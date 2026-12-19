//! Merging several notes into one. No GTK in here, so it is unit-tested.

use crate::store::{self, parse_separator, separator};
use std::io;
use std::path::{Path, PathBuf};

pub struct Merged {
    pub path: PathBuf,
    /// Originals that could not be thrown away; they are still where they were.
    pub kept: Vec<PathBuf>,
}

/// Splits a note into (stamp, text) parts. Text before the first separator belongs to the note itself,
/// so a note that was never merged is one part.
fn parts_of(stamp: &str, content: &str) -> Vec<(String, String)> {
    let mut parts = Vec::new();
    let mut stamp = stamp.to_string();
    let mut lines: Vec<&str> = Vec::new();
    for line in content.lines() {
        match parse_separator(line) {
            Some(next) => {
                parts.push((
                    std::mem::replace(&mut stamp, next.to_string()),
                    lines.join("\n"),
                ));
                lines.clear();
            }
            None => lines.push(line),
        }
    }
    parts.push((stamp, lines.join("\n")));
    parts
}

/// The merged text: every non-blank part, oldest first, each under its own separator.
/// `notes` are (stamp, content); parts with the same stamp keep the order given here.
pub fn compose(notes: &[(String, String)]) -> String {
    let mut parts: Vec<(String, String)> = notes
        .iter()
        .flat_map(|(stamp, content)| parts_of(stamp, content))
        .filter(|(_, text)| !text.trim().is_empty())
        .collect();
    parts.sort_by(|a, b| a.0.cmp(&b.0));
    parts
        .iter()
        .map(|(stamp, text)| {
            let text = text.trim_start_matches('\n').trim_end();
            format!("{}\n{text}", separator(stamp))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Writes the merged note, and only once it is on disk hands each original to `discard`.
pub fn merge(
    dir: &Path,
    name: &str,
    originals: &[PathBuf],
    stamp: &str,
    discard: &dyn Fn(&Path) -> Result<(), String>,
) -> io::Result<Merged> {
    let invalid = |m: &str| io::Error::new(io::ErrorKind::InvalidInput, m.to_string());
    let name = store::sanitize_title(name);
    if name.is_empty() {
        return Err(invalid("the merged note needs a name"));
    }
    let mut originals = originals.to_vec();
    originals.sort();
    originals.dedup();
    if originals.len() < 2 {
        return Err(invalid("pick at least two notes"));
    }
    let mut notes = Vec::new();
    for path in &originals {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let (stamp, _) =
            store::parse_file_name(&file).ok_or_else(|| invalid("not a takenote file"))?;
        notes.push((stamp, std::fs::read_to_string(path)?));
    }
    let text = compose(&notes);
    if text.is_empty() {
        return Err(invalid("the picked notes are all blank"));
    }
    // unique_path never returns an existing file, so no original can be overwritten
    let path = store::unique_path(dir, &store::file_name(stamp, &name), None);
    store::write_atomic(&path, &text)?;
    let kept = originals
        .into_iter()
        .filter(|p| {
            discard(p)
                .inspect_err(|e| eprintln!("takenote: cannot trash {}: {e}", p.display()))
                .is_err()
        })
        .collect();
    Ok(Merged { path, kept })
}

/// The name offered for the merged note: the words the titles start with in common, or else the
/// ALL-CAPS words (such as "SQL") that every title contains. Empty when they share neither.
pub fn common_name(titles: &[String]) -> String {
    let titles: Vec<Vec<char>> = titles
        .iter()
        .map(|t| store::strip_collision(t).chars().collect::<Vec<_>>())
        .filter(|t| !t.is_empty())
        .collect();
    let Some(first) = titles.first() else {
        return String::new();
    };
    let same = |a: char, b: char| a.to_lowercase().eq(b.to_lowercase());
    let mut n = titles.iter().fold(first.len(), |n, t| {
        first
            .iter()
            .zip(t)
            .take(n)
            .take_while(|(a, b)| same(**a, **b))
            .count()
    });
    // never cut inside a word: "SQL - Index" and "SQL - Inner" share "SQL", not "SQL - In"
    let inside_word = |t: &Vec<char>, n: usize| {
        n > 0 && n < t.len() && t[n - 1].is_alphanumeric() && t[n].is_alphanumeric()
    };
    while n > 0 && titles.iter().any(|t| inside_word(t, n)) {
        n -= 1;
    }
    let prefix: String = first[..n].iter().collect();
    let prefix = prefix.trim_end_matches(|c: char| !c.is_alphanumeric());
    if !prefix.is_empty() {
        return prefix.to_string();
    }

    let words = |t: &[char]| -> Vec<String> {
        t.split(|c| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| w.iter().collect())
            .collect()
    };
    let all: Vec<Vec<String>> = titles.iter().map(|t| words(t)).collect();
    let mut shared: Vec<&String> = Vec::new();
    for w in &all[0] {
        let caps = w.chars().count() >= 2 && w.chars().all(char::is_uppercase);
        if caps && !shared.contains(&w) && all.iter().all(|other| other.contains(w)) {
            shared.push(w);
        }
    }
    shared
        .iter()
        .map(|w| w.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn tmpdir() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "takenote-merge-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn note(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, body).unwrap();
        p
    }

    fn names(titles: &[&str]) -> String {
        common_name(&titles.iter().map(|t| t.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn common_name_stops_at_a_word() {
        assert_eq!(
            names(&["SQL - Index scan", "SQL - Inner join", "SQL-views"]),
            "SQL"
        );
        assert_eq!(names(&["SQL", "SQL ->", "SQL (2)"]), "SQL");
        assert_eq!(names(&["Toán rời rạc", "Toán rời - ôn"]), "Toán rời");
        assert_eq!(names(&["Ôn thi SQL cuối kỳ", "SQL - Joins"]), "SQL");
        assert_eq!(names(&["danh sách:", "Shopping"]), "");
        assert_eq!(names(&["", "SQL - x"]), "SQL - x");
        assert_eq!(names(&[]), "");
    }

    #[test]
    fn compose_orders_by_time_and_skips_blank_notes() {
        let text = compose(&[
            ("2026-12-18 09.00".into(), "sau\n\n".into()),
            ("2026-12-17 08.00".into(), "\ntrước **đậm**".into()),
            ("2026-12-17 09.00".into(), "   \n".into()),
        ]);
        assert_eq!(
            text,
            "--- 2026-12-17 08.00 ---\ntrước **đậm**\n--- 2026-12-18 09.00 ---\nsau"
        );
    }

    #[test]
    fn merging_a_merged_note_does_not_nest() {
        let big = compose(&[
            ("2026-12-10 08.00".into(), "a".into()),
            ("2026-12-12 08.00".into(), "c".into()),
        ]);
        let text = compose(&[
            ("2026-12-19 10.00".into(), big),
            ("2026-12-11 08.00".into(), "b".into()),
        ]);
        assert_eq!(
            text,
            "--- 2026-12-10 08.00 ---\na\n--- 2026-12-11 08.00 ---\nb\n--- 2026-12-12 08.00 ---\nc"
        );
    }

    #[test]
    fn originals_are_discarded_only_after_the_merged_note_exists() {
        let d = tmpdir();
        let a = note(&d, "2026-12-17 08.00 SQL - a.md", "SQL - a");
        let b = note(&d, "2026-12-18 08.00 SQL - b.md", "SQL - b");
        let gone = RefCell::new(Vec::new());
        let discard = |p: &Path| {
            assert!(d.join("2026-12-19 10.00 SQL.md").exists());
            gone.borrow_mut().push(p.to_path_buf());
            Ok(())
        };
        let m = merge(
            &d,
            "SQL",
            &[b.clone(), a.clone()],
            "2026-12-19 10.00",
            &discard,
        )
        .unwrap();
        assert_eq!(m.path, d.join("2026-12-19 10.00 SQL.md"));
        assert_eq!(*gone.borrow(), vec![a, b]);
        assert!(m.kept.is_empty());
        assert_eq!(
            fs::read_to_string(m.path).unwrap(),
            "--- 2026-12-17 08.00 ---\nSQL - a\n--- 2026-12-18 08.00 ---\nSQL - b"
        );
    }

    #[test]
    fn nothing_is_discarded_when_the_merge_cannot_happen() {
        let d = tmpdir();
        let a = note(&d, "2026-12-17 08.00 a.md", "a");
        let b = note(&d, "2026-12-18 08.00 b.md", "b");
        let never = |_: &Path| -> Result<(), String> { panic!("discard must not be called") };
        let both = [a.clone(), b.clone()];
        let st = "2026-12-19 10.00";
        assert!(merge(&d, "  ", &both, st, &never).is_err());
        assert!(merge(&d, "x", std::slice::from_ref(&a), st, &never).is_err());
        assert!(merge(&d, "x", &[a.clone(), a.clone()], st, &never).is_err());
        assert!(merge(&d, "x", &[a.clone(), d.join("missing.md")], st, &never).is_err());
        // the merged note cannot be written: the folder for it is a file
        assert!(merge(&a, "x", &both, st, &never).is_err());
        assert!(a.exists() && b.exists());
    }

    #[test]
    fn a_note_that_cannot_be_trashed_stays_and_is_reported() {
        let d = tmpdir();
        let a = note(&d, "2026-12-17 08.00 a.md", "a");
        let b = note(&d, "2026-12-18 08.00 b.md", "b");
        let m = merge(&d, "x", &[a.clone(), b.clone()], "2026-12-19 10.00", &|p| {
            if p == a {
                Err("no".into())
            } else {
                Ok(())
            }
        })
        .unwrap();
        assert_eq!(m.kept, vec![a.clone()]);
        assert!(a.exists());
    }
}
