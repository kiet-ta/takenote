# Architecture and design decisions

takenote is a Rust program (`gtk4` crate 0.11, GTK 4.12+). The code is split so that everything that can be tested without a display is plain Rust.

| Module | Role | Needs GTK |
|---|---|---|
| `src/store.rs` | File names, atomic writes, renaming, listing, the `Note` lifecycle | no |
| `src/search.rs` | Case and diacritic folding, query matching, date labels | no |
| `src/edit.rs` | Bold toggle, delete line, finding `**…**` pairs, on char indices | no |
| `src/paper.rs` | Paper geometry and Cairo drawing (frame, ruled lines, margin) | drawing only |
| `src/ui.rs` | Application, window, overlays, actions, key handling | yes |

## One resident process

`takenote` is a `GtkApplication` with `HANDLES_COMMAND_LINE`. The first launch becomes the primary instance, builds the window once (hidden) and keeps the process alive with `app.hold()`. Later launches (the key binding runs `takenote`) forward their arguments over D-Bus to the primary instance and exit, so showing the window does not pay GTK start-up cost.

- `takenote`: hidden → show a new page; visible and focused → save and hide; visible but not focused → bring it up.
- `takenote --background`: make sure the process runs, show nothing (autostart).
- `takenote --quit`: save and exit. `takenote <file.md>`: open one note.

The window is an ordinary toplevel, not a layer-shell surface. Hyprland window rules make it floating, positioned and sized. A plain toplevel receives text input from the input method (text-input-v3 with fcitx5) the same way every other GTK window does, and that was verified for Vietnamese Telex early on.

## Ruled paper: aligning text with the lines

The page is two layers in a `GtkOverlay`: a `DrawingArea` that paints the frame, the paper, the ruled lines and the red margin, and a transparent `GtkTextView` in a `ScrolledWindow` on top. The drawing area reads the scrolled window's vertical adjustment so the lines move with the text.

For the lines to meet the text, every display line must be exactly one rule pitch tall:

1. The pitch is derived from the font: the tallest Vietnamese glyph in Monaspace Krypton Bold (`Ẳ`, 1.129 em above the baseline) plus the deepest (`ỵ`, 0.47 em below), at 14 px, rounded up, plus 3 px of clearance: `ceil((1.129 + 0.47) × 14) + 3 = 26 px`.
2. `TextView` is given `pixels_above_lines = pixels_inside_wrap = pitch − H` and `pixels_below_lines = 0`, where `H` is the natural line height. That makes every display line, wrapped or not, `pitch` tall.
3. `H` and the baseline offset come from Pango at run time. GTK rounds the logical line height differently from `Layout::pixel_size()` (16 px versus 17 px for Krypton 14 px), so after the first layout the height GTK really used is read back (`iter_location`) and replaces the estimate if it differs.
4. Rule `i` is drawn at `first_baseline + i × pitch − scroll`, where `first_baseline = frame + (pitch − H) + ascent`.

The `line-height` CSS property is not used because its handling depends on the GTK version.

## File naming and the "automatic name"

A note file is `YYYY-MM-DD HH.MM <title>.md`; the stamp is the time the page was created and never changes. The title is the first non-blank line with Markdown markers, `/` and control characters removed, capped at 60 characters and 200 bytes (200 + 16 + 1 + 3 bytes stays under the 255-byte file-name limit even if every character takes four bytes).

Whether a name is still "automatic" is derived, not stored: if the title in the file name (minus a ` (2)` collision suffix) equals the title computed from the content, the name follows the first line and is updated when the window hides. Anything else was chosen with `Ctrl+R` and is left alone. This avoids keeping state outside the note files.

## Saving

Autosave runs one second after the last edit and whenever the window hides, a new page starts, or the list opens. Each write goes to a hidden temp file in the same folder and is renamed over the target, so a crash cannot leave half a note. A failed write keeps the text in memory, shows "Chưa lưu được" ("not saved") in the corner and retries every second. A hide that cannot save is refused, so text is never dropped.

## Search

`fold()` lowercases, decomposes to NFD, drops combining marks and maps `đ` to `d`. Each note's haystack is its folded date forms (`2026-12-17`, `17/12/2026`, `17/12`, `21:05`), title and body. A query matches when every whitespace-separated word occurs in the haystack, in any order.

## Bold

Bold is stored as Markdown `**text**`, so the files stay readable everywhere. The window shows the text between a pair in bold and dims the markers. Monaspace Krypton is monospaced in every weight (0.62 em advance), so bold does not move the text off the ruled lines. `Ctrl+B` with no selection and the cursor right before a closing `**` steps over the marker instead of inserting a new pair, which turns bold off while typing.

## Escape and input methods

Telex keeps the word being typed uncommitted (a "preedit") until a delimiter. If `Esc` were an application-wide accelerator it would run before the input method and could hide the window with that word still pending. `Esc` is therefore handled in a capture-phase key controller that lets the key through to the input method while a preedit is active (tracked through each widget's `preedit-changed` signal). This behaviour could not be reproduced with the test tooling (see [TESTING.md](TESTING.md)).

## Decisions left out on purpose

- No vi-style modal editing: Telex turns `dd` into `đ`, so command mode would have to switch the input method off. Not attempted.
- No `gtksourceview`: not installed by default, and the editing needed is small.
- No `layer-shell`: not needed, see above.
- No settings file: size, colours and keys are constants in the source.
