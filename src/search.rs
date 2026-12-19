//! Folding and matching for the Ctrl+K list. Pure, unit-tested.

use crate::store::{parse_image, parse_separator, parse_stamp, NoteInfo};
use unicode_normalization::UnicodeNormalization;

/// Lower-case, drop diacritics, and turn đ/Đ into d, so "tieng viet" finds "tiếng việt".
pub fn fold(s: &str) -> String {
    s.nfd()
        .filter(|c| !('\u{0300}'..='\u{036F}').contains(c))
        .flat_map(|c| {
            let c = if c == 'đ' || c == 'Đ' { 'd' } else { c };
            c.to_lowercase()
        })
        .collect()
}

/// Text that a query is matched against: every date form, the time, the title and the body.
pub fn haystack(n: &NoteInfo) -> String {
    // picture links are left out, or "png" would find every note with a picture
    let body: Vec<&str> = n
        .body
        .lines()
        .filter(|l| parse_image(l).is_none())
        .collect();
    let mut parts = vec![n.stamp.clone(), n.title.clone(), body.join("\n")];
    // the note's own time, and the time of every part of a merged note
    let own = std::iter::once(n.stamp.as_str());
    for stamp in own.chain(n.body.lines().filter_map(parse_separator)) {
        if let Some(s) = parse_stamp(stamp) {
            parts.push(format!("{:02}/{:02}/{}", s.day, s.month, s.year));
            parts.push(format!("{:02}/{:02}", s.day, s.month));
            parts.push(format!("{:02}:{:02}", s.hour, s.min));
        }
    }
    fold(&parts.join("\n"))
}

/// Every whitespace-separated word of `query` must occur in the (already folded) haystack.
pub fn matches(hay: &str, query: &str) -> bool {
    fold(query).split_whitespace().all(|t| hay.contains(t))
}

/// "17/12 21:05", with the year when it is not `current_year`.
pub fn label(stamp: &str, current_year: i32) -> String {
    match parse_stamp(stamp) {
        Some(s) if s.year == current_year => {
            format!("{:02}/{:02} {:02}:{:02}", s.day, s.month, s.hour, s.min)
        }
        Some(s) => format!(
            "{:02}/{:02}/{} {:02}:{:02}",
            s.day, s.month, s.year, s.hour, s.min
        ),
        None => stamp.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn note(stamp: &str, title: &str, body: &str) -> NoteInfo {
        NoteInfo {
            path: PathBuf::new(),
            stamp: stamp.into(),
            title: title.into(),
            body: body.into(),
        }
    }

    #[test]
    fn fold_strips_marks_case_and_d_bar() {
        assert_eq!(fold("Tiếng Việt"), "tieng viet");
        assert_eq!(fold("Đường đi"), "duong di");
        assert_eq!(fold("ẵ ặ ổ ự"), "a a o u"); // letters carrying two marks
        assert_eq!(fold("ẪẲ"), "aa");
        assert_eq!(fold("ABC xyz"), "abc xyz");
    }

    #[test]
    fn fold_handles_decomposed_input() {
        let decomposed = "tie\u{302}\u{301}ng"; // e + circumflex + acute
        assert_eq!(fold(decomposed), "tieng");
    }

    #[test]
    fn query_without_marks_finds_text_with_marks() {
        let n = note("2026-12-17 21.05", "Giải tích", "Đạo hàm riêng");
        let h = haystack(&n);
        assert!(matches(&h, "giai tich"));
        assert!(matches(&h, "dao ham"));
        assert!(matches(&h, "ĐẠO HÀM"));
        assert!(!matches(&h, "tich phan"));
    }

    #[test]
    fn all_words_needed_in_any_order() {
        let h = haystack(&note("2026-12-17 21.05", "A", "một hai ba"));
        assert!(matches(&h, "ba mot"));
        assert!(!matches(&h, "ba bon"));
        assert!(matches(&h, "   ")); // empty query shows everything
        assert!(matches(&h, ""));
    }

    #[test]
    fn dates_match_in_every_form() {
        let h = haystack(&note("2026-12-17 21.05", "x", "y"));
        for q in [
            "17/12",
            "17/12/2026",
            "2026-12-17",
            "12-17",
            "21:05",
            "2026",
        ] {
            assert!(matches(&h, q), "{q}");
        }
        assert!(!matches(&h, "18/12"));
        assert!(!matches(&h, "22:05"));
    }

    #[test]
    fn merged_parts_are_found_by_their_own_dates() {
        let body = "--- 2026-12-18 23.03 ---\nSQL";
        let h = haystack(&note("2026-12-19 14.00", "SQL", body));
        for q in ["18/12", "18/12/2026", "23:03", "19/12"] {
            assert!(matches(&h, q), "{q}");
        }
        assert!(!matches(&h, "17/12"));
    }

    #[test]
    fn picture_links_are_not_searched() {
        let h = haystack(&note(
            "2026-12-19 14.00",
            "x",
            "chú thích\n![](images/20261219-154012.png)",
        ));
        assert!(matches(&h, "chu thich"));
        assert!(!matches(&h, "png"));
        assert!(!matches(&h, "154012"));
    }

    #[test]
    fn label_shows_year_only_when_different() {
        assert_eq!(label("2026-12-17 21.05", 2026), "17/12 21:05");
        assert_eq!(label("2025-01-03 09.07", 2026), "03/01/2025 09:07");
    }
}
