//! File index.
//!
//! Built by a short-lived worker process (`beacon --index-worker <out>`) that walks the
//! file system on every CPU core and writes one packed file. The daemon memory-maps that
//! file, so names live in page cache (reclaimable by the kernel) instead of the heap, and
//! the index is available instantly at the next start.
//!
//! Layout (little endian):
//!   b"BCN2IDX1" | n_entries u64 | lower_len u64 | orig_len u64 | dirs_len u64
//!   lower names ('\n' separated) | original names | dirs ('\n' separated)
//!   offsets u32 * n | dir_ids u32 * n | is_dir u8 * n

use ignore::{WalkBuilder, WalkState};
use memchr::memmem;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const MAGIC: &[u8; 8] = b"BCN2IDX1";

#[derive(Clone, Debug)]
pub struct IndexConfig {
    pub roots: Vec<PathBuf>,
    pub exclude: Vec<String>,
    pub show_hidden: bool,
    pub max_entries: usize,
    pub max_depth: usize,
}

/// One search hit, borrowed from the index.
pub struct Hit<'a> {
    pub name: &'a str,
    pub name_lower: &'a str,
    pub dir: &'a str,
    pub is_dir: bool,
}

impl Hit<'_> {
    pub fn path(&self) -> PathBuf {
        Path::new(self.dir).join(self.name)
    }
}

pub struct FileIndex {
    map: Option<memmap2::Mmap>,
    lower: Range<usize>,
    orig: Range<usize>,
    is_dir: Range<usize>,
    offsets: Vec<u32>,
    dir_ids: Vec<u32>,
    dirs: Vec<Box<str>>,
}

impl FileIndex {
    pub fn empty() -> Self {
        FileIndex {
            map: None,
            lower: 0..0,
            orig: 0..0,
            is_dir: 0..0,
            offsets: Vec::new(),
            dir_ids: Vec::new(),
            dirs: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.offsets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.offsets.is_empty()
    }

    /// Memory-map an index file written by [`build_to_file`].
    pub fn load(path: &Path) -> std::io::Result<Self> {
        let file = File::open(path)?;
        // SAFETY: the file is written once to a temp name and atomically renamed into place,
        // so the mapped bytes never change underneath us.
        let map = unsafe { memmap2::Mmap::map(&file)? };
        let bad = || std::io::Error::new(std::io::ErrorKind::InvalidData, "bad index file");
        if map.len() < 40 || &map[..8] != MAGIC {
            return Err(bad());
        }
        let rd = |i: usize| u64::from_le_bytes(map[8 + i * 8..16 + i * 8].try_into().unwrap()) as usize;
        let (n, lower_len, orig_len, dirs_len) = (rd(0), rd(1), rd(2), rd(3));
        let mut p = 40;
        let lower = p..p + lower_len;
        p += lower_len;
        let orig = p..p + orig_len;
        p += orig_len;
        let dirs_r = p..p + dirs_len;
        p += dirs_len;
        if map.len() < p + n * 9 {
            return Err(bad());
        }
        let read_u32s = |start: usize| -> Vec<u32> {
            map[start..start + n * 4]
                .chunks_exact(4)
                .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                .collect()
        };
        let offsets = read_u32s(p);
        p += n * 4;
        let dir_ids = read_u32s(p);
        p += n * 4;
        let is_dir = p..p + n;
        let dirs = std::str::from_utf8(&map[dirs_r])
            .map_err(|_| bad())?
            .split('\n')
            .map(Box::from)
            .collect();
        Ok(FileIndex { map: Some(map), lower, orig, is_dir, offsets, dir_ids, dirs })
    }

    /// Call `f` for every name containing `key` (lower-case). Stops when `f` returns false
    /// or after `max_hits`.
    pub fn search<F: FnMut(Hit) -> bool>(&self, key: &str, max_hits: usize, mut f: F) {
        let Some(map) = &self.map else { return };
        if key.is_empty() || key.contains('\n') {
            return;
        }
        let lower = &map[self.lower.clone()];
        let orig = &map[self.orig.clone()];
        let is_dir = &map[self.is_dir.clone()];
        let finder = memmem::Finder::new(key.as_bytes());
        let n = self.offsets.len();
        let (mut start, mut hits) = (0usize, 0usize);
        while start < lower.len() {
            let Some(rel) = finder.find(&lower[start..]) else { break };
            let i = start + rel;
            let idx = self.offsets.partition_point(|&o| o as usize <= i) - 1;
            let a = self.offsets[idx] as usize;
            let end = if idx + 1 < n { self.offsets[idx + 1] as usize - 1 } else { lower.len() };
            start = end + 1;
            let (Ok(name), Ok(name_lower)) =
                (std::str::from_utf8(&orig[a..end]), std::str::from_utf8(&lower[a..end]))
            else {
                continue;
            };
            let dir = &self.dirs[self.dir_ids[idx] as usize];
            hits += 1;
            if !f(Hit { name, name_lower, dir, is_dir: is_dir[idx] != 0 }) || hits >= max_hits {
                break;
            }
        }
    }
}

/// Lower-case a name without changing its byte length (keeps both blobs aligned).
fn same_len_lower(name: &str) -> String {
    let l = name.to_lowercase();
    if l.len() == name.len() {
        l
    } else {
        name.to_ascii_lowercase()
    }
}

/// Per-thread collector: a local directory table plus (dir, name, is_dir) rows.
struct Collector {
    dirs: Vec<String>,
    dir_ids: HashMap<String, u32>,
    rows: Vec<(u32, String, bool)>,
    sink: Arc<Mutex<Vec<(Vec<String>, Vec<(u32, String, bool)>)>>>,
}

impl Drop for Collector {
    fn drop(&mut self) {
        let part = (std::mem::take(&mut self.dirs), std::mem::take(&mut self.rows));
        if let Ok(mut s) = self.sink.lock() {
            s.push(part);
        }
    }
}

/// Walk the file system in parallel and write a packed index to `out` (atomic replace).
pub fn build_to_file(cfg: &IndexConfig, out: &Path) -> std::io::Result<usize> {
    let roots: Vec<&PathBuf> = cfg.roots.iter().filter(|r| r.is_dir()).collect();
    let Some(first) = roots.first() else { return Ok(0) };
    let mut wb = WalkBuilder::new(first);
    for r in &roots[1..] {
        wb.add(r);
    }
    let exclude: Arc<HashSet<String>> = Arc::new(cfg.exclude.iter().cloned().collect());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    wb.standard_filters(false)
        .hidden(!cfg.show_hidden)
        .follow_links(false)
        .max_depth(Some(cfg.max_depth))
        .threads(threads)
        .filter_entry(move |e| {
            e.depth() == 0
                || !(e.file_type().is_some_and(|t| t.is_dir())
                    && e.file_name().to_str().is_some_and(|n| exclude.contains(n)))
        });
    let sink = Arc::new(Mutex::new(Vec::new()));
    let count = Arc::new(AtomicUsize::new(0));
    let cap = cfg.max_entries;
    wb.build_parallel().run(|| {
        let mut c = Collector {
            dirs: Vec::new(),
            dir_ids: HashMap::new(),
            rows: Vec::new(),
            sink: sink.clone(),
        };
        let count = count.clone();
        Box::new(move |res| {
            let Ok(e) = res else { return WalkState::Continue };
            if e.depth() == 0 {
                return WalkState::Continue;
            }
            if count.fetch_add(1, Ordering::Relaxed) >= cap {
                return WalkState::Quit;
            }
            let (Some(name), Some(parent)) =
                (e.file_name().to_str(), e.path().parent().and_then(|p| p.to_str()))
            else {
                return WalkState::Continue;
            };
            if name.contains('\n') || parent.contains('\n') {
                return WalkState::Continue;
            }
            let id = match c.dir_ids.get(parent) {
                Some(&id) => id,
                None => {
                    let id = c.dirs.len() as u32;
                    c.dirs.push(parent.to_owned());
                    c.dir_ids.insert(parent.to_owned(), id);
                    id
                }
            };
            let is_dir = e.file_type().is_some_and(|t| t.is_dir());
            c.rows.push((id, name.to_owned(), is_dir));
            WalkState::Continue
        })
    });

    // Merge per-thread parts into one global directory table.
    let parts = std::mem::take(&mut *sink.lock().unwrap());
    let mut dirs: Vec<String> = Vec::new();
    let mut dir_map: HashMap<String, u32> = HashMap::new();
    let (mut lower, mut orig) = (Vec::<u8>::new(), Vec::<u8>::new());
    let (mut offsets, mut ids, mut flags) = (Vec::<u32>::new(), Vec::<u32>::new(), Vec::<u8>::new());
    for (pdirs, rows) in parts {
        let remap: Vec<u32> = pdirs
            .into_iter()
            .map(|d| {
                if let Some(&id) = dir_map.get(&d) {
                    id
                } else {
                    let id = dirs.len() as u32;
                    dir_map.insert(d.clone(), id);
                    dirs.push(d);
                    id
                }
            })
            .collect();
        for (local, name, is_dir) in rows {
            if !orig.is_empty() {
                orig.push(b'\n');
                lower.push(b'\n');
            }
            offsets.push(orig.len() as u32);
            orig.extend_from_slice(name.as_bytes());
            lower.extend_from_slice(same_len_lower(&name).as_bytes());
            ids.push(remap[local as usize]);
            flags.push(is_dir as u8);
        }
    }
    let dirs_blob = dirs.join("\n");
    let n = offsets.len();

    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = out.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut w = BufWriter::new(File::create(&tmp)?);
        w.write_all(MAGIC)?;
        for v in [n, lower.len(), orig.len(), dirs_blob.len()] {
            w.write_all(&(v as u64).to_le_bytes())?;
        }
        w.write_all(&lower)?;
        w.write_all(&orig)?;
        w.write_all(dirs_blob.as_bytes())?;
        for o in &offsets {
            w.write_all(&o.to_le_bytes())?;
        }
        for d in &ids {
            w.write_all(&d.to_le_bytes())?;
        }
        w.write_all(&flags)?;
        w.flush()?;
    }
    std::fs::rename(&tmp, out)?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_load_search() {
        let base = std::env::temp_dir().join(format!("bcn-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("Docs/node_modules")).unwrap();
        std::fs::write(base.join("Docs/Invoice-001.pdf"), b"x").unwrap();
        std::fs::write(base.join("Docs/node_modules/invoice.js"), b"x").unwrap();
        std::fs::write(base.join("Résumé.txt"), b"x").unwrap();
        let cfg = IndexConfig {
            roots: vec![base.clone()],
            exclude: vec!["node_modules".into()],
            show_hidden: false,
            max_entries: 1000,
            max_depth: 10,
        };
        let out = base.join("idx.bin");
        let n = build_to_file(&cfg, &out).unwrap();
        assert_eq!(n, 3); // Docs, Invoice-001.pdf, Résumé.txt (node_modules skipped)
        let idx = FileIndex::load(&out).unwrap();
        let mut found = vec![];
        idx.search("invoice", 10, |h| {
            found.push(h.path());
            true
        });
        assert_eq!(found, vec![base.join("Docs/Invoice-001.pdf")]);
        let mut u = 0;
        idx.search("résumé", 10, |_| {
            u += 1;
            true
        });
        assert_eq!(u, 1);
        let _ = std::fs::remove_dir_all(&base);
    }
}
