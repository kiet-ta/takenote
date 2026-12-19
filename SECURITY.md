# Security policy

## Supported versions

Only the latest release and the `main` branch receive fixes.

| Version | Supported |
|---|---|
| 0.2.x | yes |

## What takenote touches

- It reads and writes `.md` files in one folder (`~/notes/` or `$TAKENOTE_DIR`) with your normal user permissions. It does not change permissions.
- `Ctrl+V` with an image on the clipboard writes a PNG under `images/` in that folder. Only `images/<name>.png|jpg` links are displayed; a double-click hands that file to your web browser.
- Merging notes moves the originals to the Trash, after the merged file has been written.
- It opens no network connections and sends no telemetry.
- It registers a name on your session D-Bus (`io.github.kiet-ta.takenote`) so a second launch can talk to the running instance. The command line accepted over D-Bus can open a note file by path (`takenote <file.md>`), so any process that can reach your session bus can ask the running instance to open a note-named `.md` file (`YYYY-MM-DD HH.MM ….md`) that you can read, and later edits are saved back to it.

## Reporting a vulnerability

Please do **not** open a public issue for a security problem.

Report it privately through GitHub: open the **Security** tab of this repository and choose **Report a vulnerability**
(https://github.com/kiet-ta/takenote/security/advisories/new). Include the version, what you did, and what you expected.

This is a hobby project maintained in spare time. You can expect an acknowledgement, but no guaranteed response time.
