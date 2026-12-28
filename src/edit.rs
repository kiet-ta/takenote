//! Text edits as pure functions over char indices (GTK buffer offsets are char offsets).

use crate::math;
use crate::store::{parse_image, parse_separator};

/// "Replace chars [start, end) of the original with `text`, then select `sel` (new coordinates)."
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Replace {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub sel: (usize, usize),
}

fn marker_at(chars: &[char], i: usize) -> bool {
    i + 2 <= chars.len() && chars[i] == '*' && chars[i + 1] == '*'
}

/// Ctrl+B. Unwraps `**sel**` (markers outside or inside the selection), otherwise wraps the selection.
/// An empty selection inserts `****` with the cursor in the middle, unless the cursor is right before a closing
/// `**`, in which case it just steps over it (turning bold off while typing).
pub fn toggle_bold(chars: &[char], a: usize, b: usize) -> Replace {
    let len = chars.len();
    let (mut s, mut e) = (a.min(b).min(len), a.max(b).min(len));
    let pairs = hidden_pairs(chars);
    // Hidden markers at the ends of a selection are not something the user picked.
    while s < e && is_hidden(&pairs, s) {
        s += 1;
    }
    while s < e && is_hidden(&pairs, e - 1) {
        e -= 1;
    }
    let empty_pair = s == e && s >= 2 && marker_at(chars, s - 2) && marker_at(chars, e);
    if empty_pair || pairs.iter().any(|p| p.inner() == (s, e)) {
        return Replace {
            start: s - 2,
            end: e + 2,
            text: chars[s..e].iter().collect(),
            sel: (s - 2, e - 2),
        };
    }
    if e - s >= 4 && marker_at(chars, s) && marker_at(chars, e - 2) {
        return Replace {
            start: s,
            end: e,
            text: chars[s + 2..e - 2].iter().collect(),
            sel: (s, e - 4),
        };
    }
    // Nothing selected and the cursor sits right before the closing `**` of a pair on this line:
    // this is the "bold off" press of the usual type-bold-text flow. Step over the marker, change no text.
    if s == e && closes_pair_at(chars, s) {
        return Replace {
            start: s,
            end: s,
            text: String::new(),
            sel: (s + 2, s + 2),
        };
    }
    // A selection that runs into bold text becomes one bold run instead of nested markers.
    if s < e {
        for p in &pairs {
            let inside = s >= p.open.1 && e <= p.close.0;
            if !inside && p.open.0 < e && s < p.close.1 {
                s = s.min(p.open.0);
                e = e.max(p.close.1);
            }
        }
    }
    let inner: String = (s..e)
        .filter(|&i| !is_hidden(&pairs, i))
        .map(|i| chars[i])
        .collect();
    let n = inner.chars().count();
    Replace {
        start: s,
        end: e,
        text: format!("**{inner}**"),
        sel: (s + 2, s + 2 + n),
    }
}

fn math_blocks_of(chars: &[char]) -> Vec<math::Block> {
    if !chars.contains(&'$') && !chars.contains(&'\\') {
        return Vec::new();
    }
    let text: String = chars.iter().collect();
    math::blocks(&text)
}

/// The `**…**` pairs that have text inside, in buffer offsets. Their markers are hidden on screen;
/// an empty `****` stays visible so there is something to type into.
pub fn hidden_pairs(chars: &[char]) -> Vec<Span> {
    let math_blocks = math_blocks_of(chars);
    let mut out = Vec::new();
    let mut base = 0;
    for (line_idx, line) in chars.split(|&c| c == '\n').enumerate() {
        if !math::in_block(&math_blocks, line_idx) {
            for sp in bold_spans(line) {
                let (a, b) = sp.inner();
                if b > a {
                    out.push(Span {
                        open: (base + sp.open.0, base + sp.open.1),
                        close: (base + sp.close.0, base + sp.close.1),
                    });
                }
            }
        }
        base += line.len() + 1;
    }
    out
}

fn is_hidden(pairs: &[Span], i: usize) -> bool {
    pairs
        .iter()
        .any(|p| (p.open.0..p.open.1).contains(&i) || (p.close.0..p.close.1).contains(&i))
}

/// Lines that are shown as one block (a separator of a merged note, or a picture), as [start, end)
/// offsets with the newline not included.
pub fn block_lines(chars: &[char]) -> Vec<(usize, usize)> {
    let math_blocks = math_blocks_of(chars);
    let mut out = Vec::new();
    let mut base = 0;
    for (line_idx, line) in chars.split(|&c| c == '\n').enumerate() {
        if !math::in_block(&math_blocks, line_idx) && matches!(line.first(), Some('-' | '!')) {
            let text: String = line.iter().collect();
            if parse_separator(&text).is_some() || parse_image(&text).is_some() {
                out.push((base, base + line.len()));
            }
        }
        base += line.len() + 1;
    }
    out
}

/// Whether some deletions in this text need the rules below instead of the toolkit's own.
pub fn needs_guard(chars: &[char]) -> bool {
    !hidden_pairs(chars).is_empty() || !block_lines(chars).is_empty()
}

/// Where the cursor should go when it lands on a block line: the next ordinary line when moving
/// `forward`, the end of the previous one otherwise. `None` if `pos` is fine where it is.
pub fn off_block(chars: &[char], pos: usize, forward: bool) -> Option<usize> {
    let seps = block_lines(chars);
    let at = seps.iter().position(|&(s, e)| (s..=e).contains(&pos))?;
    let mut down = at;
    while down + 1 < seps.len() && seps[down + 1].0 == seps[down].1 + 1 {
        down += 1;
    }
    let mut up = at;
    while up > 0 && seps[up - 1].1 + 1 == seps[up].0 {
        up -= 1;
    }
    let next = (seps[down].1 < chars.len()).then(|| seps[down].1 + 1);
    let prev = seps[up].0.checked_sub(1);
    if forward {
        next.or(prev)
    } else {
        prev.or(next)
    }
}

/// Deletes [a, b) without leaving half of a hidden pair behind: a marker in the range stays unless
/// all the text of its pair goes, in which case both markers go too. The cursor ends where `anchor` was.
fn delete_in_pairs(chars: &[char], pairs: &[Span], a: usize, b: usize, anchor: usize) -> Replace {
    let mut gone: Vec<bool> = (0..chars.len()).map(|i| i >= a && i < b).collect();
    for p in pairs {
        let (s, e) = p.inner();
        let emptied = gone[s..e].iter().all(|&g| g);
        for i in (p.open.0..p.open.1).chain(p.close.0..p.close.1) {
            gone[i] = emptied;
        }
    }
    // A block line goes whole, or it stays on a line of its own.
    for (s, e) in block_lines(chars) {
        let end = (e + 1).min(chars.len()); // the line with its newline
        if s > 0 && (a, b) == (s - 1, s) {
            // Delete at the end of the line above: remove the separator, keep that newline
            gone[s - 1] = false;
            gone[s..end].fill(true);
        } else if gone[s..end].contains(&true) {
            gone[s..end].fill(true);
        } else if s > 0 && gone[s - 1] {
            let before = (0..s).rev().find(|&i| !gone[i]);
            if before.is_some_and(|i| chars[i] != '\n') {
                gone[s - 1] = false; // or the separator would join the text before it
            }
        }
    }
    let start = gone.iter().position(|&g| g).unwrap_or(anchor);
    let end = gone.iter().rposition(|&g| g).map_or(anchor, |i| i + 1);
    let text = (start..end)
        .filter(|&i| !gone[i])
        .map(|i| chars[i])
        .collect();
    let cur = anchor - gone[..anchor].iter().filter(|&&g| g).count();
    Replace {
        start,
        end,
        text,
        sel: (cur, cur),
    }
}

/// Backspace (`forward == false`) or Delete next to hidden markers: act on the nearest visible char.
/// `None` when no marker is involved, so the toolkit's own deletion is right.
pub fn delete_char(chars: &[char], cursor: usize, forward: bool) -> Option<Replace> {
    let len = chars.len();
    let pairs = hidden_pairs(chars);
    let c = cursor.min(len);
    let plain = if forward {
        (c < len).then_some(c)
    } else {
        c.checked_sub(1)
    };
    let target = if forward {
        (c..len).find(|&i| !is_hidden(&pairs, i))
    } else {
        (0..c).rev().find(|&i| !is_hidden(&pairs, i))
    };
    let Some(t) = target else {
        // only markers on that side: swallow the key
        return plain.map(|_| delete_in_pairs(chars, &pairs, c, c, c));
    };
    let r = delete_in_pairs(chars, &pairs, t, t + 1, t);
    let is_plain = plain == Some(t) && (r.start, r.end) == (t, t + 1) && r.text.is_empty();
    (!is_plain).then_some(r)
}

/// The same rule for a selection or a word. `None` when deleting [a, b) as it is does no harm.
pub fn delete_range(chars: &[char], a: usize, b: usize) -> Option<Replace> {
    let len = chars.len();
    let (s, e) = (a.min(b).min(len), a.max(b).min(len));
    let r = delete_in_pairs(chars, &hidden_pairs(chars), s, e, s);
    let is_plain = (r.start, r.end) == (s, e) && r.text.is_empty();
    (!is_plain).then_some(r)
}

/// True when `pos` is the first char of the closing marker of a `**…**` pair on its own line.
fn closes_pair_at(chars: &[char], pos: usize) -> bool {
    let line_idx = chars[..pos].iter().filter(|&&c| c == '\n').count();
    if math::in_block(&math_blocks_of(chars), line_idx) {
        return false;
    }
    let start = chars[..pos]
        .iter()
        .rposition(|&x| x == '\n')
        .map_or(0, |i| i + 1);
    let end = chars[pos..]
        .iter()
        .position(|&x| x == '\n')
        .map_or(chars.len(), |i| pos + i);
    bold_spans(&chars[start..end])
        .iter()
        .any(|sp| sp.close.0 == pos - start)
}

/// Ctrl+Shift+K. Deletes the logical line holding the cursor (not just the wrapped screen line).
/// The cursor lands on the start of the line that moves into its place.
pub fn delete_line(chars: &[char], cursor: usize) -> Replace {
    let len = chars.len();
    let c = cursor.min(len);
    let start = chars[..c]
        .iter()
        .rposition(|&x| x == '\n')
        .map_or(0, |i| i + 1);
    match chars[c..].iter().position(|&x| x == '\n') {
        Some(i) => Replace {
            start,
            end: c + i + 1,
            text: String::new(),
            sel: (start, start),
        },
        // the newline above belongs to a picture or separator: keep it
        None if block_lines(chars).iter().any(|&(_, e)| e + 1 == start) => Replace {
            start,
            end: len,
            text: String::new(),
            sel: (start, start),
        },
        None if start > 0 => {
            let prev = chars[..start - 1]
                .iter()
                .rposition(|&x| x == '\n')
                .map_or(0, |i| i + 1);
            Replace {
                start: start - 1,
                end: len,
                text: String::new(),
                sel: (prev, prev),
            }
        }
        None => Replace {
            start: 0,
            end: len,
            text: String::new(),
            sel: (0, 0),
        },
    }
}

/// A `**…**` pair on one line; ranges are char offsets inside the line.
#[derive(Debug, PartialEq, Eq)]
pub struct Span {
    pub open: (usize, usize),
    pub close: (usize, usize),
}

impl Span {
    pub fn inner(&self) -> (usize, usize) {
        (self.open.1, self.close.0)
    }
}

/// Pairs the `**` markers of a line left to right; an odd last marker stays plain text.
pub fn bold_spans(line: &[char]) -> Vec<Span> {
    let mut marks = Vec::new();
    let mut i = 0;
    while i + 1 < line.len() {
        if line[i] == '*' && line[i + 1] == '*' {
            marks.push(i);
            i += 2;
        } else {
            i += 1;
        }
    }
    // pair the 1st marker with the 2nd, the 3rd with the 4th, ...; an odd last marker stays unpaired
    marks
        .iter()
        .step_by(2)
        .zip(marks.iter().skip(1).step_by(2))
        .map(|(&open, &close)| Span {
            open: (open, open + 2),
            close: (close, close + 2),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    fn apply(text: &str, r: &Replace) -> String {
        let ch = c(text);
        let mut out: String = ch[..r.start].iter().collect();
        out.push_str(&r.text);
        out.extend(ch[r.end..].iter());
        out
    }

    #[test]
    fn bold_wraps_selection() {
        let r = toggle_bold(&c("ab cd ef"), 3, 5);
        assert_eq!(apply("ab cd ef", &r), "ab **cd** ef");
        assert_eq!(r.sel, (5, 7)); // selection still covers "cd"
    }

    #[test]
    fn bold_unwraps_when_markers_are_outside_the_selection() {
        let r = toggle_bold(&c("ab **cd** ef"), 5, 7);
        assert_eq!(apply("ab **cd** ef", &r), "ab cd ef");
        assert_eq!(r.sel, (3, 5));
    }

    #[test]
    fn bold_unwraps_when_selection_includes_the_markers() {
        let r = toggle_bold(&c("ab **cd** ef"), 3, 9);
        assert_eq!(apply("ab **cd** ef", &r), "ab cd ef");
        assert_eq!(r.sel, (3, 5));
    }

    #[test]
    fn bold_twice_is_identity() {
        let t = "xin chào";
        let r = toggle_bold(&c(t), 4, 8);
        let once = apply(t, &r);
        let r2 = toggle_bold(&c(&once), r.sel.0, r.sel.1);
        assert_eq!(apply(&once, &r2), t);
    }

    #[test]
    fn bold_with_no_selection_inserts_markers_around_the_cursor() {
        let r = toggle_bold(&c("ab"), 1, 1);
        assert_eq!(apply("ab", &r), "a****b");
        assert_eq!(r.sel, (3, 3));
        // cursor between an empty pair removes it
        let r2 = toggle_bold(&c("a****b"), 3, 3);
        assert_eq!(apply("a****b", &r2), "ab");
        assert_eq!(r2.sel, (1, 1));
    }

    #[test]
    fn bold_handles_vietnamese_by_char_not_byte() {
        let t = "ặ ổ ự";
        let r = toggle_bold(&c(t), 2, 3);
        assert_eq!(apply(t, &r), "ặ **ổ** ự");
    }

    #[test]
    fn bold_reversed_selection_and_out_of_range_are_safe() {
        let r = toggle_bold(&c("abc"), 3, 1);
        assert_eq!(apply("abc", &r), "a**bc**");
        let r = toggle_bold(&c("abc"), 10, 20);
        assert_eq!(apply("abc", &r), "abc****");
    }

    #[test]
    fn delete_middle_first_and_last_lines() {
        let t = "one\ntwo\nthree";
        let r = delete_line(&c(t), 5); // inside "two"
        assert_eq!(apply(t, &r), "one\nthree");
        assert_eq!(r.sel, (4, 4)); // start of "three"

        let r = delete_line(&c(t), 0);
        assert_eq!(apply(t, &r), "two\nthree");
        assert_eq!(r.sel, (0, 0));

        let r = delete_line(&c(t), 11); // inside "three", the last line
        assert_eq!(apply(t, &r), "one\ntwo");
        assert_eq!(r.sel, (4, 4)); // start of "two"
    }

    #[test]
    fn delete_only_line_and_empty_buffer() {
        let r = delete_line(&c("only"), 2);
        assert_eq!(apply("only", &r), "");
        assert_eq!(r.sel, (0, 0));
        let r = delete_line(&c(""), 0);
        assert_eq!(apply("", &r), "");
    }

    #[test]
    fn delete_at_line_end_and_on_empty_lines() {
        let t = "one\n\nthree\n";
        let r = delete_line(&c(t), 3); // cursor right before the newline of "one"
        assert_eq!(apply(t, &r), "\nthree\n");
        let r = delete_line(&c(t), 4); // the empty line
        assert_eq!(apply(t, &r), "one\nthree\n");
        let r = delete_line(&c(t), 11); // the empty last line after the final newline
        assert_eq!(apply(t, &r), "one\n\nthree");
    }

    #[test]
    fn delete_wrapped_paragraph_removes_it_whole() {
        let long = "a".repeat(200);
        let t = format!("{long}\nnext");
        let r = delete_line(&c(&t), 150);
        assert_eq!(apply(&t, &r), "next");
    }

    #[test]
    fn spans_pair_left_to_right() {
        let line = c("a **b** c **d**");
        let s = bold_spans(&line);
        assert_eq!(s.len(), 2);
        assert_eq!(
            s[0],
            Span {
                open: (2, 4),
                close: (5, 7)
            }
        );
        assert_eq!(s[0].inner(), (4, 5));
        assert_eq!(s[1].inner(), (12, 13));
    }

    #[test]
    fn unmatched_marker_stays_plain() {
        assert!(bold_spans(&c("**a")).is_empty());
        assert_eq!(bold_spans(&c("**a** **b")).len(), 1);
        assert!(bold_spans(&c("a * b")).is_empty());
        let s = bold_spans(&c("****"));
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].inner(), (2, 2)); // empty bold
    }

    #[test]
    fn bold_while_typing_turns_off_by_stepping_over_the_closing_marker() {
        // Ctrl+B, type "abc", Ctrl+B, type "def"
        let mut text = String::new();
        let mut cur = 0usize;
        let press = |text: &mut String, cur: &mut usize| {
            let ch: Vec<char> = text.chars().collect();
            let r = toggle_bold(&ch, *cur, *cur);
            *text = apply(text, &r);
            *cur = r.sel.0;
        };
        let type_str = |text: &mut String, cur: &mut usize, t: &str| {
            let mut ch: Vec<char> = text.chars().collect();
            for c in t.chars() {
                ch.insert(*cur, c);
                *cur += 1;
            }
            *text = ch.into_iter().collect();
        };
        press(&mut text, &mut cur);
        type_str(&mut text, &mut cur, "abc");
        assert_eq!(text, "**abc**");
        press(&mut text, &mut cur); // turn bold off
        assert_eq!(text, "**abc**", "no extra markers");
        type_str(&mut text, &mut cur, "def");
        assert_eq!(text, "**abc**def");
        // and bold can be turned on again right after
        press(&mut text, &mut cur);
        assert_eq!(text, "**abc**def****");
        let spans = bold_spans(&text.chars().collect::<Vec<_>>());
        assert_eq!(spans.len(), 2);
    }

    #[test]
    fn stepping_over_works_for_vietnamese_and_stays_on_its_own_line() {
        let t = "xin **chào**\n**dòng hai**";
        let ch = c(t);
        let end_of_chao = t.chars().position(|x| x == 'o').unwrap() + 1; // before the closing `**`
        let r = toggle_bold(&ch, end_of_chao, end_of_chao);
        assert_eq!(apply(t, &r), t);
        assert_eq!(r.sel, (end_of_chao + 2, end_of_chao + 2));
        // cursor right AFTER the closing marker is not "bold off": it inserts a fresh pair
        let start2 = t.chars().position(|x| x == '\n').unwrap() + 1;
        let r = toggle_bold(&ch, start2 - 1, start2 - 1);
        assert_eq!(apply(t, &r), "xin **chào******\n**dòng hai**");
        // pairs never span lines: `**a` / `b** c` has no pair, so the lone marker is not a closing one
        let u = "**a\nb** c";
        let before_marker = u.chars().position(|x| x == 'b').unwrap() + 1;
        let r = toggle_bold(&c(u), before_marker, before_marker);
        assert_eq!(apply(u, &r), "**a\nb****** c");
    }

    fn after(text: &str, r: Option<Replace>) -> (String, usize) {
        let r = r.expect("a marker is involved");
        (apply(text, &r), r.sel.0)
    }

    #[test]
    fn backspace_and_delete_skip_hidden_markers() {
        let t = "**ab**";
        assert_eq!(after(t, delete_char(&c(t), 6, false)), ("**a**".into(), 3));
        assert_eq!(after(t, delete_char(&c(t), 0, true)), ("**b**".into(), 2));
        // the last bold letter takes its markers with it
        let u = "x**b**y";
        assert_eq!(after(u, delete_char(&c(u), 6, false)), ("xy".into(), 1));
        assert_eq!(after(u, delete_char(&c(u), 1, true)), ("xy".into(), 1));
        // nothing visible before the cursor: the key does nothing instead of eating a marker
        assert_eq!(after(t, delete_char(&c(t), 2, false)), (t.into(), 2));
    }

    #[test]
    fn plain_deletions_are_left_to_the_toolkit() {
        assert_eq!(delete_char(&c("abc"), 2, false), None);
        assert_eq!(delete_char(&c("**abc**"), 4, false), None);
        assert_eq!(delete_char(&c("**ab**\n"), 7, false), None);
        assert_eq!(delete_char(&c("a****b"), 3, false), None); // empty pair is visible
        assert_eq!(delete_char(&c(""), 0, false), None);
        assert_eq!(delete_range(&c("a **b** c"), 0, 9), None); // whole pair inside the range
    }

    #[test]
    fn a_selection_cannot_take_half_a_pair() {
        let t = "xy **bold** z";
        // from "y" into the middle of the word: the opening marker stays
        assert_eq!(after(t, delete_range(&c(t), 1, 7)), ("x**ld** z".into(), 1));
        // from the middle of the word past its end: the closing marker stays
        assert_eq!(
            after(t, delete_range(&c(t), 7, 13)),
            ("xy **bo**".into(), 7)
        );
    }

    #[test]
    fn bold_over_bold_text_gives_one_run() {
        let t = "**a** b **c**";
        let r = toggle_bold(&c(t), 2, 11); // the visible "a b c"
        assert_eq!(apply(t, &r), "**a b c**");
        assert_eq!(r.sel, (2, 7));
        let u = "aa **bb** cc";
        let r = toggle_bold(&c(u), 0, 6); // "aa " plus half of the bold word
        assert_eq!(apply(u, &r), "**aa bb** cc");
    }

    const SEP: &str = "--- 2026-12-18 23.03 ---"; // 24 chars

    #[test]
    fn a_separator_is_deleted_whole() {
        let t = format!("ab\n{SEP}\ncd");
        let joined = "ab\ncd".to_string();
        // Backspace at the start of the line below, Delete at the end of the line above
        assert_eq!(
            after(&t, delete_char(&c(&t), 28, false)),
            (joined.clone(), 3)
        );
        assert_eq!(after(&t, delete_char(&c(&t), 2, true)), (joined.clone(), 2));
        // a word delete or selection that ends inside the line
        assert_eq!(after(&t, delete_range(&c(&t), 20, 28)).0, joined);
        // from the middle of the line above up to the separator: it stays on its own line
        assert_eq!(
            after(&t, delete_range(&c(&t), 1, 3)).0,
            format!("a\n{SEP}\ncd")
        );
        // the whole line above may go
        assert_eq!(delete_range(&c(&t), 0, 3), None);
        // ordinary editing next to it is untouched
        assert_eq!(delete_char(&c(&t), 2, false), None);
        assert_eq!(delete_char(&c(&t), 30, false), None);
    }

    #[test]
    fn a_picture_line_is_one_block_too() {
        let link = "![](images/a.png)"; // 17 chars
        let t = format!("ab\n{link}\ncd");
        assert_eq!(block_lines(&c(&t)), vec![(3, 20)]);
        assert_eq!(after(&t, delete_char(&c(&t), 21, false)).0, "ab\ncd");
        assert_eq!(off_block(&c(&t), 3, true), Some(21));
        // Ctrl+Shift+K on the empty line under a picture leaves the picture and its newline
        let u = format!("{link}\n");
        let r = delete_line(&c(&u), 18);
        assert_eq!(apply(&u, &r), u);
    }

    #[test]
    fn the_cursor_leaves_block_lines() {
        let t = c(&format!("ab\n{SEP}\ncd"));
        assert_eq!(off_block(&t, 3, true), Some(28));
        assert_eq!(off_block(&t, 27, false), Some(2));
        assert_eq!(off_block(&t, 2, true), None);
        assert_eq!(off_block(&t, 28, false), None);
        let first = c(&format!("{SEP}\ncd")); // nothing above the first line
        assert_eq!(off_block(&first, 0, false), Some(25));
        let two = c(&format!("a\n{SEP}\n{SEP}\nb"));
        assert_eq!(off_block(&two, 2, true), Some(52));
        assert_eq!(off_block(&two, 30, false), Some(1));
        assert_eq!(off_block(&c(SEP), 0, true), None);
    }

    #[test]
    fn selecting_a_word_and_pressing_twice_restores_the_text() {
        let t = "một hai ba";
        let r1 = toggle_bold(&c(t), 4, 7);
        let once = apply(t, &r1);
        assert_eq!(once, "một **hai** ba");
        let r2 = toggle_bold(&c(&once), r1.sel.0, r1.sel.1);
        assert_eq!(apply(&once, &r2), t);
    }

    #[test]
    fn math_blocks_are_neither_bold_nor_atomic_block_lines() {
        let t = "trước\n\\[\na **b** c\n\\]\nsau";
        let ch = c(t);
        assert!(hidden_pairs(&ch).is_empty());
        assert!(block_lines(&ch).is_empty());
        assert!(!needs_guard(&ch));
        assert_eq!(off_block(&ch, 9, true), None);
        // deleting one line inside a math block removes only that line
        let r = delete_line(&ch, 9);
        assert_eq!(apply(t, &r), "trước\n\\[\n\\]\nsau");
        // single-line $$ block also suppresses bold
        let one = c("$$ a **b** c $$");
        assert!(hidden_pairs(&one).is_empty());
    }
}
