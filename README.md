# takenote

[![CI](https://github.com/kiet-ta/takenote/actions/workflows/ci.yml/badge.svg)](https://github.com/kiet-ta/takenote/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A tiny paper-style popup for jotting notes, made for **Hyprland** on **Arch Linux**.
Press a key, type, press `Esc`. Every note is a plain Markdown file named after its first line.

[Tiếng Việt](README.vi.md)

<img src="docs/screenshot.png" width="346" alt="takenote window">

## Features

- **Opens instantly.** A small background process keeps the window ready; the cursor is already in the page.
- **The page stays until `Esc`.** The toggle key shows and hides the same page; `Esc` finishes it, and the next show starts a new one. Nothing is written to disk until you type something.
- **Autosave.** One second after you stop typing and whenever the window hides. Files are written atomically (temp file, then rename).
- **Plain files.** Notes are `.md` files in `~/notes/`, for example `2026-01-15 09.30 Calculus II by parts.md`. The name follows the first line until you rename the note with `Ctrl+R`.
- **List and search** (`Ctrl+K`). Matching ignores case and diacritics (`tieng viet` finds `tiếng việt`) and understands dates (`17/12`, `17/12/2026`, `2026-12-17`, `21:05`).
- **Merge small notes.** Tick two or more in the list, press `Gộp` (merge), name the result and press `Enter`. The parts are ordered by time with a dated line between them, and the originals go to the Trash.
- **Pictures.** `Ctrl+V` with an image on the clipboard (a screenshot, "copy image" in a browser) files it under `~/notes/images/` and shows it in the note, as wide as the page. Double-click opens it in the web browser. The note keeps a plain `![](images/…)` line.
- **Display math.** `\[…\]` and `$$…$$` blocks render offline on the ruled paper while keeping text below aligned to the lines. Move the cursor into a block to reveal and edit the LaTeX source; leave it to render again. Invalid formulas stay visible (dimmed) and the `.md` file is unchanged.
- **PDF export.** `Ctrl+S` opens a Save dialog (defaulting to Downloads and remembering the last folder in the session) to export the note as a clean A4 PDF with copyable Vietnamese text, bold, merged-note dividers, images and vector formulas.
- **Ruled paper.** Text sits on the lines, including wrapped lines and stacked Vietnamese diacritics.
- **Small editing set.** Bold (stored as `**text**`, the markers are hidden), delete line, undo and redo.
- **Input methods.** Developed with fcitx5 and Vietnamese Telex (fcitx5-bamboo).
- **Offline and tiny.** No network access, no telemetry, no configuration file.

## Requirements

- Arch Linux (other distributions are untested).
- Hyprland. Developed and tested on 0.56.2 with the Lua configuration.
- GTK 4.12 or newer (built and tested against 4.24.1) and a Rust toolchain.
- Recommended font: Monaspace Krypton (`otf-monaspace` in the `extra` repository). Without it the page falls back to the default monospace font, and the line spacing, which was sized for Krypton, may be tighter than ideal for tall diacritics.

## Install

```sh
sudo pacman -S --needed gtk4 rust base-devel otf-monaspace
git clone https://github.com/kiet-ta/takenote.git
cd takenote
cargo install --path . --locked      # installs ~/.cargo/bin/takenote
```

### Hyprland configuration

Add these to `~/.config/hypr/hyprland.lua` (the Lua configuration used by Hyprland 0.55 and newer). The first three are needed; the ones after them are optional:

```lua
-- 1. Toggle the note window: hidden -> show, visible -> hide.
-- fcitx5's Quick Phrase also uses SUPER+grave by default; this bind takes it (SUPER+; still opens it).
hl.bind("SUPER + grave", hl.dsp.exec_cmd("~/.cargo/bin/takenote"))

-- 2. Start the background process at login (put it where your other autostart commands are).
hl.exec_cmd("~/.cargo/bin/takenote --background")

-- 3. Make the window a small floating, square-cornered rectangle in the top-right corner,
--    24 px from the screen edges. Use `center = true` instead of `move` to centre it.
hl.window_rule({
  match = { class = "^(io\\.github\\.kiet-ta\\.takenote)$" },
  float = true,
  size = { 346, 311 },
  move = { "monitor_w-window_w-24", "24" },
  border_size = 0, -- the page draws its own thin frame
  rounding = 0,    -- Hyprland rounds every window by default; keep the corners square
  no_anim = true,  -- appear and hide at once instead of playing the window animation
  pin = true,      -- stay above other windows, on every workspace, until you hide it
})
```

Optional: if you use `decoration.dim_inactive`, every window that is not focused gets darker, so the windows you are reading while you write would dim as soon as the note takes focus. This turns dimming off while the note is open and restores it when the note hides:

```lua
local dim_inactive_default = true -- the value you set in decoration.dim_inactive
local takenote_class = "io.github.kiet-ta.takenote"

hl.on("window.open", function(w)
  if w.class == takenote_class then
    hl.config({ decoration = { dim_inactive = false } })
  end
end)
hl.on("window.close", function(w)
  if w.class == takenote_class then
    hl.config({ decoration = { dim_inactive = dim_inactive_default } })
  end
end)
```

(Checked on Hyprland 0.56.2 by reading the option back with `hyprctl getoption decoration:dim_inactive`: `false` while the note is open, `true` after it hides. The visual effect on other windows was not measured. A config reload while the note is open turns dimming back on until the next open or close.)

Optional: open the note where you last left it, at the size you left it (`SUPER` + right-drag resizes a floating window in the default Hyprland binds). A Wayland window cannot place itself, so Hyprland has to remember the spot. Put this after the window rule above:

```lua
local state = os.getenv("XDG_STATE_HOME") or (os.getenv("HOME") .. "/.local/state")
local position_file = state .. "/takenote-position"

local function place(x, y, width, height)
  local rule = {
    name = "takenote-position", -- same name: the new rule replaces the old one
    match = { class = "^(io\\.github\\.kiet-ta\\.takenote)$" },
    move = { "min(" .. x .. ",monitor_w-window_w)", "min(" .. y .. ",monitor_h-window_h)" },
  }
  if width then
    rule.size = { "min(" .. width .. ",monitor_w)", "min(" .. height .. ",monitor_h)" }
  end
  hl.window_rule(rule)
end

local f = io.open(position_file, "r")
if f then
  local line = f:read("l") or ""
  f:close()
  local x, y, width, height = line:match("^(%d+) (%d+) (%d+) (%d+)$")
  if not x then x, y = line:match("^(%d+) (%d+)$") end -- older file: only the spot
  if x then place(x, y, width, height) end
end

hl.on("window.close", function(w)
  if w.class ~= "io.github.kiet-ta.takenote" or not w.monitor then return end
  local x = math.max(0, math.floor(w.at.x - w.monitor.x))
  local y = math.max(0, math.floor(w.at.y - w.monitor.y))
  local width, height = math.floor(w.size.x), math.floor(w.size.y)
  place(x, y, width, height)
  local out = io.open(position_file, "w")
  if out then
    out:write(x, " ", y, " ", width, " ", height, "\n")
    out:close()
  end
end)
```

(Checked on Hyprland 0.56.2 with one monitor: the spot and the size survive hiding, and the spot survives `hyprctl reload` and is pulled back inside the screen. A second monitor was not tested.)

If you still use the classic `hyprland.conf` syntax, translate the same three rules for your Hyprland version; they are not tested here.
The window class (Wayland app id) is `io.github.kiet-ta.takenote`.

## Usage

| Key | Action |
|---|---|
| `` SUPER+` `` | Show or hide the note, on the page you left |
| `Esc` | Close the list or rename box; otherwise save, hide, and start a new page next time. While an input method holds an uncommitted word, `Esc` goes to the input method first |
| `Ctrl+K` | List and search notes (newest first); `Enter` opens, `Up`/`Down` move; tick boxes to merge |
| `Ctrl+V` | Paste text, or file and show the image on the clipboard |
| `Ctrl+R` | Rename the note (empty name: follow the first line again) |
| `Ctrl+B` | Bold the selection (`**text**`); with no selection, toggles bold while typing |
| `Ctrl+Shift+K` | Delete the current line |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo |
| `Ctrl+S` | Export the note as an A4 PDF (opens a Save dialog) |
| `Ctrl+N` | Save this page and start a new one |

Mouse: drag over the lines of text to select. Drag the red margin, or the empty paper below the last line, to move the note (the pointer turns into a hand).

Command line:

| Command | Effect |
|---|---|
| `takenote` | Toggle the window (what the key binding runs) |
| `takenote --background` | Start the resident process without showing a window |
| `takenote --quit` | Save and stop the resident process |
| `takenote <file.md>` | Open one note |

Set `TAKENOTE_DIR` to store notes somewhere other than `~/notes`.

## Known limitations

- Tested on a single machine (Arch Linux, Hyprland 0.56.2, GTK 4.24.1, 1.25 display scale, fcitx5-bamboo). Other setups may behave differently.
- Occasionally Hyprland maps the window without giving it focus. The app asks for focus again after 150, 400 and 800 ms. In a 40-cycle run the window had focus within one second every time; that is a sample, not a guarantee.
- Hiding the window with the key binding while the input method holds an uncommitted word (Telex keeps a word pending until a space) can drop that word.
- If the process is killed with SIGTERM, up to about one second of typing can be lost. `takenote --quit` saves first.
- If GTK opens the `Ctrl+S` Save dialog inside the takenote process (rather than via `xdg-desktop-portal`), the `class`-only Hyprland window rule above may size it to `346×311`. If that happens, add `title = "^takenote$"` to `match` in the window rule.
- The interface text (search placeholder, "not saved" notice, rename box) is in Vietnamese and is not translatable yet.
- The window size, colours and key bindings are fixed in the source; there is no settings file.
- No vi-style editing, images or sync.

## Documentation

- [Architecture and design decisions](docs/ARCHITECTURE.md)
- [Testing and measured results](docs/TESTING.md)
- [Contributing](CONTRIBUTING.md), [Code of Conduct](CODE_OF_CONDUCT.md), [Security policy](SECURITY.md), [Changelog](CHANGELOG.md)

## License

[MIT](LICENSE)

The program embeds the KaTeX fonts (via `ratex-katex-fonts`, [SIL OFL 1.1](assets/fonts/KaTeX-OFL.txt)) and Latin Modern Roman ([GUST Font License](assets/fonts/GUST-FONT-LICENSE.txt)) to draw formulas.
