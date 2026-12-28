# Testing

## Unit tests

```sh
cargo test --locked
```

81 tests cover the logic that needs no display (file naming and limits, atomic writes, automatic and manual names, listing, search folding and matching including letters with two diacritics and decomposed input, bold toggling, line deletion, paper geometry, display-math block detection and RaTeX rasterization/outlines, and A4 PDF export) plus the GTK behaviour suite when a display is present.

CI also runs `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`.

## Measuring text against the ruled lines

`scripts/measure_alignment.py` checks the central claim of the paper UI on a real screenshot. It needs only the Python standard library.

```sh
# open a note, then capture just the window (geometry from hyprctl)
G=$(hyprctl clients -j | jq -r '.[] | select(.class=="io.github.kiet-ta.takenote") | "\(.at[0]),\(.at[1]) \(.size[0])x\(.size[1])"')
grim -g "$G" shot.png
python3 scripts/measure_alignment.py shot.png --scale 1.25   # use your monitor scale
```

For every ruled line it reports `gap`, in device pixels: the first row of the rule minus the row just below the text's baseline. `0` means the letters rest directly on the rule. The baseline row is the most common lowest-ink row over the text columns, so letters with descenders do not move it. The script exits non-zero if any row is more than one device pixel off.

## Driving the real window with key events

Hyprland can send a key to the focused window, which makes scripted tests of the real window possible:

```sh
hyprctl dispatch 'hl.dsp.send_shortcut({ mods = "CTRL", key = "b" })'
```

(Lua syntax of Hyprland 0.56.) The key goes to whichever window has focus, so check `hyprctl activewindow` first. These keys bypass the input method.

## Results (single machine)

Environment: Arch Linux, Hyprland 0.56.2, GTK 4.24.1, rustc 1.100.1, display scale 1.25, fcitx5 with bamboo. Window 346×389, text 14 px Monaspace Krypton, rule pitch 26 px.

| Check | Result |
|---|---|
| Unit tests | 44 of 44 pass; `fmt` and `clippy -D warnings` clean |
| Text on the rules | Top of page: 10–13 text rows, gap between −1 and 0 device pixels. Scrolled to the end: 15–16 rows, gap between −1 and 0. (The scale is 1.25, so one rule pitch is 32.5 device pixels.) |
| Tall diacritics on the first row | A first line of `ẲỂẤẪẶỔỰ` shows complete marks, 11 device pixels below the top edge |
| Show / hide / show | 40 consecutive cycles: 40 of 40 had focus within one second. Before the focus retries were added: 29 of 30 |
| Save and rename | Typing three lines produced the expected file; a manual rename survived later edits of the first line |
| Write failure | With the notes folder read-only the "not saved" notice appeared, the text stayed in the window, and the retry saved it after the folder was writable again |
| Hidden markers | Checked on 2026-12-19 (16 px text, 29 px pitch, scale 1.25): the unit and GTK tests in `cargo test`, and on a real window Backspace at the end of a bold word and typing over a selection that starts before one kept `**` in the saved file. Delete next to a bold word was checked only in the GTK test. Pasting over a selection, copy and paste of bold text, drag and drop, and typing Vietnamese with an input method next to a hidden marker were not checked |
| Merging | Checked on 2026-12-19: unit tests (order, no nesting, name, originals discarded only after the file exists), a GTK test that drives the real window widgets (tick, `Gộp`, `Esc`, `Enter`) with a stand-in for the Trash, and screenshots on a `gtk4-broadwayd` display of the list, the name box and a long merged note scrolled to the end. Pointer clicks from a headless browser into that display ticked and unticked a box, opened a note by its title, and pressed `Gộp` while it was already showing. Pressing `Gộp` right after the second tick made it appear was not confirmed: that display drops later clicks in that case, as it also does for a two-checkbox program with none of takenote's code. Not tried on the real desktop |
| Drag areas | Checked on 2026-12-19 on a `gtk4-broadwayd` display by asking the drag rule about points: margin and empty paper move, lines of text and the input boxes select. A real pointer drag was not performed, nor dragging an already selected piece of text (GTK then moves the text) |
| Pictures | Checked on 2026-12-19: unit tests; a GTK test (filing, one-block delete, undo, missing file, which clipboard formats count); on a `gtk4-broadwayd` display a paste through that display's clipboard, screenshots at 346×311 and 600×500, and the point-to-picture rule. Not performed: a paste of a real `wl-copy` screenshot and a real double-click that starts the browser |
| Display math | Checked on 2026-12-28: 75 of 75 tests pass (`fmt` and `clippy -D warnings` clean), including unit tests for `\[…\]` / `$$…$$` parsing, RaTeX rasterization of `\frac{\partial L}{\partial b} = 2(wx+b-y)`, width shrinking, Vietnamese diacritics in `\text{…}`, error handling, row sizing, delimiter title skipping and `**` suppression; and a GTK test on `gtk4-broadwayd` (hide/reveal on cursor enter/leave, single-line delete inside a block without removing the whole block, undo, `pixels-below-lines` room on single-line fractions, dimmed source on parse errors). Screenshots on `gtk4-broadwayd` at 346×311 (scales 1.0 and 2.0 via `GDK_SCALE=2`) and 600×500 confirmed rendering of the derivative formula, single-line sum, shrunk wide formula with Vietnamese `\text{độ lệch chuẩn}`, dimmed parse errors, arrow-key and click-to-reveal editing, and `scripts/measure_alignment.py` gave `gap = 0` device px on every text row below math blocks (rows 6 and 10 at 346×311 for scales 1.0 and 2.0; rows 6, 10 and 14 at 600×500 scale 1.0; within ±1 device px; the script's own non-zero readings on formula rows reflect centered math glyphs rather than text baselines). Not performed: visual check on real Hyprland at 1.25 scale |
| PDF export | Checked on 2026-12-28: 81 of 81 tests pass (`fmt` and `clippy -D warnings` clean), including `src/pdf.rs` unit tests (piece parsing, bold UTF-8 byte ranges, mixed A4 export, multi-page pagination, temp-file cleanup on rename error, the title line not printed twice), `pdf_name_and_extension_helpers`, and a GTK test on `gtk4-broadwayd` with a mock chooser (flush on `Ctrl+S`, suggested filename, `Esc`/toggle guard while dialog is open, cancel leaves no file, `.pdf` auto-append, remembered folder within the session, `"Đã lưu PDF"` and `"Chưa xuất được PDF"` notices). On `gtk4-broadwayd`, pressing `Ctrl+S` on a mixed note opened the GTK4 `"Lưu PDF"` `FileDialog` in `Downloads` pre-filled with `Đạo hàm theo b.pdf`, exported a 2-page A4 PDF (83.7 kB), and showed `"Đã lưu PDF"`. Checked the exported PDF with `pdfinfo` (`595.276 x 841.89 pts`, 2 pages, Title/Creator metadata), `pdffonts` (embedded subsetted `MonaspaceKrypton-Regular`/`Bold`), `pdftotext` (all Vietnamese diacritics intact, no `**` markers), and visual inspection of `pdftoppm -png -r 100` pages (vector derivative and sum formulas with `\text{độ lệch chuẩn}`, broken formula literal, dated separator, embedded image moved cleanly to page 2 without splitting, missing image literal, `1 / 2` and `2 / 2` footers). Not performed on real Hyprland: checking whether the Save dialog runs via `xdg-desktop-portal` or in-process under the `class`-only Hyprland window rule (if squeezed to 346×311, add `title = "^takenote$"`), and pressing the real global toggle shortcut while the dialog is open |
| Bold | `Ctrl+B`, type, `Ctrl+B`, type gives `**abc**def`; selecting a word and pressing `Ctrl+B` twice restores the text |
| Search | `tieng viet` finds a note whose body contains `Tiếng Việt` |
| Corners and frame | Square corners: pixels at the corner are frame colour, not the background behind the window. The frame is 2 logical pixels by construction; counting its exact device pixels is blurred by the 1.25 scale, so that number was not used |

## Not covered

- **Typing through an input method.** Keys sent with `hyprctl` skip the input method. Vietnamese Telex typing into the page was confirmed by hand early in development; typing into the search and rename boxes, and pressing `Esc` while a word is still being composed, were not exercised by the automated tests.
- Pressing the real key binding (the tests ran the same command through Hyprland instead).
- Other compositors, other distributions, other display scales, other input methods.
- Focus after showing the window is a sample (40 cycles), not a proof that it never fails.
