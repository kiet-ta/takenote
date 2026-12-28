//! A4 export for a note, with Pango text and Cairo vector formulas.

use crate::{edit, math, paper, search, store};
use gtk4::pango;
use pangocairo::functions::{create_layout, show_layout, show_layout_line};
use std::{
    borrow::Cow,
    fs::{self, File},
    io,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

const PT_PER_MM: f64 = 72.0 / 25.4;
const WIDTH: f64 = 210.0 * PT_PER_MM;
const HEIGHT: f64 = 297.0 * PT_PER_MM;
const MARGIN: f64 = 20.0 * PT_PER_MM;
const TEXT_WIDTH: f64 = WIDTH - 2.0 * MARGIN;
const BODY_END: f64 = HEIGHT - MARGIN - 22.0;
// 11 pt makes body text readable at A4 print size.
const BODY_PT: f64 = 11.0;
const BLOCK_GAP: f64 = 6.0;
const UNITS: f64 = pango::SCALE as f64;

pub struct Meta<'a> {
    pub title: &'a str,
    /// Creation date and time, formatted as "17/12/2026 21:05".
    pub created: &'a str,
}

#[derive(Debug)]
pub struct ExportInfo {
    pub pages: u32,
}

/// Export the note as an A4 PDF and replace the destination after a successful write.
pub fn export(
    content: &str,
    notes_dir: &Path,
    meta: &Meta<'_>,
    out: &Path,
) -> Result<ExportInfo, String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = out
        .parent()
        .ok_or("PDF destination has no parent directory")?;
    if out.file_name().is_none() {
        return Err("Missing PDF file name".into());
    }
    let (temp, file) = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(".takenote-{}-{id}.pdf.tmp", std::process::id()));
        match File::create_new(&path) {
            Ok(file) => break (path, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.to_string()),
        }
    };
    let result = (|| {
        let pages = write_pdf(content, notes_dir, meta, file)?;
        fs::rename(&temp, out).map_err(|error| error.to_string())?;
        Ok(ExportInfo { pages })
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[derive(Debug, PartialEq)]
enum Piece<'a> {
    Text(&'a str),
    Separator(&'a str),
    Picture { path: &'a str, source: &'a str },
    Formula { tex: String, source: Vec<&'a str> },
}

fn pieces(content: &str) -> Vec<Piece<'_>> {
    let mut blocks = math::blocks(content).into_iter().peekable();
    let mut lines = content.lines().enumerate();
    let mut pieces = Vec::new();
    while let Some((i, line)) = lines.next() {
        let piece = if blocks.peek().is_some_and(|block| block.first_line == i) {
            let Some(block) = blocks.next() else { break };
            let mut source = vec![line];
            source.extend(
                lines
                    .by_ref()
                    .take(block.last_line - i)
                    .map(|(_, line)| line),
            );
            Piece::Formula {
                tex: block.tex,
                source,
            }
        } else if let Some(stamp) = store::parse_separator(line) {
            Piece::Separator(stamp)
        } else if let Some(path) = store::parse_image(line) {
            Piece::Picture { path, source: line }
        } else {
            Piece::Text(line)
        };
        pieces.push(piece);
    }
    pieces
}

/// The heading already shows the title: drop the body line it was taken from, if the note
/// opens with it. A title chosen with `Ctrl+R`, or a merged note's name, leaves the body whole.
fn without_title_line<'a>(mut pieces: Vec<Piece<'a>>, title: &str) -> Vec<Piece<'a>> {
    let first = pieces.iter().position(|p| match p {
        Piece::Text(line) => !line.trim().is_empty(),
        _ => true,
    });
    if let Some(i) = first {
        if matches!(pieces[i], Piece::Text(line) if store::sanitize_title(line) == title) {
            pieces.remove(i);
        }
    }
    pieces
}

fn bold_text(source: &str) -> (String, pango::AttrList) {
    let chars: Vec<char> = source.chars().collect();
    let attrs = pango::AttrList::new();
    let mut text = String::with_capacity(source.len());
    let mut from = 0;
    for span in edit::bold_spans(&chars) {
        text.extend(&chars[from..span.open.0]);
        let start = text.len();
        let (a, b) = span.inner();
        text.extend(&chars[a..b]);
        let mut weight = pango::AttrInt::new_weight(pango::Weight::Bold);
        // Pango attributes use UTF-8 byte offsets in the text without the markers.
        weight.set_start_index(start as u32);
        weight.set_end_index(text.len() as u32);
        attrs.insert(weight);
        from = span.close.1;
    }
    text.extend(&chars[from..]);
    (text, attrs)
}

#[derive(Default)]
struct Page {
    items: Vec<(f64, Item)>,
    height: f64,
}

enum Item {
    TextLine {
        layout: pango::Layout,
        index: i32,
        x: f64,
        baseline: f64,
    },
    Separator(pango::Layout),
    Picture {
        image: cairo::ImageSurface,
        scale: f64,
    },
    Formula {
        outline: math::Outline,
        em: f64,
    },
}

struct Document<'a> {
    cr: &'a cairo::Context,
    pages: Vec<Page>,
    page: Page,
}

impl Document<'_> {
    fn push(&mut self, height: f64, item: Item) {
        if MARGIN + self.page.height + height > BODY_END && !self.page.items.is_empty() {
            self.pages.push(std::mem::take(&mut self.page));
        }
        let top = MARGIN + self.page.height;
        self.page.items.push((top, item));
        self.page.height += height;
    }

    fn text(&mut self, layout: pango::Layout) {
        let mut iter = layout.iter();
        let mut index = 0;
        loop {
            let Some(line) = iter.line_readonly() else {
                break;
            };
            let (_, absolute) = iter.line_extents();
            let (_, relative) = line.extents();
            let x = f64::from(absolute.x() - relative.x()) / UNITS;
            let baseline = f64::from(iter.baseline() - absolute.y()) / UNITS;
            self.push(
                f64::from(absolute.height()) / UNITS + 2.0,
                Item::TextLine {
                    layout: layout.clone(),
                    index,
                    x,
                    baseline,
                },
            );
            if !iter.next_line() {
                break;
            }
            index += 1;
        }
    }

    fn plain(&mut self, text: &str) {
        self.text(layout(self.cr, text, BODY_PT, pango::Weight::Normal));
    }

    fn piece(&mut self, piece: Piece<'_>, notes_dir: &Path) {
        match piece {
            Piece::Text(source) => {
                let (text, attrs) = bold_text(source);
                let layout = layout(self.cr, &text, BODY_PT, pango::Weight::Normal);
                layout.set_attributes(Some(&attrs));
                self.text(layout);
            }
            Piece::Separator(stamp) => {
                let label = search::label(stamp, 0);
                let layout = layout(self.cr, &label, 9.0, pango::Weight::Normal);
                let height = f64::from(layout.size().1) / UNITS;
                self.push(height + 2.0 * BLOCK_GAP, Item::Separator(layout));
            }
            Piece::Picture { path, source } => match paper::load_picture(&notes_dir.join(path)) {
                Some(image) => {
                    let scale = (TEXT_WIDTH / f64::from(image.width()))
                        .min(block_height() / f64::from(image.height()));
                    let height = scale * f64::from(image.height());
                    self.push(height + 2.0 * BLOCK_GAP, Item::Picture { image, scale });
                }
                None => self.plain(source),
            },
            Piece::Formula { tex, source } => match math::outline(&tex) {
                Ok(outline) => {
                    let em = paper::math_em_for_font(BODY_PT)
                        .min(TEXT_WIDTH / outline.width_em)
                        .min(block_height() / outline.height_em);
                    let height = em * outline.height_em;
                    self.push(height + 2.0 * BLOCK_GAP, Item::Formula { outline, em });
                }
                Err(_) => {
                    for line in source {
                        self.plain(line);
                    }
                }
            },
        }
    }
}

fn block_height() -> f64 {
    BODY_END - MARGIN - 2.0 * BLOCK_GAP
}

fn layout(cr: &cairo::Context, text: &str, size: f64, weight: pango::Weight) -> pango::Layout {
    let layout = create_layout(cr);
    let mut font = pango::FontDescription::new();
    font.set_family("Monaspace Krypton, monospace");
    font.set_absolute_size(size * UNITS);
    font.set_weight(weight);
    layout.set_font_description(Some(&font));
    layout.set_width((TEXT_WIDTH * UNITS) as i32);
    layout.set_wrap(pango::WrapMode::WordChar);
    layout.set_text(text);
    layout
}

fn write_pdf(content: &str, notes_dir: &Path, meta: &Meta<'_>, file: File) -> Result<u32, String> {
    let sync = file.try_clone().map_err(|error| error.to_string())?;
    let surface =
        cairo::PdfSurface::for_stream(WIDTH, HEIGHT, file).map_err(|error| error.to_string())?;
    fn clean(text: &str) -> Cow<'_, str> {
        if text.contains('\0') {
            Cow::Owned(text.replace('\0', "�"))
        } else {
            Cow::Borrowed(text)
        }
    }
    let pages = draw_document(
        &surface,
        &clean(content),
        notes_dir,
        &clean(meta.title),
        &clean(meta.created),
    )
    .map_err(|error| error.to_string())?;
    surface
        .finish_output_stream()
        .map_err(|error| error.to_string())?;
    surface.status().map_err(|error| error.to_string())?;
    sync.sync_all().map_err(|error| error.to_string())?;
    Ok(pages)
}

fn draw_document(
    surface: &cairo::PdfSurface,
    content: &str,
    notes_dir: &Path,
    title: &str,
    created: &str,
) -> Result<u32, cairo::Error> {
    surface.set_metadata(cairo::PdfMetadata::Title, title)?;
    surface.set_metadata(cairo::PdfMetadata::Creator, "takenote")?;
    let cr = cairo::Context::new(surface)?;
    let mut document = Document {
        cr: &cr,
        pages: Vec::new(),
        page: Page::default(),
    };
    document.text(layout(&cr, title, 22.0, pango::Weight::Bold));
    if !created.is_empty() {
        document.text(layout(&cr, created, 9.0, pango::Weight::Normal));
    }
    document.page.height += 12.0;
    for piece in without_title_line(pieces(content), title) {
        document.piece(piece, notes_dir);
    }
    document.pages.push(document.page);

    let count = document.pages.len() as u32;
    for (index, page) in document.pages.into_iter().enumerate() {
        for (top, item) in page.items {
            draw_item(&cr, top, item)?;
        }
        let footer = layout(
            &cr,
            &format!("{} / {count}", index + 1),
            9.0,
            pango::Weight::Normal,
        );
        footer.set_alignment(pango::Alignment::Center);
        cr.set_source_rgb(0.30, 0.30, 0.30);
        cr.move_to(MARGIN, HEIGHT - MARGIN - f64::from(footer.size().1) / UNITS);
        show_layout(&cr, &footer);
        cr.show_page()?;
    }
    Ok(count)
}

fn draw_item(cr: &cairo::Context, top: f64, item: Item) -> Result<(), cairo::Error> {
    cr.set_source_rgb(0.0, 0.0, 0.0);
    match item {
        Item::TextLine {
            layout,
            index,
            x,
            baseline,
        } => {
            if let Some(line) = layout.line_readonly(index) {
                cr.move_to(MARGIN + x, top + baseline);
                show_layout_line(cr, &line);
            }
        }
        Item::Separator(layout) => {
            let ink = layout.extents().0;
            let label_width = f64::from(ink.width()) / UNITS;
            let left = (WIDTH - label_width) / 2.0;
            let y = top + BLOCK_GAP;
            let middle = y + f64::from(layout.size().1) / (2.0 * UNITS);
            cr.set_source_rgb(0.65, 0.65, 0.65);
            cr.set_line_width(0.6);
            cr.move_to(MARGIN, middle);
            cr.line_to(left - 8.0, middle);
            cr.move_to(left + label_width + 8.0, middle);
            cr.line_to(WIDTH - MARGIN, middle);
            cr.stroke()?;
            cr.set_source_rgb(0.30, 0.30, 0.30);
            cr.move_to(left - f64::from(ink.x()) / UNITS, y);
            show_layout(cr, &layout);
        }
        Item::Picture { image, scale } => {
            cr.save()?;
            let x = (WIDTH - f64::from(image.width()) * scale) / 2.0;
            cr.translate(x, top + BLOCK_GAP);
            cr.scale(scale, scale);
            cr.set_source_surface(&image, 0.0, 0.0)?;
            cr.paint()?;
            cr.restore()?;
        }
        Item::Formula { outline, em } => {
            cr.save()?;
            cr.translate((WIDTH - outline.width_em * em) / 2.0, top + BLOCK_GAP);
            cr.scale(em, em);
            draw_formula(cr, outline)?;
            cr.restore()?;
        }
    }
    cr.status()
}

fn draw_formula(cr: &cairo::Context, outline: math::Outline) -> Result<(), cairo::Error> {
    use math::{OutlinePaint, PathCmd};
    for shape in outline.shapes {
        let (r, g, b, a) = shape.color;
        cr.set_source_rgba(r, g, b, a);
        for command in shape.path {
            match command {
                PathCmd::Move(x, y) => cr.move_to(x, y),
                PathCmd::Line(x, y) => cr.line_to(x, y),
                PathCmd::Quad(cx, cy, x, y) => {
                    // Cairo accepts cubics, so use the exact cubic equivalent.
                    let (from_x, from_y) = cr.current_point()?;
                    cr.curve_to(
                        (from_x + 2.0 * cx) / 3.0,
                        (from_y + 2.0 * cy) / 3.0,
                        (x + 2.0 * cx) / 3.0,
                        (y + 2.0 * cy) / 3.0,
                        x,
                        y,
                    );
                }
                PathCmd::Cubic(ax, ay, bx, by, x, y) => cr.curve_to(ax, ay, bx, by, x, y),
                PathCmd::Close => cr.close_path(),
            }
        }
        match shape.paint {
            OutlinePaint::Stroke { width_em, dashed } => {
                cr.set_line_width(width_em);
                if dashed {
                    cr.set_dash(&[4.0 * width_em], 0.0);
                }
                cr.stroke()?;
                cr.set_dash(&[], 0.0);
            }
            OutlinePaint::Winding | OutlinePaint::EvenOdd => {
                cr.set_fill_rule(match shape.paint {
                    OutlinePaint::EvenOdd => cairo::FillRule::EvenOdd,
                    _ => cairo::FillRule::Winding,
                });
                cr.fill()?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk4::{gdk, glib, prelude::*};
    use std::path::PathBuf;

    const META: Meta<'static> = Meta {
        title: "Đạo hàm theo b",
        created: "17/12/2026 21:05",
    };
    const FORMULA: &str = r"\[\frac{\partial L}{\partial b}=2(wx+b-y)\]";

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            loop {
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                let path =
                    std::env::temp_dir().join(format!("takenote-pdf-{}-{id}", std::process::id()));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    result => result.unwrap(),
                }
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_title_line_is_not_printed_twice() {
        fn kept<'a>(content: &'a str, title: &str) -> Vec<Piece<'a>> {
            without_title_line(pieces(content), title)
        }
        assert_eq!(
            kept("\n**Đạo hàm** theo b\nthân", "Đạo hàm theo b"),
            vec![Piece::Text(""), Piece::Text("thân")]
        );
        // a title chosen with Ctrl+R keeps the first line
        assert_eq!(
            kept("Dòng đầu\nthân", "Tên khác"),
            vec![Piece::Text("Dòng đầu"), Piece::Text("thân")]
        );
        // a merged note starts with a separator: nothing is dropped
        assert_eq!(
            kept("--- 2026-12-17 21.05 ---\nA", "A"),
            vec![Piece::Separator("2026-12-17 21.05"), Piece::Text("A")]
        );
    }

    #[test]
    fn recognizes_note_pieces_and_bold_utf8_ranges() {
        let formula = format!("**Tiếng** Việt\n--- 2026-12-17 21.05 ---\n![](images/a.png)\n![](images/missing.jpg)\n{FORMULA}\n$$\n\\frac{{x\n$$");
        let found = pieces(&formula);
        assert_eq!(found.len(), 6);
        assert_eq!(found[0], Piece::Text("**Tiếng** Việt"));
        assert_eq!(found[1], Piece::Separator("2026-12-17 21.05"));
        assert_eq!(
            found[2],
            Piece::Picture {
                path: "images/a.png",
                source: "![](images/a.png)"
            }
        );
        assert_eq!(
            found[3],
            Piece::Picture {
                path: "images/missing.jpg",
                source: "![](images/missing.jpg)"
            }
        );
        assert!(matches!(&found[4], Piece::Formula { tex, .. } if math::outline(tex).is_ok()));
        assert!(
            matches!(&found[5], Piece::Formula { tex, source } if math::outline(tex).is_err() && source == &["$$", "\\frac{x", "$$"])
        );
        let (text, attrs) = bold_text("ỵ **Tiếng Việt** Ẳ");
        assert_eq!(text, "ỵ Tiếng Việt Ẳ");
        let attr = attrs.attributes().pop().unwrap();
        assert_eq!(attr.start_index(), "ỵ ".len() as u32);
        assert_eq!(attr.end_index(), "ỵ Tiếng Việt".len() as u32);
    }

    #[test]
    fn exports_mixed_note_as_pdf() {
        let dir = Scratch::new();
        fs::create_dir(dir.0.join("images")).unwrap();
        let rgba = glib::Bytes::from_owned([0x81, 0x61, 0x41, 0xff].repeat(80 * 30));
        let texture = gdk::MemoryTexture::new(80, 30, gdk::MemoryFormat::R8g8b8a8, &rgba, 80 * 4);
        let picture = dir.0.join("images/a.png");
        fs::write(&picture, texture.save_to_png_bytes()).unwrap();
        assert!(paper::load_picture(&picture).is_some());
        let text = format!("**Tiếng Việt** ỵ Ẳ\n--- 2026-12-17 21.05 ---\n![](images/a.png)\n![](images/missing.jpg)\n{FORMULA}\n$$ \\frac{{x $$\nCuối ghi chú");
        let out = dir.0.join("note.pdf");
        let result = export(&text, &dir.0, &META, &out).unwrap();
        assert_eq!(result.pages, 1);
        assert!(fs::read(out).unwrap().starts_with(b"%PDF-"));
    }

    #[test]
    fn paginates_one_long_wrapped_paragraph() {
        let dir = Scratch::new();
        let text = "Tiếng Việt ỵ Ẳ ".repeat(1000);
        let result = export(&text, &dir.0, &META, &dir.0.join("long.pdf")).unwrap();
        assert!(result.pages >= 2);
    }

    #[test]
    fn removes_temp_file_after_failed_rename() {
        let dir = Scratch::new();
        let destination = dir.0.join("existing.pdf");
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("keep"), b"keep").unwrap();
        assert!(export("note", &dir.0, &META, &destination).is_err());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
        assert_eq!(fs::read(destination.join("keep")).unwrap(), b"keep");
    }
}
