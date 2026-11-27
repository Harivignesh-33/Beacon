//! User configuration (~/.config/beacon2/config.json). Unknown keys are ignored, missing ones defaulted.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// auto | dark | light
    pub theme: String,
    /// graphite (neutral) | blue (macOS-style selection) | outlined (gray + hairline)
    pub style: String,
    /// "system" (macOS blue) or "#rrggbb" — caret, text selection, and the "blue" style
    pub accent: String,
    /// key of web_shortcuts used for the "Search the web" fallback row
    pub web_engine: String,
    /// auto | gnome-terminal | any terminal accepting `-- cmd`
    pub terminal: String,
    pub file_roots: Vec<String>,
    pub file_exclude: Vec<String>,
    pub file_index_max: usize,
    pub file_index_depth: usize,
    pub show_hidden_files: bool,
    pub hide_on_blur: bool,
    pub show_preview: bool,
    pub hidden_apps: Vec<String>,
    pub max_results: usize,
    /// key -> [name, url with {q}]
    pub web_shortcuts: BTreeMap<String, (String, String)>,
}

impl Default for Config {
    fn default() -> Self {
        let web = [
            ("g", "Google", "https://www.google.com/search?q={q}"),
            ("ddg", "DuckDuckGo", "https://duckduckgo.com/?q={q}"),
            ("yt", "YouTube", "https://www.youtube.com/results?search_query={q}"),
            ("gh", "GitHub", "https://github.com/search?q={q}&type=repositories"),
            ("wiki", "Wikipedia", "https://en.wikipedia.org/w/index.php?search={q}"),
            ("maps", "Google Maps", "https://www.google.com/maps/search/{q}"),
            ("img", "Google Images", "https://www.google.com/search?tbm=isch&q={q}"),
            ("so", "Stack Overflow", "https://stackoverflow.com/search?q={q}"),
            ("tr", "Google Translate", "https://translate.google.com/?sl=auto&tl=en&text={q}"),
            ("define", "Dictionary", "https://www.google.com/search?q=define+{q}"),
            ("amz", "Amazon", "https://www.amazon.in/s?k={q}"),
            ("pypi", "PyPI", "https://pypi.org/search/?q={q}"),
            ("npm", "npm", "https://www.npmjs.com/search?q={q}"),
            ("crates", "crates.io", "https://crates.io/search?q={q}"),
            ("frappe", "Frappe Forum", "https://discuss.frappe.io/search?q={q}"),
            ("ai", "Claude", "https://claude.ai/new?q={q}"),
        ];
        Config {
            theme: "auto".into(),
            style: "outlined".into(),
            accent: "system".into(),
            web_engine: "g".into(),
            terminal: "auto".into(),
            file_roots: vec!["~".into()],
            file_exclude: [
                "node_modules", ".git", "__pycache__", "env", "venv", ".venv", "site-packages", "snap",
                "VMs", "dist", "build", "target", "logs",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            file_index_max: 2_000_000,
            file_index_depth: 12,
            show_hidden_files: false,
            hide_on_blur: true,
            show_preview: true,
            hidden_apps: vec![],
            max_results: 50,
            web_shortcuts: web
                .iter()
                .map(|(k, n, u)| (k.to_string(), (n.to_string(), u.to_string())))
                .collect(),
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Self {
        match std::fs::read(path) {
            Ok(b) => serde_json::from_slice(&b).unwrap_or_else(|e| {
                eprintln!("beacon: config error ({e}); using defaults");
                Config::default()
            }),
            Err(_) => {
                let c = Config::default();
                let _ = c.save(path);
                c
            }
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(self)?)
    }

    pub fn roots(&self, home: &Path) -> Vec<PathBuf> {
        self.file_roots
            .iter()
            .map(|r| match r.strip_prefix('~') {
                Some(rest) => home.join(rest.trim_start_matches('/')),
                None => PathBuf::from(r),
            })
            .collect()
    }
}
