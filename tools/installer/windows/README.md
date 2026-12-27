# QLX Windows installer

Inno Setup 6 installer for the desktop app: `QLX.exe` (Tauri shell), `qlx-engine.exe` (the `studio-lx` binary) and
`sample-show.qlx.json` (a small sample, not loaded by itself: the first start offers the built-in demo shows). Per-user by default
(`%LOCALAPPDATA%\Programs\QLX`, no admin); the install dialog can switch to all users.

All users: choose it in the first dialog (admin). Installs to Program Files; task "Keep the show and settings in
C:\ProgramData\QLX" writes `qlx-data.txt` (data folder pointer). `portable.ps1` builds the no-install zip (after `build.ps1`).
Details: docs/RELEASE.md.

Options: Desktop shortcut, **Add QLX to the PATH** (checked), start when I sign in. Start Menu has QLX, QLX - Choose
server and Uninstall.

## Install and update

Setup and update are the same installer (one AppId). Run it over an existing install and it replaces the program
files and shortcuts in place; a running QLX is closed first.

- PATH: a per-user install edits the user PATH, an all-users (admin) install edits the system PATH. The folder is added
  only if it is not already listed (case and trailing `\` ignored), so repeated updates never duplicate it.
- Update into a different folder: the old folder is removed from the PATH.
- Update with the PATH box cleared: the folder is removed.
- Uninstall removes the PATH entry and the program files.
- Kept through update and uninstall: the remembered server (`server.json`), window state, the show and its state. They
  live in `%APPDATA%\io.wds.qlx.desktop`, not in the install folder.
- Open a new command prompt after install; an already-open one keeps the old PATH.

## Build (on Windows)

```powershell
winget install JRSoftware.InnoSetup        # once
.\tools\installer\windows\build.ps1
```

This builds the engine (`cargo build --release -p studio-lx`), the shell (`npm ci`, `npm run tauri -- build
--no-bundle`) and the installer. Output: `dist\QLX-<version>-windows-x64-setup.exe`. `-SkipBuild` reuses existing
release builds. CI builds the same file on every `v*` tag (`.github/workflows/release.yml`).

`license.txt` is a placeholder: have it reviewed before a public release.
