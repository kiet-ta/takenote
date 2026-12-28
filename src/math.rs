//! Display-math detection and rasterization for the paper view.
//!
//! The outline drawing is adapted from openclaw-cockpit (MIT, © 2026 kiet-ta).

use ab_glyph::{Font, FontRef, OutlineCurve};
use ratex_font::{katex_ttf_glyph_char, FontId};
use ratex_layout::{
    layout_with_fallback_metrics, to_display_list, validate_layout, FallbackGlyphMetrics,
    LayoutOptions,
};
use ratex_types::{color::Color, display_item::DisplayItem, path_command::PathCommand};
use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{Arc, OnceLock},
};
use tiny_skia::{FillRule, Paint, Path, PathBuilder, PathSegment, Pixmap, Rect, Stroke, Transform};
use unicode_normalization::UnicodeNormalization;

const MAX_TEX_BYTES: usize = 8_000;
const MAX_PIXELS: f64 = 16_000_000.0;
const PADDING_PX: f64 = 2.0;
// Private-use offset keeps RaTeX from decomposing Vietnamese letters before layout.
const LATIN_OFFSET: u32 = 0xF_0000;

#[derive(Debug, PartialEq, Eq)]
pub struct Block {
    pub first_line: usize,
    pub last_line: usize,
    pub tex: String,
}

/// Closed display-math blocks in order, with inclusive indices into text.split('\n').
pub fn blocks(text: &str) -> Vec<Block> {
    let lines: Vec<_> = text.split('\n').collect();
    let last_bracket = lines.iter().rposition(|line| line.trim() == r"\]");
    let last_dollar = lines.iter().rposition(|line| line.trim() == "$$");
    let mut blocks = Vec::new();
    let mut first = 0;
    while let Some(line) = lines.get(first).map(|line| line.trim()) {
        let following = first + 1;
        if let Some((closer, last_closer)) = match line {
            r"\[" => Some((r"\]", last_bracket)),
            "$$" => Some(("$$", last_dollar)),
            _ => None,
        } {
            // Check ahead without repeatedly scanning the tail for an unmatched opener.
            if let Some(last_closer) = last_closer.filter(|&line| line >= following) {
                let last = (following..=last_closer)
                    .find(|&line| lines[line].trim() == closer)
                    .unwrap_or(last_closer);
                blocks.push(Block {
                    first_line: first,
                    last_line: last,
                    tex: lines[following..last].join("\n"),
                });
                first = last + 1;
                continue;
            }
        } else if let Some(tex) = line
            .strip_prefix(r"\[")
            .and_then(|text| text.strip_suffix(r"\]"))
            .or_else(|| line.strip_prefix("$$")?.strip_suffix("$$"))
        {
            blocks.push(Block {
                first_line: first,
                last_line: first,
                tex: tex.trim().to_owned(),
            });
        }
        first = following;
    }
    blocks
}

/// Whether a line belongs to one of the ordered blocks returned by blocks().
pub fn in_block(blocks: &[Block], line: usize) -> bool {
    blocks
        .get(blocks.partition_point(|block| block.last_line < line))
        .is_some_and(|block| block.first_line <= line)
}

#[derive(Debug)]
pub struct Rendered {
    /// Width in physical pixels.
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    /// Premultiplied BGRA for Cairo ARGB32 on little-endian machines.
    pub data: Vec<u8>,
    /// Height in logical pixels, used to count paper rows.
    pub logical_height: f64,
}

/// Render at the given logical em size, reducing it as needed to fit the width.
pub fn render(
    tex: &str,
    em_px: f64,
    scale: f64,
    ink: (f64, f64, f64),
    max_width: f64,
) -> Result<Rendered, String> {
    if [em_px, scale, max_width]
        .iter()
        .any(|&value| !value.is_finite() || value <= 0.0)
    {
        return Err("Invalid formula size".into());
    }
    let Drawing { bounds, shapes } = drawing(tex, ink)?;

    let padding = (PADDING_PX * scale).ceil();
    let max_device_width = (max_width * scale).floor();
    let room = max_device_width - 2.0 * padding;
    let em = (em_px * scale).min(room / f64::from(bounds.width()));
    let width = (f64::from(bounds.width()) * em + 2.0 * padding)
        .ceil()
        .min(max_device_width);
    let height = (f64::from(bounds.height()) * em + 2.0 * padding).ceil();
    if !em.is_finite() || em <= 0.0 || !height.is_finite() || width * height > MAX_PIXELS {
        return Err("Formula does not fit the drawing area".into());
    }
    let (width, height) = (width as u32, height as u32);
    let mut pixmap = Pixmap::new(width, height).ok_or("Invalid formula image size")?;
    let em = em as f32;
    let left = padding as f32 - bounds.left() * em;
    let top = padding as f32 - bounds.top() * em;
    let transform = Transform::from_row(em, 0.0, 0.0, em, left, top);
    for (shape, color) in shapes {
        shape.paint(&mut pixmap, color, transform, scale as f32);
    }
    let mut data = pixmap.take();
    let (pixels, _) = data.as_chunks_mut::<4>();
    if !pixels.iter().any(|pixel| pixel[3] != 0) {
        return Err("Formula has no visible ink".into());
    }
    for pixel in pixels {
        pixel.swap(0, 2);
    }
    Ok(Rendered {
        width,
        height,
        stride: 4 * width,
        data,
        logical_height: f64::from(height) / scale,
    })
}

struct Drawing {
    bounds: Rect,
    shapes: Vec<(Shape, Color)>,
}

fn drawing(tex: &str, ink: (f64, f64, f64)) -> Result<Drawing, String> {
    if tex.len() > MAX_TEX_BYTES {
        return Err("Formula is too long".into());
    }
    let latin = latin_modern().ok_or("Invalid Latin Modern font")?;
    let (tex, metrics) = prepare(tex, latin);
    let (r, g, b) = ink;
    let channel = |value: f64| value.clamp(0.0, 1.0) as f32;
    let options =
        LayoutOptions::default().with_color(Color::rgb(channel(r), channel(g), channel(b)));
    let nodes = ratex_parser::parse(&tex).map_err(|error| error.to_string())?;
    let tree = layout_with_fallback_metrics(&nodes, &options, Arc::new(metrics));
    validate_layout(&tree)?;
    let list = to_display_list(&tree);
    let mut bounds = Rect::from_ltrb(
        0.0,
        0.0,
        list.width as f32,
        (list.height + list.depth) as f32,
    )
    .ok_or("Invalid formula bounds")?;
    let mut shapes = Vec::new();
    for item in list.items {
        if let Some((shape, color)) = shape(item, latin)? {
            if let Some(ink_bounds) = shape.bounds() {
                bounds = union(bounds, ink_bounds);
            }
            shapes.push((shape, color));
        }
    }
    if !shapes
        .iter()
        .any(|(shape, color)| shape.bounds().is_some() && color.a > 0.0)
        || bounds.width() <= 0.0
        || bounds.height() <= 0.0
    {
        return Err("Formula has no visible content".into());
    }

    Ok(Drawing { bounds, shapes })
}

/// Vector geometry in em, measured from the upper left of the formula.
pub struct Outline {
    pub width_em: f64,
    pub height_em: f64,
    pub shapes: Vec<OutlineShape>,
}

pub struct OutlineShape {
    pub path: Vec<PathCmd>,
    pub color: (f64, f64, f64, f64),
    pub paint: OutlinePaint,
}

pub enum OutlinePaint {
    Winding,
    EvenOdd,
    Stroke { width_em: f64, dashed: bool },
}

pub enum PathCmd {
    Move(f64, f64),
    Line(f64, f64),
    Quad(f64, f64, f64, f64),
    Cubic(f64, f64, f64, f64, f64, f64),
    Close,
}

/// Typeset a formula as vector outlines, using black for the default ink.
pub fn outline(tex: &str) -> Result<Outline, String> {
    let Drawing { bounds, shapes } = drawing(tex, (0.0, 0.0, 0.0))?;
    let mut result = Outline {
        width_em: f64::from(bounds.width()),
        height_em: f64::from(bounds.height()),
        shapes: Vec::new(),
    };
    let x = |x: f32| f64::from(x) - f64::from(bounds.left());
    let y = |y: f32| f64::from(y) - f64::from(bounds.top());
    let commands = |path: &Path| {
        path.segments()
            .map(|segment| match segment {
                PathSegment::MoveTo(p) => PathCmd::Move(x(p.x), y(p.y)),
                PathSegment::LineTo(p) => PathCmd::Line(x(p.x), y(p.y)),
                PathSegment::QuadTo(p, q) => PathCmd::Quad(x(p.x), y(p.y), x(q.x), y(q.y)),
                PathSegment::CubicTo(p, q, r) => {
                    PathCmd::Cubic(x(p.x), y(p.y), x(q.x), y(q.y), x(r.x), y(r.y))
                }
                PathSegment::Close => PathCmd::Close,
            })
            .collect()
    };
    let rectangle = |r: Rect| {
        vec![
            PathCmd::Move(x(r.left()), y(r.top())),
            PathCmd::Line(x(r.right()), y(r.top())),
            PathCmd::Line(x(r.right()), y(r.bottom())),
            PathCmd::Line(x(r.left()), y(r.bottom())),
            PathCmd::Close,
        ]
    };
    for (shape, color) in shapes {
        let color = (
            color.r.into(),
            color.g.into(),
            color.b.into(),
            color.a.into(),
        );
        let mut push = |path, paint| result.shapes.push(OutlineShape { path, color, paint });
        match shape {
            Shape::Glyph(path) => push(commands(&path), OutlinePaint::Winding),
            Shape::Filled(paths) => {
                for path in paths {
                    push(commands(&path), OutlinePaint::EvenOdd);
                }
            }
            Shape::Stroked(path) => push(
                commands(&path),
                // Matches the 1.5 px stroke at the app's normal em size.
                OutlinePaint::Stroke {
                    width_em: 0.08,
                    dashed: false,
                },
            ),
            Shape::Area(rect)
            | Shape::Rule {
                bounds: rect,
                dashed: false,
            } => {
                push(rectangle(rect), OutlinePaint::Winding);
            }
            Shape::Rule {
                bounds: rect,
                dashed: true,
            } if rect.height() > 0.0 => {
                let middle = y(f32::midpoint(rect.top(), rect.bottom()));
                push(
                    vec![
                        PathCmd::Move(x(rect.left()), middle),
                        PathCmd::Line(x(rect.right()), middle),
                    ],
                    OutlinePaint::Stroke {
                        width_em: f64::from(rect.height()),
                        dashed: true,
                    },
                );
            }
            Shape::Rule { .. } => {}
        }
    }
    Ok(result)
}

fn latin_modern() -> Option<&'static FontRef<'static>> {
    static FONT: OnceLock<Option<FontRef<'static>>> = OnceLock::new();
    FONT.get_or_init(|| {
        FontRef::try_from_slice(include_bytes!("../assets/fonts/lmroman10-regular.otf")).ok()
    })
    .as_ref()
}

fn prepare(tex: &str, latin: &FontRef<'_>) -> (String, HashMap<char, FallbackGlyphMetrics>) {
    let mut metrics = HashMap::new();
    let em = f64::from(latin.units_per_em().unwrap_or(1000.0));
    let prepared = tex
        .nfc()
        .map(|c| {
            if !c.is_alphabetic() || !matches!(u32::from(c), 0xC0..=0x24F | 0x1E00..=0x1EFF) {
                return c;
            }
            let glyph = latin.glyph_id(c);
            let Some(private) = char::from_u32(LATIN_OFFSET + u32::from(c)) else {
                return c;
            };
            if glyph.0 == 0 {
                return c;
            }
            metrics.entry(private).or_insert_with(|| {
                let bounds = latin.outline(glyph).map(|outline| outline.bounds);
                FallbackGlyphMetrics {
                    width: f64::from(latin.h_advance_unscaled(glyph)) / em,
                    // Font coordinates grow up from the baseline.
                    height: bounds.map_or(0.0, |b| f64::from(b.min.y).max(0.0) / em),
                    depth: bounds.map_or(0.0, |b| f64::from(-b.max.y).max(0.0) / em),
                }
            });
            private
        })
        .collect();
    (prepared, metrics)
}

fn katex_font(id: FontId) -> Option<&'static FontRef<'static>> {
    use FontId::*;
    static FONTS: OnceLock<HashMap<FontId, FontRef<'static>>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            [
                AmsRegular,
                CaligraphicRegular,
                FrakturRegular,
                FrakturBold,
                MainBold,
                MainBoldItalic,
                MainItalic,
                MainRegular,
                MathBoldItalic,
                MathItalic,
                SansSerifBold,
                SansSerifItalic,
                SansSerifRegular,
                ScriptRegular,
                Size1Regular,
                Size2Regular,
                Size3Regular,
                Size4Regular,
                TypewriterRegular,
            ]
            .into_iter()
            .filter_map(|id| {
                let filename = format!("KaTeX_{}.ttf", id.as_str());
                let Cow::Borrowed(bytes) = ratex_katex_fonts::ttf_bytes(&filename)? else {
                    return None;
                };
                Some((id, FontRef::try_from_slice(bytes).ok()?))
            })
            .collect()
        })
        .get(&id)
}

enum Shape {
    Glyph(Path),
    Filled(Vec<Path>),
    Stroked(Path),
    Rule { bounds: Rect, dashed: bool },
    Area(Rect),
}

fn shape(item: DisplayItem, latin: &FontRef<'_>) -> Result<Option<(Shape, Color)>, String> {
    let (shape, color) = match item {
        DisplayItem::GlyphPath {
            x,
            y,
            scale,
            font,
            char_code,
            color,
        } => {
            let Some(outline) =
                glyph_path(&font, char_code, x as f32, y as f32, scale as f32, latin)?
            else {
                return Ok(None);
            };
            (Shape::Glyph(outline), color)
        }
        DisplayItem::Line {
            x,
            y,
            width,
            thickness,
            color,
            dashed,
        } => {
            let bounds = area(x, y - thickness / 2.0, width, thickness)?;
            (Shape::Rule { bounds, dashed }, color)
        }
        DisplayItem::Rect {
            x,
            y,
            width,
            height,
            color,
        } => (Shape::Area(area(x, y, width, height)?), color),
        DisplayItem::Path {
            x,
            y,
            commands,
            fill,
            color,
        } => {
            let at = (x as f32, y as f32);
            let shape = if fill {
                // RaTeX path pieces can overlap with opposite winding.
                let mut from = 0;
                let paths = (1..commands.len())
                    .filter(|&i| matches!(commands[i], PathCommand::MoveTo { .. }))
                    .chain([commands.len()])
                    .filter_map(|to| {
                        let part = path(&commands[from..to], at);
                        from = to;
                        part
                    })
                    .collect();
                Shape::Filled(paths)
            } else {
                Shape::Stroked(path(&commands, at).ok_or("Invalid formula path")?)
            };
            (shape, color)
        }
    };
    Ok(Some((shape, color)))
}

fn area(x: f64, y: f64, width: f64, height: f64) -> Result<Rect, String> {
    Rect::from_xywh(x as f32, y as f32, width as f32, height as f32)
        .ok_or_else(|| "Invalid formula rule".into())
}

fn union(a: Rect, b: Rect) -> Rect {
    Rect::from_ltrb(
        a.left().min(b.left()),
        a.top().min(b.top()),
        a.right().max(b.right()),
        a.bottom().max(b.bottom()),
    )
    .unwrap_or(a)
}

fn glyph_path(
    name: &str,
    code: u32,
    x: f32,
    y: f32,
    scale: f32,
    latin: &FontRef<'_>,
) -> Result<Option<Path>, String> {
    let c = char::from_u32(code).ok_or("Invalid formula character")?;
    if c.is_whitespace() {
        return Ok(None);
    }
    let id = FontId::parse(name).ok_or("Unknown formula font")?;
    let original = if (LATIN_OFFSET + 0xC0..=LATIN_OFFSET + 0x1EFF).contains(&code) {
        char::from_u32(code - LATIN_OFFSET).unwrap_or(c)
    } else {
        c
    };
    let (font, glyph) = [
        katex_font(id).map(|font| (font, katex_ttf_glyph_char(id, code))),
        katex_font(FontId::MainRegular).map(|font| (font, c)),
        Some((latin, original)),
    ]
    .into_iter()
    .flatten()
    .map(|(font, c)| (font, font.glyph_id(c)))
    .find(|(_, glyph)| glyph.0 != 0)
    .ok_or_else(|| format!("No formula glyph for {original}"))?;
    let outline = font.outline(glyph).ok_or("Missing formula glyph outline")?;
    let unit = scale / font.units_per_em().ok_or("Invalid formula font em")?;
    let to = |p: ab_glyph::Point| (x + p.x * unit, y - p.y * unit);
    let mut builder = PathBuilder::new();
    let mut last = None;
    for curve in outline.curves {
        let (start, end) = match curve {
            OutlineCurve::Line(a, b) => (a, b),
            OutlineCurve::Quad(a, _, b) => (a, b),
            OutlineCurve::Cubic(a, _, _, b) => (a, b),
        };
        if last != Some(start) {
            if last.is_some() {
                builder.close();
            }
            let (x, y) = to(start);
            builder.move_to(x, y);
        }
        let (x, y) = to(end);
        match curve {
            OutlineCurve::Line(..) => builder.line_to(x, y),
            OutlineCurve::Quad(_, c, _) => {
                let (cx, cy) = to(c);
                builder.quad_to(cx, cy, x, y);
            }
            OutlineCurve::Cubic(_, c, d, _) => {
                let ((cx, cy), (dx, dy)) = (to(c), to(d));
                builder.cubic_to(cx, cy, dx, dy, x, y);
            }
        }
        last = Some(end);
    }
    builder.close();
    builder
        .finish()
        .map(Some)
        .ok_or_else(|| "Invalid formula glyph outline".into())
}

fn path(commands: &[PathCommand], (x, y): (f32, f32)) -> Option<Path> {
    let mut builder = PathBuilder::new();
    let to = |px: f64, py: f64| (x + px as f32, y + py as f32);
    for command in commands {
        match *command {
            PathCommand::MoveTo { x, y } => {
                let (x, y) = to(x, y);
                builder.move_to(x, y);
            }
            PathCommand::LineTo { x, y } => {
                let (x, y) = to(x, y);
                builder.line_to(x, y);
            }
            PathCommand::QuadTo { x1, y1, x, y } => {
                let ((x1, y1), (x, y)) = (to(x1, y1), to(x, y));
                builder.quad_to(x1, y1, x, y);
            }
            PathCommand::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                let ((x1, y1), (x2, y2), (x, y)) = (to(x1, y1), to(x2, y2), to(x, y));
                builder.cubic_to(x1, y1, x2, y2, x, y);
            }
            PathCommand::Close => builder.close(),
        }
    }
    builder.finish()
}

impl Shape {
    fn bounds(&self) -> Option<Rect> {
        match self {
            Self::Glyph(path) | Self::Stroked(path) => Some(path.bounds()),
            Self::Filled(paths) => paths.iter().map(Path::bounds).reduce(union),
            Self::Rule { bounds, .. } | Self::Area(bounds) => Some(*bounds),
        }
    }

    fn paint(self, pixmap: &mut Pixmap, color: Color, place: Transform, scale: f32) {
        let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
        let mut paint = Paint::default();
        paint.set_color_rgba8(byte(color.r), byte(color.g), byte(color.b), byte(color.a));
        paint.anti_alias = true;
        match self {
            Self::Glyph(path) => {
                pixmap.fill_path(&path, &paint, FillRule::Winding, place, None);
            }
            Self::Filled(paths) => {
                for path in paths {
                    pixmap.fill_path(&path, &paint, FillRule::EvenOdd, place, None);
                }
            }
            Self::Stroked(path) => {
                let stroke = Stroke {
                    width: 1.5 * scale / place.sx,
                    ..Stroke::default()
                };
                pixmap.stroke_path(&path, &paint, &stroke, place, None);
            }
            Self::Area(bounds) => {
                pixmap.fill_rect(bounds, &paint, place, None);
            }
            Self::Rule { bounds, dashed } => {
                // Snap fraction bars to physical pixels so thin rules stay visible.
                let thickness = (bounds.height() * place.sy).round().max(1.0);
                let center = f32::midpoint(bounds.top(), bounds.bottom()) * place.sy + place.ty;
                let y = (center - thickness / 2.0).round();
                let mut x = bounds.left() * place.sx + place.tx;
                let right = bounds.right() * place.sx + place.tx;
                let dash = if dashed { 4.0 * thickness } else { right - x };
                while x < right {
                    if let Some(rect) = Rect::from_xywh(x, y, dash.min(right - x), thickness) {
                        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                    }
                    x += 2.0 * dash;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DERIVATIVE: &str = "\\frac{\\partial L}{\\partial b}\n=2(wx+b-y)";

    #[test]
    fn recognizes_brackets_on_multiple_lines_and_one_line() {
        let text = format!("Before\n  \\[ \n{DERIVATIVE}\n\t\\]\n \\[ x+y \\] \nAfter");
        let found = blocks(&text);
        assert_eq!(
            found,
            [
                Block {
                    first_line: 1,
                    last_line: 4,
                    tex: DERIVATIVE.into()
                },
                Block {
                    first_line: 5,
                    last_line: 5,
                    tex: "x+y".into()
                },
            ]
        );
        assert_eq!(
            (0..7)
                .map(|line| in_block(&found, line))
                .collect::<Vec<_>>(),
            [false, true, true, true, true, true, false]
        );
    }

    #[test]
    fn recognizes_adjacent_dollar_blocks_and_preserves_asterisks() {
        let found = blocks("$$\n\\text{**}\n$$\n$$ y^2 $$\r\n");
        assert_eq!(
            found,
            [
                Block {
                    first_line: 0,
                    last_line: 2,
                    tex: r"\text{**}".into()
                },
                Block {
                    first_line: 3,
                    last_line: 3,
                    tex: "y^2".into()
                },
            ]
        );
    }

    #[test]
    fn leaves_inline_and_unclosed_delimiters_in_source() {
        assert!(blocks("Inline $x$ and \\(y\\)\nA line with \\[ z \\]\n\\[\nx\n$$\ny").is_empty());
        let found = blocks("\\[\nunclosed\n$$ x $$\n$$\nunclosed");
        assert_eq!(
            found,
            [Block {
                first_line: 2,
                last_line: 2,
                tex: "x".into()
            }]
        );
    }

    #[test]
    fn renders_derivative_in_premultiplied_bgra() {
        let image = render(DERIVATIVE, 24.0, 2.0, (1.0, 0.0, 0.0), 320.0).unwrap();
        assert_eq!(image.stride, image.width * 4);
        assert_eq!(image.data.len(), (image.height * image.stride) as usize);
        assert_eq!(image.logical_height, f64::from(image.height) / 2.0);
        let (pixels, _) = image.data.as_chunks::<4>();
        assert!(pixels.iter().any(|p| p[3] == 0));
        assert!(pixels.iter().any(|p| (1..255).contains(&p[3])));
        assert!(pixels.iter().all(|p| *p == [0, 0, p[3], p[3]]));
    }

    #[test]
    fn fits_formula_to_width_at_surface_scale() {
        let natural = render(DERIVATIVE, 24.0, 2.0, (0.0, 0.0, 0.0), 320.0).unwrap();
        let narrow = render(DERIVATIVE, 24.0, 2.0, (0.0, 0.0, 0.0), 50.0).unwrap();
        assert!(natural.width > 100);
        assert!(narrow.width <= 100 && narrow.height < natural.height);
    }

    #[test]
    fn preserves_vietnamese_marks_in_math_text() {
        let draw = |tex| render(tex, 24.0, 2.0, (0.0, 0.0, 0.0), 320.0).unwrap().data;
        let accented = draw(r"\text{độ}");
        assert_eq!(accented, draw("\\text{đo\u{323}\u{302}}"));
        assert_ne!(accented, draw(r"\text{do}"));
    }

    #[test]
    fn renders_stretchy_paths_and_explicit_colors() {
        let image = render(
            r"\textcolor{blue}{\overrightarrow{AB}} + \sqrt{x}",
            24.0,
            1.0,
            (1.0, 0.0, 0.0),
            320.0,
        )
        .unwrap();
        let (pixels, _) = image.data.as_chunks::<4>();
        assert!(pixels.iter().any(|p| p[0] > 0 && p[2] == 0));
        assert!(pixels.iter().any(|p| p[2] > 0 && p[0] == 0));
    }

    #[test]
    fn reports_bad_formulas_and_dimensions() {
        let draw = |tex| render(tex, 24.0, 1.0, (0.0, 0.0, 0.0), 320.0);
        assert!(draw(r"\frac{x").is_err());
        assert!(draw(r"\text{漢}").is_err());
        assert!(draw("").is_err());
        assert!(render("x", 24.0, f64::NAN, (0.0, 0.0, 0.0), 320.0).is_err());
        assert!(render("x", 24.0, 1.0, (0.0, 0.0, 0.0), 1.0).is_err());
    }
}
