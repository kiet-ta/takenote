//! Text edits as pure functions over char indices (GTK buffer offsets are char offsets).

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
    let (s, e) = (a.min(b).min(len), a.max(b).min(len));
    if s >= 2 && marker_at(chars, s - 2) && marker_at(chars, e) {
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
    let inner: String = chars[s..e].iter().collect();
    Replace {
        start: s,
        end: e,
        text: format!("**{inner}**"),
        sel: (s + 2, e + 2),
    }
}

/// True when `pos` is the first char of the closing marker of a `**…**` pair on its own line.
fn closes_pair_at(chars: &[char], pos: usize) -> bool {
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

    #[test]
    fn selecting_a_word_and_pressing_twice_restores_the_text() {
        let t = "một hai ba";
        let r1 = toggle_bold(&c(t), 4, 7);
        let once = apply(t, &r1);
        assert_eq!(once, "một **hai** ba");
        let r2 = toggle_bold(&c(&once), r1.sel.0, r1.sel.1);
        assert_eq!(apply(&once, &r2), t);
    }
}
