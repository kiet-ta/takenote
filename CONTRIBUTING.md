# Contributing to takenote

Thanks for your interest. takenote is a small, focused tool: a popup paper note window for Hyprland on Arch Linux.
Bug reports, fixes and well-scoped improvements are welcome. By taking part you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Before you start

- **Bugs:** open an issue with the bug report form. Include your Hyprland version, GTK version, display scale and input method; several behaviours (focus, line alignment, input methods) depend on them.
- **Features:** open an issue first and describe the problem you want to solve. The project aims to stay small (no settings file, no sync, no plugins), so some good ideas will still be declined.
- **Security issues:** do not open a public issue. See [SECURITY.md](SECURITY.md).

## Development setup

```sh
sudo pacman -S --needed gtk4 rust base-devel otf-monaspace
git clone https://github.com/kiet-ta/takenote.git
cd takenote
cargo build --release
```

Run a throwaway instance on a scratch notes folder so your real notes stay untouched:

```sh
mkdir -p /tmp/takenote-dev
TAKENOTE_DIR=/tmp/takenote-dev ./target/release/takenote --background &
./target/release/takenote            # toggle the window
./target/release/takenote --quit     # stop it
```

Only one instance can run at a time (it owns the D-Bus name `io.github.kiet-ta.takenote`), so quit your installed one first.

## Checks to run before a pull request

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
```

CI runs the same three commands on Arch Linux.

The pure logic (file naming, search, text edits, paper geometry) is unit tested without GTK; add tests there for any behaviour you change.
Changes to the window itself (alignment, focus, overlays) cannot be unit tested; describe in the pull request how you checked them. [docs/TESTING.md](docs/TESTING.md) explains how the line alignment is measured on a screenshot and how to send real key events to the window with `hyprctl`.

## Pull requests

- Keep each pull request to one change, with a description that says what changed and why.
- Do not add dependencies without discussing them in an issue first.
- Do not claim more than you measured. If a change is untested on your setup, say so.
- Update `CHANGELOG.md` under `[Unreleased]` for user-visible changes.
- Commit messages: a short imperative summary line, then details if needed.

## Input method testing

Keys sent with `hyprctl dispatch` go straight to the window and bypass the input method, so they cannot show bugs that involve composing text (Vietnamese Telex, for example). If your change touches text input or `Esc` handling, please test by typing with a real input method and say which one you used.
