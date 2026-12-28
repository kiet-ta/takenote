//! Geometry and drawing of the ruled paper (frame, paper, rules, red margin).

use gtk4::{cairo, gdk, prelude::*};
use std::path::Path;

pub const FONT_PX: f64 = 16.0;
/// Frame thickness: the reference picture had 8px (of 351px); halved to 4px on request, then thinned to 2px.
pub const FRAME: i32 = 2;
/// Corner radius. 0 = square corners: the user found a hard-edged rectangle easier to type in (2026-12-17).
/// The reference picture had ~24px rounded corners.
pub const R_OUT: f64 = 0.0;
/// Window size. Width is 90% of an earlier 384px; height was 389px and was then cut by 20% on request
/// (389 * 0.8 = 311.2, rounded to whole px). The Hyprland window rule in the READMEs repeats both numbers.
pub const WIN_W: i32 = 346;
pub const WIN_H: i32 = 311;
/// Red margin at 49px of the 351px-wide reference picture, i.e. 14% of the window width (48px at 346px).
pub const MARGIN_X: i32 = (WIN_W * 49 + 175) / 351;

pub const FRAME_HEX: u32 = 0xB1D2E1;
pub const PAPER_HEX: u32 = 0xFBFDFD;
pub const RULE_HEX: u32 = 0x96BAD2;
pub const MARGIN_HEX: u32 = 0xE9ADAB;
pub const INK_HEX: u32 = 0x2A2D30;
/// The date on the line between two parts of a merged note; the line itself is the margin red.
pub const SEPARATOR_TEXT_HEX: u32 = 0xB03A2E;
/// The date is smaller than the text, so it reads as a label and not as part of the note.
const SEPARATOR_FONT_PX: f64 = 11.0;

/// Tallest and deepest Vietnamese glyphs of Monaspace Krypton Bold, in em (measured from the font file:
/// tallest `Ẳ` = 1.129, deepest `ỵ` = -0.466 -> 0.47 rounded up). Their sum bounds what a row must hold.
const GLYPH_UP_EM: f64 = 1.129;
const GLYPH_DOWN_EM: f64 = 0.47;
/// x-height of Monaspace Krypton Regular in em (measured from MonaspaceKrypton-Regular.otf: both
/// OS/2 sxHeight and the `x` outline top are 1027 at unitsPerEm = 2000).
const KRYPTON_X_HEIGHT_EM: f64 = 1027.0 / 2000.0;
/// KaTeX fontMetrics.xHeight in em, used to match math x-height to the surrounding text.
const KATEX_X_HEIGHT_EM: f64 = 0.431;
/// Pixels left between a row's deepest descender and the next row's tallest mark.
const CLEARANCE_PX: i32 = 3;

/// Distance between two rules in px: ceil((1.129 + 0.47) * 16) + 3 = 29.
pub fn pitch() -> i32 {
    ((GLYPH_UP_EM + GLYPH_DOWN_EM) * FONT_PX).ceil() as i32 + CLEARANCE_PX
}

/// Logical em size in px for display math so its x-height matches Monaspace Krypton at `FONT_PX`.
pub fn math_em_px() -> f64 {
    math_em_for_font(FONT_PX)
}

/// Match the text x-height with the KaTeX x-height at any size.
pub fn math_em_for_font(font_size: f64) -> f64 {
    font_size * KRYPTON_X_HEIGHT_EM / KATEX_X_HEIGHT_EM
}

/// RGB components in [0, 1] for a 0xRRGGBB colour.
pub fn rgb(hex: u32) -> (f64, f64, f64) {
    let c = |shift: u32| ((hex >> shift) & 0xff) as f64 / 255.0;
    (c(16), c(8), c(0))
}

/// Where the first baseline sits (drawing-area px, scroll 0) and the row pitch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub first_baseline: f64,
    pub pitch: f64,
}

/// y of every rule to draw. `paragraphs` are the (top, height) of the paragraphs in view, in view
/// coordinates. Each paragraph places its own rules, so rounding in one (GTK makes a wrapped paragraph
/// 1px taller than its rows) does not add up down the page. Below the text they carry on one pitch apart.
pub fn rule_ys(g: &Geometry, paragraphs: &[(f64, f64)], area_h: f64) -> Vec<f64> {
    let mut ys = Vec::new();
    let mut next = g.first_baseline;
    for &(top, height) in paragraphs {
        let rows = (height / g.pitch).round().max(1.0) as i64;
        ys.extend((0..rows).map(|row| top + g.first_baseline + row as f64 * g.pitch));
        next = top + g.first_baseline + rows as f64 * g.pitch;
    }
    while next <= area_h {
        ys.push(next);
        next += g.pitch;
    }
    ys.retain(|&y| y >= 0.0 && y <= area_h);
    ys
}

fn set_hex(cr: &cairo::Context, hex: u32) {
    let (r, g, b) = rgb(hex);
    cr.set_source_rgb(r, g, b);
}

fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    if r <= 0.0 {
        cr.rectangle(x, y, w, h);
        return;
    }
    let pi = std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -pi / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, pi / 2.0);
    cr.arc(x + r, y + h - r, r, pi / 2.0, pi);
    cr.arc(x + r, y + r, r, pi, 3.0 * pi / 2.0);
    cr.close_path();
}

pub fn draw(cr: &cairo::Context, w: f64, h: f64, g: &Geometry, paragraphs: &[(f64, f64)]) {
    let f = FRAME as f64;
    set_hex(cr, FRAME_HEX);
    rounded_rect(cr, 0.0, 0.0, w, h, R_OUT);
    let _ = cr.fill();

    rounded_rect(cr, f, f, w - 2.0 * f, h - 2.0 * f, (R_OUT - f).max(0.0));
    set_hex(cr, PAPER_HEX);
    let _ = cr.fill_preserve();
    cr.clip();

    set_hex(cr, RULE_HEX);
    for y in rule_ys(g, paragraphs, h) {
        cr.rectangle(f, y, w - 2.0 * f, 1.0);
    }
    let _ = cr.fill();

    set_hex(cr, MARGIN_HEX);
    cr.rectangle(MARGIN_X as f64 - 1.0, f, 2.0, h - 2.0 * f);
    let _ = cr.fill();
}

/// Rows of ruled paper that a picture of `w`×`h` pixels takes when it is drawn `width` px wide.
pub fn image_rows(width: i32, w: i32, h: i32) -> i32 {
    let drawn = width as f64 * h as f64 / w.max(1) as f64;
    ((drawn / pitch() as f64).ceil() as i32).max(1)
}

/// Rows of ruled paper that a display-math block of `source_lines` source lines and rendered
/// `logical_height` px takes: at least its source lines, and enough whole rows for the image.
pub fn math_rows(source_lines: i32, logical_height: f64) -> i32 {
    source_lines
        .max((logical_height / pitch() as f64).ceil() as i32)
        .max(1)
}

/// A copy of `picture` that is `width` px wide on the logical page of a display at `scale`. Shrinking a
/// screenshot costs about 14 ms, so it is done once and not on every draw.
pub fn shrink(
    picture: &cairo::ImageSurface,
    width: i32,
    scale: f64,
) -> Option<cairo::ImageSurface> {
    let device_w = (width as f64 * scale).round().max(1.0) as i32;
    let factor = device_w as f64 / picture.width().max(1) as f64;
    let device_h = (picture.height() as f64 * factor).round().max(1.0) as i32;
    let copy = cairo::ImageSurface::create(cairo::Format::ARgb32, device_w, device_h).ok()?;
    {
        let cr = cairo::Context::new(&copy).ok()?;
        cr.scale(factor, factor);
        cr.set_source_surface(picture, 0.0, 0.0).ok()?;
        cr.paint().ok()?;
    }
    copy.set_device_scale(scale, scale);
    Some(copy)
}

/// Load a note's PNG or JPEG as a Cairo surface.
pub fn load_picture(path: &Path) -> Option<cairo::ImageSurface> {
    let texture = gdk::Texture::from_filename(path).ok()?;
    let (w, h) = (texture.width(), texture.height());
    let format = cairo::Format::ARgb32;
    let stride = format.stride_for_width(w as u32).ok()?;
    let mut data = vec![0u8; stride as usize * h as usize];
    // GDK's default download format is the premultiplied ARGB32 that Cairo wants
    texture.download(&mut data, stride as usize);
    cairo::ImageSurface::create_for_data(data, format, w, h, stride).ok()
}

/// A picture made by `shrink`, its top left corner at (x, y): one device pixel for each of its own.
pub fn draw_image(cr: &cairo::Context, picture: &cairo::ImageSurface, x: f64, y: f64) {
    if cr.set_source_surface(picture, x, y).is_ok() {
        let _ = cr.paint();
    }
}

/// A line across the page at height `y` with `label` in its middle.
pub fn draw_separator(cr: &cairo::Context, w: f64, y: f64, label: &str) {
    let f = FRAME as f64;
    set_hex(cr, MARGIN_HEX);
    cr.rectangle(f, y.round() - 1.0, w - 2.0 * f, 2.0);
    let _ = cr.fill();

    cr.select_font_face(
        "Monaspace Krypton",
        cairo::FontSlant::Normal,
        cairo::FontWeight::Normal,
    );
    cr.set_font_size(SEPARATOR_FONT_PX);
    let Ok(ext) = cr.text_extents(label) else {
        return;
    };
    let x = ((w - ext.width()) / 2.0).round();
    set_hex(cr, PAPER_HEX);
    cr.rectangle(
        x - 6.0,
        y - SEPARATOR_FONT_PX / 2.0 - 1.0,
        ext.width() + 12.0,
        SEPARATOR_FONT_PX + 2.0,
    );
    let _ = cr.fill();
    set_hex(cr, SEPARATOR_TEXT_HEX);
    cr.move_to(
        x - ext.x_bearing(),
        y - ext.y_bearing() - ext.height() / 2.0,
    );
    let _ = cr.show_text(label);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitch_matches_the_spec_derivation() {
        assert_eq!(pitch(), 29);
        // a row must hold the tallest mark plus the deepest descender with room to spare
        assert!(pitch() as f64 > (GLYPH_UP_EM + GLYPH_DOWN_EM) * FONT_PX);
    }

    #[test]
    fn a_picture_takes_whole_rows() {
        assert_eq!(image_rows(280, 280, 29), 1);
        assert_eq!(image_rows(280, 560, 290), 5); // 145 px drawn
        assert_eq!(image_rows(280, 1200, 500), 5); // 116.7 px
        assert_eq!(image_rows(560, 1200, 500), 9); // twice as wide: 233 px
        assert_eq!(image_rows(280, 1000, 1), 1);
    }

    #[test]
    fn a_formula_takes_at_least_its_source_lines_and_whole_rows() {
        assert_eq!(math_rows(1, 29.0), 1);
        assert_eq!(math_rows(1, 30.0), 2);
        assert_eq!(math_rows(4, 50.0), 4);
        assert_eq!(math_rows(4, 117.0), 5);
        assert!((math_em_px() - 16.0 * 0.5135 / 0.431).abs() < 1e-9);
    }

    const G: Geometry = Geometry {
        first_baseline: 30.0,
        pitch: 26.0,
    };

    #[test]
    fn an_empty_page_is_ruled_to_the_bottom() {
        assert_eq!(rule_ys(&G, &[], 100.0), vec![30.0, 56.0, 82.0]);
        assert_eq!(rule_ys(&G, &[(0.0, 26.0)], 100.0), vec![30.0, 56.0, 82.0]);
    }

    #[test]
    fn rounding_does_not_add_up_down_the_page() {
        // two wrapped paragraphs, each 1px taller than its two rows
        let ys = rule_ys(&G, &[(0.0, 53.0), (53.0, 53.0), (106.0, 26.0)], 170.0);
        assert_eq!(ys, vec![30.0, 56.0, 83.0, 109.0, 136.0, 162.0]);
    }

    #[test]
    fn rules_follow_a_scrolled_page() {
        // the first paragraph in view starts above the top of the page
        assert_eq!(rule_ys(&G, &[(-52.0, 78.0)], 60.0), vec![4.0, 30.0, 56.0]);
    }
}
