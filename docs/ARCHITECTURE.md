# Architecture and design decisions

takenote is a Rust program (`gtk4` crate 0.11, GTK 4.12+). The code is split so that everything that can be tested without a display is plain Rust.

| Module | Role | Needs GTK |
|---|---|---|
| `src/store.rs` | File names, atomic writes, renaming, listing, the `Note` lifecycle | no |
| `src/merge.rs` | Merging notes into one, the name offered for it | no |
| `src/search.rs` | Case and diacritic folding, query matching, date labels | no |
| `src/edit.rs` | Bold toggle, delete line, finding `**…**` pairs, on char indices | no |
| `src/math.rs` | Display-math block detection, RaTeX rasterization and vector outlines | no |
| `src/paper.rs` | Paper geometry and Cairo drawing (frame, ruled lines, margin) | drawing only |
| `src/pdf.rs` | A4 PDF export with Pango text and Cairo vector formulas | drawing only |
| `src/ui.rs` | Application, window, overlays, actions, key handling | yes |

## One resident process

`takenote` is a `GtkApplication` with `HANDLES_COMMAND_LINE`. The first launch becomes the primary instance, builds the window once (hidden) and keeps the process alive with `app.hold()`. Later launches (the key binding runs `takenote`) forward their arguments over D-Bus to the primary instance and exit, so showing the window does not pay GTK start-up cost.

- `takenote`: hidden → show the page that was left; visible and focused → save and hide; visible but not focused → bring it up. `Esc` hides and starts a new page. A page kept while hidden is re-read from its file before it is shown, so an edit or deletion made elsewhere is not overwritten.
- `takenote --background`: make sure the process runs, show nothing (autostart).
- `takenote --quit`: save and exit. `takenote <file.md>`: open one note.

The window is an ordinary toplevel, not a layer-shell surface. Hyprland window rules make it floating, positioned and sized. A plain toplevel receives text input from the input method (text-input-v3 with fcitx5) the same way every other GTK window does, and that was verified for Vietnamese Telex early on.

## Ruled paper: aligning text with the lines

The page is two layers in a `GtkOverlay`: a `DrawingArea` that paints the frame, the paper, the ruled lines and the red margin, and a transparent `GtkTextView` in a `ScrolledWindow` on top. The drawing area reads the scrolled window's vertical adjustment so the lines move with the text.

For the lines to meet the text, every display line must be exactly one rule pitch tall:

1. The pitch is derived from the font: the tallest Vietnamese glyph in Monaspace Krypton Bold (`Ẳ`, 1.129 em above the baseline) plus the deepest (`ỵ`, 0.47 em below), at 16 px, rounded up, plus 3 px of clearance: `ceil((1.129 + 0.47) × 16) + 3 = 29 px`.
2. `TextView` is given `pixels_above_lines = pixels_inside_wrap = pitch − H` and `pixels_below_lines = 0`, where `H` is the natural line height. That makes every display line `pitch` tall, except that GTK adds 1 px to a wrapped paragraph as a whole (see 4).
3. `H` and the baseline offset come from Pango at run time. GTK rounds the logical line height differently from `Layout::pixel_size()` (at 14 px Krypton it was 16 px versus 17 px), so after the first layout the height GTK really used is read back (`iter_location`) and replaces the estimate if it differs.
4. Each paragraph in view gets its rules from where GTK actually put it: row `j` at `top + first_baseline + j × pitch`, where `first_baseline = frame + (pitch − H) + ascent`; below the text they continue one pitch apart. A single grid from the top of the page drifted, because GTK makes a wrapped paragraph 1 px taller than its rows and that added up down a long note.

The `line-height` CSS property is not used because its handling depends on the GTK version.

## File naming and the "automatic name"

A note file is `YYYY-MM-DD HH.MM <title>.md`; the stamp is the time the page was created and never changes. The title is the first non-blank line with Markdown markers, `/` and control characters removed, capped at 60 characters and 200 bytes (200 + 16 + 1 + 3 bytes stays under the 255-byte file-name limit even if every character takes four bytes).

Whether a name is still "automatic" is derived, not stored: if the title in the file name (minus a ` (2)` collision suffix) equals the title computed from the content, the name follows the first line and is updated when the window hides. Anything else was chosen with `Ctrl+R` and is left alone. This avoids keeping state outside the note files.

## Saving

Autosave runs one second after the last edit and whenever the window hides, a new page starts, or the list opens. Each write goes to a hidden temp file in the same folder and is renamed over the target, so a crash cannot leave half a note. A failed write keeps the text in memory, shows "Chưa lưu được" ("not saved") in the corner and retries every second. A hide that cannot save is refused, so text is never dropped.

## Search

`fold()` lowercases, decomposes to NFD, drops combining marks and maps `đ` to `d`. Each note's haystack is its folded date forms (`2026-12-17`, `17/12/2026`, `17/12`, `21:05`), title and body. A query matches when every whitespace-separated word occurs in the haystack, in any order.

## Bold

Bold is stored as Markdown `**text**`, so the files stay readable everywhere. The window shows the text between a pair in bold and hides the markers (an empty `****` stays visible, dimmed). Because the markers are still in the buffer, the text is read with hidden characters included, and Backspace, Delete, word delete, cut, typing over and pasting over a selection remove a marker only together with its partner, when no text is left between them. Monaspace Krypton is monospaced in every weight (0.62 em advance), so bold does not move the text off the ruled lines. `Ctrl+B` with no selection and the cursor right before a closing `**` steps over the marker instead of inserting a new pair, which turns bold off while typing.

## Merged notes

A merged note is ordinary text in which each part starts with a line `--- YYYY-MM-DD HH.MM ---` (the time of the note it came from). There is no title line: the name is the file name, and a note that starts with such a line never renames itself. Merging a merged note again splits it at these lines, so parts are reordered by time and never nest. The merged file is written first (atomically); only then are the originals moved to the Trash with `gio::File::trash`. A note that cannot be trashed stays and is reported.

In the window the line is drawn on the paper: its text is hidden (the newline stays visible, so the row keeps one pitch; a transparent colour is not enough because a selection repaints it), and `paper::draw_separator` paints the line and the date at that row. The cursor never stays on such a row, and any deletion that touches it removes the whole line.

## Pictures

A picture is one line `![](images/NAME.png)`; only that exact shape, inside the note's own `images/` folder, is shown (no other folders, no URLs). The line's text is hidden like a separator's, a tag with `pixels_below_lines = (rows − 1) × pitch` makes room, and the picture is drawn on the paper at the width of the writing area, so it follows the window size and the text below stays on the lines. The tag has to cover the newline too: GTK takes paragraph spacing from the first visible character. The same rules as for separators apply: the cursor never stays on the line and a deletion that touches it removes it whole. The file is kept when its line is deleted. Pictures are decoded once per page, and drawn from a copy shrunk to the current width (shrinking a 1920×1200 capture on every draw took 14 ms).

`Ctrl+V` takes the image only when the clipboard offers no plain text. A double-click opens the file with the handler of `https`, that is the web browser.

## Display math

Display-math blocks are closed `\[…\]` or `$$…$$` blocks (either single-line or delimiter lines around multi-line TeX). Inline math (`$…$`, `\(…\)`) stays literal so glyphs never disturb the 0.62 em monospace grid and ruled lines. The `.md` file is unchanged.

Rendering is offline via RaTeX (`ratex-parser`, `ratex-layout`, `ratex-font`, `ratex-types`, `ratex-katex-fonts`) with glyph outlines rasterized through `ab_glyph` and `tiny-skia` into premultiplied BGRA for Cairo `ARGB32`, instead of `ratex-render` (which scans system fonts, prints to stderr and drops Vietnamese diacritics). An embedded Latin Modern Roman font supplies accented Vietnamese letters inside `\text{…}` via a private-use codepoint mapping so RaTeX does not decompose them before layout. The logical em size is `FONT_PX × 0.5135 / 0.431` (matching Monaspace Krypton's measured x-height `1027 / 2000` em to KaTeX's `0.431` em).

When the cursor and selection are outside a block of `n` source lines whose rendered image is `h` logical px tall, the block takes `rows = max(n, ceil(h / pitch))` ruled rows: each source line's text is hidden (newlines stay visible), `(rows − n) × pitch` is placed as `pixels_below_lines` on the last line (covering its newline), and the transparent formula is drawn on the paper layer centered horizontally in the writing area and vertically in its `rows` rows, shrunk to fit if wider than the page. Moving the cursor or selection into the block reveals the raw monospace source for editing; moving back out renders it again. Unlike separators and pictures, math lines are never skipped by cursor movement or deleted as one atomic block. `**` inside a math block is not styled as bold, `store::title_of` skips delimiter-only lines (`\[`, `\]`, `$$`), and syntax or layout errors keep the source visible in the dimmed `marker` colour so text is never lost. Rendered surfaces are cached per page by `(tex, max_width, scale, ink)` and cleared when changing pages.

## PDF export

`Ctrl+S` flushes the Markdown note (still exporting from the buffer if writing `.md` fails) and opens a modal `gtk::FileDialog` ("Lưu PDF") with a `.pdf` filter. The suggested file name is `<title>.pdf` (sanitized, without timestamp or collision suffix; `takenote.pdf` when untitled). The initial folder is `Downloads` (or `$HOME`) on first use and is remembered in memory for the rest of the session; `.pdf` is appended automatically if omitted. While the dialog is open, `Esc`, window closing, and the global toggle shortcut keep the window and page intact. The chooser is injected into `Ui` so GTK tests can drive the full flow without opening a real dialog.

`src/pdf.rs` writes a clean A4 document (20 mm margins, no ruled lines) to a temp file in the destination folder and renames it into place. Text uses 11 pt Monaspace Krypton via Pango+Cairo so Vietnamese text stays selectable and copyable (`**…**` becomes Pango bold attributes). Separators draw a dated rule, images scale to the text width without splitting across pages (missing files print their link), display-math blocks draw vector paths via `math::outline` (sharing layout logic with on-screen rendering, at `11 × 0.5135 / 0.431` pt em; broken formulas print their source), and each page carries an `n / N` footer plus Title and Creator metadata.

## Escape and input methods

Telex keeps the word being typed uncommitted (a "preedit") until a delimiter. If `Esc` were an application-wide accelerator it would run before the input method and could hide the window with that word still pending. `Esc` is therefore handled in a capture-phase key controller that lets the key through to the input method while a preedit is active (tracked through each widget's `preedit-changed` signal). This behaviour could not be reproduced with the test tooling (see [TESTING.md](TESTING.md)).

## Decisions left out on purpose

- No vi-style modal editing: Telex turns `dd` into `đ`, so command mode would have to switch the input method off. Not attempted.
- No `gtksourceview`: not installed by default, and the editing needed is small.
- No `layer-shell`: not needed, see above.
- No settings file: size, colours and keys are constants in the source.
