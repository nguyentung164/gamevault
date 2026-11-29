# GameVault

Fast multi-drive PC Game Library Manager & Multi-Site Update Tracker built with **Rust** and **GPUI** (`gpui-kit`).

## Features

- **Fast Multi-Drive Scanner**: Parallel folder scanning across multiple drives/directories with automatic version detection (PE metadata, folder/file heuristics) and disk usage calculation.
- **Multi-Site Update Tracking**: Track latest versions across custom game download sites, inspect release feeds, extract/verify download links, and check Steam news / PCGamingWiki info.
- **Rich Library Views**: Grid, List, and customizable 18-column Data Table (resizable columns, column picker presets, sorting, grouping by drive, context menus) plus Dashboard & Disk Analytics.
- **Game Utilities**: Launch games directly, Vietnamese patch (Việt hóa) lookup, Save Manager, Move Game between drives, Cleaner, Steam cover art sync, themes, and system tray support.
- **Local-First Storage**: Saves library data locally in `%LOCALAPPDATA%\GameVault\library.json`.

## Build & Run (Windows)

### Prerequisites
- Rust stable toolchain (`x86_64-pc-windows-msvc`)

### Development
```powershell
.\run.ps1
```

### Standalone Release Build (`.exe`)
```powershell
.\build-release.ps1
```
Outputs the optimized standalone binary (no console window) to `dist\GameVault.exe`.

Optional flags:
```powershell
.\build-release.ps1 -CreateDesktopShortcut -Launch
```

### Run Tests
```powershell
cargo test
```

### Publish a New Release (In-App Auto-Update)
GameVault automatically checks [GitHub Releases](https://github.com/nguyentung164/gamevault/releases) for newer versions and lets users download, verify SHA-256, replace `GameVault.exe`, and relaunch in one click.

To publish a new release via GitHub Actions (`.github/workflows/release.yml`):
```powershell
git tag v0.2.0
git push origin v0.2.0
```
The workflow automatically syncs `Cargo.toml` version to the tag, runs `cargo test`, builds the optimized Windows binary, generates `GameVault.exe.sha256` & `GameVault-windows-x64.zip`, and creates the GitHub Release with auto-generated release notes.
