//! Frecency + learned query associations ("f" -> Firefox after you pick it a few times).
//! File format is identical to Beacon 1 (Python), so history carries over.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

#[derive(Serialize, Deserialize, Default, Debug)]
pub struct History {
    /// key -> (count, last_used_unix)
    #[serde(default)]
    pub items: HashMap<String, (u32, f64)>,
    /// typed prefix -> {key: count}
    #[serde(default)]
    pub queries: HashMap<String, HashMap<String, u32>>,
}

const MAX_PREFIX: usize = 16;

fn prefix(q: &str, n: usize) -> &str {
    match q.char_indices().nth(n) {
        Some((i, _)) => &q[..i],
        None => q,
    }
}

impl History {
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(tmp, path)
    }

    pub fn boost(&self, key: &str, q: &str) -> f32 {
        let mut b = 0.0f32;
        if let Some(&(n, t)) = self.items.get(key) {
            let age_days = ((now() - t) / 86400.0) as f32;
            b += (6.0 * (1.0 + n as f32).log2()).min(20.0) * 0.5f32.powf(age_days / 21.0);
        }
        if !q.is_empty() {
            if let Some(n) = self.queries.get(prefix(q, MAX_PREFIX)).and_then(|m| m.get(key)) {
                b += (18.0 + 4.0 * *n as f32).min(32.0);
            }
        }
        b
    }

    pub fn record(&mut self, key: &str, q: &str) {
        let e = self.items.entry(key.to_owned()).or_insert((0, 0.0));
        e.0 += 1;
        e.1 = now();
        let q = q.trim().to_lowercase();
        let len = q.chars().count().min(MAX_PREFIX);
        for i in 1..=len {
            let m = self.queries.entry(prefix(&q, i).to_owned()).or_default();
            *m.entry(key.to_owned()).or_insert(0) += 1;
            if m.len() > 6 {
                let mut v: Vec<(String, u32)> = m.drain().collect();
                v.sort_by(|a, b| b.1.cmp(&a.1));
                v.truncate(6);
                m.extend(v);
            }
        }
        if self.items.len() > 3000 {
            let mut v: Vec<(String, f64)> = self.items.iter().map(|(k, v)| (k.clone(), v.1)).collect();
            v.sort_by(|a, b| a.1.total_cmp(&b.1));
            for (k, _) in v.into_iter().take(500) {
                self.items.remove(&k);
            }
        }
        if self.queries.len() > 4000 {
            let drop: Vec<String> = self.queries.keys().take(1000).cloned().collect();
            for k in drop {
                self.queries.remove(&k);
            }
        }
    }

    pub fn forget(&mut self, key: &str) {
        self.items.remove(key);
        for m in self.queries.values_mut() {
            m.remove(key);
        }
    }

    /// Most "frecent" keys, best first.
    pub fn top(&self, n: usize) -> Vec<String> {
        let t = now();
        let mut v: Vec<(&String, f64)> = self
            .items
            .iter()
            .map(|(k, &(c, last))| (k, (1.0 + c as f64).log2() * 0.5f64.powf((t - last) / 86400.0 / 7.0)))
            .collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v.into_iter().take(n).map(|(k, _)| k.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learns() {
        let mut h = History::default();
        assert_eq!(h.boost("app:firefox", "f"), 0.0);
        h.record("app:firefox", "fi");
        assert!(h.boost("app:firefox", "f") > 20.0);
        assert!(h.boost("app:firefox", "fi") > 20.0);
        assert_eq!(h.top(1), vec!["app:firefox".to_string()]);
        let json = serde_json::to_string(&h).unwrap();
        assert!(json.contains("[1,")); // same [count, ts] shape as Beacon 1
    }
}
