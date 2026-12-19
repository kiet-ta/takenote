# Changelog

All notable changes to this project are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Fixed

- In long notes the text slid off the ruled lines, one pixel for every wrapped paragraph. The lines now follow each paragraph.

### Added

- Pictures: `Ctrl+V` files the image on the clipboard under `images/` and shows it in the note, scaled to the page width; double-click opens it in the browser.
- Documentation: the Hyprland snippet also remembers the size of the note.
- Merge notes: tick boxes in the `Ctrl+K` list, a `Gộp` button and a name box. Parts are ordered by time with a dated line between them; the originals go to the Trash.

### Changed

- The toggle key shows and hides the same page. A new page is started by `Esc` (or `Ctrl+N`), no longer by every show.
- Documentation: the Hyprland window rule pins the note above other windows (`pin`).
- Documentation: the Hyprland window rule turns off the open and close animation (`no_anim`).
- Text is 16 px (was 14 px); the ruled lines are 29 px apart (was 26 px).
- The `**` around bold text is hidden. Deleting, cutting, typing over and pasting over keep the pair whole.
- Documentation: the example toggle key is now `` SUPER+` `` (was `SUPER+SHIFT+N`).
- Press and drag on the red margin or on the empty paper below the text moves the note, without a compositor modifier; dragging over text selects it.
- The window is 346×311 (height reduced by 20% from 389).
- Documentation: optional Hyprland snippet that reopens the note where it was last left.
- Documentation: the Hyprland example now places the window in the top-right corner (24 px from the edges) and includes an optional snippet that keeps other windows from dimming while the note is open.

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

[Unreleased]: https://github.com/kiet-ta/takenote/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/kiet-ta/takenote/releases/tag/v0.1.0
