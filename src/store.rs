//! Note files: naming, atomic writes, renaming, listing. No GTK in here, so it is unit-tested.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Title limits. 60 characters keeps names readable. 200 bytes is the hard cap:
/// 200 + 16 (stamp) + 1 (space) + 3 (".md") = 220 < 255, the file-name limit,
/// even when every character takes 4 bytes in UTF-8.
pub const TITLE_MAX_CHARS: usize = 60;
pub const TITLE_MAX_BYTES: usize = 200;
const STAMP_LEN: usize = 16; // "YYYY-MM-DD HH.MM"

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub min: u32,
}

/// Parses the leading "YYYY-MM-DD HH.MM" of `s`.
pub fn parse_stamp(s: &str) -> Option<Stamp> {
    let b = s.as_bytes();
    if b.len() < STAMP_LEN || !b[..STAMP_LEN].is_ascii() {
        return None;
    }
    if b[4] != b'-' || b[7] != b'-' || b[10] != b' ' || b[13] != b'.' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<u32> {
        let t = &s[r];
        if t.bytes().all(|c| c.is_ascii_digit()) {
            t.parse().ok()
        } else {
            None
        }
    };
    let st = Stamp {
        year: num(0..4)? as i32,
        month: num(5..7)?,
        day: num(8..10)?,
        hour: num(11..13)?,
        min: num(14..16)?,
    };
    if !(1..=12).contains(&st.month) || !(1..=31).contains(&st.day) || st.hour > 23 || st.min > 59 {
        return None;
    }
    Some(st)
}

/// The line that starts each part of a merged note: "--- 2026-12-18 23.03 ---".
pub fn separator(stamp: &str) -> String {
    format!("--- {stamp} ---")
}

/// The stamp of a separator line, or `None` for any other line.
pub fn parse_separator(line: &str) -> Option<&str> {
    let stamp = line.strip_prefix("--- ")?.strip_suffix(" ---")?;
    (stamp.len() == STAMP_LEN && parse_stamp(stamp).is_some()).then_some(stamp)
}

/// The line that shows a picture stored under the note's own `images/` folder.
pub fn image_link(name: &str) -> String {
    format!("![](images/{name})")
}

/// The relative path of an image line, "![alt](images/name.png)". Anything else is ordinary text:
/// no links, no other folders, no network.
pub fn parse_image(line: &str) -> Option<&str> {
    let (_, target) = line.strip_prefix("![")?.split_once("](")?;
    let path = target.strip_suffix(')')?;
    let name = path.strip_prefix("images/")?;
    let lower = name.to_ascii_lowercase();
    let picture = [".png", ".jpg", ".jpeg"].iter().any(|e| lower.ends_with(e));
    (picture && !name.starts_with('.') && !name.contains(['/', '\\', ')'])).then_some(path)
}

fn starts_merged(content: &str) -> bool {
    content.lines().next().and_then(parse_separator).is_some()
}

/// Turns raw text into a safe file-name title (no markup, no `/`, no control chars,
/// single spaces, capped by characters and bytes).
pub fn sanitize_title(raw: &str) -> String {
    let no_bold = raw.replace("**", "");
    let trimmed = no_bold.trim_start_matches(|c: char| c == '#' || c.is_whitespace());
    let mut out = String::new();
    let mut prev_space = false;
    for c in trimmed.chars() {
        let c = if c.is_control() || c == '/' { ' ' } else { c };
        if c.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    let mut t = String::new();
    for (n, c) in out.trim_end().chars().enumerate() {
        if n + 1 > TITLE_MAX_CHARS || t.len() + c.len_utf8() > TITLE_MAX_BYTES {
            break;
        }
        t.push(c);
    }
    t.trim_end().to_string()
}

fn is_math_delimiter(line: &str) -> bool {
    matches!(line.trim(), r"\[" | r"\]" | "$$")
}

/// Title of a note = its first line that still has text after cleaning.
pub fn title_of(content: &str) -> String {
    content
        .lines()
        .filter(|l| {
            parse_separator(l).is_none() && parse_image(l).is_none() && !is_math_delimiter(l)
        })
        .map(sanitize_title)
        .find(|t| !t.is_empty())
        .unwrap_or_default()
}

pub fn file_name(stamp: &str, title: &str) -> String {
    if title.is_empty() {
        format!("{stamp}.md")
    } else {
        format!("{stamp} {title}.md")
    }
}

/// Splits "2026-12-17 21.05 title.md" into ("2026-12-17 21.05", "title").
pub fn parse_file_name(name: &str) -> Option<(String, String)> {
    let stem = name.strip_suffix(".md")?;
    if stem.len() < STAMP_LEN || !stem.is_char_boundary(STAMP_LEN) {
        return None;
    }
    parse_stamp(stem)?;
    let (stamp, rest) = stem.split_at(STAMP_LEN);
    if rest.is_empty() {
        Some((stamp.to_string(), String::new()))
    } else {
        rest.strip_prefix(' ')
            .map(|t| (stamp.to_string(), t.to_string()))
    }
}

/// "foo (2)" -> "foo": the suffix added on a name collision is not part of the title.
pub fn strip_collision(title: &str) -> &str {
    if let Some(idx) = title.rfind(" (") {
        let tail = &title[idx + 2..];
        if let Some(num) = tail.strip_suffix(')') {
            if !num.is_empty()
                && num.bytes().all(|c| c.is_ascii_digit())
                && num.parse::<u32>().is_ok_and(|n| n >= 2)
            {
                return &title[..idx];
            }
        }
    }
    title
}

/// First free path for `file_name` in `dir`; `own` (the note's current file) counts as free.
pub fn unique_path(dir: &Path, file_name: &str, own: Option<&Path>) -> PathBuf {
    let stem = file_name.strip_suffix(".md").unwrap_or(file_name);
    let mut n = 1u32;
    loop {
        let name = if n == 1 {
            format!("{stem}.md")
        } else {
            format!("{stem} ({n}).md")
        };
        let p = dir.join(name);
        if !p.exists() || Some(p.as_path()) == own {
            return p;
        }
        n += 1;
    }
}

/// Write to a temp file in the same folder, then rename over the target.
pub fn write_atomic(path: &Path, content: &str) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no parent"))?;
    fs::create_dir_all(dir)?;
    let fname = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{fname}.tmp"));
    let res = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

#[derive(Debug, Clone)]
pub struct NoteInfo {
    pub path: PathBuf,
    pub stamp: String,
    pub title: String,
    pub body: String,
}

/// All notes in `dir`, newest first. Files that cannot be read or are not named like notes are skipped.
pub fn list(dir: &Path) -> Vec<NoteInfo> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<NoteInfo> = rd
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            let (stamp, title) = parse_file_name(&name)?;
            let body = fs::read_to_string(e.path()).ok()?;
            Some(NoteInfo {
                path: e.path(),
                stamp,
                title,
                body,
            })
        })
        .collect();
    v.sort_by(|a, b| b.stamp.cmp(&a.stamp).then_with(|| b.path.cmp(&a.path)));
    v
}

/// One page. The file is created on the first non-blank save.
/// `auto` means the file name still follows the first line; it is derived, never stored:
/// a name that differs from the first line was chosen by the user and is left alone.
#[derive(Debug)]
pub struct Note {
    dir: PathBuf,
    stamp: String,
    path: Option<PathBuf>,
    auto: bool,
}

impl Note {
    pub fn blank(dir: PathBuf, stamp: String) -> Self {
        Note {
            dir,
            stamp,
            path: None,
            auto: true,
        }
    }

    pub fn open(path: &Path) -> io::Result<(Self, String)> {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let (stamp, title) = parse_file_name(&name).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "not a takenote file name")
        })?;
        let content = fs::read_to_string(path)?;
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        // a merged note keeps the name it was given, even if a part happens to start with it
        let auto = !starts_merged(&content) && strip_collision(&title) == title_of(&content);
        Ok((
            Note {
                dir,
                stamp,
                path: Some(path.to_path_buf()),
                auto,
            },
            content,
        ))
    }

    /// The note's file, once it has one.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    #[cfg(test)]
    pub fn is_auto(&self) -> bool {
        self.auto
    }

    /// The folder of the note; picture links are relative to it.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Creation timestamp of the note ("YYYY-MM-DD HH.MM").
    pub fn stamp(&self) -> &str {
        &self.stamp
    }

    /// Title part of the current file name, if the file exists.
    pub fn file_title(&self) -> Option<String> {
        let name = self
            .path
            .as_ref()?
            .file_name()?
            .to_string_lossy()
            .into_owned();
        parse_file_name(&name).map(|(_, t)| t)
    }

    /// Autosave. Creates the file only when there is text; never renames.
    pub fn save(&mut self, content: &str) -> io::Result<()> {
        match self.path.clone() {
            Some(p) => write_atomic(&p, content),
            None => {
                if content.trim().is_empty() {
                    return Ok(());
                }
                self.create(content)
            }
        }
    }

    fn create(&mut self, content: &str) -> io::Result<()> {
        let name = file_name(&self.stamp, &title_of(content));
        let p = unique_path(&self.dir, &name, None);
        write_atomic(&p, content)?;
        self.path = Some(p);
        Ok(())
    }

    /// Save, then (if the name still follows the first line) rename to match it.
    pub fn finish(&mut self, content: &str) -> io::Result<()> {
        self.save(content)?;
        if !self.auto {
            return Ok(());
        }
        if let Some(p) = self.path.clone() {
            let want = title_of(content);
            let cur = self.file_title().unwrap_or_default();
            if strip_collision(&cur) != want {
                let target = unique_path(&self.dir, &file_name(&self.stamp, &want), Some(&p));
                if target != p {
                    fs::rename(&p, &target)?;
                    self.path = Some(target);
                }
            }
        }
        Ok(())
    }

    /// User-chosen name. An empty name hands the name back to the first line.
    pub fn rename(&mut self, new_title: &str, content: &str) -> io::Result<()> {
        let title = sanitize_title(new_title);
        if title.is_empty() {
            self.auto = true;
            self.ensure_file(content)?;
            return self.finish(content);
        }
        self.ensure_file(content)?;
        let p = self.path.clone().expect("file exists after ensure_file");
        let target = unique_path(&self.dir, &file_name(&self.stamp, &title), Some(&p));
        if target != p {
            fs::rename(&p, &target)?;
            self.path = Some(target);
        }
        self.auto = !starts_merged(content) && title == title_of(content);
        Ok(())
    }

    /// Like `save`, but also creates the file for a blank page (needed to rename it).
    fn ensure_file(&mut self, content: &str) -> io::Result<()> {
        match self.path.clone() {
            Some(p) => write_atomic(&p, content),
            None => self.create(content),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn tmpdir(tag: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "takenote-test-{}-{}-{}",
            tag,
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    const ST: &str = "2026-12-17 21.05";

    #[test]
    fn stamp_parses_and_rejects() {
        let s = parse_stamp("2026-12-17 21.05 abc").unwrap();
        assert_eq!(
            (s.year, s.month, s.day, s.hour, s.min),
            (2026, 12, 17, 21, 5)
        );
        assert!(parse_stamp("2026-13-17 21.05").is_none());
        assert!(parse_stamp("2026-12-17 24.05").is_none());
        assert!(parse_stamp("2026-12-17 21:05").is_none());
        assert!(parse_stamp("hello").is_none());
        assert!(parse_stamp("2026-12-17 21.0é").is_none());
    }

    #[test]
    fn sanitize_cleans_markup_slashes_and_controls() {
        assert_eq!(sanitize_title("## **Toán** rời rạc"), "Toán rời rạc");
        assert_eq!(sanitize_title("a/b\tc\n d"), "a b c d");
        assert_eq!(sanitize_title("   "), "");
        assert_eq!(sanitize_title("###"), "");
    }

    #[test]
    fn sanitize_caps_chars_and_bytes() {
        let long = "x".repeat(100);
        assert_eq!(sanitize_title(&long).chars().count(), TITLE_MAX_CHARS);
        let emoji = "😀".repeat(100); // 4 bytes each
        let t = sanitize_title(&emoji);
        assert!(t.len() <= TITLE_MAX_BYTES, "{} bytes", t.len());
        assert_eq!(t.chars().count(), TITLE_MAX_BYTES / 4);
        // worst case still fits a 255-byte file name
        assert!(file_name(ST, &t).len() <= 255);
        let vi = "ệ".repeat(100); // 3 bytes each
        assert!(sanitize_title(&vi).chars().count() <= TITLE_MAX_CHARS);
    }

    #[test]
    fn title_is_first_nonblank_cleaned_line() {
        assert_eq!(title_of("\n\n  Giải tích 2\nbody"), "Giải tích 2");
        assert_eq!(title_of("###\nreal title"), "real title");
        assert_eq!(title_of(""), "");
    }

    #[test]
    fn math_delimiter_lines_are_never_a_title() {
        assert_eq!(title_of("\\[\nE = mc^2\n\\]"), "E = mc^2");
        assert_eq!(title_of("  $$  \n\\frac{a}{b}\n$$"), "\\frac{a}{b}");
        assert_eq!(title_of("\\[\n\\]\nTiêu đề"), "Tiêu đề");
        assert_eq!(title_of("$$\n$$"), "");
    }

    #[test]
    fn separator_lines_are_exact_and_never_a_title() {
        assert_eq!(separator(ST), "--- 2026-12-17 21.05 ---");
        assert_eq!(parse_separator(&separator(ST)), Some(ST));
        for no in [
            "---",
            "--- x ---",
            "--- 2026-13-17 21.05 ---",
            " --- 2026-12-17 21.05 ---",
        ] {
            assert_eq!(parse_separator(no), None, "{no}");
        }
        assert_eq!(title_of("--- 2026-12-17 21.05 ---\nSQL\n"), "SQL");
    }

    #[test]
    fn image_lines_are_strict_and_never_a_title() {
        let link = image_link("20261219-154012.png");
        assert_eq!(link, "![](images/20261219-154012.png)");
        assert_eq!(parse_image(&link), Some("images/20261219-154012.png"));
        assert_eq!(parse_image("![ảnh](images/a.JPG)"), Some("images/a.JPG"));
        for no in [
            "![](a.png)",
            "![](images/../a.png)",
            "![](images/.a.png)",
            "![](images/a.gif)",
            "![](https://x/images/a.png)",
            "xem ![](images/a.png)",
            "![](images/a.png) nhé",
        ] {
            assert_eq!(parse_image(no), None, "{no}");
        }
        assert_eq!(title_of(&format!("{link}\nchú thích")), "chú thích");
        assert_eq!(title_of(&link), "");
    }

    #[test]
    fn a_merged_note_keeps_its_name() {
        let d = tmpdir("merged");
        let p = d.join("2026-12-19 10.00 SQL.md");
        fs::write(&p, "--- 2026-12-17 21.05 ---\nSQL").unwrap();
        let (mut n, _) = Note::open(&p).unwrap();
        assert!(!n.is_auto()); // although the first part is exactly the name
        n.finish("--- 2026-12-17 21.05 ---\nkhác").unwrap();
        assert_eq!(n.path().unwrap(), p);
    }

    #[test]
    fn file_name_roundtrip() {
        assert_eq!(file_name(ST, "Toán"), "2026-12-17 21.05 Toán.md");
        assert_eq!(file_name(ST, ""), "2026-12-17 21.05.md");
        assert_eq!(
            parse_file_name("2026-12-17 21.05 Toán.md"),
            Some((ST.into(), "Toán".into()))
        );
        assert_eq!(
            parse_file_name("2026-12-17 21.05.md"),
            Some((ST.into(), String::new()))
        );
        assert_eq!(parse_file_name("2026-12-17 21.05Toán.md"), None);
        assert_eq!(parse_file_name("notes.md"), None);
        assert_eq!(parse_file_name("2026-12-17 21.05 Toán.txt"), None);
    }

    #[test]
    fn collision_suffix_is_not_part_of_title() {
        assert_eq!(strip_collision("foo (2)"), "foo");
        assert_eq!(strip_collision("foo (12)"), "foo");
        assert_eq!(strip_collision("foo (1)"), "foo (1)");
        assert_eq!(strip_collision("foo"), "foo");
        assert_eq!(strip_collision("(2)"), "(2)");
    }

    #[test]
    fn unique_path_adds_numbers() {
        let d = tmpdir("uniq");
        let n = "2026-12-17 21.05 a.md";
        assert_eq!(unique_path(&d, n, None), d.join(n));
        fs::write(d.join(n), "x").unwrap();
        assert_eq!(
            unique_path(&d, n, None),
            d.join("2026-12-17 21.05 a (2).md")
        );
        fs::write(d.join("2026-12-17 21.05 a (2).md"), "x").unwrap();
        assert_eq!(
            unique_path(&d, n, None),
            d.join("2026-12-17 21.05 a (3).md")
        );
        assert_eq!(unique_path(&d, n, Some(&d.join(n))), d.join(n)); // own file is free
    }

    #[test]
    fn atomic_write_leaves_no_temp_file() {
        let d = tmpdir("atomic");
        let p = d.join("2026-12-17 21.05 a.md");
        write_atomic(&p, "one").unwrap();
        write_atomic(&p, "two").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "two");
        let names: Vec<_> = fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["2026-12-17 21.05 a.md".to_string()]);
    }

    #[test]
    fn blank_page_writes_nothing() {
        let d = tmpdir("blank");
        let mut n = Note::blank(d.clone(), ST.into());
        n.save("   \n \n").unwrap();
        n.finish("").unwrap();
        assert!(n.path().is_none());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 0);
    }

    #[test]
    fn first_text_creates_file_named_by_first_line() {
        let d = tmpdir("create");
        let mut n = Note::blank(d.clone(), ST.into());
        n.save("T").unwrap();
        assert_eq!(n.path().unwrap(), d.join("2026-12-17 21.05 T.md"));
    }

    #[test]
    fn finish_renames_while_name_is_automatic() {
        let d = tmpdir("auto");
        let mut n = Note::blank(d.clone(), ST.into());
        n.save("T").unwrap();
        n.save("Toán rời rạc\nbody").unwrap(); // autosave never renames
        assert_eq!(n.path().unwrap(), d.join("2026-12-17 21.05 T.md"));
        n.finish("Toán rời rạc\nbody").unwrap();
        assert_eq!(
            n.path().unwrap(),
            d.join("2026-12-17 21.05 Toán rời rạc.md")
        );
        assert_eq!(
            fs::read_to_string(n.path().unwrap()).unwrap(),
            "Toán rời rạc\nbody"
        );
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
    }

    #[test]
    fn manual_rename_locks_the_name() {
        let d = tmpdir("lock");
        let mut n = Note::blank(d.clone(), ST.into());
        n.save("First").unwrap();
        n.rename("Giải tích", "First").unwrap();
        assert!(!n.is_auto());
        assert_eq!(n.path().unwrap(), d.join("2026-12-17 21.05 Giải tích.md"));
        n.finish("Changed first line").unwrap();
        assert_eq!(n.path().unwrap(), d.join("2026-12-17 21.05 Giải tích.md"));
        assert_eq!(
            fs::read_to_string(n.path().unwrap()).unwrap(),
            "Changed first line"
        );
    }

    #[test]
    fn lock_is_derived_when_reopening() {
        let d = tmpdir("reopen");
        let mut n = Note::blank(d.clone(), ST.into());
        n.save("First").unwrap();
        n.rename("Custom", "First").unwrap();
        let (reopened, content) = Note::open(n.path().unwrap()).unwrap();
        assert_eq!(content, "First");
        assert!(!reopened.is_auto());

        let mut m = Note::blank(d.clone(), "2026-12-17 22.00".into());
        m.save("Auto").unwrap();
        let (r2, _) = Note::open(m.path().unwrap()).unwrap();
        assert!(r2.is_auto());
    }

    #[test]
    fn rename_to_empty_gives_the_name_back_to_the_first_line() {
        let d = tmpdir("unlock");
        let mut n = Note::blank(d.clone(), ST.into());
        n.save("Alpha").unwrap();
        n.rename("Custom", "Alpha").unwrap();
        n.rename("  ", "Alpha").unwrap();
        assert!(n.is_auto());
        assert_eq!(n.path().unwrap(), d.join("2026-12-17 21.05 Alpha.md"));
    }

    #[test]
    fn rename_creates_the_file_of_a_blank_page() {
        let d = tmpdir("renameblank");
        let mut n = Note::blank(d.clone(), ST.into());
        n.rename("Chưa có chữ", "").unwrap();
        assert_eq!(n.path().unwrap(), d.join("2026-12-17 21.05 Chưa có chữ.md"));
    }

    #[test]
    fn same_minute_notes_do_not_overwrite_each_other() {
        let d = tmpdir("same");
        let mut a = Note::blank(d.clone(), ST.into());
        let mut b = Note::blank(d.clone(), ST.into());
        a.save("Same").unwrap();
        b.save("Same").unwrap();
        assert_ne!(a.path(), b.path());
        assert_eq!(b.path().unwrap(), d.join("2026-12-17 21.05 Same (2).md"));
        // collision suffix does not count as a user-chosen name
        let (rb, _) = Note::open(b.path().unwrap()).unwrap();
        assert!(rb.is_auto());
    }

    #[test]
    fn list_is_newest_first_and_skips_junk() {
        let d = tmpdir("list");
        fs::write(d.join("2026-12-16 09.00 old.md"), "old body").unwrap();
        fs::write(d.join("2026-12-17 21.05 new.md"), "new body").unwrap();
        fs::write(d.join("random.md"), "x").unwrap();
        fs::write(d.join(".2026-12-17 21.05 new.md.tmp"), "x").unwrap();
        fs::write(d.join("2026-12-17 21.05 other.txt"), "x").unwrap();
        let l = list(&d);
        let titles: Vec<_> = l.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(titles, vec!["new", "old"]);
        assert_eq!(l[0].body, "new body");
        assert!(list(&d.join("missing")).is_empty());
    }

    #[test]
    fn write_failure_is_reported_and_keeps_old_file() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmpdir("ro");
        let mut n = Note::blank(d.clone(), ST.into());
        n.save("keep me").unwrap();
        let p = n.path().unwrap().to_path_buf();
        fs::set_permissions(&d, fs::Permissions::from_mode(0o555)).unwrap();
        let r = n.save("lost?");
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        if r.is_ok() {
            // running as a user that ignores permissions (root): nothing to assert
            return;
        }
        assert_eq!(fs::read_to_string(&p).unwrap(), "keep me");
        // the caller still holds the text and can retry
        n.save("lost?").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "lost?");
    }
}
