//! Beacon 2.0 — a Spotlight-style launcher for GNOME.
//!
//! One resident process (started at login) that shows/hides in ~20 ms over D-Bus:
//!   beacon2 --daemon | --toggle | --show [text] | --hide | --quit
//! `beacon2 --index-worker <out>` is the internal low-priority file scanner.

mod config;
mod engine;
mod ui;
mod util;

use beacon_core::index::{build_to_file, IndexConfig};
use config::Config;
use gtk::{gio, glib, prelude::*};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use ui::{Paths, Ui};

const APP_ID: &str = "io.github.beacon2.app";

fn index_worker(out: &str) -> glib::ExitCode {
    let job: serde_json::Value = std::env::var("BEACON_INDEX_JOB")
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let strs = |k: &str| -> Vec<String> {
        job[k].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
    };
    let cfg = IndexConfig {
        roots: strs("roots").into_iter().map(PathBuf::from).collect(),
        exclude: strs("exclude"),
        show_hidden: job["show_hidden"].as_bool().unwrap_or(false),
        max_entries: job["max_entries"].as_u64().unwrap_or(2_000_000) as usize,
        max_depth: job["max_depth"].as_u64().unwrap_or(12) as usize,
    };
    match build_to_file(&cfg, std::path::Path::new(out)) {
        Ok(_) => glib::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("beacon: indexing failed: {e}");
            glib::ExitCode::FAILURE
        }
    }
}

fn paths() -> Paths {
    Paths {
        config: glib::user_config_dir().join("beacon2/config.json"),
        history: glib::user_data_dir().join("beacon2/history.json"),
        index: glib::user_cache_dir().join("beacon2/files.idx"),
    }
}

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--index-worker") => return index_worker(args.get(2).map_or("", String::as_str)),
        Some("--help" | "-h") => {
            println!("Beacon 2.0 — Spotlight-style launcher\n\nUsage: beacon2 [--daemon|--toggle|--show [text]|--hide|--quit]");
            return glib::ExitCode::SUCCESS;
        }
        _ => {}
    }
    // Under XWayland we can position the window and take focus reliably on GNOME.
    std::env::set_var("GDK_BACKEND", "x11");

    let app = gtk::Application::new(Some(APP_ID), gio::ApplicationFlags::HANDLES_COMMAND_LINE);
    let holder: Rc<RefCell<Option<Rc<Ui>>>> = Rc::new(RefCell::new(None));

    let h = holder.clone();
    app.connect_startup(move |app| {
        let p = paths();
        // carry history over from Beacon 1 on first run
        if !p.history.exists() {
            let old = glib::user_data_dir().join("beacon/history.json");
            if old.exists() {
                let _ = std::fs::create_dir_all(p.history.parent().unwrap());
                let _ = std::fs::copy(old, &p.history);
            }
        }
        let cfg = Config::load(&p.config);
        let ui = Ui::new(app, cfg, p);
        std::mem::forget(app.hold());
        for name in ["toggle", "show", "hide", "quit"] {
            let a = gio::SimpleAction::new(name, None);
            let u = ui.clone();
            a.connect_activate(move |_, _| match name {
                "toggle" => u.toggle(),
                "show" => u.show(None),
                "hide" => u.hide(),
                _ => u.quit(),
            });
            app.add_action(&a);
        }
        *h.borrow_mut() = Some(ui);
    });

    let h = holder.clone();
    app.connect_command_line(move |_, cl| {
        let args: Vec<String> = cl.arguments().iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let Some(ui) = h.borrow().clone() else { return 0 };
        match args.get(1).map(String::as_str) {
            Some("--daemon") => {}
            Some("--show") => {
                let text = args[2..].join(" ");
                ui.show(if text.is_empty() { None } else { Some(&text) });
            }
            Some("--hide") => ui.hide(),
            Some("--snapshot") => ui.snapshot(args.get(2).map_or("/tmp/beacon2.png", String::as_str)),
            Some("--quit") => ui.quit(),
            _ => ui.toggle(),
        }
        0
    });

    app.run()
}
