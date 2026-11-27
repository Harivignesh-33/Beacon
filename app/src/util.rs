//! Small system helpers: spawning (without our forced X11 backend), clipboard, launching apps.

use gtk::{gdk, gio, glib, prelude::*};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn home() -> PathBuf {
    glib::home_dir()
}

pub fn tilde(p: &str) -> String {
    let h = home();
    let h = h.to_string_lossy();
    if p == h {
        "~".into()
    } else if let Some(rest) = p.strip_prefix(&format!("{h}/")) {
        format!("~/{rest}")
    } else {
        p.to_owned()
    }
}

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// Spawn a detached child. GLib reaps it; GDK_BACKEND (forced to x11 for us) is removed.
pub fn spawn(argv: &[&str]) -> bool {
    spawn_in(argv, None)
}

pub fn spawn_in(argv: &[&str], cwd: Option<&Path>) -> bool {
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE,
    );
    launcher.unsetenv("GDK_BACKEND");
    let dir = cwd.map(Path::to_path_buf).unwrap_or_else(home);
    launcher.set_cwd(&dir);
    let args: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
    match launcher.spawn(&args) {
        Ok(_) => true,
        Err(e) => {
            notify("Beacon", &format!("Could not run {}: {}", argv[0], e.message()));
            false
        }
    }
}

pub fn sh(cmd: &str) -> bool {
    spawn(&["/bin/sh", "-c", cmd])
}

pub fn open_uri(uri: &str) {
    spawn(&["gio", "open", uri]);
}

pub fn open_path(p: &Path) {
    if let Ok(uri) = glib::filename_to_uri(p, None) {
        open_uri(&uri);
    }
}

pub fn notify(title: &str, body: &str) {
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE,
    );
    launcher.unsetenv("GDK_BACKEND");
    let argv = ["notify-send", "-a", "Beacon", "-i", "beacon", title, body];
    let args: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
    let _ = launcher.spawn(&args);
}

pub fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|d| d.join(name))
            .find(|p| p.is_file())
    })
}

pub fn copy(text: &str) {
    let cb = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
    cb.set_text(text);
    cb.store();
}

pub fn server_time(win: &gtk::Window) -> u32 {
    win.window()
        .and_then(|w| w.downcast::<gdkx11::X11Window>().ok())
        .map(|w| gdkx11::functions::x11_get_server_time(&w))
        .unwrap_or(0)
}

fn launch_ctx() -> Option<gio::AppLaunchContext> {
    let display = gdk::Display::default()?;
    let ctx: gio::AppLaunchContext = display.app_launch_context()?.upcast();
    ctx.unsetenv("GDK_BACKEND");
    Some(ctx)
}

pub fn launch_app(info: &gio::AppInfo, action: Option<&str>, files: &[PathBuf]) {
    let ctx = launch_ctx();
    let res = if let Some(a) = action {
        match info.downcast_ref::<gio::DesktopAppInfo>() {
            Some(d) => {
                d.launch_action(a, ctx.as_ref());
                Ok(())
            }
            None => Ok(()),
        }
    } else {
        let gfiles: Vec<gio::File> = files.iter().map(gio::File::for_path).collect();
        info.launch(&gfiles, ctx.as_ref())
    };
    if let Err(e) = res {
        notify("Beacon", &format!("Could not open {}: {}", info.display_name(), e.message()));
    }
}

pub fn show_in_folder(path: &Path) {
    let Ok(uri) = glib::filename_to_uri(path, None) else { return };
    let ok = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>)
        .and_then(|bus| {
            bus.call_sync(
                Some("org.freedesktop.FileManager1"),
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1",
                "ShowItems",
                Some(&(vec![uri.to_string()], "").to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                3000,
                None::<&gio::Cancellable>,
            )
        })
        .is_ok();
    if !ok {
        if let Some(parent) = path.parent() {
            open_path(parent);
        }
    }
}

pub fn terminal(term_cfg: &str, cmd: Option<&str>, cwd: Option<&Path>) {
    let term = if term_cfg == "auto" {
        ["gnome-terminal", "ptyxis", "kgx", "x-terminal-emulator", "xterm"]
            .into_iter()
            .find(|t| which(t).is_some())
            .unwrap_or("xterm")
            .to_string()
    } else {
        term_cfg.to_string()
    };
    let mut argv: Vec<String> = vec![term.clone()];
    if term == "gnome-terminal" {
        if let Some(d) = cwd {
            argv.push(format!("--working-directory={}", d.display()));
        }
    }
    if let Some(c) = cmd {
        argv.extend([
            "--".into(),
            "bash".into(),
            "-lc".into(),
            format!("{c}; echo; echo \"[exit $?] — press Enter to close\"; read -r"),
        ]);
    }
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    spawn_in(&refs, cwd);
}

pub fn trash(path: &Path) -> bool {
    match gio::File::for_path(path).trash(None::<&gio::Cancellable>) {
        Ok(()) => {
            notify("Moved to Trash", &tilde(&path.to_string_lossy()));
            true
        }
        Err(e) => {
            notify("Beacon", &format!("Could not trash: {}", e.message()));
            false
        }
    }
}

pub fn human_size(n: u64) -> String {
    let mut v = n as f64;
    for unit in ["B", "KB", "MB", "GB", "TB"] {
        if v < 1024.0 || unit == "TB" {
            return if unit == "B" { format!("{v:.0} {unit}") } else { format!("{v:.1} {unit}") };
        }
        v /= 1024.0;
    }
    unreachable!()
}

pub fn pretty_ago(ts: f64) -> String {
    let d = now() - ts;
    if d < 60.0 {
        "just now".into()
    } else if d < 3600.0 {
        format!("{} min ago", (d / 60.0) as u64)
    } else if d < 86400.0 {
        format!("{} h ago", (d / 3600.0) as u64)
    } else if d < 172800.0 {
        "yesterday".into()
    } else if d < 86400.0 * 30.0 {
        format!("{} days ago", (d / 86400.0) as u64)
    } else {
        glib::DateTime::from_unix_local(ts as i64)
            .and_then(|t| t.format("%d %b %Y"))
            .map(|s| s.to_string())
            .unwrap_or_default()
    }
}

pub fn fmt_time(ts: f64, fmt: &str) -> String {
    glib::DateTime::from_unix_local(ts as i64)
        .and_then(|t| t.format(fmt))
        .map(|s| s.to_string())
        .unwrap_or_default()
}

pub fn gsettings_string(schema: &str, key: &str) -> Option<String> {
    let src = gio::SettingsSchemaSource::default()?;
    src.lookup(schema, true)?;
    Some(gio::Settings::new(schema).string(key).to_string())
}

pub fn esc(s: &str) -> String {
    glib::markup_escape_text(s).to_string()
}

/// Bold the part of `text` matching `query` (substring, else word initials).
pub fn highlight(text: &str, query: &str) -> String {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return esc(text);
    }
    let lower = text.to_lowercase();
    if lower.len() == text.len() {
        if let Some(i) = lower.find(&q) {
            let j = i + q.len();
            return format!("{}<b>{}</b>{}", esc(&text[..i]), esc(&text[i..j]), esc(&text[j..]));
        }
    }
    let qc: Vec<char> = q.chars().collect();
    let (mut out, mut qi, mut prev_alnum) = (String::new(), 0usize, false);
    for ch in text.chars() {
        let lc = ch.to_lowercase().next().unwrap_or(ch);
        if qi < qc.len() && lc == qc[qi] && !prev_alnum {
            out.push_str(&format!("<b>{}</b>", esc(&ch.to_string())));
            qi += 1;
        } else {
            out.push_str(&esc(&ch.to_string()));
        }
        prev_alnum = ch.is_alphanumeric();
    }
    if qi == qc.len() { out } else { esc(text) }
}
