<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-en-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/banner-en-light.svg" />
  <img src="docs/assets/banner-en-light.svg" width="100%" alt="Raptim — Edge-docked · Instant summon · Native Windows launcher" />
</picture>

<p>
  <a href="README.md">简体中文</a> · <strong>English</strong>
</p>

<p>
  <a href="#ui-previews">UI Previews</a> ·
  <a href="#core-features">Core Features</a> ·
  <a href="#performance--lightweight-benchmarks">Benchmarks</a> ·
  <a href="#tech-stack--architecture">Architecture</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="#documentation">Documentation</a>
</p>

<p>
  <a href="https://github.com/KHWLGH/Raptim/releases"><img src="https://img.shields.io/github/v/release/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=006EC8" alt="Release" /></a>
  <a href="#quick-start"><img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20x64-0078D4?style=flat-square&labelColor=1E293B&logo=windows11&logoColor=white" alt="Platform" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0--only-334155?style=flat-square&labelColor=1E293B" alt="License" /></a>
  <a href="https://github.com/KHWLGH/Raptim/stargazers"><img src="https://img.shields.io/github/stars/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0284C7" alt="Stars" /></a>
</p>

<br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/overview-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/overview-light.png" />
  <img src="docs/previews/en/overview-light.png" alt="Raptim English UI Overview" width="100%" />
</picture>

<sub>Main grid, live search overlay, item editor, and settings window (automatically adapts to GitHub Light / Dark theme)</sub>

</div>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## Overview

Raptim gathers your frequently used programs, files, folders, URLs, and installed Windows Store apps into a single compact launcher. It docks cleanly to a screen edge and hides out of the way until summoned by a global hotkey or a hover at the edge, then lets you launch anything by name, alias, or Pinyin.

Built natively with **Rust**, **Slint**, and embedded **SQLite**, Raptim requires no WebView or external runtime and never performs background whole-disk indexing. All settings, groups, entries, and cached icons live offline in a local database directory; the only network requests happen when you add or refresh a web URL icon (or click external links in About).

> [!NOTE]
> Ships with built-in **English** and **Simplified Chinese (`简体中文`)** UI and docs (auto-matching Windows UI language with live switching in **Settings → General**), plus live **`90%–150%` UI size scaling** (also accessible via `Ctrl+=` / `Ctrl+-` / `Ctrl+0`).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## Core Features

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>🗂️ Groups &amp; Flexible Views</strong><br />
      <sub><code>GRID · LIST · COMPACT</code></sub><br /><br />
      Two-level groups and categories with drag-and-drop reordering and cross-group moves, supporting Small/Medium/Large icon grids, a two-line standard list, and a single-line compact list.
    </td>
    <td width="50%" valign="top">
      <strong>🔍 Instant Search &amp; Full Keyboard Flow</strong><br />
      <sub><code>PINYIN · KEYBOARD</code></sub><br /><br />
      Filters names, aliases, and notes with multi-keyword matching and Chinese Pinyin / initials; supports optional type-to-search, IME composition protection, and end-to-end keyboard navigation.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>📥 Easy Import &amp; Batch Maintenance</strong><br />
      <sub><code>DRAG-DROP · BATCH</code></sub><br /><br />
      Drag and drop local files or browser URLs, scan Start Menu and Store apps, bulk move/copy/delete items, audit broken targets with in-place relocation, and batch-convert paths between relative and absolute.
    </td>
    <td width="50%" valign="top">
      <strong>📌 Edge Auto-Hide &amp; Flexible Summon</strong><br />
      <sub><code>EDGE DOCK · HOTKEY</code></sub><br /><br />
      Dock to left, right, or top screen edges with configurable 1–12 px visible strip, critically damped slide animation, hide-on-focus-loss, always-on-top, system tray, and global hotkey (<code>Ctrl+Alt+Space</code> default).
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>🎮 Game Do Not Disturb (DND)</strong><br />
      <sub><code>FULLSCREEN DND</code></sub><br /><br />
      Automatically detects fullscreen geometry and <code>SHQueryUserNotificationState</code> plus up to 100 strict protected executables to block accidental popups while gaming, with an instant session bypass toggle.
    </td>
    <td width="50%" valign="top">
      <strong>💾 Portable Storage &amp; Display Customization</strong><br />
      <sub><code>SQLITE WAL · UI SCALE · I18N</code></sub><br /><br />
      Stores everything in <code>raptim.db</code> beside the executable or under <code>--data-dir</code>, supports validated JSON export/restore, Light/Dark themes, live bilingual switching, and <code>90%–150%</code> global UI scaling.
    </td>
  </tr>
</table>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## UI Previews

<table>
  <tr>
    <td width="50%" align="center">
      <strong>Main Window · Grid View</strong><br />
      <sub>Top group tabs, category sidebar, and multi-column icon grid</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-grid.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-grid.png" />
        <img src="docs/previews/en/light/main-grid.png" alt="Main window grid view" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Main Window · Live Search</strong><br />
      <sub>All / Group / Category scopes with multi-keyword and Pinyin matching</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-search.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-search.png" />
        <img src="docs/previews/en/light/main-search.png" alt="Main window live search" width="320" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>Scan &amp; Import Installed Apps</strong><br />
      <sub>Background scan of Start Menu and Store/UWP apps with batch import</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-discover.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-discover.png" />
        <img src="docs/previews/en/light/main-discover.png" alt="Scan and import installed apps" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Item Editor</strong><br />
      <sub>Programs, files, folders, URLs, shortcuts, and App AUMIDs</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/editor-program.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/editor-program.png" />
        <img src="docs/previews/en/light/editor-program.png" alt="Item editor window" width="360" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>Settings · Summon &amp; Hide</strong><br />
      <sub>Global hotkey recorder, edge auto-hide, strip width, and always on top</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/settings-summon.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/settings-summon.png" />
        <img src="docs/previews/en/light/settings-summon.png" alt="Settings Summon and Hide" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Settings · Game DND Protection</strong><br />
      <sub>Fullscreen protection, session bypass, and strict protected app list</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/settings-protection.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/settings-protection.png" />
        <img src="docs/previews/en/light/settings-protection.png" alt="Settings Game DND" width="420" />
      </picture>
    </td>
  </tr>
</table>

<details>
<summary>View More UI Screenshots (List &amp; Compact List, Batch Actions, Broken Check &amp; Settings)</summary>

<table>
  <tr>
    <td width="50%" align="center">
      <strong>Main Window · Standard List</strong><br />
      <sub>Two-line list showing remarks first, falling back to target path when notes are empty</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-list.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-list.png" />
        <img src="docs/previews/en/light/main-list.png" alt="Main window standard list view" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Main Window · Compact List</strong><br />
      <sub>Tight single-line list showing icon and name for high density</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-list-compact.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-list-compact.png" />
        <img src="docs/previews/en/light/main-list-compact.png" alt="Main window compact list view" width="320" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>Batch Multi-Select</strong><br />
      <sub>Select multiple items to move, copy, or delete from the floating action bar</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-batch.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-batch.png" />
        <img src="docs/previews/en/light/main-batch.png" alt="Batch multi-select" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Broken Item Check</strong><br />
      <sub>Offline scan for missing files, folders, and uninstalled apps with quick relocate or remove</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-broken.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-broken.png" />
        <img src="docs/previews/en/light/main-broken.png" alt="Broken item check" width="320" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>Settings · General</strong><br />
      <sub>Theme, bilingual language, UI size scaling, autostart, click mode, and hover-to-switch</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/settings-general.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/settings-general.png" />
        <img src="docs/previews/en/light/settings-general.png" alt="Settings General" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Settings · About</strong><br />
      <sub>Version info, one-click diagnostics copy, GPLv3 license, and third-party attributions</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/settings-about.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/settings-about.png" />
        <img src="docs/previews/en/light/settings-about.png" alt="Settings About" width="420" />
      </picture>
    </td>
  </tr>
</table>

</details>

> [!TIP]
> To render all 22 UI scenes locally, including the compact list, run `powershell -File scripts/preview.ps1 -Preset all -Lang en`. See [Headless UI Preview Generator](docs/en/DEVELOPMENT.md#headless-ui-preview-generator).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## Performance & Lightweight Benchmarks

With dedicated `icon BLOB` storage, viewport on-demand icon decoding (24 MiB LRU cache), lazy search indexing, and LTO size-optimized builds, Raptim maintains low latency and minimal idle footprint on a **300-item** dataset:

<table width="100%">
  <tr>
    <td width="25%" align="center">
      <h3>12.07 MiB</h3>
      <sub>Single EXE · Zero WebView</sub>
    </td>
    <td width="25%" align="center">
      <h3>138.8 ms</h3>
      <sub>Cold Start to First Frame</sub>
    </td>
    <td width="25%" align="center">
      <h3>17.2 MB</h3>
      <sub>Idle Private RAM · Zero VRAM</sub>
    </td>
    <td width="25%" align="center">
      <h3>0.052 ms</h3>
      <sub>300-Item Pinyin Query</sub>
    </td>
  </tr>
</table>

| Metric | Measured Baseline | Key Mechanism |
| --- | ---: | --- |
| Release binary size | **12.07 MiB** | `opt-level = "z"` + `lto = "fat"` + `strip = true` + SQLite module trimming |
| Cold start to first frame | **138.8 ms** | Metadata-only startup; decodes visible viewport icons only (300 items / 2.98 MB real icons) |
| Idle Private memory | **17.2 MB** | CPU software renderer (zero resident GPU textures/shaders) + cache shrink when hidden |
| Refresh all 300 entries | **0.57 ms** | Skips reading icon BLOBs; diff-checks item signatures before updating Slint models |
| 300-item Pinyin query | **0.052 ms** | Lazy tone-less index built on first non-empty search with `u64` fingerprint reuse |
| Idle polling / Always-on-top slide writes | **0 polls / 0 writes** | Zero polling while hidden & normal; zero window frame/style writes during always-on-top slide |

```mermaid
xychart-beta
    title "Core Path Latency Reduction (300 items / 7.34 MiB icons, %)"
    x-axis ["First Frame", "Full Table Read", "Startup DB", "List Refresh", "300-Entry Seed"]
    y-axis "Reduction (%)" 0 --> 100
    bar [45.2, 85.2, 87.9, 97.3, 99.0]
```

> Full before/after comparisons (including the 7.34 MiB synthetic icon fixture), icon pipeline budgeting, and tested/rejected optimizations are documented in [Performance & Boundaries](docs/en/PERFORMANCE.md).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## Tech Stack & Architecture

<div align="center">

[![Rust](https://img.shields.io/badge/Rust-1.92%2B%20%7C%20Ed.%202024-CE422B?style=for-the-badge&labelColor=1E293B&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Slint](https://img.shields.io/badge/UI-Slint%201.18%20Fluent-2379F4?style=for-the-badge&labelColor=1E293B)](https://slint.dev/)
[![SQLite](https://img.shields.io/badge/Storage-SQLite%20WAL-005EB0?style=for-the-badge&labelColor=1E293B&logo=sqlite&logoColor=white)](docs/en/ARCHITECTURE.md#data-storage--compatibility-boundaries)
[![Native](https://img.shields.io/badge/Native-Win32%20No%20WebView-334155?style=for-the-badge&labelColor=1E293B)](docs/en/ARCHITECTURE.md)
[![Portable](https://img.shields.io/badge/Mode-Offline--First-0D9488?style=for-the-badge&labelColor=1E293B)](docs/en/USAGE.md#getting-started-and-cli-flags)

</div>

```mermaid
flowchart LR
  TRIG["Global Hotkey · Edge Hover · Tray"] -->|"NativeSignal + ticket"| GATE{"DisplayPolicy<br/>Game DND Gate"}
  GATE -->|"Normal / Bypass"| UI["Slint 1.18 Software UI<br/>Grid & Pinyin Search"]
  GATE -.->|"Fullscreen / Strict Block"| LOG["protection-log.csv<br/>(redacted paths)"]
  UI -->|"Launch / OLE Drop"| WIN["Win32 Shell & Extraction<br/>(background workers)"]
  UI <-->|"Lazy Meta / Viewport Icons"| DB[("raptim.db<br/>SQLite WAL Store")]
```

| Layer | Choice | Rationale |
| --- | --- | --- |
| Language & build | Rust 1.92+ (Edition 2024) | Native release builds enable `opt-level = "z"`, `lto = "fat"`, and `strip = true` for a compact single `.exe`. |
| UI & renderer | Slint 1.18.0 (Fluent style, `winit` backend, software renderer) | `.slint` templates compile directly to native code without WebView/Electron browser overhead; CPU software rendering avoids holding GPU shaders/VRAM resident while idling in the background. |
| Local storage | `rusqlite` (embedded SQLite, WAL mode) | Single-file database holds all configuration, collections, and icons without external services; `.cargo/config.toml` trims unused FTS/RTree/JSON1 SQLite modules to keep binary size down. |
| Windows integration | `windows` 0.62 | Direct Win32 Shell, DWM, OLE drag-and-drop, global hotkeys, system tray, native dialogs, clipboard, and WinHTTP calls. |
| Minimal features | `image`, `pinyin`, etc. | Only required crate features are enabled (e.g., PNG/JPEG/ICO for `image`, tone-less dictionary for `pinyin`), with heavy extraction work offloaded to worker threads. |

For module layout, threading model, and Win32/DWM boundaries, see [Architecture](docs/en/ARCHITECTURE.md).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## Quick Start

### Download Pre-built Binary

Download the latest release from [GitHub Releases](https://github.com/KHWLGH/Raptim/releases) and run the portable `raptim.exe` directly — all configuration and icons are stored beside it in `raptim.db`.

### Build from Source

**Prerequisites:** Windows 10 / 11 (x64) · Rust 1.92+ (Edition 2024) · Visual Studio C++ Build Tools & Windows SDK (including `rc.exe`)

```powershell
cargo run --release --locked
```

The compiled executable is placed at `target/release/raptim.exe`. Supported launch flags:

```powershell
# Portable mode (same as default: reads and writes in the executable directory)
.\target\release\raptim.exe --portable

# Isolated data directory (ideal for testing, development, or multiple profiles)
.\target\release\raptim.exe --data-dir C:\Temp\RaptimTrial

# Silent startup (collapses to screen edge if docked, otherwise stays hidden in tray)
.\target\release\raptim.exe --silent
```

> [!IMPORTANT]
> **Backup tip**: Raptim does not maintain automatic internal database backups. Before backing up or replacing data, exit Raptim cleanly and copy the entire data directory (including `raptim.db`, `raptim.db-wal`, and `raptim.db-shm`). See [Usage Guide](docs/en/USAGE.md#backups-exportrestore-and-troubleshooting).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## Documentation

| Document | Contents |
| --- | --- |
| [Usage Guide](docs/en/USAGE.md) | CLI flags, daily interactions, shortcuts, all settings, JSON export/restore, and troubleshooting |
| [Architecture](docs/en/ARCHITECTURE.md) | Module layout, threading & events, SQLite schema, `dup_key` deduplication, policy state machine, and Win32/DWM boundaries |
| [Development & Build](docs/en/DEVELOPMENT.md) | Environment setup, Cargo/SQLite build config, headless verification gate, preview generator, tests, and changelog workflow |
| [Performance & Boundaries](docs/en/PERFORMANCE.md) | Storage and startup benchmarks, icon cache budget, edge frame-write findings, and rejected optimizations |
| [Changelog](CHANGELOG.md) | Release index (`zh-CN` & `en-US`; latest [0.1.2](changelog/0.1.2/en-US.md)) |
| [License (GPL-3.0-only)](LICENSE) · [Third-Party Notices](THIRD_PARTY_NOTICES.md) | Full GNU GPLv3 text, direct dependency license review, and asset attribution |

<details>
<summary>Development &amp; Headless Verification Gate</summary>

Run the headless verification gate to check formatting, Clippy, unit tests, and the release build without popping up any windows:

```powershell
powershell -File scripts/verify.ps1           # fmt + clippy (-D warnings) + debug unit tests + release build
powershell -File scripts/verify.ps1 -Release  # runs clippy and unit tests in release profile
```

See [Development & Build](docs/en/DEVELOPMENT.md#quality-checks-and-verification-gate) for custom `-TargetDir` and `-Jobs` options.

</details>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

## License & Repository

Copyright (C) 2026 KHWLGH

Released under the **GNU General Public License v3.0 (`GPL-3.0-only`)**. See [LICENSE](LICENSE) for full terms. This software is provided as-is without any warranty.

Slint 1.18.0 uses the `GPL-3.0-only` license path (with the official `AboutSlint` component displayed in **Settings → About**), and all remaining dependencies use permissive licenses compatible with `GPL-3.0-only`. The bundled `ui/icons/rust.svg` logo is licensed under CC BY 4.0. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for the complete inventory.

### Star History

<div align="center">
  <a href="https://www.star-history.com/#KHWLGH/Raptim&Date">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=KHWLGH/Raptim&type=Date&theme=dark" />
      <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=KHWLGH/Raptim&type=Date" />
      <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=KHWLGH/Raptim&type=Date" width="100%" />
    </picture>
  </a>
</div>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/divider-light.svg" />
    <img src="docs/assets/divider-light.svg" width="100%" alt="" />
  </picture>
</p>

<div align="center">

[![Downloads](https://img.shields.io/github/downloads/KHWLGH/Raptim/total?style=flat-square&labelColor=1E293B&color=006EC8)](https://github.com/KHWLGH/Raptim/releases)
[![Issues](https://img.shields.io/github/issues/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0284C7)](https://github.com/KHWLGH/Raptim/issues)
[![Last commit](https://img.shields.io/github/last-commit/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0D9488)](https://github.com/KHWLGH/Raptim/commits/main)
[![Repo size](https://img.shields.io/github/repo-size/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=475569)](https://github.com/KHWLGH/Raptim)
[![Top language](https://img.shields.io/github/languages/top/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=CE422B)](https://github.com/KHWLGH/Raptim)

<p>
  <a href="https://github.com/KHWLGH/Raptim/issues">Report Issues or Suggestions</a> ·
  <a href="https://github.com/KHWLGH/Raptim/releases">Releases</a> ·
  <a href="https://slint.dev/">Slint</a> ·
  <a href="https://www.rust-lang.org/">Rust</a> ·
  <a href="#">Back to Top ↑</a>
</p>

</div>
