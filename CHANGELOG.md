# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Display math: `\[…\]` and `$$…$$` blocks render offline on the ruled paper via RaTeX (with Vietnamese diacritics preserved in `\text{…}`), aligned to whole ruled rows so text below stays on the lines. Moving the cursor or selection into a block reveals its LaTeX source for editing; syntax errors stay visible and dimmed; `.md` files are unchanged.
- PDF export: `Ctrl+S` flushes the note and opens a "Lưu PDF" Save dialog (suggesting `<title>.pdf`, starting in Downloads and remembering the last folder for the session) to export a clean A4 PDF with copyable Vietnamese text, bold runs, dated dividers, images and vector formulas.

## [0.2.0] - 2026-12-19

### Added

- Merge notes: tick boxes in the `Ctrl+K` list, a `Gộp` (merge) button and a name box. Parts are ordered by time with a dated line between them; the originals go to the Trash.
- Pictures: `Ctrl+V` files the image on the clipboard under `images/` and shows it in the note, as wide as the page; double-click opens it in the browser.

### Changed

- The toggle key shows and hides the same page. A new page is started by `Esc` (or `Ctrl+N`), no longer by every show.
- Press and drag on the red margin or on the empty paper below the text moves the note, without a compositor modifier; dragging over text selects it.
- The `**` around bold text is hidden. Deleting, cutting, typing over and pasting over keep the pair whole.
- Text is 16 px (was 14 px) and the ruled lines are 29 px apart (was 26 px).
- The window is 346×311 (was 346×389).
- Hyprland example: toggle key `` SUPER+` ``; note in the top-right corner, pinned above other windows, without window animation, reopened at its last place and size; optional snippet that keeps other windows from dimming.

### Fixed

- A wrapped paragraph no longer pushes the text below it off the ruled lines.

## [0.1.0] - 2026-12-17

First release.

### Added

- Resident GTK4 process with a hidden window; `takenote` toggles it, `--background` starts it, `--quit` stops it, `takenote <file.md>` opens a note.
- Paper window: ruled lines with text sitting on them (including wrapped lines and Vietnamese stacked diacritics), red margin, thin frame, square corners.
- One new blank page per open; the file is created only when text is typed.
- Autosave one second after typing stops and on hide, with atomic writes; a "not saved" notice and retry when a write fails.
- File names `YYYY-MM-DD HH.MM first line.md`, renamed to follow the first line until the user renames the note (`Ctrl+R`).
- List and search overlay (`Ctrl+K`) that ignores case and diacritics and matches dates.
- Bold (`Ctrl+B`), delete line (`Ctrl+Shift+K`), undo and redo, new page (`Ctrl+N`).
- `Esc` is passed to the input method first while a word is being composed.
- Focus is requested again at 150, 400 and 800 ms after the window is shown.

[Unreleased]: https://github.com/kiet-ta/takenote/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/kiet-ta/takenote/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/kiet-ta/takenote/releases/tag/v0.1.0
