//! The window: search entry, grouped result list, preview pane, footer, action panel.

use crate::config::Config;
use crate::engine::{Engine, Icon, Item};
use crate::util::*;
use beacon_core::history::History;
use beacon_core::index::FileIndex;
use gtk::{gdk, gdk_pixbuf, gio, glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

const WIDTH: i32 = 800;
const MAX_LIST: i32 = 470;

pub struct Paths {
    pub config: PathBuf,
    pub history: PathBuf,
    pub index: PathBuf,
}

pub struct Ui {
    app: gtk::Application,
    win: gtk::ApplicationWindow,
    #[allow(dead_code)]
    root: gtk::Box,
    entry: gtk::Entry,
    chip: gtk::Label,
    body: gtk::Box,
    scroller: gtk::ScrolledWindow,
    listbox: gtk::ListBox,
    preview: gtk::Box,
    pv_sep: gtk::Box,
    status: gtk::Label,
    keys: gtk::Box,
    css: gtk::CssProvider,
    pub engine: RefCell<Engine>,
    pub paths: Paths,
    results: RefCell<Rc<Vec<Item>>>,
    groups: Rc<RefCell<Vec<String>>>,
    mode_actions: RefCell<Vec<crate::engine::Action>>,
    action_mode: Cell<Option<usize>>,
    visible: Cell<bool>,
    last_hide: Cell<Option<Instant>>,
    debounce: RefCell<Option<glib::SourceId>>,
    preview_src: RefCell<Option<glib::SourceId>>,
    toast_src: RefCell<Option<glib::SourceId>>,
    save_src: RefCell<Option<glib::SourceId>>,
    search_ms: Cell<f64>,
    keepalive: RefCell<Vec<glib::Object>>,
}

fn css(w: &impl IsA<gtk::Widget>, classes: &[&str]) {
    let ctx = w.style_context();
    for c in classes {
        ctx.add_class(c);
    }
}

fn label(text: &str, classes: &[&str], xalign: f32) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(xalign);
    css(&l, classes);
    l
}

fn sep() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    css(&b, &["lm-sep"]);
    b
}

fn icon_widget(icon: &Icon, size: i32) -> gtk::Widget {
    match icon {
        Icon::Text(t) => {
            let l = label(t, &["lm-emoji"], 0.5);
            l.set_size_request(size, size);
            l.upcast()
        }
        Icon::Thumb(p) => match gdk_pixbuf::Pixbuf::from_file_at_scale(p, size, size, true) {
            Ok(pb) => gtk::Image::from_pixbuf(Some(&pb)).upcast(),
            Err(_) => icon_widget(&Icon::Name("image-x-generic".into()), size),
        },
        Icon::G(g) => {
            let img = gtk::Image::from_gicon(g, gtk::IconSize::Dialog);
            img.set_pixel_size(size);
            img.upcast()
        }
        Icon::Name(n) => {
            let img = gtk::Image::from_icon_name(Some(n), gtk::IconSize::Dialog);
            img.set_pixel_size(size);
            img.upcast()
        }
    }
}

const CSS: &str = r#"
@define-color lm_bg %BG%;
@define-color lm_fg %FG%;
@define-color lm_dim %DIM%;
@define-color lm_faint %FAINT%;
@define-color lm_line %LINE%;
@define-color lm_card %CARD%;
window.lm-window, window.lm-window.background { background-color: transparent; }
.lm-root { background-color: @lm_bg; background-image: none; color: @lm_fg; border-radius: 16px; border: 1px solid %OUTLINE%; box-shadow: none; }
.lm-search { padding: 15px 20px 13px 18px; }
.lm-search image { color: @lm_dim; }
entry.lm-entry, .lm-entry { font-size: 23px; font-weight: 300; background: transparent; background-image: none; border: none;
  box-shadow: none; outline: none; color: @lm_fg; caret-color: %ACCENT%; padding: 2px 0; min-height: 36px; }
.lm-entry selection { background-color: alpha(%ACCENT%, 0.28); color: @lm_fg; }
.lm-chip { background-color: alpha(@lm_fg, 0.06); color: @lm_dim; border-radius: 6px; border: 1px solid alpha(@lm_fg, 0.12);
  padding: 3px 12px; font-size: 11.5px; font-weight: 700; }
.lm-sep { background-color: @lm_line; min-height: 1px; min-width: 1px; }
.lm-list, .lm-list row { background: transparent; }
.lm-list { padding: 4px 8px 8px 8px; }
.lm-list row { border-radius: 9px; padding: 6px 9px; margin: 1px 0; outline: none; border: 1px solid transparent; }
.lm-list row:hover { background-color: alpha(@lm_fg, 0.04); }
.lm-list row:selected, .lm-list row:selected:hover, .lm-list row:selected:focus { background-color: %SELBG%; background-image: none; box-shadow: none; border: 1px solid %SELLINE%; }
.lm-list row:selected .lm-title, .lm-list row:selected .lm-title b { color: %SELFG%; }
.lm-list row:selected .lm-sub { color: %SELSUB%; }
.lm-list row:selected .lm-icon { color: %SELFG%; }
.lm-list row:selected .lm-hint { color: %SELFG%; border-color: alpha(%SELFG%, 0.30); }
.lm-title { font-size: 14.5px; color: @lm_fg; }
.lm-sub { font-size: 11.5px; color: @lm_dim; }
.lm-hint { font-size: 10.5px; font-weight: 600; color: @lm_faint; border-radius: 6px; padding: 1px 6px; border: 1px solid alpha(@lm_fg, 0.08); }
.lm-group { font-size: 10.5px; font-weight: 800; letter-spacing: 1px; color: @lm_faint; padding: 12px 12px 4px 12px; }
.lm-icon { color: alpha(@lm_fg, 0.75); }
.lm-emoji { font-size: 24px; }
.lm-preview { padding: 20px 20px 16px 20px; }
.lm-pv-title { font-size: 16px; font-weight: 700; color: @lm_fg; }
.lm-pv-sub { font-size: 12px; color: @lm_dim; }
.lm-pv-big { font-size: 36px; font-weight: 300; color: @lm_fg; }
.lm-pv-key { font-size: 11.5px; color: @lm_faint; }
.lm-pv-val { font-size: 11.5px; color: @lm_fg; }
.lm-pv-text, .lm-pv-text text { background-color: transparent; color: @lm_fg; font-family: monospace; font-size: 11px; }
.lm-pv-textbox { border-radius: 10px; background-color: @lm_card; border: 1px solid @lm_line; padding: 8px; }
.lm-pv-list { font-size: 12px; color: @lm_dim; }
.lm-footer { padding: 8px 16px 9px 16px; }
.lm-footer label { font-size: 11.5px; color: @lm_dim; }
.lm-footer .lm-brand { font-weight: 700; color: @lm_fg; }
.lm-key { background-color: alpha(@lm_fg, 0.07); border: 1px solid alpha(@lm_fg, 0.10); border-radius: 6px; padding: 0 6px;
  font-size: 10.5px; font-weight: 700; color: @lm_fg; }
.lm-toast { color: @lm_fg; font-weight: 700; }
.lm-empty { font-size: 13px; color: @lm_dim; padding: 26px; }
.lm-root scrolledwindow undershoot.top, .lm-root scrolledwindow undershoot.bottom,
.lm-root scrolledwindow overshoot.top, .lm-root scrolledwindow overshoot.bottom { background: none; box-shadow: none; border: none; }
.lm-root scrollbar, .lm-root scrollbar trough { background: transparent; border: none; }
.lm-root scrollbar slider { min-width: 4px; border-radius: 4px; background-color: alpha(@lm_fg, 0.22); border: none; }
"#;

impl Ui {
    pub fn new(app: &gtk::Application, cfg: Config, paths: Paths) -> Rc<Self> {
        let win = gtk::ApplicationWindow::new(app);
        win.set_title("Beacon");
        css(&win, &["lm-window"]);
        win.set_decorated(false);
        win.set_resizable(false);
        win.set_skip_taskbar_hint(true);
        win.set_skip_pager_hint(true);
        win.set_keep_above(true);
        win.set_type_hint(gdk::WindowTypeHint::Dialog);
        win.set_default_size(WIDTH, -1);
        if let Some(screen) = WidgetExt::screen(&win) {
            if let (Some(v), true) = (screen.rgba_visual(), screen.is_composited()) {
                win.set_visual(Some(&v));
            }
        }
        win.set_app_paintable(true);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        css(&root, &["lm-root"]);
        root.set_size_request(WIDTH, -1);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        css(&bar, &["lm-search"]);
        let sicon = gtk::Image::from_icon_name(Some("system-search-symbolic"), gtk::IconSize::LargeToolbar);
        sicon.set_pixel_size(22);
        bar.pack_start(&sicon, false, false, 0);
        let entry = gtk::Entry::new();
        css(&entry, &["lm-entry"]);
        entry.set_has_frame(false);
        entry.set_placeholder_text(Some("Search apps, files, math, web…   ? for help"));
        bar.pack_start(&entry, true, true, 0);
        let chip = label("", &["lm-chip"], 0.5);
        chip.set_valign(gtk::Align::Center);
        chip.set_no_show_all(true);
        bar.pack_end(&chip, false, false, 0);
        root.pack_start(&bar, false, false, 0);

        let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
        body.pack_start(&sep(), false, false, 0);
        let panes = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let scroller = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_propagate_natural_height(true);
        scroller.set_max_content_height(MAX_LIST);
        scroller.set_min_content_height(60);
        let listbox = gtk::ListBox::new();
        css(&listbox, &["lm-list"]);
        listbox.set_selection_mode(gtk::SelectionMode::Single);
        listbox.set_activate_on_single_click(true);
        scroller.add(&listbox);
        panes.pack_start(&scroller, true, true, 0);
        let pv_sep = sep();
        panes.pack_start(&pv_sep, false, false, 0);
        let preview = gtk::Box::new(gtk::Orientation::Vertical, 8);
        css(&preview, &["lm-preview"]);
        preview.set_size_request(300, -1);
        panes.pack_start(&preview, false, false, 0);
        body.pack_start(&panes, true, true, 0);
        body.pack_start(&sep(), false, false, 0);
        let foot = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        css(&foot, &["lm-footer"]);
        foot.pack_start(&label("Beacon", &["lm-brand"], 0.0), false, false, 0);
        let status = label("", &[], 0.0);
        status.set_ellipsize(pango::EllipsizeMode::End);
        foot.pack_start(&status, true, true, 0);
        let keys = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        foot.pack_end(&keys, false, false, 0);
        body.pack_start(&foot, false, false, 0);
        root.pack_start(&body, true, true, 0);
        win.add(&root);
        root.show_all();
        body.set_no_show_all(true);
        body.hide();

        let provider = gtk::CssProvider::new();
        if let Some(screen) = gdk::Screen::default() {
            gtk::StyleContext::add_provider_for_screen(&screen, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 20);
        }

        let history = History::load(&paths.history);
        let ui = Rc::new(Ui {
            app: app.clone(),
            win,
            root,
            entry,
            chip,
            body,
            scroller,
            listbox,
            preview,
            pv_sep,
            status,
            keys,
            css: provider,
            engine: RefCell::new(Engine::new(cfg, history)),
            paths,
            results: RefCell::new(Rc::new(vec![])),
            groups: Rc::new(RefCell::new(vec![])),
            mode_actions: RefCell::new(vec![]),
            action_mode: Cell::new(None),
            visible: Cell::new(false),
            last_hide: Cell::new(None),
            debounce: RefCell::new(None),
            preview_src: RefCell::new(None),
            toast_src: RefCell::new(None),
            save_src: RefCell::new(None),
            search_ms: Cell::new(0.0),
            keepalive: RefCell::new(vec![]),
        });
        let groups = ui.groups.clone();
        ui.listbox.set_header_func(Some(Box::new(move |row, before| {
            let g = groups.borrow();
            let cur = g.get(row.index().max(0) as usize).cloned().unwrap_or_default();
            let prev = before.and_then(|b| g.get(b.index().max(0) as usize).cloned());
            if cur.is_empty() || prev.as_deref() == Some(cur.as_str()) {
                row.set_header(None::<&gtk::Widget>);
            } else if row.header().and_then(|h| h.downcast::<gtk::Label>().ok()).map(|l| l.text().to_string()) != Some(cur.to_uppercase()) {
                row.set_header(Some(&label(&cur.to_uppercase(), &["lm-group"], 0.0)));
            }
        })));
        ui.apply_theme();
        ui.connect();
        ui.load_index();
        let stale = std::fs::metadata(&ui.paths.index)
            .and_then(|m| m.modified())
            .map_or(true, |t| t.elapsed().map_or(true, |e| e > Duration::from_secs(600)));
        if stale {
            let u = ui.clone();
            glib::timeout_add_seconds_local_once(3, move || u.rebuild_index());
        }
        let u = ui.clone();
        glib::timeout_add_seconds_local(20 * 60, move || {
            u.rebuild_index();
            glib::ControlFlow::Continue
        });
        ui
    }

    fn connect(self: &Rc<Self>) {
        let u = self.clone();
        self.win.connect_delete_event(move |_, _| {
            u.hide();
            glib::Propagation::Stop
        });
        let u = self.clone();
        self.win.connect_focus_out_event(move |_, _| {
            if u.engine.borrow().cfg.hide_on_blur && u.visible.get() {
                let u2 = u.clone();
                glib::timeout_add_local_once(Duration::from_millis(60), move || {
                    if u2.visible.get() && !u2.win.is_active() {
                        u2.hide();
                    }
                });
            }
            glib::Propagation::Proceed
        });
        let u = self.clone();
        self.win.connect_key_press_event(move |_, ev| u.on_key(ev));
        let u = self.clone();
        self.entry.connect_changed(move |_| u.on_changed());
        let u = self.clone();
        self.listbox.connect_row_selected(move |_, _| u.on_row_selected());
        let u = self.clone();
        self.listbox.connect_row_activated(move |_, row| u.activate_index(row.index() as usize, 0));
        let u = self.clone();
        self.listbox.connect_button_press_event(move |lb, ev| {
            if ev.button() == 3 {
                if let Some(row) = lb.row_at_y(ev.position().1 as i32) {
                    lb.select_row(Some(&row));
                    u.enter_action_mode();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        // follow the system theme
        for schema in ["org.gnome.desktop.interface"] {
            let s = gio::Settings::new(schema);
            for key in ["color-scheme", "gtk-theme"] {
                let u = self.clone();
                s.connect_changed(Some(key), move |_, _| u.apply_theme());
            }
            self.keepalive.borrow_mut().push(s.upcast());
        }
        let mon = gio::AppInfoMonitor::get();
        let u = self.clone();
        mon.connect_changed(move |_| u.engine.borrow_mut().reload_apps());
        self.keepalive.borrow_mut().push(mon.upcast());
    }

    // ───────────── theme ─────────────

    pub fn apply_theme(&self) {
        let cfg = self.engine.borrow().cfg.clone();
        let mut mode = cfg.theme.clone();
        if mode == "auto" {
            let scheme = gsettings_string("org.gnome.desktop.interface", "color-scheme").unwrap_or_default();
            let gtk_theme = gsettings_string("org.gnome.desktop.interface", "gtk-theme").unwrap_or_default();
            mode = if scheme == "prefer-dark" || gtk_theme.ends_with("-dark") { "dark".into() } else { "light".into() };
        }
        let dark = mode == "dark";
        let (bg, fg, dim, faint, line, card) = if dark {
            ("#1C1C1E", "#F5F5F7", "rgba(245,245,247,0.60)", "rgba(245,245,247,0.40)", "rgba(255,255,255,0.08)", "rgba(255,255,255,0.04)")
        } else {
            ("#FFFFFF", "#1D1D1F", "rgba(29,29,31,0.58)", "rgba(29,29,31,0.42)", "rgba(0,0,0,0.08)", "rgba(0,0,0,0.03)")
        };
        // Window outline: a neutral hairline in every style.
        let outline = if dark { "rgba(255,255,255,0.14)" } else { "rgba(0,0,0,0.14)" };
        let system_blue = if dark { "#0A84FF" } else { "#007AFF" };
        let accent = if cfg.accent.starts_with('#') { cfg.accent.clone() } else { system_blue.to_string() };
        // style: graphite (neutral) | blue (macOS selection) | outlined (gray + hairline)
        let (selbg, selline, selfg, selsub): (String, String, String, String) = match cfg.style.as_str() {
            "blue" => (accent.clone(), "transparent".into(), "#FFFFFF".into(), "rgba(255,255,255,0.80)".into()),
            "outlined" => (
                (if dark { "rgba(255,255,255,0.06)" } else { "rgba(0,0,0,0.035)" }).into(),
                (if dark { "rgba(255,255,255,0.30)" } else { "rgba(0,0,0,0.24)" }).into(),
                fg.into(),
                dim.into(),
            ),
            _ => (
                (if dark { "rgba(255,255,255,0.09)" } else { "rgba(0,0,0,0.06)" }).into(),
                "transparent".into(),
                fg.into(),
                dim.into(),
            ),
        };
        let css_text = CSS
            .replace("%SELBG%", &selbg)
            .replace("%SELLINE%", &selline)
            .replace("%SELFG%", &selfg)
            .replace("%SELSUB%", &selsub)
            .replace("%OUTLINE%", outline)
            .replace("%ACCENT%", &accent)
            .replace("%BG%", bg)
            .replace("%FG%", fg)
            .replace("%DIM%", dim)
            .replace("%FAINT%", faint)
            .replace("%LINE%", line)
            .replace("%CARD%", card);
        if let Err(e) = self.css.load_from_data(css_text.as_bytes()) {
            eprintln!("beacon: theme CSS error: {e}");
        }
    }

    // ───────────── show / hide ─────────────

    fn place(&self) {
        let Some(display) = gdk::Display::default() else { return };
        let mon = display
            .default_seat()
            .and_then(|s| s.pointer())
            .and_then(|p| {
                let (_, x, y) = p.position();
                display.monitor_at_point(x, y)
            })
            .or_else(|| display.primary_monitor())
            .or_else(|| display.monitor(0));
        if let Some(m) = mon {
            let g = m.workarea();
            self.win.move_(g.x() + (g.width() - WIDTH) / 2, g.y() + (g.height() as f64 * 0.17) as i32);
        }
    }

    pub fn show(self: &Rc<Self>, text: Option<&str>) {
        if let Some(t) = text {
            self.entry.set_text(t);
        }
        self.place();
        self.win.set_opacity(0.0);
        self.win.show();
        self.win.present_with_time(server_time(self.win.upcast_ref()));
        self.visible.set(true);
        self.entry.grab_focus();
        if !self.entry.text().is_empty() {
            self.entry.select_region(0, -1);
        }
        self.refresh(false);
        let w = self.win.clone();
        let step = Cell::new(0.0);
        glib::timeout_add_local(Duration::from_millis(12), move || {
            step.set((step.get() + 0.25f64).min(1.0));
            w.set_opacity(step.get());
            if step.get() >= 1.0 { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
        });
    }

    pub fn hide(&self) {
        if !self.visible.get() {
            return;
        }
        self.visible.set(false);
        self.last_hide.set(Some(Instant::now()));
        self.action_mode.set(None);
        self.win.hide();
    }

    pub fn toggle(self: &Rc<Self>) {
        if self.visible.get() && self.win.is_active() {
            self.hide();
        } else if self.last_hide.get().is_some_and(|t| t.elapsed() < Duration::from_millis(300)) {
            // the shortcut press itself stole focus and hid us — treat as "close"
        } else {
            self.show(None);
        }
    }

    /// Debug aid: render the panel to a PNG (Wayland blocks normal screenshots of other apps).
    pub fn snapshot(&self, out: &str) {
        let (w, h) = (self.root.allocated_width(), self.root.allocated_height());
        let Ok(surface) = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, w, h) else { return };
        if let Ok(cr) = gtk::cairo::Context::new(&surface) {
            self.root.draw(&cr);
        }
        if let Some(pb) = gdk::pixbuf_get_from_surface(&surface, 0, 0, w, h) {
            let _ = pb.savev(out, "png", &[]);
        }
    }

    pub fn quit(&self) {
        self.save_history();
        self.app.quit();
    }

    // ───────────── search ─────────────

    fn on_changed(self: &Rc<Self>) {
        self.action_mode.set(None);
        if let Some(id) = self.debounce.borrow_mut().take() {
            id.remove();
        }
        let delay = if self.entry.text().len() < 2 { 10 } else { 25 };
        let u = self.clone();
        let id = glib::timeout_add_local(Duration::from_millis(delay), move || {
            u.debounce.borrow_mut().take();
            u.refresh(false);
            glib::ControlFlow::Break
        });
        *self.debounce.borrow_mut() = Some(id);
    }

    pub fn requery(self: &Rc<Self>) {
        if self.visible.get() && self.action_mode.get().is_none() {
            self.refresh(true);
        }
    }

    pub fn set_text(&self, t: &str) {
        self.entry.set_text(t);
        self.entry.set_position(-1);
    }

    fn refresh(self: &Rc<Self>, keep_selection: bool) {
        let text = self.entry.text().to_string();
        let prev = if keep_selection { self.selected_index().unwrap_or(0) } else { 0 };
        let t0 = Instant::now();
        let (items, mode) = self.engine.borrow_mut().search(&text);
        self.search_ms.set(t0.elapsed().as_secs_f64() * 1000.0);
        let n = items.len();
        *self.results.borrow_mut() = Rc::new(items);
        self.populate(&text);
        if n > 0 {
            self.select_index(prev.min(n - 1));
        } else {
            self.render_preview();
        }
        if mode.is_empty() {
            self.chip.hide();
        } else {
            self.chip.set_text(mode);
            self.chip.show();
        }
        self.update_status();
    }

    fn clear_list(&self) {
        for c in self.listbox.children() {
            self.listbox.remove(&c);
        }
    }

    fn populate(self: &Rc<Self>, query: &str) {
        self.clear_list();
        let results = self.results.borrow().clone();
        let q = query.trim().trim_start_matches('\'').trim();
        *self.groups.borrow_mut() = results.iter().map(|it| it.group.clone()).collect();
        for (i, it) in results.iter().enumerate() {
            self.listbox.add(&self.make_row(it, i, q));
        }
        let has = !results.is_empty();
        let typed = !query.trim().is_empty();
        if !has && typed {
            let row = gtk::ListBoxRow::new();
            row.set_selectable(false);
            row.set_activatable(false);
            row.add(&label(&format!("No results for “{}”", query.trim()), &["lm-empty"], 0.5));
            self.listbox.add(&row);
        }
        let show_pv = has && self.engine.borrow().cfg.show_preview;
        if has || typed {
            self.body.set_no_show_all(false);
            self.body.show_all();
            self.body.set_no_show_all(true);
        } else {
            self.body.hide();
        }
        self.preview.set_visible(show_pv);
        self.pv_sep.set_visible(show_pv);
        let u = self.clone();
        glib::idle_add_local_once(move || u.shrink());
    }

    fn shrink(&self) {
        let (_, nat) = self.listbox.preferred_height();
        self.scroller.set_min_content_height(nat.clamp(60, MAX_LIST));
        self.win.resize(WIDTH, 1);
    }

    fn make_row(&self, it: &Item, idx: usize, q: &str) -> gtk::ListBoxRow {
        let row = gtk::ListBoxRow::new();
        let bx = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let icon = icon_widget(&it.icon, 30);
        css(&icon, &["lm-icon"]);
        icon.set_valign(gtk::Align::Center);
        bx.pack_start(&icon, false, false, 0);
        let v = gtk::Box::new(gtk::Orientation::Vertical, 1);
        v.set_valign(gtk::Align::Center);
        let title = label("", &["lm-title"], 0.0);
        title.set_markup(&if it.highlight { highlight(&it.title, q) } else { esc(&it.title) });
        title.set_ellipsize(pango::EllipsizeMode::End);
        v.pack_start(&title, false, false, 0);
        if !it.subtitle.is_empty() {
            let s = label(&it.subtitle, &["lm-sub"], 0.0);
            s.set_ellipsize(pango::EllipsizeMode::Middle);
            v.pack_start(&s, false, false, 0);
        }
        bx.pack_start(&v, true, true, 0);
        if idx < 9 {
            let h = label(&format!("Alt {}", idx + 1), &["lm-hint"], 0.5);
            h.set_valign(gtk::Align::Center);
            bx.pack_end(&h, false, false, 0);
        }
        row.add(&bx);
        row.show_all();
        row
    }

    // ───────────── selection ─────────────

    fn selected_index(&self) -> Option<usize> {
        self.listbox.selected_row().map(|r| r.index() as usize)
    }

    fn row_count(&self) -> usize {
        match self.action_mode.get() {
            Some(_) => self.mode_actions.borrow().len(),
            None => self.results.borrow().len(),
        }
    }

    fn select_index(self: &Rc<Self>, i: usize) {
        if let Some(row) = self.listbox.row_at_index(i as i32) {
            self.listbox.select_row(Some(&row));
            let u = self.clone();
            glib::idle_add_local_once(move || u.scroll_to(&row, i));
        }
    }

    fn scroll_to(&self, row: &gtk::ListBoxRow, i: usize) {
        let adj = self.scroller.vadjustment();
        if i == 0 {
            adj.set_value(0.0);
            return;
        }
        let a = row.allocation();
        if a.height() <= 1 {
            return;
        }
        let hdr = row.header().map_or(0, |h| h.allocated_height());
        adj.clamp_page((a.y() - hdr - 6) as f64, (a.y() + a.height() + 6) as f64);
    }

    fn move_sel(self: &Rc<Self>, delta: i32) {
        let n = self.row_count() as i32;
        if n == 0 {
            return;
        }
        let cur = self.selected_index().map_or(0, |i| i as i32);
        let mut i = cur + delta;
        if i < 0 {
            i = if delta == -1 { n - 1 } else { 0 };
        } else if i >= n {
            i = if delta == 1 { 0 } else { n - 1 };
        }
        self.select_index(i as usize);
    }

    fn on_row_selected(self: &Rc<Self>) {
        if let Some(id) = self.preview_src.borrow_mut().take() {
            id.remove();
        }
        let u = self.clone();
        let id = glib::timeout_add_local(Duration::from_millis(15), move || {
            u.preview_src.borrow_mut().take();
            u.render_preview();
            glib::ControlFlow::Break
        });
        *self.preview_src.borrow_mut() = Some(id);
        self.update_keys();
    }

    fn current(&self) -> Option<Item> {
        let idx = self.action_mode.get().or_else(|| self.selected_index())?;
        self.results.borrow().get(idx).cloned()
    }

    // ───────────── preview ─────────────

    fn pv_icon(&self, icon: &Icon) -> gtk::Widget {
        let w = icon_widget(icon, 72);
        css(&w, &["lm-icon"]);
        w.set_halign(gtk::Align::Center);
        w.set_margin_top(6);
        w
    }

    fn render_preview(&self) {
        for c in self.preview.children() {
            self.preview.remove(&c);
        }
        let Some(it) = self.current() else { return };
        let p = &self.preview;
        if self.action_mode.get().is_some() {
            p.pack_start(&self.pv_icon(&it.icon), false, false, 0);
            let t = label(&it.title, &["lm-pv-title"], 0.5);
            t.set_line_wrap(true);
            t.set_justify(gtk::Justification::Center);
            p.pack_start(&t, false, false, 0);
            p.pack_start(&label("Choose an action · Esc to go back", &["lm-pv-sub"], 0.5), false, false, 0);
            p.show_all();
            return;
        }
        let pv = &it.preview;
        let mut meta = pv.meta.clone();
        let mut image: Option<PathBuf> = None;
        let mut text = pv.text.clone();
        let mut list: Option<Vec<String>> = None;
        if let Some((path, is_dir)) = &pv.file {
            file_preview(path, *is_dir, &mut meta, &mut image, &mut text, &mut list);
            if image.is_none() {
                if let Icon::Thumb(t) = &it.icon {
                    image = Some(t.clone());
                }
            }
        }
        let wrap = |l: &gtk::Label, center: bool, chars: i32| {
            l.set_line_wrap(true);
            l.set_line_wrap_mode(pango::WrapMode::WordChar);
            l.set_max_width_chars(chars);
            if center {
                l.set_justify(gtk::Justification::Center);
            }
        };
        if let Some(img) = image.as_ref().and_then(|i| gdk_pixbuf::Pixbuf::from_file_at_scale(i, 264, 200, true).ok()) {
            p.pack_start(&gtk::Image::from_pixbuf(Some(&img)), false, false, 2);
        } else if pv.big.is_none() {
            p.pack_start(&self.pv_icon(&it.icon), false, false, 0);
        }
        if let Some(big) = &pv.big {
            if let Some(d) = &pv.desc {
                let l = label(d, &["lm-pv-sub"], 0.0);
                wrap(&l, false, 34);
                p.pack_start(&l, false, false, 0);
            }
            let b = label(big, &["lm-pv-big"], 0.0);
            wrap(&b, false, 14);
            b.set_selectable(true);
            b.set_can_focus(false);
            p.pack_start(&b, false, false, 0);
        } else {
            let t = label(&it.title, &["lm-pv-title"], 0.5);
            wrap(&t, true, 28);
            p.pack_start(&t, false, false, 0);
            if !it.subtitle.is_empty() {
                let s = label(&it.subtitle, &["lm-pv-sub"], 0.5);
                wrap(&s, true, 34);
                p.pack_start(&s, false, false, 0);
            }
            if let Some(d) = pv.desc.as_ref().filter(|d| **d != it.subtitle) {
                let s = label(d, &["lm-pv-sub"], 0.5);
                wrap(&s, true, 34);
                p.pack_start(&s, false, false, 0);
            }
        }
        if !meta.is_empty() {
            p.pack_start(&sep(), false, false, 4);
            let grid = gtk::Grid::new();
            grid.set_column_spacing(10);
            grid.set_row_spacing(4);
            for (i, (k, v)) in meta.iter().enumerate() {
                grid.attach(&label(k, &["lm-pv-key"], 1.0), 0, i as i32, 1, 1);
                let val = label(v, &["lm-pv-val"], 0.0);
                wrap(&val, false, 30);
                val.set_selectable(true);
                val.set_can_focus(false);
                grid.attach(&val, 1, i as i32, 1, 1);
            }
            p.pack_start(&grid, false, false, 0);
        }
        if let Some(names) = list {
            p.pack_start(&sep(), false, false, 4);
            let txt = if names.is_empty() { "(empty)".to_string() } else { names.join("\n") };
            let l = label(&txt, &["lm-pv-list"], 0.0);
            l.set_ellipsize(pango::EllipsizeMode::End);
            p.pack_start(&l, false, false, 0);
        }
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            let sw = gtk::ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
            sw.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
            sw.set_min_content_height(150);
            sw.set_max_content_height(230);
            sw.set_propagate_natural_height(true);
            let tv = gtk::TextView::new();
            css(&tv, &["lm-pv-text"]);
            tv.set_editable(false);
            tv.set_cursor_visible(false);
            tv.set_can_focus(false);
            tv.set_wrap_mode(gtk::WrapMode::WordChar);
            tv.set_left_margin(8);
            tv.set_right_margin(8);
            if let Some(buf) = tv.buffer() {
                buf.set_text(&t.chars().take(20000).collect::<String>());
            }
            sw.add(&tv);
            let frame = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            css(&frame, &["lm-pv-textbox"]);
            frame.pack_start(&sw, true, true, 0);
            p.pack_start(&frame, true, true, 4);
        }
        p.show_all();
    }

    // ───────────── footer ─────────────

    fn update_status(&self) {
        let n = self.results.borrow().len();
        let mut s = if self.entry.text().trim().is_empty() {
            "Suggestions · type ? for everything Beacon can do".to_string()
        } else if n > 0 {
            format!("{n} result{} · {:.1} ms", if n == 1 { "" } else { "s" }, self.search_ms.get())
        } else {
            String::new()
        };
        if self.engine.borrow().indexing {
            s.push_str("  ·  indexing files…");
        }
        if self.toast_src.borrow().is_none() {
            self.status.set_text(&s);
            self.status.style_context().remove_class("lm-toast");
        }
    }

    pub fn toast(self: &Rc<Self>, msg: &str) {
        self.status.set_text(msg);
        self.status.style_context().add_class("lm-toast");
        if let Some(id) = self.toast_src.borrow_mut().take() {
            id.remove();
        }
        let u = self.clone();
        let id = glib::timeout_add_local(Duration::from_millis(1800), move || {
            u.toast_src.borrow_mut().take();
            u.update_status();
            glib::ControlFlow::Break
        });
        *self.toast_src.borrow_mut() = Some(id);
    }

    fn update_keys(&self) {
        for c in self.keys.children() {
            self.keys.remove(&c);
        }
        let Some(it) = self.current() else { return };
        let mut pairs: Vec<(&str, String)> = vec![];
        if self.action_mode.get().is_some() {
            pairs.push(("↵", "Run".into()));
            pairs.push(("Esc", "Back".into()));
        } else {
            if let Some(a) = it.actions.first() {
                pairs.push(("↵", a.title.clone()));
            }
            if let Some(a) = it.actions.get(1) {
                pairs.push(("Ctrl ↵", a.title.clone()));
            }
            if it.complete.is_some() {
                pairs.push(("Tab", "Complete".into()));
            }
            if it.actions.len() > 2 {
                pairs.push(("Ctrl K", "Actions".into()));
            }
        }
        for (k, t) in pairs {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 5);
            b.pack_start(&label(k, &["lm-key"], 0.5), false, false, 0);
            b.pack_start(&label(&t.chars().take(22).collect::<String>(), &[], 0.0), false, false, 0);
            self.keys.pack_start(&b, false, false, 0);
        }
        self.keys.show_all();
    }

    // ───────────── actions ─────────────

    fn enter_action_mode(self: &Rc<Self>) {
        let idx = match self.action_mode.get().or_else(|| self.selected_index()) {
            Some(i) => i,
            None => return,
        };
        let results = self.results.borrow().clone();
        let Some(it) = results.get(idx) else { return };
        if it.actions.is_empty() {
            return;
        }
        let mut acts = it.actions.clone();
        if let Some((p, false)) = &it.preview.file {
            let at = acts.len().saturating_sub(2); // before "Copy name" / "Move to Trash"
            for (k, a) in crate::engine::open_with_actions(p).into_iter().enumerate() {
                acts.insert(at + k, a);
            }
        }
        self.action_mode.set(Some(idx));
        self.clear_list();
        *self.groups.borrow_mut() = vec!["Actions".to_string(); acts.len()];
        let keys = ["↵", "Ctrl ↵", "Shift ↵"];
        for (i, a) in acts.iter().enumerate() {
            let mut ai = Item::new(&a.title, *keys.get(i).unwrap_or(&""), Icon::Name(a.icon.into()), 0.0, "Actions");
            ai.highlight = false;
            self.listbox.add(&self.make_row(&ai, i, ""));
        }
        *self.mode_actions.borrow_mut() = acts;
        self.select_index(0);
        self.chip.set_text("Actions");
        self.chip.show();
        self.render_preview();
        let u = self.clone();
        glib::idle_add_local_once(move || u.shrink());
    }

    fn exit_action_mode(self: &Rc<Self>) {
        if self.action_mode.take().is_some() {
            self.refresh(false);
        }
    }

    fn activate_index(self: &Rc<Self>, row: usize, n: usize) {
        if let Some(owner) = self.action_mode.get() {
            let act = self.mode_actions.borrow().get(row).cloned();
            if let Some(act) = act {
                self.run(owner, act);
            }
            return;
        }
        let it = match self.results.borrow().get(row) {
            Some(it) => it.clone(),
            None => return,
        };
        if n < it.actions.len() {
            self.run_action(row, n);
        } else if n == 0 {
            if let Some(c) = &it.complete {
                self.set_text(c);
            }
        }
    }

    fn activate_selected(self: &Rc<Self>, n: usize) {
        if let Some(i) = self.selected_index() {
            self.activate_index(i, n);
        }
    }

    fn run_action(self: &Rc<Self>, item_idx: usize, act_idx: usize) {
        let act = self.results.borrow().get(item_idx).and_then(|it| it.actions.get(act_idx).cloned());
        if let Some(act) = act {
            self.run(item_idx, act);
        }
    }

    fn run(self: &Rc<Self>, item_idx: usize, act: crate::engine::Action) {
        let Some(it) = self.results.borrow().get(item_idx).cloned() else { return };
        if let Some(k) = &it.key {
            let q = self.entry.text().to_string();
            self.engine.borrow_mut().history.record(k, &q);
            self.save_history_soon();
        }
        if act.keep_open {
            self.action_mode.set(None);
            (act.run)(self);
            return;
        }
        self.hide();
        let u = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(40), move || (act.run)(&u));
    }

    // ───────────── services used by actions ─────────────

    pub fn terminal_cfg(&self) -> String {
        self.engine.borrow().cfg.terminal.clone()
    }

    pub fn hide_app(&self, id: &str) {
        let cfg = {
            let mut e = self.engine.borrow_mut();
            if !e.cfg.hidden_apps.iter().any(|a| a == id) {
                e.cfg.hidden_apps.push(id.to_owned());
            }
            e.reload_apps();
            e.cfg.clone()
        };
        let _ = cfg.save(&self.paths.config);
        notify("Hidden from Beacon", &format!("{id} — remove it from hidden_apps in the config to undo"));
    }

    pub fn trash(&self, p: &Path) {
        if trash(p) {
            let mut e = self.engine.borrow_mut();
            e.history.forget(&format!("file:{}", p.display()));
            e.dropped.insert(p.to_path_buf());
        }
    }

    pub fn open_config(&self) {
        open_path(&self.paths.config);
    }

    fn save_history_soon(self: &Rc<Self>) {
        if let Some(id) = self.save_src.borrow_mut().take() {
            id.remove();
        }
        let u = self.clone();
        let id = glib::timeout_add_seconds_local(2, move || {
            u.save_src.borrow_mut().take();
            u.save_history();
            glib::ControlFlow::Break
        });
        *self.save_src.borrow_mut() = Some(id);
    }

    fn save_history(&self) {
        let _ = self.engine.borrow().history.save(&self.paths.history);
    }

    pub fn load_index(&self) {
        if let Ok(idx) = FileIndex::load(&self.paths.index) {
            let mut e = self.engine.borrow_mut();
            e.files = idx;
            e.dropped.clear();
        }
    }

    /// Re-scan in a low-priority child process (same binary, `--index-worker`).
    pub fn rebuild_index(self: &Rc<Self>) {
        if self.engine.borrow().indexing {
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let cfg = self.engine.borrow().cfg.clone();
        let job = serde_json::json!({
            "roots": cfg.roots(&home()),
            "exclude": cfg.file_exclude,
            "show_hidden": cfg.show_hidden_files,
            "max_entries": cfg.file_index_max,
            "max_depth": cfg.file_index_depth,
        });
        let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::NONE);
        launcher.unsetenv("GDK_BACKEND");
        launcher.setenv("BEACON_INDEX_JOB", job.to_string(), true);
        let exe = exe.to_string_lossy().into_owned();
        let out = self.paths.index.to_string_lossy().into_owned();
        let argv = ["nice", "-n", "15", exe.as_str(), "--index-worker", out.as_str()];
        let args: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
        let Ok(proc) = launcher.spawn(&args) else { return };
        self.engine.borrow_mut().indexing = true;
        let u = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let _ = proc.wait_future().await;
            u.engine.borrow_mut().indexing = false;
            u.load_index();
            if u.visible.get() {
                u.update_status();
                if u.entry.text().trim().chars().count() >= 2 {
                    u.requery();
                }
            }
        });
    }

    // ───────────── keyboard ─────────────

    fn on_key(self: &Rc<Self>, ev: &gdk::EventKey) -> glib::Propagation {
        use gdk::keys::constants as k;
        let key = ev.keyval();
        let st = ev.state();
        let ctrl = st.contains(gdk::ModifierType::CONTROL_MASK);
        let shift = st.contains(gdk::ModifierType::SHIFT_MASK);
        let alt = st.contains(gdk::ModifierType::MOD1_MASK);
        let stop = glib::Propagation::Stop;
        if key == k::Escape {
            if self.action_mode.get().is_some() {
                self.exit_action_mode();
            } else if !self.entry.text().is_empty() {
                self.entry.set_text("");
            } else {
                self.hide();
            }
            return stop;
        }
        if key == k::Down || (ctrl && (key == k::n || key == k::j)) {
            self.move_sel(1);
            return stop;
        }
        if key == k::Up || (ctrl && key == k::p) {
            self.move_sel(-1);
            return stop;
        }
        if key == k::Page_Down {
            self.move_sel(6);
            return stop;
        }
        if key == k::Page_Up {
            self.move_sel(-6);
            return stop;
        }
        if key == k::Return || key == k::KP_Enter || key == k::ISO_Enter {
            let n = if self.action_mode.get().is_some() { 0 } else if ctrl { 1 } else if shift { 2 } else { 0 };
            self.activate_selected(n);
            return stop;
        }
        if key == k::Tab || key == k::ISO_Left_Tab {
            if self.action_mode.get().is_some() {
                self.exit_action_mode();
            } else if let Some(it) = self.current() {
                match (&it.complete, shift) {
                    (Some(c), false) => self.set_text(c),
                    _ => self.enter_action_mode(),
                }
            }
            return stop;
        }
        if ctrl && (key == k::k || key == k::K || key == k::period) {
            if self.action_mode.get().is_some() {
                self.exit_action_mode();
            } else {
                self.enter_action_mode();
            }
            return stop;
        }
        if key == k::Left && self.action_mode.get().is_some() {
            self.exit_action_mode();
            return stop;
        }
        if alt {
            if let Some(d) = key.to_unicode().and_then(|c| c.to_digit(10)).filter(|d| (1..=9).contains(d)) {
                let i = d as usize - 1;
                if i < self.row_count() {
                    self.select_index(i);
                    self.activate_index(i, 0);
                }
                return stop;
            }
        }
        if ctrl && (key == k::c || key == k::C) && self.entry.selection_bounds().is_none() {
            if let Some(it) = self.current() {
                copy(it.copy.as_deref().unwrap_or(&it.title));
                self.toast("Copied ✓");
            }
            return stop;
        }
        if ctrl && key == k::comma {
            self.hide();
            self.open_config();
            return stop;
        }
        if ctrl && (key == k::o || key == k::O) {
            if let Some(p) = self.current().and_then(|it| it.preview.file.map(|f| f.0)) {
                self.hide();
                show_in_folder(&p);
            }
            return stop;
        }
        if ctrl && (key == k::q || key == k::w) {
            self.hide();
            return stop;
        }
        glib::Propagation::Proceed
    }
}

fn file_preview(
    path: &Path,
    is_dir: bool,
    meta: &mut Vec<(String, String)>,
    image: &mut Option<PathBuf>,
    text: &mut Option<String>,
    list: &mut Option<Vec<String>>,
) {
    let Ok(md) = std::fs::metadata(path) else {
        meta.push(("Status".into(), "File no longer exists".into()));
        return;
    };
    if is_dir {
        let mut names: Vec<String> = std::fs::read_dir(path)
            .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        names.sort_by_key(|n| n.to_lowercase());
        let total = names.len();
        let visible: Vec<String> = names.into_iter().filter(|n| !n.starts_with('.')).collect();
        meta.push(("Kind".into(), "Folder".into()));
        let hidden = total - visible.len();
        meta.push(("Items".into(), if hidden > 0 { format!("{} (+{hidden} hidden)", visible.len()) } else { visible.len().to_string() }));
        *list = Some(visible.into_iter().take(14).collect());
    } else {
        let (ct, _) = gio::content_type_guess(Some(path), &[]);
        meta.push(("Kind".into(), gio::content_type_get_description(&ct).to_string()));
        meta.push(("Size".into(), human_size(md.len())));
        if ct.starts_with("image/") && md.len() < 60 * 1024 * 1024 {
            *image = Some(path.to_path_buf());
        } else if gio::content_type_is_a(&ct, "text/plain") || ct == "application/json" {
            use std::io::Read;
            if let Ok(f) = std::fs::File::open(path) {
                let mut buf = Vec::with_capacity(4000);
                let _ = f.take(4000).read_to_end(&mut buf);
                *text = Some(String::from_utf8_lossy(&buf).into_owned());
            }
        }
    }
    if let Some(t) = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
        let ts = t.as_secs_f64();
        meta.push(("Modified".into(), format!("{}  ({})", fmt_time(ts, "%d %b %Y, %H:%M"), pretty_ago(ts))));
    }
    if let Some(parent) = path.parent() {
        meta.push(("Where".into(), tilde(&parent.to_string_lossy())));
    }
}
