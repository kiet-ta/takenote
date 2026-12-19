//! Geometry and drawing of the ruled paper (frame, paper, rules, red margin).

use gtk4::cairo;

pub const FONT_PX: f64 = 14.0;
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

/// Tallest and deepest Vietnamese glyphs of Monaspace Krypton Bold, in em (measured from the font file:
/// tallest `Ẳ` = 1.129, deepest `ỵ` = -0.466 -> 0.47 rounded up). Their sum bounds what a row must hold.
const GLYPH_UP_EM: f64 = 1.129;
const GLYPH_DOWN_EM: f64 = 0.47;
/// Pixels left between a row's deepest descender and the next row's tallest mark.
const CLEARANCE_PX: i32 = 3;

/// Distance between two rules in px: ceil((1.129 + 0.47) * 14) + 3 = 26.
pub fn pitch() -> i32 {
    ((GLYPH_UP_EM + GLYPH_DOWN_EM) * FONT_PX).ceil() as i32 + CLEARANCE_PX
}

/// Where the first baseline sits (drawing-area px, scroll 0) and the row pitch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub first_baseline: f64,
    pub pitch: f64,
}

/// y of every rule that is visible: rows are `first_baseline + i * pitch - scroll`, i >= 0.
pub fn rule_ys(g: &Geometry, scroll: f64, area_h: f64) -> Vec<f64> {
    let top = scroll - g.first_baseline;
    let first = if top <= 0.0 {
        0
    } else {
        (top / g.pitch).floor() as i64
    };
    let mut ys = Vec::new();
    let mut i = first;
    loop {
        let y = g.first_baseline + i as f64 * g.pitch - scroll;
        if y > area_h {
            break;
        }
        if y >= 0.0 {
            ys.push(y);
        }
        i += 1;
    }
    ys
}

fn set_hex(cr: &cairo::Context, hex: u32) {
    let c = |shift: u32| ((hex >> shift) & 0xff) as f64 / 255.0;
    cr.set_source_rgb(c(16), c(8), c(0));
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

pub fn draw(cr: &cairo::Context, w: f64, h: f64, g: &Geometry, scroll: f64) {
    let f = FRAME as f64;
    set_hex(cr, FRAME_HEX);
    rounded_rect(cr, 0.0, 0.0, w, h, R_OUT);
    let _ = cr.fill();

    rounded_rect(cr, f, f, w - 2.0 * f, h - 2.0 * f, (R_OUT - f).max(0.0));
    set_hex(cr, PAPER_HEX);
    let _ = cr.fill_preserve();
    cr.clip();

    set_hex(cr, RULE_HEX);
    for y in rule_ys(g, scroll, h) {
        cr.rectangle(f, y, w - 2.0 * f, 1.0);
    }
    let _ = cr.fill();

    set_hex(cr, MARGIN_HEX);
    cr.rectangle(MARGIN_X as f64 - 1.0, f, 2.0, h - 2.0 * f);
    let _ = cr.fill();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitch_matches_the_spec_derivation() {
        assert_eq!(pitch(), 26);
        // a row must hold the tallest mark plus the deepest descender with room to spare
        assert!(pitch() as f64 > (GLYPH_UP_EM + GLYPH_DOWN_EM) * FONT_PX);
    }

    #[test]
    fn rules_start_at_first_baseline_and_step_by_pitch() {
        let g = Geometry {
            first_baseline: 30.0,
            pitch: 26.0,
        };
        assert_eq!(rule_ys(&g, 0.0, 100.0), vec![30.0, 56.0, 82.0]);
    }

    #[test]
    fn rules_scroll_with_the_text() {
        let g = Geometry {
            first_baseline: 30.0,
            pitch: 26.0,
        };
        // scrolled by exactly one row: row 0 slid up to y=4 and is still visible, the rest keep their place
        assert_eq!(rule_ys(&g, 26.0, 100.0), vec![4.0, 30.0, 56.0, 82.0]);
        // scrolled by 10px: every rule moves up 10px and the first one leaves the top
        assert_eq!(rule_ys(&g, 10.0, 100.0), vec![20.0, 46.0, 72.0, 98.0]);
        // scrolled far: still fills to the bottom
        let ys = rule_ys(&g, 1000.0, 100.0);
        assert!(ys.first().unwrap() >= &0.0 && ys.last().unwrap() > &(100.0 - 26.0));
    }

    #[test]
    fn rules_fill_the_empty_page_to_the_bottom() {
        let g = Geometry {
            first_baseline: 30.0,
            pitch: 26.0,
        };
        let ys = rule_ys(&g, 0.0, 432.0);
        assert!(ys.last().unwrap() + 26.0 > 432.0);
        assert!(ys.windows(2).all(|w| w[1] - w[0] == 26.0));
    }
}
