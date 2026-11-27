//! Search engine: providers produce scored items; the engine merges, caps and groups them.

use crate::config::Config;
use crate::ui::Ui;
use crate::util::*;
use beacon_core::calc;
use beacon_core::history::History;
use beacon_core::index::FileIndex;
use beacon_core::matcher::score_fields;
use gtk::{gio, glib, prelude::*};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

pub type Run = Rc<dyn Fn(&Rc<Ui>)>;

#[derive(Clone)]
pub struct Action {
    pub title: String,
    pub icon: &'static str,
    pub keep_open: bool,
    pub run: Run,
}

impl Action {
    pub fn new(title: impl Into<String>, icon: &'static str, f: impl Fn(&Rc<Ui>) + 'static) -> Self {
        Action { title: title.into(), icon, keep_open: false, run: Rc::new(f) }
    }
    pub fn keep_open(mut self) -> Self {
        self.keep_open = true;
        self
    }
}

#[derive(Clone)]
#[allow(dead_code)] // Text: used by emoji provider (phase 2)
pub enum Icon {
    G(gio::Icon),
    Name(String),
    Thumb(PathBuf),
    Text(String),
}

#[derive(Clone, Default)]
pub struct Preview {
    pub big: Option<String>,
    pub desc: Option<String>,
    pub meta: Vec<(String, String)>,
    /// file preview computed lazily on selection
    pub file: Option<(PathBuf, bool)>,
    pub text: Option<String>,
}

#[derive(Clone)]
pub struct Item {
    pub title: String,
    pub subtitle: String,
    pub icon: Icon,
    pub score: f32,
    pub group: String,
    pub key: Option<String>,
    pub actions: Vec<Action>,
    pub preview: Preview,
    pub complete: Option<String>,
    pub copy: Option<String>,
    pub highlight: bool,
}

impl Item {
    pub fn new(title: impl Into<String>, subtitle: impl Into<String>, icon: Icon, score: f32, group: &str) -> Self {
        Item {
            title: title.into(),
            subtitle: subtitle.into(),
            icon,
            score,
            group: group.into(),
            key: None,
            actions: vec![],
            preview: Preview::default(),
            complete: None,
            copy: None,
            highlight: true,
        }
    }

    pub fn with_copy(mut self, text: impl Into<String>) -> Self {
        let t: String = text.into();
        if !self.actions.iter().any(|a| a.title.starts_with("Copy")) {
            let c = t.clone();
            self.actions.push(Action::new("Copy", "edit-copy-symbolic", move |_| copy(&c)));
        }
        self.copy = Some(t);
        self
    }
}

fn name(s: &str) -> Icon {
    Icon::Name(s.to_owned())
}

// ───────────────────────── apps ─────────────────────────

struct AppEntry {
    info: Option<gio::AppInfo>,
    path: Option<PathBuf>, // AppImage
    id: String,
    name: String,
    generic: String,
    keywords: String,
    exe: String,
    desc: String,
    panel: bool,
    key: String,
}

fn load_apps(hidden: &[String]) -> Vec<AppEntry> {
    let mut out = Vec::new();
    for a in gio::AppInfo::all() {
        let id = a.id().map(|s| s.to_string()).unwrap_or_default();
        let panel = id.starts_with("gnome-") && id.ends_with("-panel.desktop");
        if (!panel && !a.should_show()) || hidden.contains(&id) {
            continue;
        }
        let d = a.downcast_ref::<gio::DesktopAppInfo>();
        out.push(AppEntry {
            name: a.display_name().to_string(),
            generic: d.and_then(|d| d.generic_name()).map(|s| s.to_string()).unwrap_or_default(),
            keywords: d
                .map(|d| d.keywords().iter().map(|k| k.as_str()).collect::<Vec<_>>().join(" "))
                .unwrap_or_default(),
            exe: a.executable().file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            desc: a.description().map(|s| s.to_string()).unwrap_or_default(),
            key: format!("{}{}", if panel { "set:" } else { "app:" }, id),
            panel,
            id,
            path: None,
            info: Some(a),
        });
    }
    if let Ok(rd) = std::fs::read_dir(home().join("Applications")) {
        for e in rd.flatten() {
            let fname = e.file_name().to_string_lossy().into_owned();
            if !fname.to_lowercase().ends_with(".appimage") {
                continue;
            }
            let stem = &fname[..fname.len() - 9];
            let nice = stem.split(['_', '-']).take_while(|p| !p.chars().next().is_some_and(|c| c.is_ascii_digit()))
                .collect::<Vec<_>>()
                .join(" ");
            let path = e.path();
            out.push(AppEntry {
                info: None,
                key: format!("appimage:{}", path.display()),
                name: if nice.is_empty() { fname.clone() } else { nice },
                generic: "AppImage".into(),
                keywords: fname.clone(),
                exe: fname.clone(),
                desc: path.display().to_string(),
                panel: false,
                id: fname,
                path: Some(path),
            });
        }
    }
    out
}

// ───────────────────────── engine ─────────────────────────

pub struct Engine {
    pub cfg: Config,
    pub history: History,
    apps: Vec<AppEntry>,
    pub files: FileIndex,
    pub indexing: bool,
    pub dropped: HashSet<PathBuf>,
    recent: Vec<PathBuf>,
    recent_rank: HashMap<PathBuf, usize>,
    recent_mtime: Option<SystemTime>,
    special: Vec<(PathBuf, &'static str)>,
    user_dirs: Vec<PathBuf>,
    exes: Option<HashSet<String>>,
}

const GROUP_LIMITS: &[(&str, usize)] =
    &[("Applications", 6), ("Settings", 4), ("System", 5), ("Files", 8), ("Commands", 2)];

impl Engine {
    pub fn new(cfg: Config, history: History) -> Self {
        use glib::UserDirectory as U;
        let mut special = vec![(home(), "user-home")];
        for (d, icon) in [
            (U::Downloads, "folder-download"),
            (U::Documents, "folder-documents"),
            (U::Pictures, "folder-pictures"),
            (U::Music, "folder-music"),
            (U::Videos, "folder-videos"),
            (U::Desktop, "user-desktop"),
            (U::Templates, "folder-templates"),
            (U::PublicShare, "folder-publicshare"),
        ] {
            if let Some(p) = glib::user_special_dir(d) {
                special.push((p, icon));
            }
        }
        let user_dirs = special.iter().skip(1).map(|(p, _)| p.clone()).collect();
        let apps = load_apps(&cfg.hidden_apps);
        Engine {
            cfg,
            history,
            apps,
            files: FileIndex::empty(),
            indexing: false,
            dropped: HashSet::new(),
            recent: vec![],
            recent_rank: HashMap::new(),
            recent_mtime: None,
            special,
            user_dirs,
            exes: None,
        }
    }

    pub fn reload_apps(&mut self) {
        self.apps = load_apps(&self.cfg.hidden_apps);
    }

    // ---------- results ----------

    fn app_item(&self, e: &AppEntry, score: f32) -> Item {
        if let Some(path) = &e.path {
            let p = path.clone();
            let mut it = Item::new(&e.name, format!("AppImage · {}", tilde(&e.desc)), name("application-x-executable"), score, "Applications");
            it.key = Some(e.key.clone());
            it.actions.push(Action::new("Open", "media-playback-start-symbolic", move |_| {
                spawn(&[&p.to_string_lossy()]);
            }));
            return it;
        }
        let info = e.info.clone().unwrap();
        let icon = info.icon().map(Icon::G).unwrap_or_else(|| name("application-x-executable"));
        let (sub, group) = if e.panel {
            ("Settings".to_string(), "Settings")
        } else {
            (if !e.generic.is_empty() { e.generic.clone() } else if !e.desc.is_empty() { e.desc.clone() } else { "Application".into() }, "Applications")
        };
        let mut it = Item::new(&e.name, sub.clone(), icon, score, group);
        it.key = Some(e.key.clone());
        let i2 = info.clone();
        it.actions.push(Action::new("Open", "media-playback-start-symbolic", move |_| launch_app(&i2, None, &[])));
        if let Some(d) = info.downcast_ref::<gio::DesktopAppInfo>() {
            for act in d.list_actions() {
                let (i3, a) = (info.clone(), act.to_string());
                it.actions.push(Action::new(d.action_name(&act).to_string(), "go-next-symbolic", move |_| {
                    launch_app(&i3, Some(&a), &[])
                }));
            }
            if let Some(f) = d.filename() {
                it.actions.push(Action::new("Show .desktop file", "folder-symbolic", move |_| show_in_folder(&f)));
            }
        }
        let id = e.id.clone();
        it.actions.push(Action::new("Hide from Beacon", "view-conceal-symbolic", move |ui| ui.hide_app(&id)));
        let mut meta = vec![];
        if let Some(c) = info.commandline() {
            meta.push(("Command".into(), c.to_string_lossy().into_owned()));
        }
        meta.push(("ID".into(), e.id.clone()));
        if let Some(&(n, t)) = self.history.items.get(&e.key) {
            meta.push(("Used".into(), format!("{n}× · last {}", pretty_ago(t))));
        }
        it.preview = Preview { desc: (!e.desc.is_empty() && e.desc != sub).then(|| e.desc.clone()), meta, ..Default::default() };
        it
    }

    fn apps_query(&self, q: &str, out: &mut Vec<Item>) {
        for e in &self.apps {
            let s = score_fields(q, &[(&e.name, 1.0), (&e.generic, 0.78), (&e.keywords, 0.72), (&e.exe, 0.8)]);
            if s < if e.panel { 34.0 } else { 26.0 } {
                continue;
            }
            out.push(self.app_item(e, if e.panel { s * 0.86 } else { s + 6.0 }));
        }
    }

    pub fn icon_for(&self, path: &Path, is_dir: bool) -> Icon {
        if is_dir {
            let i = self.special.iter().find(|(p, _)| p == path).map_or("folder", |(_, i)| *i);
            return name(i);
        }
        if let Ok(uri) = glib::filename_to_uri(path, None) {
            let h = glib::compute_checksum_for_data(glib::ChecksumType::Md5, uri.as_bytes());
            if let Some(h) = h {
                for size in ["normal", "large"] {
                    let t = glib::user_cache_dir().join("thumbnails").join(size).join(format!("{h}.png"));
                    if t.exists() {
                        return Icon::Thumb(t);
                    }
                }
            }
        }
        let (ct, _) = gio::content_type_guess(Some(path), &[]);
        Icon::G(gio::content_type_get_icon(&ct))
    }

    pub fn file_item(&self, path: &Path, is_dir: bool, score: f32) -> Item {
        let fname = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
        let dir = path.parent().map(|p| tilde(&p.to_string_lossy())).unwrap_or_default();
        let mut it = Item::new(&fname, dir, self.icon_for(path, is_dir), score, "Files");
        it.key = Some(format!("file:{}", path.display()));
        let p = path.to_path_buf();
        let p1 = p.clone();
        it.actions.push(Action::new("Open", "document-open-symbolic", move |_| open_path(&p1)));
        let p2 = p.clone();
        it.actions.push(Action::new("Show in Files", "folder-open-symbolic", move |_| show_in_folder(&p2)));
        let p3 = p.clone();
        it.actions.push(Action::new("Copy path", "edit-copy-symbolic", move |_| copy(&p3.to_string_lossy())));
        let cwd = if is_dir { p.clone() } else { p.parent().map(Path::to_path_buf).unwrap_or_else(home) };
        it.actions.push(Action::new("Open terminal here", "utilities-terminal-symbolic", move |ui| {
            terminal(&ui.terminal_cfg(), None, Some(&cwd))
        }));
        if which("code").is_some() {
            let p4 = p.clone();
            it.actions.push(Action::new("Open in VS Code", "text-editor-symbolic", move |_| {
                spawn(&["code", &p4.to_string_lossy()]);
            }));
        }
        let n2 = fname.clone();
        it.actions.push(Action::new("Copy name", "edit-copy-symbolic", move |_| copy(&n2)));
        let p6 = p.clone();
        it.actions.push(Action::new("Move to Trash", "user-trash-symbolic", move |ui| ui.trash(&p6)));
        it.copy = Some(p.to_string_lossy().into_owned());
        it.preview.file = Some((p, is_dir));
        let t = tilde(&path.to_string_lossy());
        it.complete = Some(if is_dir { format!("{t}/") } else { t });
        it
    }

    fn load_recent(&mut self) {
        let path = glib::user_data_dir().join("recently-used.xbel");
        let Ok(mt) = std::fs::metadata(&path).and_then(|m| m.modified()) else { return };
        if self.recent_mtime == Some(mt) {
            return;
        }
        self.recent_mtime = Some(mt);
        let Ok(xml) = std::fs::read_to_string(&path) else { return };
        let mut items: Vec<(String, String)> = Vec::new();
        for chunk in xml.split("<bookmark ").skip(1) {
            let head = chunk.split('>').next().unwrap_or("");
            let attr = |n: &str| {
                head.split(&format!("{n}=\"")).nth(1).and_then(|r| r.split('"').next()).map(str::to_owned)
            };
            if let Some(href) = attr("href").filter(|h| h.starts_with("file://")) {
                let when = attr("visited").or_else(|| attr("modified")).unwrap_or_default();
                items.push((when, href.replace("&amp;", "&")));
            }
        }
        items.sort_by(|a, b| b.0.cmp(&a.0));
        self.recent = items
            .into_iter()
            .take(400)
            .filter_map(|(_, h)| glib::filename_from_uri(&h).ok().map(|(p, _)| p))
            .filter(|p| p.exists())
            .collect();
        self.recent_rank = self.recent.iter().enumerate().map(|(i, p)| (p.clone(), i)).collect();
    }

    fn files_query(&mut self, q: &str, limit: usize, out: &mut Vec<Item>) {
        if q.chars().count() < 2 {
            return;
        }
        self.load_recent();
        let words: Vec<&str> = q.split_whitespace().collect();
        let Some(&key) = words.iter().max_by_key(|w| w.len()) else { return };
        let others: Vec<&str> = words.iter().copied().filter(|w| *w != key).collect();
        let max_hits = if key.len() <= 3 { 3000 } else { 15000 };
        let mut scored: Vec<(f32, PathBuf, bool)> = Vec::new();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let score = |name: &str, path: &Path, is_dir: bool, rank: Option<usize>, user_dirs: &[PathBuf]| -> f32 {
            let stem = if is_dir { name } else { name.rsplit_once('.').map_or(name, |(s, _)| s) };
            let mut s = if stem == key || name == key {
                70.0
            } else if name.starts_with(key) {
                60.0
            } else {
                let i = name.find(key).unwrap_or(0);
                if i == 0 || !name[..i].chars().next_back().is_some_and(char::is_alphanumeric) { 52.0 } else { 44.0 }
            };
            let depth = path.components().count() as f32 - 4.0;
            s -= (depth - 1.0).max(0.0) * 1.3;
            if let Some(r) = rank {
                s += 26.0 - r as f32 * 0.05;
            }
            if user_dirs.iter().any(|d| path.starts_with(d)) {
                s += 6.0;
            }
            if is_dir {
                s += 2.0;
            }
            s
        };
        let user_dirs = self.user_dirs.clone();
        self.files.search(key, max_hits, |h| {
            if others.is_empty() || {
                let full = format!("{}/{}", h.dir, h.name).to_lowercase();
                others.iter().all(|w| full.contains(w))
            } {
                let path = h.path();
                if !self.dropped.contains(&path) {
                    let s = score(h.name_lower, &path, h.is_dir, self.recent_rank.get(&path).copied(), &user_dirs);
                    seen.insert(path.clone());
                    scored.push((s, path, h.is_dir));
                }
            }
            true
        });
        for p in &self.recent {
            let n = p.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            if n.contains(key) && !seen.contains(p) {
                let full = p.to_string_lossy().to_lowercase();
                if others.iter().all(|w| full.contains(w)) {
                    let d = p.is_dir();
                    scored.push((score(&n, p, d, self.recent_rank.get(p).copied(), &user_dirs), p.clone(), d));
                }
            }
        }
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (s, p, d) in scored.into_iter().take(limit) {
            out.push(self.file_item(&p, d, s));
        }
    }

    fn paths_query(&self, raw: &str) -> Vec<Item> {
        let text = raw.trim();
        let full = if let Some(rest) = text.strip_prefix('~') {
            home().join(rest.trim_start_matches('/'))
        } else {
            PathBuf::from(text)
        };
        let (dir, pre) = if text.ends_with('/') || text == "~" {
            (full.clone(), String::new())
        } else {
            (
                full.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("/")),
                full.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            )
        };
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return vec![Item::new("No such folder", tilde(&dir.to_string_lossy()), name("dialog-warning-symbolic"), 10.0, "Files")];
        };
        let pl = pre.to_lowercase();
        let mut found: Vec<(f32, String, PathBuf, bool)> = rd
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with('.') && !pre.starts_with('.') {
                    return None;
                }
                let nl = n.to_lowercase();
                if !pl.is_empty() && !nl.contains(&pl) {
                    return None;
                }
                let is_dir = e.path().is_dir();
                let s = if nl.starts_with(&pl) { 80.0 } else { 60.0 } + if is_dir { 5.0 } else { 0.0 };
                Some((s, nl, e.path(), is_dir))
            })
            .collect();
        found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut out = vec![];
        if pre.is_empty() {
            let mut it = self.file_item(&dir, true, 200.0);
            it.title = format!("Open {}", dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or("/".into()));
            out.push(it);
        }
        for (s, _, p, d) in found.into_iter().take(80) {
            out.push(self.file_item(&p, d, s));
        }
        out
    }

    fn calc_query(&self, raw: &str, forced: bool, out: &mut Vec<Item>) {
        let text = raw.trim().trim_start_matches('=').trim();
        if text.is_empty() {
            return;
        }
        if let Some((s, desc)) = calc::base_convert(text) {
            let mut it = Item::new(&s, &desc, name("accessories-calculator"), 150.0, "Calculator").with_copy(s.clone());
            it.highlight = false;
            it.preview = Preview { big: Some(s), desc: Some(format!("{desc} =")), ..Default::default() };
            out.push(it);
            return;
        }
        if !forced && !calc::looks_like_math(text) {
            return;
        }
        let Some(v) = calc::evaluate(text) else {
            if forced {
                out.push(Item::new("…", "Keep typing an expression", name("accessories-calculator"), 200.0, "Calculator"));
            }
            return;
        };
        let pretty = calc::format_num(v);
        let plain = calc::plain_num(v);
        let mut it = Item::new(&pretty, format!("{text} ="), name("accessories-calculator"), 150.0, "Calculator");
        it.highlight = false;
        let (p1, p2, eq) = (plain.clone(), pretty.clone(), format!("{text} = {pretty}"));
        it.actions.push(Action::new("Copy result", "edit-copy-symbolic", move |_| copy(&p1)));
        it.actions.push(Action::new("Copy formatted", "edit-copy-symbolic", move |_| copy(&p2)));
        it.actions.push(Action::new("Copy equation", "edit-copy-symbolic", move |_| copy(&eq)));
        it.copy = Some(plain);
        let mut meta = vec![];
        if v.fract() == 0.0 && v.abs() < 9.0e15 {
            let n = v as i64;
            meta.push(("Hex".into(), format!("{n:#x}")));
            meta.push(("Binary".into(), format!("{n:#b}")));
            meta.push(("Octal".into(), format!("{n:#o}")));
            if let Some(r) = calc::to_roman(n.unsigned_abs()) {
                meta.push(("Roman".into(), r));
            }
        } else {
            meta.push(("Scientific".into(), format!("{v:.6e}")));
        }
        it.preview = Preview { big: Some(pretty), desc: Some(format!("{text} =")), meta, ..Default::default() };
        out.push(it);
    }

    fn web_item(&self, key: &str, text: &str, score: f32, group: &str) -> Option<Item> {
        let (wname, url) = self.cfg.web_shortcuts.get(key)?;
        let full = url.replace("{q}", &glib::uri_escape_string(text, None::<&str>, true));
        let mut it = Item::new(format!("Search {wname} for “{text}”"), format!("{key} · {full}"), name("web-browser"), score, group);
        it.highlight = false;
        let (f1, f2) = (full.clone(), full);
        it.actions.push(Action::new("Open", "web-browser-symbolic", move |_| open_uri(&f1)));
        it.actions.push(Action::new("Copy URL", "edit-copy-symbolic", move |_| copy(&f2)));
        Some(it)
    }

    fn url_item(raw: &str) -> Option<Item> {
        let t = raw.trim();
        if t.contains(' ') || t.len() < 4 {
            return None;
        }
        let lower = t.to_lowercase();
        let has_scheme = lower.starts_with("http://") || lower.starts_with("https://");
        let host = lower.trim_start_matches("http://").trim_start_matches("https://");
        let host = host.split(['/', '?', '#']).next().unwrap_or("");
        let host_only = host.split(':').next().unwrap_or("");
        let is_local = host_only == "localhost" || host_only.ends_with(".localhost");
        let is_ip = host_only.split('.').count() == 4 && host_only.split('.').all(|p| p.parse::<u8>().is_ok());
        let tld = host_only.rsplit('.').next().unwrap_or("");
        let looks_domain = host_only.contains('.')
            && tld.len() >= 2
            && tld.chars().all(|c| c.is_ascii_alphabetic())
            && host_only.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
        let file_ext = ["py", "js", "json", "txt", "md", "pdf", "png", "jpg", "csv", "xlsx", "docx", "html", "css", "sh", "log", "rs", "toml"];
        if !has_scheme && looks_domain && !host.contains('/') && file_ext.contains(&tld) && !lower.contains('/') {
            return None;
        }
        if !(has_scheme || is_local || is_ip || looks_domain) {
            return None;
        }
        let full = if has_scheme {
            t.to_owned()
        } else if is_local || is_ip {
            format!("http://{t}")
        } else {
            format!("https://{t}")
        };
        let mut it = Item::new(format!("Open {t}"), &full, name("web-browser"), 160.0, "Web");
        it.highlight = false;
        let (f1, f2) = (full.clone(), full);
        it.actions.push(Action::new("Open in browser", "web-browser-symbolic", move |_| open_uri(&f1)));
        it.actions.push(Action::new("Copy URL", "edit-copy-symbolic", move |_| copy(&f2)));
        Some(it)
    }

    fn system_query(&self, q: &str, out: &mut Vec<Item>) {
        // parametric commands
        let words: Vec<&str> = q.split_whitespace().collect();
        if let [w, n] = words.as_slice() {
            let num = n.trim_end_matches('%').parse::<u32>().ok();
            match (*w, num) {
                ("vol" | "volume", Some(v)) => {
                    let v = v.min(150);
                    let mut it = Item::new(format!("Set volume to {v}%"), "Default output", name("audio-volume-high"), 190.0, "System");
                    it.actions.push(Action::new("Set volume", "audio-volume-high-symbolic", move |_| {
                        spawn(&["wpctl", "set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{v}%")]);
                    }));
                    out.push(it);
                }
                ("brightness" | "bright", Some(v)) => {
                    let v = v.min(100);
                    let mut it = Item::new(format!("Set brightness to {v}%"), "Built-in display", name("display-brightness"), 190.0, "System");
                    it.actions.push(Action::new("Set brightness", "display-brightness-symbolic", move |_| {
                        spawn(&["gdbus", "call", "--session", "--dest", "org.gnome.SettingsDaemon.Power",
                            "--object-path", "/org/gnome/SettingsDaemon/Power", "--method",
                            "org.freedesktop.DBus.Properties.Set", "org.gnome.SettingsDaemon.Power.Screen",
                            "Brightness", &format!("<int32 {v}>")]);
                    }));
                    out.push(it);
                }
                ("wifi" | "wi-fi", None) if *n == "on" || *n == "off" => {
                    let st = n.to_string();
                    let mut it = Item::new(format!("Turn Wi-Fi {n}"), "", name("network-wireless"), 190.0, "System");
                    it.actions.push(Action::new("Apply", "network-wireless-symbolic", move |_| {
                        spawn(&["nmcli", "radio", "wifi", &st]);
                    }));
                    out.push(it);
                }
                ("bluetooth" | "bt", None) if *n == "on" || *n == "off" => {
                    let cmd = if *n == "on" { "unblock" } else { "block" };
                    let mut it = Item::new(format!("Turn Bluetooth {n}"), "", name("bluetooth"), 190.0, "System");
                    it.actions.push(Action::new("Apply", "bluetooth-symbolic", move |_| {
                        spawn(&["rfkill", cmd, "bluetooth"]);
                    }));
                    out.push(it);
                }
                _ => {}
            }
        }
        for c in system_commands() {
            let s = score_fields(q, &[(c.title, 1.0), (c.keywords, 0.85)]);
            if s >= 30.0 {
                let mut it = Item::new(c.title, (c.subtitle)(), name(c.icon), s * 0.95, "System");
                it.key = Some(format!("sys:{}", c.id));
                let f = c.run;
                it.actions.push(Action::new(c.title.trim_end_matches('…'), c.icon, move |ui| f(ui)));
                out.push(it);
            }
        }
    }

    fn shell_query(&mut self, raw: &str, out: &mut Vec<Item>) {
        let t = raw.trim();
        if let Some(cmd) = t.strip_prefix('>') {
            let cmd = cmd.trim().to_owned();
            if cmd.is_empty() {
                out.push(Item::new("Type a command to run in a terminal", "e.g.  > htop", name("utilities-terminal"), 200.0, "Shell"));
                return;
            }
            out.push(terminal_item(&cmd, 200.0, "Shell"));
            return;
        }
        let head = t.split(' ').next().unwrap_or("");
        if head.is_empty() || head.starts_with('.') {
            return;
        }
        let exes = self.exes.get_or_insert_with(|| {
            let mut s = HashSet::new();
            if let Some(paths) = std::env::var_os("PATH") {
                for d in std::env::split_paths(&paths) {
                    if let Ok(rd) = std::fs::read_dir(d) {
                        s.extend(rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()));
                    }
                }
            }
            s
        });
        if exes.contains(head) {
            out.push(terminal_item(t, 34.0, "Commands"));
        }
    }

    fn help() -> Vec<Item> {
        let rows: &[(&str, &str, &str, &str)] = &[
            ("", "Apps, settings, files", "Just type — fuzzy and initials (“vsc”)", "system-search"),
            ("~/", "Browse folders", "Tab completes a path", "folder"),
            ("'", "Files only", "' invoice — more file results", "folder-documents"),
            ("=", "Calculator", "2^10 + 15%  ·  sqrt(2)  ·  20% of 450  ·  255 in hex", "accessories-calculator"),
            ("g ", "Web search", "g / yt / gh / wiki / maps / so / tr / ai <query>", "web-browser"),
            ("> ", "Run in terminal", "> htop", "utilities-terminal"),
            ("", "System", "lock · sleep · wifi off · volume 40 · mute · dark mode · empty trash", "preferences-system"),
            ("", "Keys", "↵ open · Ctrl ↵ second action · Tab complete/actions · Ctrl K actions · Alt 1-9 · Ctrl C copy", "input-keyboard"),
        ];
        rows.iter()
            .enumerate()
            .map(|(i, (prefix, title, sub, icon))| {
                let mut it = Item::new(*title, *sub, name(icon), 300.0 - i as f32, "Help");
                it.highlight = false;
                if !prefix.is_empty() {
                    let p = prefix.to_string();
                    it.complete = Some(p.clone());
                    it.actions.push(Action::new("Use", "go-next-symbolic", move |ui| ui.set_text(&p)).keep_open());
                }
                it
            })
            .collect()
    }

    pub fn resolve(&self, key: &str) -> Option<Item> {
        if let Some(p) = key.strip_prefix("file:") {
            let p = Path::new(p);
            return p.exists().then(|| self.file_item(p, p.is_dir(), 0.0));
        }
        if key.starts_with("app:") || key.starts_with("set:") || key.starts_with("appimage:") {
            return self.apps.iter().find(|e| e.key == key).map(|e| self.app_item(e, 0.0));
        }
        if let Some(id) = key.strip_prefix("sys:") {
            let c = system_commands().into_iter().find(|c| c.id == id)?;
            let mut it = Item::new(c.title, (c.subtitle)(), name(c.icon), 0.0, "System");
            it.key = Some(key.to_owned());
            let f = c.run;
            it.actions.push(Action::new(c.title.trim_end_matches('…'), c.icon, move |ui| f(ui)));
            return Some(it);
        }
        None
    }

    /// Returns (items, mode label for the chip).
    pub fn search(&mut self, raw: &str) -> (Vec<Item>, &'static str) {
        let text = raw.trim();
        let q = text.to_lowercase();
        if q.is_empty() {
            let mut out = vec![];
            for key in self.history.top(14) {
                if let Some(mut it) = self.resolve(&key) {
                    it.group = "Suggestions".into();
                    out.push(it);
                }
                if out.len() >= 8 {
                    break;
                }
            }
            return (out, "");
        }
        if q == "?" || q == "help" {
            return (Self::help(), "Help");
        }
        if text.starts_with('/') || text.starts_with('~') {
            return (self.paths_query(text), "Folders");
        }
        if text.starts_with('>') {
            let mut out = vec![];
            self.shell_query(text, &mut out);
            return (out, "Terminal");
        }
        if text.starts_with('=') {
            let mut out = vec![];
            self.calc_query(text, true, &mut out);
            return (out, "Calculator");
        }
        if let Some(sub) = text.strip_prefix('\'').or_else(|| q.strip_prefix("f ").map(|_| &text[2..])) {
            let sub = sub.trim().to_lowercase();
            let mut out = vec![];
            self.files_query(&sub, 40, &mut out);
            for it in &mut out {
                if let Some(k) = &it.key {
                    it.score += self.history.boost(k, &sub);
                }
            }
            out.sort_by(|a, b| b.score.total_cmp(&a.score));
            return (out, "Files");
        }

        let mut out: Vec<Item> = Vec::new();
        let mut mode = "";
        let (head, rest) = text.split_once(' ').unwrap_or((text, ""));
        let prefixed = !rest.trim().is_empty() && self.cfg.web_shortcuts.contains_key(&head.to_lowercase());
        if prefixed {
            if let Some(it) = self.web_item(&head.to_lowercase(), rest.trim(), 210.0, "Web") {
                out.push(it);
                mode = "Web";
            }
        }
        self.calc_query(text, false, &mut out);
        if let Some(it) = Self::url_item(text) {
            out.push(it);
        }
        self.system_query(&q, &mut out);
        self.shell_query(text, &mut out);
        self.apps_query(&q, &mut out);
        self.files_query(&q, 8, &mut out);
        for it in &mut out {
            if let Some(k) = &it.key {
                it.score += self.history.boost(k, &q);
            }
        }
        out.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut counts: HashMap<String, usize> = HashMap::new();
        out.retain(|it| {
            let lim = GROUP_LIMITS.iter().find(|(g, _)| *g == it.group).map_or(12, |(_, n)| *n);
            let c = counts.entry(it.group.clone()).or_default();
            *c += 1;
            *c <= lim
        });
        let mut out = arrange(out);
        if !prefixed {
            let engine = self.cfg.web_engine.clone();
            if let Some(it) = self.web_item(&engine, text, 1.0, "Search the Web") {
                out.push(it);
            }
            if engine != "ai" {
                if let Some(it) = self.web_item("ai", text, 0.5, "Search the Web") {
                    out.push(it);
                }
            }
        }
        out.truncate(self.cfg.max_results.max(10));
        (out, mode)
    }
}

/// Spotlight-style ordering: Top Hit, then groups ordered by their best score.
fn arrange(mut items: Vec<Item>) -> Vec<Item> {
    if items.is_empty() {
        return items;
    }
    const NOT_TOP: &[&str] = &["Calculator", "Web", "System", "Shell", "Commands", "Help"];
    if items[0].score >= 60.0 && !NOT_TOP.contains(&items[0].group.as_str()) {
        items[0].group = "Top Hit".into();
    }
    let top = items.remove(0);
    let mut order: Vec<String> = vec![];
    let mut groups: HashMap<String, Vec<Item>> = HashMap::new();
    for it in items {
        if !groups.contains_key(&it.group) {
            order.push(it.group.clone());
        }
        groups.entry(it.group.clone()).or_default().push(it);
    }
    let mut out = vec![top];
    for g in order {
        out.extend(groups.remove(&g).unwrap_or_default());
    }
    out
}

/// "Open with …" entries — computed only when the action panel opens (mime lookups are not free).
pub fn open_with_actions(path: &Path) -> Vec<Action> {
    let (ct, _) = gio::content_type_guess(Some(path), &[]);
    gio::AppInfo::all_for_type(&ct)
        .into_iter()
        .take(6)
        .map(|app| {
            let p = path.to_path_buf();
            let title = format!("Open with {}", app.display_name());
            Action::new(title, "document-open-symbolic", move |_| launch_app(&app, None, &[p.clone()]))
        })
        .collect()
}

fn terminal_item(cmd: &str, score: f32, group: &str) -> Item {
    let mut it = Item::new(format!("Run in terminal: {cmd}"), "Opens a terminal and keeps it open", name("utilities-terminal"), score, group);
    it.highlight = false;
    let (c1, c2) = (cmd.to_owned(), cmd.to_owned());
    it.actions.push(Action::new("Run in terminal", "utilities-terminal-symbolic", move |ui| {
        terminal(&ui.terminal_cfg(), Some(&c1), None)
    }));
    it.actions.push(Action::new("Run silently", "system-run-symbolic", move |_| {
        sh(&c2);
    }));
    it
}

// ───────────────────────── system commands ─────────────────────────

pub struct SysCmd {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: Box<dyn Fn() -> String>,
    pub icon: &'static str,
    pub keywords: &'static str,
    pub run: Rc<dyn Fn(&Rc<Ui>)>,
}

fn sub(s: &'static str) -> Box<dyn Fn() -> String> {
    Box::new(move || s.to_string())
}

fn cmd(argv: &'static [&'static str]) -> Rc<dyn Fn(&Rc<Ui>)> {
    Rc::new(move |_| {
        spawn(argv);
    })
}

fn color_scheme() -> String {
    gsettings_string("org.gnome.desktop.interface", "color-scheme").unwrap_or_default()
}

pub fn system_commands() -> Vec<SysCmd> {
    let mut v = vec![
        SysCmd { id: "lock", title: "Lock Screen", subtitle: sub("Lock the session"), icon: "system-lock-screen", keywords: "lock screen away", run: cmd(&["loginctl", "lock-session"]) },
        SysCmd { id: "suspend", title: "Sleep", subtitle: sub("Suspend the computer"), icon: "weather-clear-night", keywords: "suspend sleep standby", run: cmd(&["systemctl", "suspend"]) },
        SysCmd { id: "logout", title: "Log Out…", subtitle: sub("End this session"), icon: "system-log-out", keywords: "logout log out sign out", run: cmd(&["gnome-session-quit", "--logout"]) },
        SysCmd { id: "reboot", title: "Restart…", subtitle: sub("Restart the computer"), icon: "system-reboot", keywords: "restart reboot", run: cmd(&["gnome-session-quit", "--reboot"]) },
        SysCmd { id: "poweroff", title: "Shut Down…", subtitle: sub("Power off the computer"), icon: "system-shutdown", keywords: "shutdown shut down power off turn off", run: cmd(&["gnome-session-quit", "--power-off"]) },
        SysCmd {
            id: "dark", title: "Toggle Dark Mode",
            subtitle: Box::new(|| if color_scheme() == "prefer-dark" { "Currently dark".into() } else { "Currently light".into() }),
            icon: "weather-clear-night-symbolic", keywords: "dark mode light mode theme appearance night",
            run: Rc::new(|_| {
                let s = gio::Settings::new("org.gnome.desktop.interface");
                let dark = s.string("color-scheme") == "prefer-dark";
                let _ = s.set_string("color-scheme", if dark { "default" } else { "prefer-dark" });
                let theme = s.string("gtk-theme").to_string();
                if theme.starts_with("Yaru") {
                    let base = theme.trim_end_matches("-dark");
                    let _ = s.set_string("gtk-theme", &if dark { base.to_string() } else { format!("{base}-dark") });
                }
                gio::Settings::sync();
            }),
        },
        SysCmd {
            id: "dnd", title: "Toggle Do Not Disturb", subtitle: sub("Silence notification banners"),
            icon: "notifications-disabled-symbolic", keywords: "do not disturb dnd notifications focus quiet",
            run: Rc::new(|_| {
                let s = gio::Settings::new("org.gnome.desktop.notifications");
                let _ = s.set_boolean("show-banners", !s.boolean("show-banners"));
                gio::Settings::sync();
            }),
        },
        SysCmd { id: "wifi", title: "Toggle Wi-Fi", subtitle: sub("Turn wireless on or off"), icon: "network-wireless", keywords: "wifi wi-fi wireless network internet",
            run: Rc::new(|_| { sh("[ \"$(nmcli radio wifi)\" = enabled ] && nmcli radio wifi off || nmcli radio wifi on"); }) },
        SysCmd { id: "bt", title: "Toggle Bluetooth", subtitle: sub("Block / unblock Bluetooth"), icon: "bluetooth", keywords: "bluetooth bt",
            run: Rc::new(|_| { sh("rfkill list bluetooth | grep -q 'Soft blocked: yes' && rfkill unblock bluetooth || rfkill block bluetooth"); }) },
        SysCmd { id: "mute", title: "Toggle Mute", subtitle: sub("Mute / unmute speakers"), icon: "audio-volume-muted", keywords: "mute unmute sound audio silence", run: cmd(&["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]) },
        SysCmd { id: "micmute", title: "Toggle Microphone", subtitle: sub("Mute / unmute microphone"), icon: "microphone-sensitivity-muted", keywords: "mic microphone mute", run: cmd(&["wpctl", "set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"]) },
        SysCmd {
            id: "trash-empty", title: "Empty Trash",
            subtitle: Box::new(|| {
                let n = std::fs::read_dir(glib::user_data_dir().join("Trash/files")).map_or(0, |r| r.count());
                format!("{n} item{} in Trash", if n == 1 { "" } else { "s" })
            }),
            icon: "user-trash-full", keywords: "empty trash bin recycle", run: cmd(&["gio", "trash", "--empty"]),
        },
        SysCmd { id: "trash", title: "Open Trash", subtitle: sub("Show deleted files"), icon: "user-trash", keywords: "trash bin recycle deleted", run: Rc::new(|_| open_uri("trash:///")) },
        SysCmd { id: "terminal", title: "New Terminal", subtitle: sub("Open a terminal window"), icon: "utilities-terminal", keywords: "terminal console shell bash", run: Rc::new(|ui| terminal(&ui.terminal_cfg(), None, None)) },
        SysCmd { id: "beacon-config", title: "Beacon Preferences", subtitle: sub("~/.config/beacon2/config.json"), icon: "preferences-system", keywords: "beacon settings preferences config", run: Rc::new(|ui| ui.open_config()) },
        SysCmd { id: "beacon-reindex", title: "Rebuild File Index", subtitle: sub("Rescan your files"), icon: "view-refresh", keywords: "beacon reindex rebuild index refresh files", run: Rc::new(|ui| ui.rebuild_index()) },
        SysCmd { id: "beacon-quit", title: "Quit Beacon", subtitle: sub("Stop the background service"), icon: "application-exit", keywords: "beacon quit exit", run: Rc::new(|ui| ui.quit()) },
    ];
    let awake = home().join(".local/bin/keep-awake-toggle");
    if awake.exists() {
        v.push(SysCmd { id: "awake", title: "Keep Screen Awake", subtitle: sub("Toggle (your keep-awake script)"), icon: "video-display", keywords: "keep awake caffeine screen awake stay on",
            run: Rc::new(move |_| { spawn(&[&awake.to_string_lossy()]); }) });
    }
    let winclip = home().join(".local/bin/winclip");
    if winclip.exists() {
        v.push(SysCmd { id: "clip", title: "Clipboard History", subtitle: sub("WinClip"), icon: "edit-paste", keywords: "clipboard clip paste history winclip",
            run: Rc::new(move |_| {
                let w = winclip.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(150), move || { spawn(&[&w.to_string_lossy(), "--show"]); });
            }) });
    }
    v
}
