# takenote

[![CI](https://github.com/kiet-ta/takenote/actions/workflows/ci.yml/badge.svg)](https://github.com/kiet-ta/takenote/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A tiny paper-style popup for jotting notes, made for **Hyprland** on **Arch Linux**.
Press a key, type, press `Esc`. Every note is a plain Markdown file named after its first line.

[Tiếng Việt](README.vi.md)

![takenote window](docs/screenshot.png)

## Features

- **Opens instantly.** A small background process keeps the window ready; the cursor is already in the page.
- **One fresh page per open.** Nothing is written to disk until you type something.
- **Autosave.** One second after you stop typing and whenever the window hides. Files are written atomically (temp file, then rename).
- **Plain files.** Notes are `.md` files in `~/notes/`, for example `2026-01-15 09.30 Calculus II by parts.md`. The name follows the first line until you rename the note with `Ctrl+R`.
- **List and search** (`Ctrl+K`). Matching ignores case and diacritics (`tieng viet` finds `tiếng việt`) and understands dates (`17/12`, `17/12/2026`, `2026-12-17`, `21:05`).
- **Ruled paper.** Text sits on the lines, including wrapped lines and stacked Vietnamese diacritics.
- **Small editing set.** Bold (`**text**`), delete line, undo and redo.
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
-- 1. Toggle the note window: hidden -> new page, visible -> hide.
hl.bind("SUPER + SHIFT + N", hl.dsp.exec_cmd("~/.cargo/bin/takenote"))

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

Optional: open the note where you last left it. A Wayland window cannot place itself, so Hyprland has to remember the spot. Put this after the window rule above:

```lua
local state = os.getenv("XDG_STATE_HOME") or (os.getenv("HOME") .. "/.local/state")
local position_file = state .. "/takenote-position"

local function place(x, y)
  hl.window_rule({
    name = "takenote-position", -- same name: the new rule replaces the old one
    match = { class = "^(io\\.github\\.kiet-ta\\.takenote)$" },
    move = { "min(" .. x .. ",monitor_w-window_w)", "min(" .. y .. ",monitor_h-window_h)" },
  })
end

local f = io.open(position_file, "r")
if f then
  local x, y = (f:read("l") or ""):match("^(%d+) (%d+)$")
  f:close()
  if x then place(x, y) end
end

hl.on("window.close", function(w)
  if w.class ~= "io.github.kiet-ta.takenote" or not w.monitor then return end
  local x = math.max(0, math.floor(w.at.x - w.monitor.x))
  local y = math.max(0, math.floor(w.at.y - w.monitor.y))
  place(x, y)
  local out = io.open(position_file, "w")
  if out then
    out:write(x, " ", y, "\n")
    out:close()
  end
end)
```

(Checked on Hyprland 0.56.2 with one monitor: the spot survives hiding and `hyprctl reload`, and a saved spot outside the screen is pulled back inside. A second monitor was not tested.)

If you still use the classic `hyprland.conf` syntax, translate the same three rules for your Hyprland version; they are not tested here.
The window class (Wayland app id) is `io.github.kiet-ta.takenote`.

## Usage

| Key | Action |
|---|---|
| `SUPER+SHIFT+N` | Show a new blank page; press again to hide |
| `Esc` | Close the list or rename box; otherwise save and hide. While an input method holds an uncommitted word, `Esc` goes to the input method first |
| `Ctrl+K` | List and search notes (newest first); `Enter` opens, `Up`/`Down` move |
| `Ctrl+R` | Rename the note (empty name: follow the first line again) |
| `Ctrl+B` | Bold the selection (`**text**`); with no selection, toggles bold while typing |
| `Ctrl+Shift+K` | Delete the current line |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo |
| `Ctrl+N` | Save this page and start a new one |

Mouse: press and drag anywhere on the note to move it. To select text, click where it starts, then `Shift`+click or `Shift`+drag to where it ends.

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
- The interface text (search placeholder, "not saved" notice, rename box) is in Vietnamese and is not translatable yet.
- The window size, colours and key bindings are fixed in the source; there is no settings file.
- No vi-style editing, images or sync.

## Documentation

- [Architecture and design decisions](docs/ARCHITECTURE.md)
- [Testing and measured results](docs/TESTING.md)
- [Contributing](CONTRIBUTING.md), [Code of Conduct](CODE_OF_CONDUCT.md), [Security policy](SECURITY.md), [Changelog](CHANGELOG.md)

## License

[MIT](LICENSE)
