use beacon_core::index::{build_to_file, FileIndex, IndexConfig};
use std::time::Instant;
fn rss_anon() -> String {
    std::fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("RssAnon")).unwrap().to_string()
}
fn main() {
    let home = std::env::var("HOME").unwrap();
    let cfg = IndexConfig {
        roots: vec![home.clone().into()],
        exclude: ["node_modules", ".git", "__pycache__", "env", "venv", ".venv", "site-packages", "snap", "VMs", "dist", "build", "target", "logs"].iter().map(|s| s.to_string()).collect(),
        show_hidden: false, max_entries: 2_000_000, max_depth: 10,
    };
    let out = std::env::temp_dir().join("bcn-bench.idx");
    let t = Instant::now();
    let n = build_to_file(&cfg, &out).unwrap();
    println!("walk+write: {n} entries in {:?}", t.elapsed());
    drop(cfg);
    let t = Instant::now();
    let idx = FileIndex::load(&out).unwrap();
    println!("load: {:?}  {}", t.elapsed(), rss_anon());
    for q in ["invoice", "set", "netzwerk", "a", "zzqx"] {
        let t = Instant::now();
        let mut hits = 0;
        idx.search(q, usize::MAX, |_| { hits += 1; true });
        println!("search {q:10} {hits:7} hits in {:?}", t.elapsed());
    }
}
