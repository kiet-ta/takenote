//! The GTK side: resident application, the paper window, overlays, actions and key bindings.

use crate::{edit, math, merge, paper, pdf, search, store};
use gtk::{gdk, gio, glib, pango, prelude::*};
use gtk4 as gtk;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

const APP_ID: &str = "io.github.kiet-ta.takenote";
/// Autosave after this long without typing: short enough to lose at most a few seconds on a crash,
/// long enough not to write on every key.
const SAVE_IDLE_MS: u64 = 1000;
/// Transient status notices (such as "Đã lưu PDF") clear after this long.
const STATUS_CLEAR_MS: u64 = 3000;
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
  font-family: "Monaspace Krypton", monospace; font-size: @FONT@px; padding: 0; margin: 0;
}
.paper-text text selection, .paper-text selection { background-color: @FRAME@; color: @INK@; }
scrolledwindow.paper-scroll, scrolledwindow.paper-scroll viewport { background: transparent; background-color: transparent; }
scrolledwindow.paper-scroll undershoot.top, scrolledwindow.paper-scroll undershoot.bottom,
scrolledwindow.paper-scroll overshoot.top, scrolledwindow.paper-scroll overshoot.bottom { background: none; }
.paper-panel { background-color: @PAPER@; background-image: none; border: 1px solid @RULE@; border-radius: 0; padding: 4px; }
entry.paper-entry {
  background-color: transparent; background-image: none; color: @INK@; caret-color: @INK@;
  border: none; border-bottom: 1px solid @RULE@; border-radius: 0; box-shadow: none; outline: none;
  min-height: 26px; padding: 0 4px; font-family: "Monaspace Krypton", monospace; font-size: @FONT@px;
}
entry.paper-entry.flat { border-bottom: none; }
entry.paper-entry text { color: @INK@; background: transparent; }
entry.paper-entry text placeholder { color: #8FA0AA; }
entry.paper-entry text selection { background-color: @FRAME@; color: @INK@; }
list.paper-list, list.paper-list row { background: transparent; background-color: transparent; }
list.paper-list row { min-height: 26px; padding: 0 4px; border-radius: 0; }
list.paper-list row:selected { background-color: @SELECT@; }
list.paper-list row label { color: @INK@; font-family: "Monaspace Krypton", monospace; font-size: @FONT@px; }
list.paper-list check {
  min-width: 12px; min-height: 12px; margin: 0 6px 0 0; padding: 0; border-radius: 0; box-shadow: none;
  background-color: @PAPER@; background-image: none; border: 1px solid @INK@; color: @INK@;
}
list.paper-list check:checked { background-color: @FRAME@; }
button.paper-button {
  background: @FRAME@; background-image: none; border: none; border-radius: 0; box-shadow: none;
  min-height: 26px; padding: 0 4px;
}
button.paper-button label { color: @INK@; font-family: "Monaspace Krypton", monospace; font-size: @FONT@px; }
.paper-status { background-color: @PAPER@; color: #B03A2E; font-family: "Monaspace Krypton", monospace; font-size: 11px; padding: 0 3px; }
.paper-status.ok { color: @INK@; }
"#;

struct ListItem {
    info: store::NoteInfo,
    hay: String,
}

/// Sends a file to the Trash. A field so that tests do not touch the real one.
type Discard = Box<dyn Fn(&Path) -> Result<(), String>>;

fn trash(path: &Path) -> Result<(), String> {
    gio::File::for_path(path)
        .trash(gio::Cancellable::NONE)
        .map_err(|e| e.to_string())
}

/// Shows a picture full size. A field so that tests do not start a browser.
type Open = Box<dyn Fn(&Path) -> Result<(), String>>;

/// Picks where to save a PDF, calling `done` with `Some(path)` or `None` if cancelled.
/// A field so that tests can return a path without opening a real dialog.
type ChoosePdf =
    Box<dyn Fn(&gtk::ApplicationWindow, &Path, &str, Box<dyn FnOnce(Option<PathBuf>)>)>;

/// The browser rather than whatever opens PNG files: the user wants the picture on a full page.
fn open_in_browser(path: &Path) -> Result<(), String> {
    let browser = gio::AppInfo::default_for_uri_scheme("https").ok_or("no web browser")?;
    let uri = gio::File::for_path(path).uri();
    browser
        .launch_uris(&[uri.as_str()], None::<&gio::AppLaunchContext>)
        .map_err(|e| e.to_string())
}

fn choose_pdf_dialog(
    win: &gtk::ApplicationWindow,
    folder: &Path,
    name: &str,
    done: Box<dyn FnOnce(Option<PathBuf>)>,
) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("PDF (*.pdf)"));
    filter.add_suffix("pdf");
    filter.add_mime_type("application/pdf");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);

    let dialog = gtk::FileDialog::builder()
        .title("Lưu PDF")
        .modal(true)
        .initial_folder(&gio::File::for_path(folder))
        .initial_name(name)
        .filters(&filters)
        .default_filter(&filter)
        .build();
    dialog.save(Some(win), gio::Cancellable::NONE, move |res| {
        if let Err(e) = &res {
            if !e.matches(gtk::DialogError::Dismissed) && !e.matches(gtk::DialogError::Cancelled) {
                eprintln!("takenote: PDF dialog error: {e}");
            }
        }
        done(res.ok().and_then(|f| f.path()));
    });
}

fn default_pdf_dir() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Downloads)
        .filter(|p| p.is_dir())
        .unwrap_or_else(glib::home_dir)
}

fn suggested_pdf_name(title: &str) -> String {
    let clean = store::sanitize_title(title);
    let stem = if clean.is_empty() { "takenote" } else { &clean };
    if stem.to_ascii_lowercase().ends_with(".pdf") {
        stem.to_string()
    } else {
        format!("{stem}.pdf")
    }
}

fn ensure_pdf_extension(path: PathBuf) -> PathBuf {
    let has_pdf = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if has_pdf {
        return path;
    }
    let mut os = path.into_os_string();
    os.push(".pdf");
    PathBuf::from(os)
}

/// Decoded pictures of the open page, by their link path.
/// A shrunk copy, with the width and display scale it was made for.
type Shrunk = ((i32, u64), gtk::cairo::ImageSurface);

#[derive(Default)]
struct Pictures {
    full: RefCell<HashMap<String, gtk::cairo::ImageSurface>>,
    /// Copies shrunk to the size last drawn.
    shown: RefCell<HashMap<String, Shrunk>>,
}

impl Pictures {
    /// Pixel size of the picture, decoding it the first time. `None` if it cannot be read.
    fn size(&self, dir: &Path, link: &str) -> Option<(i32, i32)> {
        if !self.full.borrow().contains_key(link) {
            let picture = paper::load_picture(&dir.join(link))?;
            self.full.borrow_mut().insert(link.to_string(), picture);
        }
        self.known(link)
    }

    fn known(&self, link: &str) -> Option<(i32, i32)> {
        self.full
            .borrow()
            .get(link)
            .map(|p| (p.width(), p.height()))
    }

    /// The copy to draw `width` px wide on a display at `scale`.
    fn at_width(&self, link: &str, width: i32, scale: f64) -> Option<gtk::cairo::ImageSurface> {
        let key = (width, scale.to_bits());
        if let Some((made_for, copy)) = self.shown.borrow().get(link) {
            if *made_for == key {
                return Some(copy.clone());
            }
        }
        let copy = paper::shrink(self.full.borrow().get(link)?, width, scale)?;
        self.shown
            .borrow_mut()
            .insert(link.to_string(), (key, copy.clone()));
        Some(copy)
    }

    fn clear(&self) {
        self.full.borrow_mut().clear();
        self.shown.borrow_mut().clear();
    }
}

/// Width of the writing area, where pictures and formulas are drawn.
fn writing_width(view: &gtk::TextView) -> i32 {
    let width = match view.width() {
        // not laid out yet: what it will be in a window of the usual size
        0 => paper::WIN_W - paper::MARGIN_X - 2 * TEXT_PAD - paper::FRAME,
        w => w,
    };
    width - view.left_margin() - view.right_margin()
}

fn surface_scale(widget: &impl IsA<gtk::Widget>) -> f64 {
    widget
        .native()
        .and_then(|n| n.surface())
        .map_or(1.0, |s| s.scale())
}

type FormulaKey = (String, i32, u64, (u64, u64, u64));

#[derive(Clone)]
struct Formula {
    surface: gtk::cairo::ImageSurface,
    logical_width: f64,
    logical_height: f64,
}

/// Rendered display-math blocks of the open page, keyed by (tex, max_width, scale, ink).
#[derive(Default)]
struct Formulas {
    cache: RefCell<HashMap<FormulaKey, Option<Formula>>>,
}

impl Formulas {
    fn get(&self, tex: &str, max_width: i32, scale: f64, ink: (f64, f64, f64)) -> Option<Formula> {
        let key: FormulaKey = (
            tex.to_owned(),
            max_width,
            scale.to_bits(),
            (ink.0.to_bits(), ink.1.to_bits(), ink.2.to_bits()),
        );
        if let Some(hit) = self.cache.borrow().get(&key) {
            return hit.clone();
        }
        let made = math::render(tex, paper::math_em_px(), scale, ink, f64::from(max_width))
            .ok()
            .and_then(|rendered| {
                let width = i32::try_from(rendered.width).ok()?;
                let height = i32::try_from(rendered.height).ok()?;
                let stride = i32::try_from(rendered.stride).ok()?;
                let logical_width = f64::from(rendered.width) / scale;
                let logical_height = rendered.logical_height;
                let surface = gtk::cairo::ImageSurface::create_for_data(
                    rendered.data,
                    gtk::cairo::Format::ARgb32,
                    width,
                    height,
                    stride,
                )
                .ok()?;
                surface.set_device_scale(scale, scale);
                Some(Formula {
                    surface,
                    logical_width,
                    logical_height,
                })
            });
        self.cache.borrow_mut().insert(key, made.clone());
        made
    }

    fn clear(&self) {
        self.cache.borrow_mut().clear();
    }
}

struct State {
    dir: PathBuf,
    note: store::Note,
    timer: Option<glib::SourceId>,
    status_timer: Option<glib::SourceId>,
    /// Last folder picked in the PDF save dialog during this session.
    pdf_dir: Option<PathBuf>,
    items: Vec<ListItem>,
    shown: Vec<PathBuf>,
    /// Notes ticked for merging; survives a change of the search text.
    picked: Vec<PathBuf>,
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
    merge_button: gtk::Button,
    merge_entry: gtk::Entry,
    discard: Discard,
    open: Open,
    choose_pdf: ChoosePdf,
    pictures: Rc<Pictures>,
    formulas: Rc<Formulas>,
    /// Line ranges of display-math blocks currently revealed because the cursor or selection is in them.
    active_math: RefCell<Vec<(usize, usize)>>,
    /// Counts the pages loaded, so that a slow paste does not land on another page.
    page: Cell<u32>,
    rename_bar: gtk::Box,
    rename_entry: gtk::Entry,
    tags: Tags,
    geom: Rc<Cell<paper::Geometry>>,
    /// Line height GTK actually used, learned after the first layout (overrides the Pango estimate).
    h_learned: Cell<Option<i32>>,
    loading: Cell<bool>,
    /// True while the PDF save dialog is open, so Esc and the toggle key never drop the page.
    exporting: Cell<bool>,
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

/// The whole text, hidden `**` markers included: leaving them out would save the note without its bold.
fn buffer_text(buf: &gtk::TextBuffer) -> String {
    let (s, e) = buf.bounds();
    buf.text(&s, &e, true).to_string()
}

fn content(ui: &Ui) -> String {
    buffer_text(&ui.buf)
}

fn set_status(ui: &Ui, msg: Option<&str>) {
    if let Some(id) = ui.st.borrow_mut().status_timer.take() {
        id.remove();
    }
    ui.status.remove_css_class("ok");
    match msg {
        Some(m) => {
            ui.status.set_label(m);
            ui.status.set_visible(true);
        }
        None => ui.status.set_visible(false),
    }
}

fn flash_status(ui: &Rc<Ui>, msg: &str) {
    if let Some(id) = ui.st.borrow_mut().status_timer.take() {
        id.remove();
    }
    ui.status.add_css_class("ok");
    ui.status.set_label(msg);
    ui.status.set_visible(true);
    let u = ui.clone();
    let id = glib::timeout_add_local_once(Duration::from_millis(STATUS_CLEAR_MS), move || {
        u.st.borrow_mut().status_timer = None;
        u.status.remove_css_class("ok");
        u.status.set_visible(false);
    });
    ui.st.borrow_mut().status_timer = Some(id);
}

fn load_text(ui: &Ui, text: &str) {
    ui.page.set(ui.page.get().wrapping_add(1));
    ui.pictures.clear();
    ui.formulas.clear();
    // a picture needs a newline after it to get its room, and a line to type on
    let ends_in_picture = text
        .rsplit('\n')
        .next()
        .is_some_and(|l| store::parse_image(l).is_some());
    let text = if ends_in_picture {
        std::borrow::Cow::Owned(format!("{text}\n"))
    } else {
        std::borrow::Cow::Borrowed(text)
    };
    ui.loading.set(true);
    ui.buf.set_enable_undo(false);
    ui.buf.set_text(&text);
    ui.buf.set_enable_undo(true);
    ui.buf.place_cursor(&ui.buf.start_iter());
    ui.loading.set(false);
    restyle(ui);
    ui.sw.vadjustment().set_value(0.0);
}

struct Tags {
    bold: gtk::TextTag,
    /// The dim `****` of a bold run that has no text yet.
    marker: gtk::TextTag,
    hidden: gtk::TextTag,
    /// The text of a `--- date ---` or picture line: hidden (its newline keeps the row); the paper
    /// draws it.
    separator: gtk::TextTag,
    /// Extra room under a picture line, one tag per number of rows.
    rows: RefCell<HashMap<i32, gtk::TextTag>>,
}

fn make_tags(buf: &gtk::TextBuffer) -> Tags {
    let tag = |name: &str, prop: &str, value: &dyn glib::value::ToValue| {
        buf.create_tag(Some(name), &[(prop, value)])
            .expect("new tag")
    };
    Tags {
        bold: tag("bold", "weight", &700i32),
        marker: tag("marker", "foreground", &"#A9B7BF"),
        hidden: tag("hidden", "invisible", &true),
        separator: tag("separator", "invisible", &true),
        rows: RefCell::default(),
    }
}

/// The tag that makes a picture line `rows` ruled rows tall.
fn rows_tag(buf: &gtk::TextBuffer, tags: &Tags, rows: i32) -> gtk::TextTag {
    tags.rows
        .borrow_mut()
        .entry(rows)
        .or_insert_with(|| {
            let below = (rows - 1) * paper::pitch();
            buf.create_tag(None, &[("pixels-below-lines", &below)])
                .expect("new tag")
        })
        .clone()
}

fn selection_lines(buf: &gtk::TextBuffer) -> (usize, usize) {
    let a = buf.iter_at_mark(&buf.get_insert()).line() as usize;
    let b = buf.iter_at_mark(&buf.selection_bound()).line() as usize;
    (a.min(b), a.max(b))
}

fn block_active(block: &math::Block, (sel_lo, sel_hi): (usize, usize)) -> bool {
    block.first_line <= sel_hi && sel_lo <= block.last_line
}

fn active_math_ranges(buf: &gtk::TextBuffer, blocks: &[math::Block]) -> Vec<(usize, usize)> {
    let sel = selection_lines(buf);
    blocks
        .iter()
        .filter(|b| block_active(b, sel))
        .map(|b| (b.first_line, b.last_line))
        .collect()
}

/// Bold the text between `**` pairs, hide the markers, blank separator, picture and display-math
/// lines. `rows_of` says how tall the picture of a link is; `math_rows_of` says how many ruled rows
/// a rendered display-math block takes, `None` if it failed to render. Returns the line ranges of
/// math blocks left visible because the cursor or selection is inside them.
/// Whole-buffer rescan: notes are short.
fn style(
    buf: &gtk::TextBuffer,
    tags: &Tags,
    rows_of: &dyn Fn(&str) -> Option<i32>,
    math_rows_of: &dyn Fn(&math::Block) -> Option<i32>,
) -> Vec<(usize, usize)> {
    let (s, e) = buf.bounds();
    for tag in [&tags.bold, &tags.marker, &tags.hidden, &tags.separator] {
        buf.remove_tag(tag, &s, &e);
    }
    for tag in tags.rows.borrow().values() {
        buf.remove_tag(tag, &s, &e);
    }
    let text = buffer_text(buf);
    let blocks = math::blocks(&text);
    let sel = selection_lines(buf);
    let mut line_offsets = Vec::new();
    let mut base = 0usize;
    for line in text.split('\n') {
        let len = line.chars().count();
        line_offsets.push((base, len));
        base += len + 1;
    }
    let total_chars = buf.char_count();
    let mut active = Vec::new();
    for block in &blocks {
        if block_active(block, sel) {
            active.push((block.first_line, block.last_line));
            continue;
        }
        match math_rows_of(block) {
            Some(rows) => {
                for &(lbase, llen) in &line_offsets[block.first_line..=block.last_line] {
                    if llen > 0 {
                        buf.apply_tag(
                            &tags.separator,
                            &buf.iter_at_offset(lbase as i32),
                            &buf.iter_at_offset((lbase + llen) as i32),
                        );
                    }
                }
                let source_lines = (block.last_line - block.first_line + 1) as i32;
                let extra = rows - source_lines;
                if extra > 0 {
                    let (lbase, llen) = line_offsets[block.last_line];
                    // up to and including the newline: GTK spaces a line by its first visible char
                    let tag = rows_tag(buf, tags, extra + 1);
                    let end = ((lbase + llen + 1) as i32).min(total_chars);
                    buf.apply_tag(
                        &tag,
                        &buf.iter_at_offset(lbase as i32),
                        &buf.iter_at_offset(end),
                    );
                }
            }
            // a formula that fails to parse or lay out stays readable, dimmed like a missing picture
            None => {
                let (sbase, _) = line_offsets[block.first_line];
                let (ebase, elen) = line_offsets[block.last_line];
                buf.apply_tag(
                    &tags.marker,
                    &buf.iter_at_offset(sbase as i32),
                    &buf.iter_at_offset((ebase + elen) as i32),
                );
            }
        }
    }
    for (line_idx, line) in text.split('\n').enumerate() {
        if math::in_block(&blocks, line_idx) {
            continue;
        }
        let (base, _) = line_offsets[line_idx];
        let chars: Vec<char> = line.chars().collect();
        if store::parse_separator(line).is_some() {
            let end = buf.iter_at_offset((base + chars.len()) as i32);
            buf.apply_tag(&tags.separator, &buf.iter_at_offset(base as i32), &end);
        }
        if let Some(link) = store::parse_image(line) {
            let at = |o: usize| buf.iter_at_offset((base + o) as i32);
            match rows_of(link) {
                Some(rows) => {
                    buf.apply_tag(&tags.separator, &at(0), &at(chars.len()));
                    // up to and including the newline: GTK spaces a line by its first visible char
                    let tag = rows_tag(buf, tags, rows);
                    let end = ((base + chars.len() + 1) as i32).min(total_chars);
                    buf.apply_tag(&tag, &at(0), &buf.iter_at_offset(end));
                }
                // a missing picture stays readable as its link
                None => buf.apply_tag(&tags.marker, &at(0), &at(chars.len())),
            }
        }
        for sp in edit::bold_spans(&chars) {
            let at = |o: usize| buf.iter_at_offset((base + o) as i32);
            let (a, b) = sp.inner();
            let marker = if b > a { &tags.hidden } else { &tags.marker };
            buf.apply_tag(marker, &at(sp.open.0), &at(sp.open.1));
            buf.apply_tag(marker, &at(sp.close.0), &at(sp.close.1));
            if b > a {
                buf.apply_tag(&tags.bold, &at(a), &at(b));
            }
        }
    }
    active
}

fn restyle(ui: &Ui) {
    let dir = ui.st.borrow().note.dir().to_path_buf();
    let width = writing_width(&ui.view);
    let scale = surface_scale(&ui.paper);
    let ink = paper::rgb(paper::INK_HEX);
    let active = style(
        &ui.buf,
        &ui.tags,
        &|link| {
            ui.pictures
                .size(&dir, link)
                .map(|(w, h)| paper::image_rows(width, w, h))
        },
        &|block| {
            ui.formulas.get(&block.tex, width, scale, ink).map(|f| {
                paper::math_rows(
                    (block.last_line - block.first_line + 1) as i32,
                    f.logical_height,
                )
            })
        },
    );
    *ui.active_math.borrow_mut() = active;
    redraw_paper(&ui.paper);
}

/// The paper follows the text: rules, separators and pictures sit where their rows are.
/// Draw again once the new layout exists.
fn redraw_paper(paper: &gtk::DrawingArea) {
    paper.queue_draw();
    let paper = paper.clone();
    glib::idle_add_local_once(move || paper.queue_draw());
}

/// (top, height), in view coordinates, of the paragraphs from the first one in view to `bottom`.
fn visible_paragraphs(view: &gtk::TextView, bottom: f64) -> Vec<(f64, f64)> {
    let buf = view.buffer();
    let (first, _) = view.line_at_y(view.visible_rect().y());
    let mut paragraphs = Vec::new();
    for line in first.line()..buf.line_count() {
        let Some(start) = buf.iter_at_line(line) else {
            break;
        };
        let (y, height) = view.line_yrange(&start);
        let (_, top) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, y);
        if top as f64 > bottom {
            break;
        }
        paragraphs.push((top as f64, height as f64));
    }
    paragraphs
}

fn draw_separators(cr: &gtk::cairo::Context, view: &gtk::TextView, width: f64) {
    let buf = view.buffer();
    let raw = buffer_text(&buf);
    let blocks = math::blocks(&raw);
    let year = current_year();
    for (line, text) in raw.split('\n').enumerate() {
        if math::in_block(&blocks, line) {
            continue;
        }
        let Some(stamp) = store::parse_separator(text) else {
            continue;
        };
        let Some(start) = buf.iter_at_line(line as i32) else {
            continue;
        };
        let (y, height) = view.line_yrange(&start);
        let (_, top) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, y);
        let middle = (paper::FRAME + top) as f64 + height as f64 / 2.0;
        paper::draw_separator(cr, width, middle, &search::label(stamp, year));
    }
}

fn draw_pictures(
    cr: &gtk::cairo::Context,
    view: &gtk::TextView,
    paper_area: &gtk::DrawingArea,
    pictures: &Pictures,
) {
    let buf = view.buffer();
    let raw = buffer_text(&buf);
    let blocks = math::blocks(&raw);
    let width = writing_width(view);
    let scale = surface_scale(paper_area);
    for (line, text) in raw.split('\n').enumerate() {
        if math::in_block(&blocks, line) {
            continue;
        }
        let Some(link) = store::parse_image(text) else {
            continue;
        };
        let (Some(picture), Some(start)) = (
            pictures.at_width(link, width, scale),
            buf.iter_at_line(line as i32),
        ) else {
            continue;
        };
        let (y, _) = view.line_yrange(&start);
        let (_, top) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, y);
        let corner = gtk::graphene::Point::new(view.left_margin() as f32, top as f32);
        let Some(at) = view.compute_point(paper_area, &corner) else {
            continue;
        };
        paper::draw_image(cr, &picture, at.x() as f64, at.y() as f64);
    }
}

fn draw_math(
    cr: &gtk::cairo::Context,
    view: &gtk::TextView,
    paper_area: &gtk::DrawingArea,
    formulas: &Formulas,
) {
    let buf = view.buffer();
    let raw = buffer_text(&buf);
    let blocks = math::blocks(&raw);
    if blocks.is_empty() {
        return;
    }
    let sel = selection_lines(&buf);
    let width = writing_width(view);
    let scale = surface_scale(paper_area);
    let ink = paper::rgb(paper::INK_HEX);
    let paper_h = paper_area.height() as f64;
    let snap = |v: f64| (v * scale).round() / scale;
    for block in &blocks {
        if block_active(block, sel) {
            continue;
        }
        let Some(formula) = formulas.get(&block.tex, width, scale, ink) else {
            continue;
        };
        let (Some(start), Some(end)) = (
            buf.iter_at_line(block.first_line as i32),
            buf.iter_at_line(block.last_line as i32),
        ) else {
            continue;
        };
        let (y_first, _) = view.line_yrange(&start);
        let (y_last, h_last) = view.line_yrange(&end);
        let block_h = (y_last + h_last - y_first) as f64;
        let (_, top) = view.buffer_to_window_coords(gtk::TextWindowType::Widget, 0, y_first);
        let corner = gtk::graphene::Point::new(view.left_margin() as f32, top as f32);
        let Some(at) = view.compute_point(paper_area, &corner) else {
            continue;
        };
        if at.y() as f64 + block_h < 0.0 || at.y() as f64 > paper_h {
            continue;
        }
        let x = snap(at.x() as f64 + ((width as f64 - formula.logical_width) / 2.0).max(0.0));
        let y = snap(at.y() as f64 + ((block_h - formula.logical_height) / 2.0).max(0.0));
        paper::draw_image(cr, &formula.surface, x, y);
    }
}

/// The picture under a point of the text view, if any.
fn picture_at(view: &gtk::TextView, pictures: &Pictures, x: f64, y: f64) -> Option<String> {
    let (bx, by) = view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
    let (start, top) = view.line_at_y(by);
    let mut end = start;
    if !end.ends_line() {
        end.forward_to_line_end();
    }
    let line = view.buffer().text(&start, &end, true);
    let link = store::parse_image(&line)?;
    let (w, h) = pictures.known(link)?;
    let width = writing_width(view);
    let drawn = width as f64 * h as f64 / w.max(1) as f64;
    let left = view.left_margin();
    (bx >= left && bx < left + width && by >= top && ((by - top) as f64) < drawn)
        .then(|| link.to_string())
}

/// Double-click a picture to see it full size. Presses on a picture are kept from the text view,
/// which would move the cursor and could scroll the picture away before the second click.
fn install_picture_opening(ui: &Rc<Ui>) {
    let click = gtk::GestureClick::new();
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let u = ui.clone();
    click.connect_pressed(move |g, presses, x, y| {
        let Some(link) = picture_at(&u.view, &u.pictures, x, y) else {
            return;
        };
        g.set_state(gtk::EventSequenceState::Claimed);
        if presses == 2 {
            let path = u.st.borrow().note.dir().join(link);
            if let Err(e) = (u.open)(&path) {
                eprintln!("takenote: cannot show {}: {e}", path.display());
                set_status(&u, Some("Không mở được ảnh"));
            }
        }
    });
    ui.view.add_controller(click);
}

/// An image on the clipboard with no plain text beside it: that is what `Ctrl+V` files as a picture.
fn offers_only_image(formats: &gdk::ContentFormats) -> bool {
    let all = formats.clone().union_deserialize_types();
    all.contains_type(gdk::Texture::static_type()) && !all.contains_type(glib::types::Type::STRING)
}

/// Writes the picture as a new PNG in `dir` and returns its name. No spaces, so that other
/// Markdown readers can follow the link.
fn save_picture(dir: &Path, texture: &gdk::Texture) -> std::io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let stamp = glib::DateTime::now_local()
        .ok()
        .and_then(|d| d.format("%Y%m%d-%H%M%S").ok())
        .map_or_else(|| "picture".to_string(), |s| s.to_string());
    let mut name = format!("{stamp}.png");
    let mut n = 1;
    while dir.join(&name).exists() {
        n += 1;
        name = format!("{stamp}-{n}.png");
    }
    let tmp = dir.join(format!(".{name}.tmp"));
    let written = texture
        .save_to_png(&tmp)
        .map_err(std::io::Error::other)
        .and_then(|()| std::fs::rename(&tmp, dir.join(&name)));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written.map(|()| name)
}

/// Files the picture and puts its link on a line of its own at `mark`, with a line to type on below.
fn insert_image(ui: &Ui, texture: &gdk::Texture, mark: &gtk::TextMark) {
    let dir = ui.st.borrow().note.dir().join("images");
    let name = match save_picture(&dir, texture) {
        Ok(name) => name,
        Err(e) => {
            eprintln!("takenote: cannot save the picture: {e}");
            set_status(ui, Some("Không lưu được ảnh"));
            return;
        }
    };
    let mut at = ui.buf.iter_at_mark(mark);
    let lead = if at.starts_line() { "" } else { "\n" };
    ui.buf.begin_user_action();
    ui.buf
        .insert(&mut at, &format!("{lead}{}\n", store::image_link(&name)));
    ui.buf.end_user_action();
    ui.buf.place_cursor(&at);
    ui.view.scroll_mark_onscreen(&ui.buf.get_insert());
}

fn paste_picture(ui: &Rc<Ui>, view: &gtk::TextView) {
    let clipboard = view.clipboard();
    if !offers_only_image(&clipboard.formats()) {
        return;
    }
    view.stop_signal_emission_by_name("paste-clipboard");
    ui.buf.delete_selection(true, true);
    // the cursor may move while the image is read
    let mark = ui
        .buf
        .create_mark(None, &ui.buf.iter_at_mark(&ui.buf.get_insert()), false);
    let (u, page) = (ui.clone(), ui.page.get());
    clipboard.read_texture_async(gio::Cancellable::NONE, move |read| {
        if u.page.get() == page {
            match read {
                Ok(Some(texture)) => insert_image(&u, &texture, &mark),
                _ => set_status(&u, Some("Không dán được ảnh")),
            }
        }
        u.buf.delete_mark(&mark);
    });
}

/// Typing, arrows and clicks never leave the cursor on a separator or picture line.
fn install_separator_skip(buf: &gtk::TextBuffer) {
    let last = Cell::new(0);
    buf.connect_cursor_position_notify(move |buf| {
        let pos = buf.cursor_position();
        if !buf.has_selection() {
            let chars: Vec<char> = buffer_text(buf).chars().collect();
            if let Some(to) = edit::off_block(&chars, pos as usize, pos >= last.get()) {
                buf.place_cursor(&buf.iter_at_offset(to as i32));
                return;
            }
        }
        last.set(pos);
    });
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
    replace_text(&ui.view, &ui.buf, r);
}

fn replace_text(view: &gtk::TextView, buf: &gtk::TextBuffer, r: &edit::Replace) {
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
    view.scroll_mark_onscreen(&buf.get_insert());
}

// ---------------------------------------------------------------- hidden markers

fn selected(buf: &gtk::TextBuffer) -> Option<(usize, usize)> {
    buf.selection_bounds()
        .map(|(s, e)| (s.offset() as usize, e.offset() as usize))
}

/// Runs before the text view's own deletion and replaces it when a hidden marker is in the way.
fn guard_delete(view: &gtk::TextView, signal: &str, forward: bool, word: bool) {
    let buf = view.buffer();
    let chars: Vec<char> = buffer_text(&buf).chars().collect();
    if !edit::needs_guard(&chars) {
        return;
    }
    let cursor = buf.iter_at_mark(&buf.get_insert());
    let r = if let Some((s, e)) = selected(&buf) {
        edit::delete_range(&chars, s, e)
    } else if word {
        let mut to = cursor;
        if forward {
            to.forward_visible_word_end();
        } else {
            to.backward_visible_word_start();
        }
        let (a, b) = (cursor.offset() as usize, to.offset() as usize);
        // always our own range: the view's word range may reach into a hidden marker
        Some(edit::delete_range(&chars, a, b).unwrap_or(edit::Replace {
            start: a.min(b),
            end: a.max(b),
            text: String::new(),
            sel: (a.min(b), a.min(b)),
        }))
    } else {
        edit::delete_char(&chars, cursor.offset() as usize, forward)
    };
    if let Some(r) = r {
        view.stop_signal_emission_by_name(signal);
        replace_text(view, &buf, &r);
    }
}

/// Before typing or pasting replaces a selection: delete it here if the view's own deletion would
/// take only one marker of a hidden pair.
fn clear_selection_safely(view: &gtk::TextView) {
    let buf = view.buffer();
    let chars: Vec<char> = buffer_text(&buf).chars().collect();
    if let Some(r) = selected(&buf).and_then(|(s, e)| edit::delete_range(&chars, s, e)) {
        replace_text(view, &buf, &r);
    }
}

/// Backspace, Delete, word delete, cut, typing over and pasting over must not eat half of a hidden pair.
fn install_marker_guards(view: &gtk::TextView) {
    view.connect_backspace(|v| guard_delete(v, "backspace", false, false));
    view.connect_delete_from_cursor(|v, kind, count| match kind {
        gtk::DeleteType::Chars => guard_delete(v, "delete-from-cursor", count > 0, false),
        gtk::DeleteType::WordEnds => guard_delete(v, "delete-from-cursor", count > 0, true),
        _ => {}
    });
    view.connect_cut_clipboard(|v| {
        let buf = v.buffer();
        let chars: Vec<char> = buffer_text(&buf).chars().collect();
        let Some(r) = selected(&buf).and_then(|(s, e)| edit::delete_range(&chars, s, e)) else {
            return;
        };
        v.stop_signal_emission_by_name("cut-clipboard");
        buf.copy_clipboard(&v.clipboard());
        replace_text(v, &buf, &r);
    });
    view.connect_paste_clipboard(clear_selection_safely);
    // Capture phase: before the input method turns the key into text.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = view.downgrade();
    keys.connect_key_pressed(move |_, key, _, state| {
        let shortcut = state.intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK,
        );
        let types_text = key.to_unicode().is_some_and(|c| !c.is_control())
            || matches!(key, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::Tab);
        if let Some(view) = weak.upgrade().filter(|_| types_text && !shortcut) {
            clear_selection_safely(&view);
        }
        glib::Propagation::Proceed
    });
    view.add_controller(keys);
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
    let any = ui.list_panel.get_visible() || ui.rename_bar.get_visible();
    ui.list_panel.set_visible(false);
    ui.rename_bar.set_visible(false);
    any
}

fn overlay_open(ui: &Ui) -> bool {
    ui.list_panel.get_visible() || ui.rename_bar.get_visible()
}

fn new_page(ui: &Rc<Ui>) -> bool {
    if ui.exporting.get() || !flush(ui) {
        return false;
    }
    blank_page(ui);
    true
}

/// An empty page dated now. The page before it is not saved here: the caller has done that.
fn blank_page(ui: &Rc<Ui>) {
    close_overlays(ui);
    let dir = ui.st.borrow().dir.clone();
    ui.st.borrow_mut().note = store::Note::blank(dir, now_stamp());
    load_text(ui, "");
    ui.view.grab_focus();
}

/// Brings the page that was left on screen up to date before it is shown again. Its file may have
/// been edited, renamed or trashed while the note was hidden, and saving the old text over that
/// would undo it. A page with nothing on it just gets the current time.
fn refresh_page(ui: &Rc<Ui>) {
    let path = ui.st.borrow().note.path().map(Path::to_path_buf);
    let Some(path) = path else {
        if content(ui).trim().is_empty() {
            blank_page(ui);
        }
        return;
    };
    match store::Note::open(&path) {
        Ok((note, text)) if text != content(ui) => {
            ui.st.borrow_mut().note = note;
            load_text(ui, &text);
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => blank_page(ui),
        // unchanged: keep the cursor, the scroll position and the undo history
        _ => {}
    }
}

fn open_path(ui: &Rc<Ui>, path: &Path) -> bool {
    if ui.exporting.get() || !flush(ui) {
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

/// Saves and hides. Stays on screen, and says so, if the note cannot be saved.
fn hide(ui: &Rc<Ui>) -> bool {
    if ui.exporting.get() || !flush(ui) {
        return false;
    }
    close_overlays(ui);
    ui.win.set_visible(false);
    true
}

/// `takenote` with no arguments: hidden -> show the same page; visible and focused -> hide; visible
/// elsewhere -> focus. Only `Esc` (and `Ctrl+N`) start a new page.
fn toggle(ui: &Rc<Ui>) {
    if ui.exporting.get() {
        ui.win.present();
        return;
    }
    if !ui.win.is_visible() {
        refresh_page(ui);
        present(ui);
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
    let (from, to) = (a.min(b), a.max(b));
    if edit::block_lines(&chars)
        .iter()
        .any(|&(s, e)| from <= e && to >= s)
    {
        return; // bold markers around a separator would break it
    }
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

fn act_export_pdf(ui: &Rc<Ui>) {
    if overlay_open(ui) || ui.exporting.get() {
        return;
    }
    // Save the Markdown note now; still export from the buffer even if the write fails.
    let _ = flush(ui);
    let text = content(ui);
    let (notes_dir, title, created, folder) = {
        let st = ui.st.borrow();
        let title = st
            .note
            .file_title()
            .map(|t| store::strip_collision(&t).to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| store::title_of(&text));
        let created = search::label(st.note.stamp(), 0);
        let folder = st
            .pdf_dir
            .clone()
            .filter(|p| p.is_dir())
            .unwrap_or_else(default_pdf_dir);
        (st.note.dir().to_path_buf(), title, created, folder)
    };
    let initial_name = suggested_pdf_name(&title);
    ui.exporting.set(true);
    let u = ui.clone();
    (ui.choose_pdf)(
        &ui.win,
        &folder,
        &initial_name,
        Box::new(move |picked| {
            u.exporting.set(false);
            let Some(path) = picked else {
                return;
            };
            let out = ensure_pdf_extension(path);
            if let Some(parent) = out.parent().filter(|p| p.is_dir()) {
                u.st.borrow_mut().pdf_dir = Some(parent.to_path_buf());
            }
            let meta = pdf::Meta {
                title: &title,
                created: &created,
            };
            match pdf::export(&text, &notes_dir, &meta, &out) {
                Ok(_) => flash_status(&u, "Đã lưu PDF"),
                Err(e) => {
                    eprintln!("takenote: PDF export failed: {e}");
                    set_status(&u, Some("Chưa xuất được PDF"));
                }
            }
        }),
    );
}

fn on_escape(ui: &Rc<Ui>) {
    if ui.exporting.get() {
        return;
    }
    if ui.list_panel.get_visible() && ui.merge_entry.get_visible() {
        // cancel naming only: the list and its ticks stay
        ui.merge_entry.set_visible(false);
        sync_merge_bar(ui);
        ui.list_entry.grab_focus();
    } else if close_overlays(ui) {
        ui.view.grab_focus();
    } else if hide(ui) {
        // Esc finishes the note: the next show starts a new one
        blank_page(ui);
    }
}

fn pick(ui: &Rc<Ui>, path: &Path, on: bool) {
    {
        let mut st = ui.st.borrow_mut();
        st.picked.retain(|p| p != path);
        if on {
            st.picked.push(path.to_path_buf());
        }
    }
    sync_merge_bar(ui);
}

/// The button shows once two notes are ticked; the name box takes its place while naming.
fn sync_merge_bar(ui: &Ui) {
    let n = ui.st.borrow().picked.len();
    ui.merge_button.set_label(&format!("Gộp ({n})"));
    if n < 2 {
        ui.merge_entry.set_visible(false);
    }
    ui.merge_button
        .set_visible(n >= 2 && !ui.merge_entry.get_visible());
}

fn ask_merge_name(ui: &Rc<Ui>) {
    let titles: Vec<String> = {
        let st = ui.st.borrow();
        st.items
            .iter()
            .filter(|it| st.picked.contains(&it.info.path))
            .map(|it| it.info.title.clone())
            .collect()
    };
    ui.merge_entry.set_text(&merge::common_name(&titles));
    ui.merge_entry.set_visible(true);
    sync_merge_bar(ui);
    ui.merge_entry.grab_focus();
    ui.merge_entry.select_region(0, -1);
}

fn do_merge(ui: &Rc<Ui>) {
    let name = ui.merge_entry.text().to_string();
    if store::sanitize_title(&name).is_empty() {
        set_status(ui, Some("Cần đặt tên"));
        return;
    }
    // Save first: the open page may be one of the notes being merged.
    if !flush(ui) {
        return;
    }
    let (dir, picked) = {
        let st = ui.st.borrow();
        (st.dir.clone(), st.picked.clone())
    };
    let merged = merge::merge(&dir, &name, &picked, &now_stamp(), &ui.discard)
        .and_then(|m| Ok((store::Note::open(&m.path)?, m.kept)));
    match merged {
        Ok(((note, text), kept)) => {
            // Not `open_path`: saving the old page again would bring a trashed note back.
            ui.st.borrow_mut().note = note;
            ui.st.borrow_mut().picked.clear();
            close_overlays(ui);
            load_text(ui, &text);
            ui.view.grab_focus();
            if kept.is_empty() {
                set_status(ui, None);
            } else {
                set_status(
                    ui,
                    Some(&format!("Còn {} ghi chú cũ chưa bỏ được", kept.len())),
                );
            }
        }
        Err(e) => {
            eprintln!("takenote: merge failed: {e}");
            set_status(ui, Some("Không gộp được"));
        }
    }
}

fn populate(ui: &Rc<Ui>, query: &str) {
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
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            // Only a click on the text opens the note, so ticking the box never does.
            let click = gtk::GestureClick::new();
            let (weak, path) = (Rc::downgrade(ui), it.info.path.clone());
            click.connect_released(move |_, _, _, _| {
                if let Some(ui) = weak.upgrade() {
                    open_path(&ui, &path);
                }
            });
            lab.add_controller(click);
            let tick = gtk::CheckButton::builder()
                .active(st.picked.contains(&it.info.path))
                .focus_on_click(false)
                .build();
            let (weak, path) = (Rc::downgrade(ui), it.info.path.clone());
            tick.connect_toggled(move |t| {
                if let Some(ui) = weak.upgrade() {
                    pick(&ui, &path, t.is_active());
                }
            });
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            row.append(&tick);
            row.append(&lab);
            ui.list_box.append(&row);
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
    if ui.exporting.get() {
        return;
    }
    if ui.list_panel.get_visible() {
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
    ui.st.borrow_mut().picked.clear();
    ui.merge_entry.set_visible(false);
    sync_merge_bar(ui);
    ui.list_entry.set_text("");
    populate(ui, "");
    ui.list_panel.set_visible(true);
    ui.list_entry.grab_focus();
}

fn show_rename(ui: &Rc<Ui>) {
    if ui.exporting.get() {
        return;
    }
    if ui.rename_bar.get_visible() {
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
        .replace("@SELECT@", SELECT_HEX)
        .replace("@FONT@", &paper::FONT_PX.to_string());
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

fn build(
    app: &gtk::Application,
    dir: PathBuf,
    discard: Discard,
    open: Open,
    choose_pdf: ChoosePdf,
) -> Rc<Ui> {
    install_css();

    let buf = gtk::TextBuffer::new(None);
    let tags = make_tags(&buf);

    let view = gtk::TextView::builder()
        .buffer(&buf)
        .wrap_mode(gtk::WrapMode::WordChar)
        .left_margin(2)
        .right_margin(2)
        .top_margin(0)
        .bottom_margin(paper::pitch())
        .build();
    view.add_css_class("paper-text");
    install_marker_guards(&view);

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
    install_separator_skip(&buf);
    let paper_area = gtk::DrawingArea::builder()
        .hexpand(true)
        .vexpand(true)
        .build();
    let pictures = Rc::new(Pictures::default());
    let formulas = Rc::new(Formulas::default());
    // Bare paper (the margin and the edges) is a handle for moving the note.
    paper_area.set_cursor_from_name(Some("grab"));
    {
        let g = geom.clone();
        let text = view.downgrade();
        let shown = pictures.clone();
        let math_shown = formulas.clone();
        paper_area.set_draw_func(move |area, cr, w, h| {
            let view = text.upgrade();
            let paragraphs = view
                .as_ref()
                .map(|v| visible_paragraphs(v, h as f64))
                .unwrap_or_default();
            paper::draw(cr, w as f64, h as f64, &g.get(), &paragraphs);
            if let Some(view) = view {
                draw_separators(cr, &view, w as f64);
                draw_pictures(cr, &view, area, &shown);
                draw_math(cr, &view, area, &math_shown);
            }
        });
        let pa = paper_area.clone();
        sw.vadjustment()
            .connect_value_changed(move |_| pa.queue_draw());
        // line positions of a long note are only final once GTK has measured it
        let pa = paper_area.clone();
        sw.vadjustment().connect_changed(move |_| pa.queue_draw());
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
    let merge_button = gtk::Button::builder()
        .focus_on_click(false)
        .visible(false)
        .build();
    merge_button.add_css_class("paper-button");
    let merge_entry = paper_entry("Đặt tên cho ghi chú lớn");
    merge_entry.set_visible(false);
    list_panel.append(&merge_button);
    list_panel.append(&merge_entry);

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
        merge_button,
        merge_entry,
        discard,
        open,
        choose_pdf,
        pictures,
        formulas,
        active_math: RefCell::new(Vec::new()),
        page: Cell::new(0),
        rename_bar,
        rename_entry,
        tags,
        geom,
        h_learned: Cell::new(None),
        loading: Cell::new(false),
        exporting: Cell::new(false),
        composing: Cell::new(false),
        st: RefCell::new(State {
            note: store::Note::blank(dir.clone(), now_stamp()),
            dir,
            timer: None,
            status_timer: None,
            pdf_dir: None,
            items: Vec::new(),
            shown: Vec::new(),
            picked: Vec::new(),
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
        let u = ui.clone();
        ui.buf.connect_mark_set(move |buf, _, mark| {
            if u.loading.get() {
                return;
            }
            if !matches!(mark.name().as_deref(), Some("insert" | "selection_bound")) {
                return;
            }
            let text = buffer_text(buf);
            let blocks = math::blocks(&text);
            let active = active_math_ranges(buf, &blocks);
            if active != *u.active_math.borrow() {
                restyle(&u);
            }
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
        ui.merge_button.connect_clicked(move |_| ask_merge_name(&u));
        let u = ui.clone();
        ui.merge_entry.connect_activate(move |_| do_merge(&u));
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
        for entry in [&ui.list_entry, &ui.rename_entry, &ui.merge_entry] {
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

    install_drag_to_move(&ui.win, &ui.view);
    install_picture_opening(&ui);
    {
        let u = ui.clone();
        ui.view
            .connect_paste_clipboard(move |view| paste_picture(&u, view));
        // pictures and formulas follow the width and scale of the note; restyle after GTK finishes layout
        let u = ui.clone();
        ui.paper.connect_resize(move |_, _, _| {
            let u = u.clone();
            glib::idle_add_local_once(move || restyle(&u));
        });
        let u = ui.clone();
        ui.paper.connect_scale_factor_notify(move |_| {
            let u = u.clone();
            glib::idle_add_local_once(move || restyle(&u));
        });
    }
    register_actions(app, &ui);
    ui
}

/// Whether the point (view coordinates) is on the empty paper under the last line of text.
fn below_text(view: &gtk::TextView, x: f64, y: f64) -> bool {
    let (_, buffer_y) =
        view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
    let (line_y, height) = view.line_yrange(&view.buffer().end_iter());
    buffer_y >= line_y + height
}

/// Whether a drag starting at (x, y) of the window moves the note. On the lines of text and in the
/// input boxes a drag selects; the margin and the empty paper are the handle.
fn drag_moves(win: &gtk::ApplicationWindow, view: &gtk::TextView, x: f64, y: f64) -> bool {
    let Some(hit) = win.pick(x, y, gtk::PickFlags::DEFAULT) else {
        return true;
    };
    // an ancestor check: over an empty box the pointer is on its placeholder label
    if hit.ancestor(gtk::Entry::static_type()).is_some() {
        return false;
    }
    if !(hit == *view.upcast_ref::<gtk::Widget>() || hit.is_ancestor(view)) {
        return true;
    }
    win.compute_point(view, &gtk::graphene::Point::new(x as f32, y as f32))
        .is_none_or(|p| below_text(view, p.x() as f64, p.y() as f64))
}

/// Press and drag on the margin or the empty paper moves the note, no compositor modifier needed.
/// The gesture runs in the capture phase and claims the pointer once it passes GTK's drag threshold,
/// so a plain click still reaches what is under it. `Shift`+drag never moves the note.
fn install_drag_to_move(win: &gtk::ApplicationWindow, view: &gtk::TextView) {
    let drag = gtk::GestureDrag::new();
    drag.set_button(gdk::BUTTON_PRIMARY);
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (weak, text) = (win.downgrade(), view.downgrade());
    drag.connect_drag_begin(move |g, x, y| {
        let (Some(win), Some(view)) = (weak.upgrade(), text.upgrade()) else {
            return;
        };
        if g.current_event_state()
            .contains(gdk::ModifierType::SHIFT_MASK)
            || !drag_moves(&win, &view, x, y)
        {
            g.set_state(gtk::EventSequenceState::Denied);
        }
    });
    let weak = win.downgrade();
    drag.connect_drag_update(move |g, dx, dy| {
        let Some(win) = weak.upgrade() else { return };
        if !win.drag_check_threshold(0, 0, dx as i32, dy as i32) {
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

    // A hand over the empty paper, the text cursor over the lines.
    let motion = gtk::EventControllerMotion::new();
    let text = view.downgrade();
    motion.connect_motion(move |_, x, y| {
        if let Some(view) = text.upgrade() {
            let name = if below_text(&view, x, y) {
                "grab"
            } else {
                "text"
            };
            view.set_cursor_from_name(Some(name));
        }
    });
    view.add_controller(motion);
}

fn register_actions(app: &gtk::Application, ui: &Rc<Ui>) {
    type Handler = fn(&Rc<Ui>);
    let defs: [(&str, &[&str], Handler); 9] = [
        ("toggle-bold", &["<Control>b"], act_bold),
        ("delete-line", &["<Control><Shift>k"], act_delete_line),
        ("show-list", &["<Control>k"], show_list),
        ("rename", &["<Control>r"], show_rename),
        ("new-page", &["<Control>n"], act_new_page),
        ("export-pdf", &["<Control>s"], act_export_pdf),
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
            let ui = build(
                app,
                notes_dir(),
                Box::new(trash),
                Box::new(open_in_browser),
                Box::new(choose_pdf_dialog),
            );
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

#[cfg(test)]
mod tests {
    use super::*;

    fn no_pdf_chooser() -> ChoosePdf {
        Box::new(|_, _, _, done| done(None))
    }

    #[test]
    fn pdf_name_and_extension_helpers() {
        assert_eq!(suggested_pdf_name("Đạo hàm theo b"), "Đạo hàm theo b.pdf");
        assert_eq!(suggested_pdf_name("  "), "takenote.pdf");
        assert_eq!(suggested_pdf_name("report.PDF"), "report.PDF");
        assert_eq!(suggested_pdf_name("a/b **c**"), "a b c.pdf");
        assert_eq!(
            ensure_pdf_extension(PathBuf::from("/tmp/note")),
            PathBuf::from("/tmp/note.pdf")
        );
        assert_eq!(
            ensure_pdf_extension(PathBuf::from("/tmp/bai 1.2")),
            PathBuf::from("/tmp/bai 1.2.pdf")
        );
        assert_eq!(
            ensure_pdf_extension(PathBuf::from("/tmp/note.pdf")),
            PathBuf::from("/tmp/note.pdf")
        );
        assert_eq!(
            ensure_pdf_extension(PathBuf::from("/tmp/note.PDF")),
            PathBuf::from("/tmp/note.PDF")
        );
    }

    // One GTK test function: GTK must stay on one thread. Skipped where there is no display (CI).
    #[test]
    fn gtk_behaviour() {
        if gtk::init().is_err() {
            eprintln!("no display: skipped");
            return;
        }
        hidden_markers_stay_in_the_file_and_stay_paired();
        separators_hold_together();
        ticked_notes_are_merged_through_the_list();
        a_pasted_picture_is_filed_and_deleted_whole();
        the_page_stays_until_escape();
        display_math_renders_reveals_and_keeps_source();
        ctrl_s_exports_pdf_remembers_folder_and_handles_cancel_and_errors();
    }

    fn ctrl_s_exports_pdf_remembers_folder_and_handles_cancel_and_errors() {
        let dir = std::env::temp_dir().join(format!("takenote-pdf-ui-{}", std::process::id()));
        let out_dir = dir.join("exports");
        std::fs::create_dir_all(&out_dir).unwrap();
        let app = gtk::Application::builder()
            .application_id("io.github.kiet-ta.takenote.PdfExport")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();

        type Pending = Rc<RefCell<Option<Box<dyn FnOnce(Option<PathBuf>)>>>>;
        let seen: Rc<RefCell<Vec<(PathBuf, String)>>> = Rc::new(RefCell::new(Vec::new()));
        let pending: Pending = Rc::new(RefCell::new(None));
        let chooser: ChoosePdf = {
            let seen = seen.clone();
            let pending = pending.clone();
            Box::new(move |_, folder, name, done| {
                seen.borrow_mut()
                    .push((folder.to_path_buf(), name.to_string()));
                *pending.borrow_mut() = Some(done);
            })
        };
        let ui = build(
            &app,
            dir.clone(),
            Box::new(|_| Ok(())),
            Box::new(|_| Ok(())),
            chooser,
        );
        let note =
            "Đạo hàm theo b\n\\[\n\\frac{\\partial L}{\\partial b}=2(wx+b-y)\n\\]\n**Ghi chú**";
        ui.buf.set_text(note);

        // 1. Ctrl+S flushes the Markdown note and opens the chooser with suggested name
        act_export_pdf(&ui);
        assert!(ui.exporting.get());
        assert_eq!(store::list(&dir).len(), 1);
        assert_eq!(seen.borrow().len(), 1);
        assert_eq!(seen.borrow()[0].1, "Đạo hàm theo b.pdf");

        // While the dialog is open, Esc and toggle must not drop or hide the page
        on_escape(&ui);
        assert_eq!(content(&ui), note);
        assert!(!hide(&ui));
        toggle(&ui);
        assert_eq!(content(&ui), note);

        // 2. Cancelling creates no PDF and leaves the page intact
        pending.borrow_mut().take().unwrap()(None);
        assert!(!ui.exporting.get());
        assert_eq!(std::fs::read_dir(&out_dir).unwrap().count(), 0);
        assert_eq!(content(&ui), note);

        // 3. Picking a path without .pdf appends .pdf, writes a valid PDF, shows "Đã lưu PDF"
        act_export_pdf(&ui);
        let chosen = out_dir.join("bai 1.2");
        pending.borrow_mut().take().unwrap()(Some(chosen));
        let written = out_dir.join("bai 1.2.pdf");
        assert!(written.exists());
        assert!(std::fs::read(&written).unwrap().starts_with(b"%PDF-"));
        assert!(ui.status.get_visible());
        assert_eq!(ui.status.label(), "Đã lưu PDF");

        // 4. Next Ctrl+S in the same session remembers the chosen folder
        act_export_pdf(&ui);
        assert_eq!(seen.borrow().last().unwrap().0, out_dir);

        // 5. Write error (target is a directory) shows "Chưa xuất được PDF" and keeps note text
        let bad_target = out_dir.join("blocked.pdf");
        std::fs::create_dir(&bad_target).unwrap();
        pending.borrow_mut().take().unwrap()(Some(bad_target));
        assert!(ui.status.get_visible());
        assert_eq!(ui.status.label(), "Chưa xuất được PDF");
        assert_eq!(content(&ui), note);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn display_math_renders_reveals_and_keeps_source() {
        let dir = std::env::temp_dir().join(format!("takenote-math-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = gtk::Application::builder()
            .application_id("io.github.kiet-ta.takenote.Math")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let ui = build(
            &app,
            dir.clone(),
            Box::new(|_| Ok(())),
            Box::new(|_| Ok(())),
            no_pdf_chooser(),
        );
        let visible = || {
            let (s, e) = ui.buf.bounds();
            ui.buf.text(&s, &e, false).to_string()
        };

        // 1. Multi-line \[ ... \] block hides source when cursor is outside, reveals when cursor enters
        let note = "Tiêu đề\n\\[\n\\frac{\\partial L}{\\partial b}\n=2(wx+b-y)\n\\]\nDòng dưới";
        load_text(&ui, note);
        assert_eq!(content(&ui), note);
        // Cursor starts on line 0: lines 1..=4 are hidden (only their newlines stay visible)
        assert_eq!(visible(), "Tiêu đề\n\n\n\n\nDòng dưới");

        // Move cursor into the block (line 2): raw source becomes visible
        let line2 = ui.buf.iter_at_line(2).unwrap();
        ui.buf.place_cursor(&line2);
        assert_eq!(visible(), note);

        // Deleting one line inside the block deletes only that line, not the whole block
        act_delete_line(&ui);
        assert_eq!(content(&ui), "Tiêu đề\n\\[\n=2(wx+b-y)\n\\]\nDòng dưới");
        // Undo restores it
        act_undo(&ui);
        assert_eq!(content(&ui), note);

        // Move cursor back outside (line 5): hidden again
        let line5 = ui.buf.iter_at_line(5).unwrap();
        ui.buf.place_cursor(&line5);
        assert_eq!(visible(), "Tiêu đề\n\n\n\n\nDòng dưới");

        // 2. Single-line $$ fraction needs extra rows below (pixels-below-lines > 0)
        let single = "Trước\n$$ \\frac{\\partial L}{\\partial b} = 2(wx+b-y) $$\nSau";
        load_text(&ui, single);
        assert_eq!(visible(), "Trước\n\nSau");
        let math_nl = ui.buf.iter_at_line(2).unwrap();
        let mut prev = math_nl;
        prev.backward_char(); // the '\n' at the end of line 1
        let extra = prev.tags().iter().map(|t| t.pixels_below_lines()).max();
        assert!(
            extra.is_some_and(|px| px >= paper::pitch()),
            "expected extra row(s) below single-line fraction, got {extra:?}"
        );
        // Moving cursor onto line 1 clears the extra spacing and shows the source
        ui.buf.place_cursor(&ui.buf.iter_at_line(1).unwrap());
        assert_eq!(visible(), single);
        let mut prev = ui.buf.iter_at_line(2).unwrap();
        prev.backward_char();
        assert_eq!(
            prev.tags()
                .iter()
                .map(|t| t.pixels_below_lines())
                .max()
                .unwrap_or(0),
            0
        );

        // 3. Parse error keeps source visible with the dimmed marker tag (never drops text)
        let broken = "Trước\n\\[\n\\frac{x\n\\]\nSau";
        load_text(&ui, broken);
        assert_eq!(content(&ui), broken);
        assert_eq!(visible(), broken);
        assert!(ui.buf.iter_at_line(2).unwrap().has_tag(&ui.tags.marker));
        // Entering the broken block removes the dim tag so it edits as normal text
        ui.buf.place_cursor(&ui.buf.iter_at_line(2).unwrap());
        assert!(!ui.buf.iter_at_line(2).unwrap().has_tag(&ui.tags.marker));

        // 4. `**` inside a math block is not styled as bold
        let stars = "Trước\n\\[\n\\text{**bold**}\n\\]\nSau";
        load_text(&ui, stars);
        ui.buf.place_cursor(&ui.buf.iter_at_line(2).unwrap());
        assert_eq!(visible(), stars);
        assert!(!ui.buf.iter_at_line(2).unwrap().has_tag(&ui.tags.bold));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn the_page_stays_until_escape() {
        let dir = std::env::temp_dir().join(format!("takenote-page-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = gtk::Application::builder()
            .application_id("io.github.kiet-ta.takenote.Pages")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let ui = build(
            &app,
            dir.clone(),
            Box::new(|_| Ok(())),
            Box::new(|_| Ok(())),
            no_pdf_chooser(),
        );
        // hidden with the toggle key: the same page comes back
        ui.buf.insert_at_cursor("giữ lại");
        assert!(hide(&ui));
        refresh_page(&ui);
        assert_eq!(content(&ui), "giữ lại");

        // edited elsewhere while hidden: the file wins
        let file = store::list(&dir)[0].path.clone();
        std::fs::write(&file, "sửa ở ngoài").unwrap();
        refresh_page(&ui);
        assert_eq!(content(&ui), "sửa ở ngoài");

        // Esc saves, and the next show is a blank page
        on_escape(&ui);
        refresh_page(&ui);
        assert_eq!(content(&ui), "");
        assert_eq!(store::list(&dir).len(), 1);

        // trashed while hidden: hiding and showing must not bring it back
        let file = store::list(&dir)[0].path.clone();
        assert!(open_path(&ui, &file));
        assert!(hide(&ui));
        std::fs::remove_file(&file).unwrap();
        refresh_page(&ui);
        assert_eq!(content(&ui), "");
        assert!(hide(&ui));
        assert!(store::list(&dir).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn a_pasted_picture_is_filed_and_deleted_whole() {
        let only = |types: &[&str]| offers_only_image(&gdk::ContentFormats::new(types));
        assert!(only(&["image/png"]));
        assert!(only(&["image/png", "text/html"])); // "copy image" in a browser
        assert!(!only(&["image/png", "text/plain;charset=utf-8"]));
        assert!(!only(&["text/plain;charset=utf-8"]));

        let dir = std::env::temp_dir().join(format!("takenote-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = gtk::Application::builder()
            .application_id("io.github.kiet-ta.takenote.Pictures")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let ui = build(
            &app,
            dir.clone(),
            Box::new(|_| Ok(())),
            Box::new(|_| Ok(())),
            no_pdf_chooser(),
        );
        // 560x290 px: 145 px tall in the 280 px writing width, so 5 rows
        let (w, h) = (560, 290);
        let pixels = gtk::glib::Bytes::from_owned(vec![200u8; w * h * 4]);
        let texture = gdk::MemoryTexture::new(
            w as i32,
            h as i32,
            gdk::MemoryFormat::R8g8b8a8,
            &pixels,
            w * 4,
        );
        load_text(&ui, "trước");
        let end = ui.buf.end_iter();
        ui.buf.place_cursor(&end);
        let mark = ui.buf.create_mark(None, &end, false);
        insert_image(&ui, texture.upcast_ref(), &mark);

        let saved: Vec<PathBuf> = std::fs::read_dir(dir.join("images"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(saved.len(), 1);
        let name = saved[0].file_name().unwrap().to_string_lossy().into_owned();
        let with_picture = format!("trước\n{}\n", store::image_link(&name));
        assert_eq!(content(&ui), with_picture);
        assert_eq!(
            ui.buf.cursor_position(),
            with_picture.chars().count() as i32
        );
        let newline = ui
            .buf
            .iter_at_offset(with_picture.chars().count() as i32 - 1);
        let room = newline.tags().iter().map(|t| t.pixels_below_lines()).max();
        assert_eq!(room, Some(4 * paper::pitch()));

        ui.view.emit_by_name::<()>("backspace", &[]);
        assert_eq!(content(&ui), "trước\n");
        assert!(saved[0].exists()); // the file is kept
        ui.buf.undo();
        assert_eq!(content(&ui), with_picture);

        // a missing picture is left as readable text
        load_text(&ui, "![](images/none.png)");
        assert_eq!(content(&ui), "![](images/none.png)\n");
        let (s, e) = ui.buf.bounds();
        assert_eq!(ui.buf.text(&s, &e, false), "![](images/none.png)\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn separators_hold_together() {
        let view = gtk::TextView::new();
        let buf = view.buffer();
        let tags = make_tags(&buf);
        install_marker_guards(&view);
        install_separator_skip(&buf);
        let sep = store::separator("2026-12-18 23.03");
        let text = format!("ab\n{sep}\ncd");
        let set = |cursor: i32| {
            buf.set_text(&text);
            style(&buf, &tags, &|_| None, &|_| None);
            buf.place_cursor(&buf.iter_at_offset(0));
            buf.place_cursor(&buf.iter_at_offset(cursor));
        };

        set(28); // start of "cd"
        view.emit_by_name::<()>("backspace", &[]);
        assert_eq!(buffer_text(&buf), "ab\ncd");

        set(2); // end of "ab"
        view.emit_by_name::<()>("delete-from-cursor", &[&gtk::DeleteType::Chars, &1i32]);
        assert_eq!(buffer_text(&buf), "ab\ncd");

        set(2);
        buf.place_cursor(&buf.iter_at_offset(10)); // downwards onto the separator
        assert_eq!(buf.cursor_position(), 28);
        buf.place_cursor(&buf.iter_at_offset(27)); // and back up
        assert_eq!(buf.cursor_position(), 2);
    }

    fn ticked_notes_are_merged_through_the_list() {
        let dir = std::env::temp_dir().join(format!("takenote-ui-{}", std::process::id()));
        let bin = dir.join("trash");
        std::fs::create_dir_all(&bin).unwrap();
        for (name, body) in [
            ("2026-12-17 08.00 SQL - a.md", "SQL - a"),
            ("2026-12-18 08.00 SQL - b.md", "SQL - b"),
            ("2026-12-19 08.00 other.md", "other"),
        ] {
            std::fs::write(dir.join(name), body).unwrap();
        }
        let app = gtk::Application::builder()
            .application_id("io.github.kiet-ta.takenote.Test")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(gio::Cancellable::NONE).unwrap();
        let to = bin.clone();
        let discard: Discard = Box::new(move |p| {
            std::fs::rename(p, to.join(p.file_name().unwrap())).map_err(|e| e.to_string())
        });
        let ui = build(
            &app,
            dir.clone(),
            discard,
            Box::new(|_| Ok(())),
            no_pdf_chooser(),
        );
        let tick = |row: i32| {
            ui.list_box
                .row_at_index(row)
                .and_then(|r| r.child())
                .and_then(|b| b.first_child())
                .and_then(|c| c.downcast::<gtk::CheckButton>().ok())
                .expect("a checkbox first in the row")
        };

        show_list(&ui); // newest first: other, b, a
        tick(1).set_active(true);
        assert!(!ui.merge_button.get_visible());
        tick(2).set_active(true);
        assert!(ui.merge_button.get_visible());
        assert_eq!(ui.merge_button.label().unwrap(), "Gộp (2)");

        ui.list_entry.set_text("other"); // ticked notes filtered out stay ticked
        ui.list_entry.set_text("");
        assert!(tick(1).is_active() && tick(2).is_active() && !tick(0).is_active());

        ui.merge_button.emit_clicked();
        assert_eq!(ui.merge_entry.text(), "SQL");
        on_escape(&ui);
        assert!(ui.list_panel.get_visible() && !ui.merge_entry.get_visible());
        assert!(tick(1).is_active() && ui.merge_button.get_visible());

        ui.merge_button.emit_clicked();
        ui.merge_entry.emit_activate();
        let merged = "--- 2026-12-17 08.00 ---\nSQL - a\n--- 2026-12-18 08.00 ---\nSQL - b";
        assert_eq!(content(&ui), merged);
        assert!(!ui.list_panel.get_visible());
        let mut left: Vec<String> = store::list(&dir).into_iter().map(|n| n.title).collect();
        left.sort();
        assert_eq!(left, ["SQL", "other"]);
        assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 2);
        // saving the open page afterwards must not bring the old notes back
        assert!(flush(&ui));
        assert_eq!(store::list(&dir).len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn hidden_markers_stay_in_the_file_and_stay_paired() {
        let view = gtk::TextView::new();
        let buf = view.buffer();
        let tags = make_tags(&buf);
        install_marker_guards(&view);
        let set = |text: &str, cursor: i32| {
            buf.set_text(text);
            style(&buf, &tags, &|_| None, &|_| None);
            buf.place_cursor(&buf.iter_at_offset(cursor));
        };
        let visible = || {
            let (s, e) = buf.bounds();
            buf.text(&s, &e, false).to_string()
        };
        let backspace = || view.emit_by_name::<()>("backspace", &[]);
        let delete = |kind: gtk::DeleteType, count: i32| {
            view.emit_by_name::<()>("delete-from-cursor", &[&kind, &count])
        };

        set("một **chữ đậm**", 0);
        assert_eq!(visible(), "một chữ đậm");
        assert_eq!(buffer_text(&buf), "một **chữ đậm**");

        set("**ab**", 6);
        backspace();
        assert_eq!(buffer_text(&buf), "**a**");
        buf.undo();
        assert_eq!(buffer_text(&buf), "**ab**");

        set("**ab**", 0);
        delete(gtk::DeleteType::Chars, 1);
        assert_eq!(buffer_text(&buf), "**b**");

        set("x **ab** ", 9);
        delete(gtk::DeleteType::WordEnds, -1);
        assert_eq!(buffer_text(&buf), "x ");

        set("xy **bold** z", 0);
        buf.select_range(&buf.iter_at_offset(1), &buf.iter_at_offset(7));
        backspace();
        assert_eq!(buffer_text(&buf), "x**ld** z");

        // typing over a selection that holds only the opening marker
        set("xy **bold** z", 0);
        buf.select_range(&buf.iter_at_offset(1), &buf.iter_at_offset(7));
        clear_selection_safely(&view);
        buf.insert_at_cursor("Q");
        assert_eq!(buffer_text(&buf), "xQ**ld** z");

        set("xy", 2);
        backspace();
        assert_eq!(buffer_text(&buf), "x");
    }
}
