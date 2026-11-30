# CleverGit 2.2 Packaging & Installers

This directory contains native packaging scripts and installer recipes for **CleverGit 2.2 — Obsidian Studio** (`clevergit` binary) across Linux (`deb` and `appimage`), `macos` (`.app` bundle / `.dmg`), and `windows` (portable `.zip` + Inno Setup `.exe`).

All output artifacts default to `target/packaging/<platform>/` so the repository working tree stays clean.

---

## Scope & Exclusions

By design, these packaging recipes cover only standard standalone desktop distribution:

- **Included:** Linux `.deb`, Linux `.AppImage`, macOS `.app` / `.dmg`, and Windows portable `.zip` + Inno Setup 6 `.exe`.
- **Excluded (out of scope):**
  - No Flatpak manifest or build recipe.
  - No Apple Developer `codesign` or notarization (`notarytool` / `stapler`) steps; the macOS recipe builds an unsigned local bundle.
  - No Windows Explorer or macOS Finder native shell extensions.

---

## 1. Linux `.deb` (`deb`)

- **Files:** `packaging/linux/build-deb.sh`, `packaging/linux/deb-control.in`, `packaging/linux/clevergit.desktop`
- **Prerequisites:** `cargo`, `dpkg-deb`, and optionally `desktop-file-validate` (`desktop-file-utils`).
- **Build command:**
  ```bash
  packaging/linux/build-deb.sh
  ```
- **Useful flags:**
  - `--version <ver>` (default `2.2.0`)
  - `--arch <deb-arch>` (default `dpkg --print-architecture` or `amd64`)
  - `--bin <path>` (package a prebuilt `clevergit` binary instead of running `cargo build --release`)
  - `--skip-build` (use existing `target/release/clevergit`)
  - `--stage-only` (populate staged directory without invoking `dpkg-deb`)
  - `--out-dir <dir>` (default `target/packaging/deb`)
- **Output:** `target/packaging/deb/clevergit_<version>_<arch>.deb`

---

## 2. Linux `.AppImage` (`appimage`)

- **Files:** `packaging/linux/build-appimage.sh`, `packaging/linux/AppRun`, `packaging/linux/clevergit.desktop`
- **Prerequisites:** `cargo`, `appimagetool` (or set `APPIMAGETOOL=/path/to/appimagetool`).
- **Build command:**
  ```bash
  packaging/linux/build-appimage.sh
  ```
- **Useful flags:**
  - `--version <ver>` (default `2.2.0`)
  - `--arch <arch>` (default `uname -m`)
  - `--bin <path>` / `--skip-build`
  - `--stage-only` (create staged `CleverGit.AppDir` without running `appimagetool`)
  - `--out-dir <dir>` (default `target/packaging/appimage`)
- **Output:** `target/packaging/appimage/CleverGit-<version>-<arch>.AppImage` (or `CleverGit.AppDir` with `--stage-only`)

---

## 3. macOS `.app` & `.dmg` (`macos`)

- **Files:** `packaging/macos/build-dmg.sh`, `packaging/macos/Info.plist`
- **Prerequisites:** `cargo` and macOS `hdiutil` (plus `sips` / `iconutil` for `.icns` generation; optional `create-dmg`).
- **Build command:**
  ```bash
  packaging/macos/build-dmg.sh
  ```
- **Useful flags:**
  - `--version <ver>` (default `2.2.0`)
  - `--arch <arch>` (default `uname -m`)
  - `--bin <path>` / `--skip-build`
  - `--stage-only` (assemble `CleverGit.app` only; works on Linux/macOS for bundle layout checks)
  - `--out-dir <dir>` (default `target/packaging/macos`)
- **Output:** `target/packaging/macos/CleverGit-<version>-<arch>.dmg` (unsigned bundle; no Apple notarization)

---

## 4. Windows Installer & Portable ZIP (`windows`)

- **Files:** `packaging/windows/build-installer.ps1`, `packaging/windows/clevergit.iss`
- **Prerequisites:** PowerShell 5.1+, `cargo` (`x86_64-pc-windows-msvc`), and Inno Setup 6 (`ISCC.exe`) for the `.exe` setup wizard. Optional `magick` (ImageMagick) for multi-size `.ico` generation (falls back to a valid PNG-wrapped `.ico`).
- **Build commands:**
  ```powershell
  # Build portable ZIP + Inno Setup installer
  .\packaging\windows\build-installer.ps1

  # Build portable ZIP only (without Inno Setup)
  .\packaging\windows\build-installer.ps1 -PortableOnly
  ```
- **Useful parameters:** `-Version`, `-Target`, `-BinaryPath`, `-OutDir`, `-SkipBuild`, `-PortableOnly`, `-Help`.
- **Output:**
  - `target\packaging\windows\CleverGit-<version>-windows-x64-portable.zip`
  - `target\packaging\windows\CleverGit-<version>-Setup-x64.exe`

---

## Static Validation Checks

```bash
for s in packaging/linux/build-deb.sh packaging/linux/build-appimage.sh packaging/linux/AppRun packaging/macos/build-dmg.sh; do
  test -x "$s" && bash -n "$s"
done
desktop-file-validate packaging/linux/clevergit.desktop
python3 -c "import plistlib; plistlib.load(open('packaging/macos/Info.plist', 'rb'))"
```
