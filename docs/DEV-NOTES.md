# Dev notes

Development only. Image of the panel, app state and a typed note, written to a folder for `/fix-notes`. Not in release builds.

## Switches

| Switch | Where | Effect |
|---|---|---|
| Cargo feature `dev-tools` | `cargo build -p studio-lx --features dev-tools` | Server code in. Without it: `NOTE` answers `DEV NOTES NOT IN THIS BUILD`, the panel shows nothing. Off in CI release and installer builds. |
| Docker build arg `CARGO_FEATURES` | `docker build --build-arg CARGO_FEATURES=dev-tools .` | Same feature in the image. Default empty (off). Launch: set the build arg in the deploy config. |
| NOTE BUTTON | TOOLS > LABS > DEV NOTES (this browser) | Shows the NOTE button in the status bar. Off by default. |

Remove: delete `public/look/devnotes.js`, its `<script>` in `index.html`, `Q.devNotesPanel` and `Q.labsRedraw` in `settings.js`, `look/devnotes.rs`, the feature, and the `devnote` branches in `server.rs`.

## Use

- Button: NOTE in the status bar. The image is taken first (clean frame), then a dialog: drag on the image to mark a region (red box), type, SAVE.
- Line: `NOTE text`. The server saves state and text; the panel adds the image a moment later.
- LABS > DEV NOTES > NOTE NOW does the same as the button.

## Files

Folder: `QLX_DEV_NOTES` if set; else `./.dev-notes` when the server runs from a checkout (a `.claude/commands/fix-notes.md` in the working folder); else `<show>.dev-notes` beside the show data. `.dev-notes/` is git-ignored.

```
.dev-notes/inbox/0007_1781234567.json   seq (4 digits) _ unix time
.dev-notes/inbox/0007_1781234567.png    omitted when no image
.dev-notes/archive/                     moved here by /fix-notes
```

JSON: `note`, `seq`, `unix`, `build` (version, commit), `show` (name, file, revision), `lastCommand`, `log` (last 20 command-log rows), `settings`, `panel` (page, mode, space, tabs, bar text and selection, command line, feedback, viewport, last page errors, marked `region` in image pixels, `imageScale`), `image` (file name or null). The .json is written last and by rename: a .json in the inbox is complete.

## Image

The panel serialises its DOM and CSS into an SVG and draws that to a canvas: no library, no screen-share prompt, same in the desktop app. It does not show scroll offsets, dialogs, or CSS background images. Scaled down if it would pass the 1 MB request limit. Writes run on a separate thread.

## Not tested

Tauri window (WebView2) and Safari image capture; over a real KVM; with an A/B pair (a note is saved on the copy that served the request).
