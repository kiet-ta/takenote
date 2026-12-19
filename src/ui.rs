//! The GTK side: resident application, the paper window, overlays, actions and key bindings.

use crate::{edit, paper, search, store};
use gtk::{gdk, gio, glib, pango, prelude::*};
use gtk4 as gtk;
use std::cell::{Cell, OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

const APP_ID: &str = "io.github.kiet-ta.takenote";
/// Autosave after this long without typing: short enough to lose at most a few seconds on a crash,
/// long enough not to write on every key.
const SAVE_IDLE_MS: u64 = 1000;
/// Gap between the red margin / right frame edge and the text.
const TEXT_PAD: i32 = 6;
/// Overlay panels sit inside the frame with a small gap.
const PANEL_INSET: i32 = paper::FRAME + 6;
const SELECT_HEX: &str = "#DCEAF2";

const CSS: &str = r#"
window.takenote, window.takenote.background, window.takenote.csd, window.takenote.solid-csd {
  background: transparent; background-color: transparent; box-shadow: none; border: none; border-radius: 0;
}
.paper-text, .paper-text text {
  background: transparent; background-color: transparent; color: @INK@; caret-color: @INK@;
  font-family: "Monaspace Krypton", monospace; font-size: 14px; padding: 0; margin: 0;
}
.paper-text text selection, .paper-text selection { background-color: @FRAME@; color: @INK@; }
scrolledwindow.paper-scroll, scrolledwindow.paper-scroll viewport { background: transparent; background-color: transparent; }
scrolledwindow.paper-scroll undershoot.top, scrolledwindow.paper-scroll undershoot.bottom,
scrolledwindow.paper-scroll overshoot.top, scrolledwindow.paper-scroll overshoot.bottom { background: none; }
.paper-panel { background-color: @PAPER@; background-image: none; border: 1px solid @RULE@; border-radius: 0; padding: 4px; }
entry.paper-entry {
  background-color: transparent; background-image: none; color: @INK@; caret-color: @INK@;
  border: none; border-bottom: 1px solid @RULE@; border-radius: 0; box-shadow: none; outline: none;
  min-height: 26px; padding: 0 4px; font-family: "Monaspace Krypton", monospace; font-size: 14px;
}
entry.paper-entry.flat { border-bottom: none; }
entry.paper-entry text { color: @INK@; background: transparent; }
entry.paper-entry text placeholder { color: #8FA0AA; }
entry.paper-entry text selection { background-color: @FRAME@; color: @INK@; }
list.paper-list, list.paper-list row { background: transparent; background-color: transparent; }
list.paper-list row { min-height: 26px; padding: 0 4px; border-radius: 0; }
list.paper-list row:selected { background-color: @SELECT@; }
list.paper-list row label { color: @INK@; font-family: "Monaspace Krypton", monospace; font-size: 14px; }
.paper-status { color: #B03A2E; font-family: "Monaspace Krypton", monospace; font-size: 11px; }
"#;

struct ListItem {
    info: store::NoteInfo,
    hay: String,
}

struct State {
    dir: PathBuf,
    note: store::Note,
    timer: Option<glib::SourceId>,
    items: Vec<ListItem>,
    shown: Vec<PathBuf>,
}

struct Ui {
    win: gtk::ApplicationWindow,
    buf: gtk::TextBuffer,
    view: gtk::TextView,
    sw: gtk::ScrolledWindow,
    paper: gtk::DrawingArea,
    status: gtk::Label,
    list_panel: gtk::Box,
    list_entry: gtk::Entry,
    list_box: gtk::ListBox,
    list_scroll: gtk::ScrolledWindow,
    rename_bar: gtk::Box,
    rename_entry: gtk::Entry,
    bold: gtk::TextTag,
    marker: gtk::TextTag,
    geom: Rc<Cell<paper::Geometry>>,
    /// Line height GTK actually used, learned after the first layout (overrides the Pango estimate).
    h_learned: Cell<Option<i32>>,
    loading: Cell<bool>,
    /// True while the input method holds an uncommitted word (preedit) in the focused field.
    composing: Cell<bool>,
    st: RefCell<State>,
}

fn notes_dir() -> PathBuf {
    std::env::var_os("TAKENOTE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| glib::home_dir().join("notes"))
}

fn now_stamp() -> String {
    glib::DateTime::now_local()
        .ok()
        .and_then(|d| d.format("%Y-%m-%d %H.%M").ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "1970-01-01 00.00".into())
}

fn current_year() -> i32 {
    glib::DateTime::now_local()
        .map(|d| d.year())
        .unwrap_or(1970)
}

fn debug() -> bool {
    std::env::var_os("TAKENOTE_DEBUG").is_some()
}

// ---------------------------------------------------------------- text helpers

fn content(ui: &Ui) -> String {
    let (s, e) = ui.buf.bounds();
    ui.buf.text(&s, &e, false).to_string()
}

fn set_status(ui: &Ui, msg: Option<&str>) {
    match msg {
        Some(m) => {
            ui.status.set_label(m);
            ui.status.set_visible(true);
        }
        None => ui.status.set_visible(false),
    }
}

fn load_text(ui: &Ui, text: &str) {
    ui.loading.set(true);
    ui.buf.set_enable_undo(false);
    ui.buf.set_text(text);
    ui.buf.set_enable_undo(true);
    ui.loading.set(false);
    restyle(ui);
    ui.buf.place_cursor(&ui.buf.start_iter());
    ui.sw.vadjustment().set_value(0.0);
}

/// Bold text between `**` pairs, dim markers. Whole-buffer rescan: notes are short.
fn restyle(ui: &Ui) {
    let (s, e) = ui.buf.bounds();
    ui.buf.remove_tag(&ui.bold, &s, &e);
    ui.buf.remove_tag(&ui.marker, &s, &e);
    let text = ui.buf.text(&s, &e, false);
    let mut base = 0usize;
    for line in text.split('\n') {
        let chars: Vec<char> = line.chars().collect();
        for sp in edit::bold_spans(&chars) {
            let at = |o: usize| ui.buf.iter_at_offset((base + o) as i32);
            ui.buf.apply_tag(&ui.marker, &at(sp.open.0), &at(sp.open.1));
            ui.buf
                .apply_tag(&ui.marker, &at(sp.close.0), &at(sp.close.1));
            let (a, b) = sp.inner();
            if b > a {
                ui.buf.apply_tag(&ui.bold, &at(a), &at(b));
            }
        }
        base += chars.len() + 1;
    }
}

fn sel_offsets(ui: &Ui) -> (usize, usize) {
    if let Some((s, e)) = ui.buf.selection_bounds() {
        (s.offset() as usize, e.offset() as usize)
    } else {
        let c = ui.buf.iter_at_mark(&ui.buf.get_insert()).offset() as usize;
        (c, c)
    }
}

fn apply_replace(ui: &Ui, r: &edit::Replace) {
    let buf = &ui.buf;
    buf.begin_user_action();
    let mut s = buf.iter_at_offset(r.start as i32);
    let mut e = buf.iter_at_offset(r.end as i32);
    buf.delete(&mut s, &mut e);
    let mut at = buf.iter_at_offset(r.start as i32);
    buf.insert(&mut at, &r.text);
    buf.end_user_action();
    buf.select_range(
        &buf.iter_at_offset(r.sel.1 as i32),
        &buf.iter_at_offset(r.sel.0 as i32),
    );
    ui.view.scroll_mark_onscreen(&buf.get_insert());
}

// ---------------------------------------------------------------- paper metrics

/// Make every display line exactly one rule pitch tall and compute where the baselines are.
/// Natural line height H and the baseline offset come from Pango for the CSS font, at run time.
/// GTK rounds the logical line height itself (16px where `pixel_size()` says 17 for Krypton 14px),
/// so after the first layout the height GTK really used is read back and, if different, replaces the estimate.
fn apply_metrics(ui: &Rc<Ui>) {
    let layout = ui.view.create_pango_layout(Some("Hxg"));
    let logical = layout.extents().1;
    let h_pango = (logical.height() as f64 / pango::SCALE as f64).round() as i32;
    let h = ui.h_learned.get().unwrap_or(h_pango);
    let asc = layout.baseline() as f64 / pango::SCALE as f64;
    let p = paper::pitch();
    let extra = (p - h).max(0);
    ui.view.set_pixels_above_lines(extra);
    ui.view.set_pixels_inside_wrap(extra);
    ui.view.set_pixels_below_lines(0);
    let first_baseline = paper::FRAME as f64 + extra as f64 + asc;
    ui.geom.set(paper::Geometry {
        first_baseline,
        pitch: p as f64,
    });
    if debug() {
        eprintln!("metrics: H={h} (pango {h_pango}, learned {:?}) ascent={asc} pitch={p} extra={extra} first_baseline={first_baseline}", ui.h_learned.get());
    }
    ui.paper.queue_draw();

    let u = ui.clone();
    glib::timeout_add_local_once(Duration::from_millis(150), move || {
        let start = u.buf.start_iter();
        let seen = u.view.iter_location(&start).height();
        if debug() {
            let (y, total) = u.view.line_yrange(&start);
            eprintln!("textview: line0 y={y} total_height={total} text_height={seen}");
        }
        if seen > 0 && seen != h && u.h_learned.get() != Some(seen) {
            u.h_learned.set(Some(seen));
            apply_metrics(&u);
        }
    });
}

// ---------------------------------------------------------------- saving

fn flush(ui: &Rc<Ui>) -> bool {
    if let Some(id) = ui.st.borrow_mut().timer.take() {
        id.remove();
    }
    let text = content(ui);
    let r = ui.st.borrow_mut().note.finish(&text);
    match r {
        Ok(()) => {
            set_status(ui, None);
            true
        }
        Err(e) => {
            eprintln!("takenote: save failed: {e}");
            set_status(ui, Some("Chưa lưu được"));
            schedule_save(ui);
            false
        }
    }
}

fn schedule_save(ui: &Rc<Ui>) {
    if let Some(id) = ui.st.borrow_mut().timer.take() {
        id.remove();
    }
    let u = ui.clone();
    let id = glib::timeout_add_local_once(Duration::from_millis(SAVE_IDLE_MS), move || {
        u.st.borrow_mut().timer = None;
        let text = content(&u);
        let r = u.st.borrow_mut().note.save(&text);
        match r {
            Ok(()) => set_status(&u, None),
            Err(e) => {
                eprintln!("takenote: autosave failed: {e}");
                set_status(&u, Some("Chưa lưu được"));
                schedule_save(&u);
            }
        }
    });
    ui.st.borrow_mut().timer = Some(id);
}

// ---------------------------------------------------------------- pages and window

fn close_overlays(ui: &Ui) -> bool {
    let any = ui.list_panel.is_visible() || ui.rename_bar.is_visible();
    ui.list_panel.set_visible(false);
    ui.rename_bar.set_visible(false);
    any
}

fn overlay_open(ui: &Ui) -> bool {
    ui.list_panel.is_visible() || ui.rename_bar.is_visible()
}

fn new_page(ui: &Rc<Ui>) -> bool {
    if !flush(ui) {
        return false;
    }
    close_overlays(ui);
    let dir = ui.st.borrow().dir.clone();
    ui.st.borrow_mut().note = store::Note::blank(dir, now_stamp());
    load_text(ui, "");
    ui.view.grab_focus();
    true
}

fn open_path(ui: &Rc<Ui>, path: &Path) -> bool {
    if !flush(ui) {
        return false;
    }
    match store::Note::open(path) {
        Ok((note, text)) => {
            ui.st.borrow_mut().note = note;
            close_overlays(ui);
            load_text(ui, &text);
            ui.view.grab_focus();
            true
        }
        Err(e) => {
            eprintln!("takenote: cannot open {}: {e}", path.display());
            set_status(ui, Some("Không mở được"));
            false
        }
    }
}

fn present(ui: &Rc<Ui>) {
    ui.win.present();
    apply_metrics(ui);
    ui.view.grab_focus();
    // Hyprland sometimes maps the window without focusing it (seen in 1 of 30 shows with the pointer not moving),
    // and a later activation request fixes it. Ask again a few times in the first second.
    for ms in [150u64, 400, 800] {
        let u = ui.clone();
        glib::timeout_add_local_once(Duration::from_millis(ms), move || {
            if u.win.is_visible() && !u.win.is_active() {
                u.win.present();
                u.view.grab_focus();
            }
        });
    }
}

fn hide(ui: &Rc<Ui>) {
    if flush(ui) {
        close_overlays(ui);
        ui.win.set_visible(false);
    }
}

/// `takenote` with no arguments: hidden -> new page; visible and focused -> hide; visible elsewhere -> focus.
fn toggle(ui: &Rc<Ui>) {
    if !ui.win.is_visible() {
        if new_page(ui) {
            present(ui);
        }
    } else if ui.win.is_active() {
        hide(ui);
    } else {
        present(ui);
    }
}

// ---------------------------------------------------------------- actions

fn act_bold(ui: &Rc<Ui>) {
    if overlay_open(ui) {
        return;
    }
    let chars: Vec<char> = content(ui).chars().collect();
    let (a, b) = sel_offsets(ui);
    apply_replace(ui, &edit::toggle_bold(&chars, a, b));
}

fn act_delete_line(ui: &Rc<Ui>) {
    if overlay_open(ui) {
        return;
    }
    let chars: Vec<char> = content(ui).chars().collect();
    let cursor = ui.buf.iter_at_mark(&ui.buf.get_insert()).offset() as usize;
    apply_replace(ui, &edit::delete_line(&chars, cursor));
}

fn act_new_page(ui: &Rc<Ui>) {
    new_page(ui);
}

fn act_undo(ui: &Rc<Ui>) {
    if !overlay_open(ui) && ui.buf.can_undo() {
        ui.buf.undo();
    }
}

fn act_redo(ui: &Rc<Ui>) {
    if !overlay_open(ui) && ui.buf.can_redo() {
        ui.buf.redo();
    }
}

fn on_escape(ui: &Rc<Ui>) {
    if close_overlays(ui) {
        ui.view.grab_focus();
    } else {
        hide(ui);
    }
}

fn populate(ui: &Ui, query: &str) {
    while let Some(c) = ui.list_box.first_child() {
        ui.list_box.remove(&c);
    }
    let year = current_year();
    let mut shown = Vec::new();
    {
        let st = ui.st.borrow();
        for it in st.items.iter().filter(|it| search::matches(&it.hay, query)) {
            let title = if it.info.title.is_empty() {
                "(chưa có tiêu đề)"
            } else {
                it.info.title.as_str()
            };
            let text = format!("{} · {}", search::label(&it.info.stamp, year), title);
            let lab = gtk::Label::builder()
                .label(text)
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            ui.list_box.append(&lab);
            shown.push(it.info.path.clone());
        }
    }
    if let Some(r) = ui.list_box.row_at_index(0) {
        ui.list_box.select_row(Some(&r));
    }
    ui.list_scroll.vadjustment().set_value(0.0);
    ui.st.borrow_mut().shown = shown;
}

fn move_selection(ui: &Ui, delta: i32) {
    let n = ui.st.borrow().shown.len() as i32;
    if n == 0 {
        return;
    }
    let cur = ui.list_box.selected_row().map_or(-1, |r| r.index());
    let next = (cur + delta).clamp(0, n - 1);
    if let Some(r) = ui.list_box.row_at_index(next) {
        ui.list_box.select_row(Some(&r));
        if let Some(b) = r.compute_bounds(&ui.list_box) {
            let adj = ui.list_scroll.vadjustment();
            let (top, bot) = (b.y() as f64, (b.y() + b.height()) as f64);
            if top < adj.value() {
                adj.set_value(top);
            } else if bot > adj.value() + adj.page_size() {
                adj.set_value(bot - adj.page_size());
            }
        }
    }
}

fn open_row(ui: &Rc<Ui>, index: i32) {
    let p = ui.st.borrow().shown.get(index as usize).cloned();
    if let Some(p) = p {
        open_path(ui, &p);
    }
}

fn show_list(ui: &Rc<Ui>) {
    if ui.list_panel.is_visible() {
        on_escape(ui);
        return;
    }
    if !flush(ui) {
        return;
    }
    ui.rename_bar.set_visible(false);
    let dir = ui.st.borrow().dir.clone();
    let items: Vec<ListItem> = store::list(&dir)
        .into_iter()
        .map(|info| {
            let hay = search::haystack(&info);
            ListItem { info, hay }
        })
        .collect();
    ui.st.borrow_mut().items = items;
    ui.list_entry.set_text("");
    populate(ui, "");
    ui.list_panel.set_visible(true);
    ui.list_entry.grab_focus();
}

fn show_rename(ui: &Rc<Ui>) {
    if ui.rename_bar.is_visible() {
        on_escape(ui);
        return;
    }
    ui.list_panel.set_visible(false);
    let text = content(ui);
    let title = ui
        .st
        .borrow()
        .note
        .file_title()
        .unwrap_or_else(|| store::title_of(&text));
    ui.rename_entry.set_text(&title);
    ui.rename_bar.set_visible(true);
    ui.rename_entry.grab_focus();
    ui.rename_entry.select_region(0, -1);
}

fn do_rename(ui: &Rc<Ui>) {
    let name = ui.rename_entry.text().to_string();
    let text = content(ui);
    let r = ui.st.borrow_mut().note.rename(&name, &text);
    match r {
        Ok(()) => {
            set_status(ui, None);
            close_overlays(ui);
            ui.view.grab_focus();
        }
        Err(e) => {
            eprintln!("takenote: rename failed: {e}");
            set_status(ui, Some("Không đổi được tên"));
        }
    }
}

// ---------------------------------------------------------------- construction

fn install_css() {
    let hex = |h: u32| format!("#{h:06X}");
    let css = CSS
        .replace("@INK@", &hex(paper::INK_HEX))
        .replace("@FRAME@", &hex(paper::FRAME_HEX))
        .replace("@PAPER@", &hex(paper::PAPER_HEX))
        .replace("@RULE@", &hex(paper::RULE_HEX))
        .replace("@SELECT@", SELECT_HEX);
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&css);
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

fn paper_entry(placeholder: &str) -> gtk::Entry {
    let e = gtk::Entry::builder().placeholder_text(placeholder).build();
    e.add_css_class("paper-entry");
    e
}

fn build(app: &gtk::Application) -> Rc<Ui> {
    install_css();

    let buf = gtk::TextBuffer::new(None);
    let bold = buf
        .create_tag(Some("bold"), &[("weight", &700i32)])
        .expect("bold tag");
    let marker = buf
        .create_tag(Some("marker"), &[("foreground", &"#A9B7BF")])
        .expect("marker tag");

    let view = gtk::TextView::builder()
        .buffer(&buf)
        .wrap_mode(gtk::WrapMode::WordChar)
        .left_margin(2)
        .right_margin(2)
        .top_margin(0)
        .bottom_margin(paper::pitch())
        .build();
    view.add_css_class("paper-text");

    let sw = gtk::ScrolledWindow::builder()
        .child(&view)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::External)
        .margin_start(paper::MARGIN_X + TEXT_PAD)
        .margin_end(paper::FRAME + TEXT_PAD)
        .margin_top(paper::FRAME)
        .margin_bottom(paper::FRAME)
        .build();
    sw.add_css_class("paper-scroll");

    let geom = Rc::new(Cell::new(paper::Geometry {
        first_baseline: (paper::FRAME + paper::pitch()) as f64,
        pitch: paper::pitch() as f64,
    }));
    let paper_area = gtk::DrawingArea::builder()
        .hexpand(true)
        .vexpand(true)
        .build();
    {
        let g = geom.clone();
        let adj = sw.vadjustment();
        paper_area.set_draw_func(move |_, cr, w, h| {
            paper::draw(cr, w as f64, h as f64, &g.get(), adj.value())
        });
        let pa = paper_area.clone();
        sw.vadjustment()
            .connect_value_changed(move |_| pa.queue_draw());
    }

    let list_entry = paper_entry("Tìm theo ngày, tiêu đề, nội dung");
    let list_box = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .activate_on_single_click(true)
        .build();
    list_box.add_css_class("paper-list");
    let list_scroll = gtk::ScrolledWindow::builder()
        .child(&list_box)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::External)
        .build();
    list_scroll.add_css_class("paper-scroll");
    let list_panel = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .margin_start(PANEL_INSET)
        .margin_end(PANEL_INSET)
        .margin_top(PANEL_INSET)
        .margin_bottom(PANEL_INSET)
        .visible(false)
        .build();
    list_panel.add_css_class("paper-panel");
    list_panel.append(&list_entry);
    list_panel.append(&list_scroll);

    let rename_entry = paper_entry("Đặt tên (để trống: theo dòng đầu)");
    rename_entry.set_hexpand(true);
    rename_entry.add_css_class("flat");
    let rename_bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .valign(gtk::Align::Start)
        .margin_start(PANEL_INSET)
        .margin_end(PANEL_INSET)
        .margin_top(PANEL_INSET)
        .visible(false)
        .build();
    rename_bar.add_css_class("paper-panel");
    rename_bar.append(&rename_entry);

    let status = gtk::Label::builder()
        .halign(gtk::Align::End)
        .valign(gtk::Align::End)
        .margin_end(PANEL_INSET)
        .margin_bottom(PANEL_INSET - 2)
        .visible(false)
        .build();
    status.add_css_class("paper-status");

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&paper_area));
    overlay.add_overlay(&sw);
    overlay.add_overlay(&list_panel);
    overlay.add_overlay(&rename_bar);
    overlay.add_overlay(&status);

    let win = gtk::ApplicationWindow::builder()
        .application(app)
        .title("takenote")
        .decorated(false)
        .default_width(paper::WIN_W)
        .default_height(paper::WIN_H)
        .child(&overlay)
        .build();
    win.add_css_class("takenote");

    let dir = notes_dir();
    let ui = Rc::new(Ui {
        win,
        buf,
        view,
        sw,
        paper: paper_area,
        status,
        list_panel,
        list_entry,
        list_box,
        list_scroll,
        rename_bar,
        rename_entry,
        bold,
        marker,
        geom,
        h_learned: Cell::new(None),
        loading: Cell::new(false),
        composing: Cell::new(false),
        st: RefCell::new(State {
            note: store::Note::blank(dir.clone(), now_stamp()),
            dir,
            timer: None,
            items: Vec::new(),
            shown: Vec::new(),
        }),
    });

    {
        let u = ui.clone();
        ui.buf.connect_changed(move |_| {
            if u.loading.get() {
                return;
            }
            restyle(&u);
            schedule_save(&u);
        });
    }
    {
        let u = ui.clone();
        ui.view.connect_realize(move |_| apply_metrics(&u));
    }
    {
        let u = ui.clone();
        ui.win.connect_close_request(move |_| {
            hide(&u);
            glib::Propagation::Stop
        });
    }
    {
        let u = ui.clone();
        ui.list_entry
            .connect_changed(move |e| populate(&u, e.text().as_str()));
        let u = ui.clone();
        ui.list_entry.connect_activate(move |_| {
            let idx = u.list_box.selected_row().map(|r| r.index());
            if let Some(i) = idx {
                open_row(&u, i);
            }
        });
        let u = ui.clone();
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, _| match key {
            gdk::Key::Down => {
                move_selection(&u, 1);
                glib::Propagation::Stop
            }
            gdk::Key::Up => {
                move_selection(&u, -1);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        ui.list_entry.add_controller(keys);
        let u = ui.clone();
        ui.list_box
            .connect_row_activated(move |_, row| open_row(&u, row.index()));
    }
    {
        let u = ui.clone();
        ui.rename_entry.connect_activate(move |_| do_rename(&u));
    }

    // Escape must reach the input method first when a word is being composed (Vietnamese Telex keeps the
    // word uncommitted until a delimiter), otherwise hiding the window would drop that word.
    {
        let track = |u: &Rc<Ui>, preedit: &str| u.composing.set(!preedit.is_empty());
        let u = ui.clone();
        ui.view.connect_preedit_changed(move |_, p| track(&u, p));
        for entry in [&ui.list_entry, &ui.rename_entry] {
            if let Some(text) = entry
                .delegate()
                .and_then(|d| d.downcast::<gtk::Text>().ok())
            {
                let u = ui.clone();
                text.connect_preedit_changed(move |_, p| track(&u, p));
            }
        }
        let u = ui.clone();
        let esc = gtk::EventControllerKey::new();
        esc.set_propagation_phase(gtk::PropagationPhase::Capture);
        esc.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape && !u.composing.get() {
                on_escape(&u);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        ui.win.add_controller(esc);
    }

    install_drag_to_move(&ui.win);
    register_actions(app, &ui);
    ui
}

/// Press and drag anywhere on the note moves it, no compositor modifier needed. The text view would
/// otherwise take the drag as a mouse selection, so this gesture runs in the capture phase and claims
/// the pointer once it passes GTK's drag threshold; a plain click still places the cursor.
/// Shift+drag is left to the text view, which selects from the cursor to the pointer.
fn install_drag_to_move(win: &gtk::ApplicationWindow) {
    let drag = gtk::GestureDrag::new();
    drag.set_button(gdk::BUTTON_PRIMARY);
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = win.downgrade();
    drag.connect_drag_update(move |g, dx, dy| {
        let Some(win) = weak.upgrade() else { return };
        if !win.drag_check_threshold(0, 0, dx as i32, dy as i32)
            || g.current_event_state()
                .contains(gdk::ModifierType::SHIFT_MASK)
        {
            return;
        }
        let (Some((x, y)), Some(device), Some(surface)) =
            (g.start_point(), g.device(), win.surface())
        else {
            return;
        };
        let Ok(toplevel) = surface.downcast::<gdk::Toplevel>() else {
            return;
        };
        let (tx, ty) = win.surface_transform();
        let time = g.current_event_time();
        g.set_state(gtk::EventSequenceState::Claimed);
        toplevel.begin_move(&device, gdk::BUTTON_PRIMARY as i32, x + tx, y + ty, time);
        // The compositor owns the pointer from here and GTK may never see the release.
        g.reset();
    });
    win.add_controller(drag);
}

fn register_actions(app: &gtk::Application, ui: &Rc<Ui>) {
    type Handler = fn(&Rc<Ui>);
    let defs: [(&str, &[&str], Handler); 8] = [
        ("toggle-bold", &["<Control>b"], act_bold),
        ("delete-line", &["<Control><Shift>k"], act_delete_line),
        ("show-list", &["<Control>k"], show_list),
        ("rename", &["<Control>r"], show_rename),
        ("new-page", &["<Control>n"], act_new_page),
        ("escape", &[], on_escape),
        ("undo", &["<Control>z"], act_undo),
        ("redo", &["<Control><Shift>z", "<Control>y"], act_redo),
    ];
    for (name, accels, handler) in defs {
        let action = gio::SimpleAction::new(name, None);
        let u = ui.clone();
        action.connect_activate(move |_, _| handler(&u));
        app.add_action(&action);
        app.set_accels_for_action(&format!("app.{name}"), accels);
    }
}

// ---------------------------------------------------------------- application

fn handle_args(
    app: &gtk::Application,
    ui: &Rc<Ui>,
    cl: &gio::ApplicationCommandLine,
) -> glib::ExitCode {
    let args: Vec<String> = cl
        .arguments()
        .into_iter()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    match args.first().map(String::as_str) {
        Some("--background") => {}
        Some("--quit") => {
            flush(ui);
            app.quit();
        }
        Some(a) if !a.starts_with("--") => {
            if let Some(p) = cl.create_file_for_arg(a).path() {
                if open_path(ui, &p) {
                    present(ui);
                }
            }
        }
        _ => toggle(ui),
    }
    glib::ExitCode::SUCCESS
}

pub fn run() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    let cell: Rc<OnceCell<Rc<Ui>>> = Rc::new(OnceCell::new());
    {
        let cell = cell.clone();
        app.connect_startup(move |app| {
            // Stay alive with no window showing; the window is built once and hidden.
            std::mem::forget(app.hold());
            let ui = build(app);
            let _ = cell.set(ui);
        });
    }
    {
        let cell = cell.clone();
        app.connect_command_line(move |app, cl| match cell.get() {
            Some(ui) => handle_args(app, ui, cl),
            None => glib::ExitCode::FAILURE,
        });
    }
    app.run()
}
