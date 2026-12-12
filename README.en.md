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
  <a href="https://github.com/KHWLGH/Raptim/releases"><img src="https://img.shields.io/github/downloads/KHWLGH/Raptim/total?style=flat-square&labelColor=1E293B&color=006EC8" alt="Downloads" /></a>
  <a href="https://github.com/KHWLGH/Raptim/issues"><img src="https://img.shields.io/github/issues/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0284C7" alt="Issues" /></a>
</p>

<br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/overview-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/overview-light.png" />
  <img src="docs/previews/en/overview-light.png" alt="Raptim English UI Overview" width="100%" />
</picture>

<sub>Main grid, live search overlay, item editor, and settings window (automatically adapts to GitHub Light / Dark theme)</sub>

</div>

## Overview

Raptim brings programs, files, folders, URLs and Windows Store apps together with 42 Windows actions and custom keystrokes. Dock the launcher at an edge or corner, bring it back with a hotkey or a hover, and find items by name, alias or Pinyin.

Each system action has its own built-in icon. Choose a custom icon per item or reset it to the default. To configure `Win+D`, select the `Win` button and type `D` without pressing the system shortcut. Select only `Win` and leave the key field empty for a Start menu shortcut.

Built natively with **Rust**, **Slint**, and embedded **SQLite**, Raptim requires no WebView or external runtime and never performs background whole-disk indexing. Settings, groups, entries and cached icons stay local. Raptim uses the network to fetch or refresh website icons and when you manually check for updates.

> [!NOTE]
> Ships with built-in **English** and **Simplified Chinese (`简体中文`)** UI and docs (auto-matching Windows UI language with live switching in **Settings → General**), plus live **`80%–150%` fine-grained UI size scaling** (`5%` steps, also accessible via `Ctrl+=` / `Ctrl+-` / `Ctrl+0` in Main and Settings windows).

## Core Features

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>🗂️ Groups &amp; Flexible Views</strong><br />
      <sub><code>GRID · LIST · COMPACT</code></sub><br /><br />
      Organize items in groups and categories with drag-and-drop reordering and cross-group moves. Choose from three grid sizes, a standard list or a compact list. In waterfall view, the current category heading and item count stay at the top of the item area as you scroll.
    </td>
    <td width="50%" valign="top">
      <strong>🔍 Instant Search &amp; Full Keyboard Flow</strong><br />
      <sub><code>PINYIN · KEYBOARD</code></sub><br /><br />
      Search names, aliases and notes using multiple keywords, Chinese Pinyin or initials. Results highlight name matches and show matching aliases and notes. An empty search shows recent items from this session.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>📥 Easy Import &amp; Batch Maintenance</strong><br />
      <sub><code>DRAG-DROP · BATCH</code></sub><br /><br />
      Drop files and URLs or scan installed apps. Ctrl-click or Shift-click to select across categories, review hidden selections and undo removals within 8 seconds. Audit broken targets, relocate items and convert paths in bulk.
    </td>
    <td width="50%" valign="top">
      <strong>📌 Edge Auto-Hide &amp; Flexible Summon</strong><br />
      <sub><code>EDGE DOCK · HOTKEY</code></sub><br /><br />
      Drag the launcher to the left, right or top edge, or any corner of the work area. Move away to let it slide out of view and hover at its dock to reveal it. You can also use the global hotkey (<code>Ctrl+Alt+Space</code> by default), middle-click, or tray.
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
      Stores everything in <code>raptim.db</code> beside the executable or under <code>--data-dir</code>, supports online SQLite backup and restore, Light/Dark themes, live bilingual switching, and <code>80%–150%</code> fine-grained UI scaling.
    </td>
  </tr>
</table>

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
      <strong>Add &amp; Edit Items</strong><br />
      <sub>Target and launch fields adapt to the item type. Aliases and notes stay expanded.</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/editor-program.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/editor-program.png" />
        <img src="docs/previews/en/light/editor-program.png" alt="Item editor window" width="360" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>Settings · Window</strong><br />
      <sub>Global hotkey, middle-click gestures, and summon position</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/settings-summon.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/settings-summon.png" />
        <img src="docs/previews/en/light/settings-summon.png" alt="Summon settings" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Settings · DND</strong><br />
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
<summary>View More UI Screenshots (System Actions, Keystrokes, Lists, Waterfall View, Batch Actions &amp; Settings)</summary>

<table>
  <tr>
    <td width="50%" align="center">
      <strong>System Action · Built-in Icons</strong><br />
      <sub>Use the selected action's icon or choose a custom one</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/editor-system-action.png" />
        <img src="docs/previews/en/light/editor-system-action.png" alt="System Action editor" width="360" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Keystroke · Modifiers and Key</strong><br />
      <sub>Select Win alone, or enter D for Win+D</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/editor-keystroke.png" />
        <img src="docs/previews/en/light/editor-keystroke.png" alt="Win selected with D as the primary key" width="360" />
      </picture>
    </td>
  </tr>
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
      <strong>Settings · Data &amp; About</strong><br />
      <sub>Data folder, SQLite backup and restore, version, update checks and licensing</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/settings-about.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/settings-about.png" />
        <img src="docs/previews/en/light/settings-about.png" alt="Data &amp; About settings" width="420" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>Settings · Edge Auto-Hide</strong><br />
      <sub>Edge strip width, reveal and collapse delays, and window behavior</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/settings-edge.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/settings-edge.png" />
        <img src="docs/previews/en/light/settings-edge.png" alt="Edge auto-hide settings" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Main Window · Waterfall View</strong><br />
      <sub>Hide the sidebar to browse, collapse and organize categories on one page</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-waterfall.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-waterfall.png" />
        <img src="docs/previews/en/light/main-waterfall.png" alt="Waterfall view" width="320" />
      </picture>
    </td>
  </tr>
</table>

</details>

> [!TIP]
> To render all 26 UI scenes locally, including waterfall sections, system actions, adding and editing keystrokes and the compact settings pages, run `powershell -File scripts/preview.ps1 -Preset all -Lang en`. See [Headless UI Preview Generator](docs/en/DEVELOPMENT.md#headless-ui-preview-generator).

## Performance & Lightweight Benchmarks

Binary size is measured from the `0.2.0` Windows x64 release build. Startup, memory and search figures are from earlier measurements on a **300-item** dataset and were not remeasured for this release.

<table width="100%">
  <tr>
    <td width="25%" align="center">
      <h3>12.46 MiB</h3>
      <sub>Single EXE · Zero WebView</sub>
    </td>
    <td width="25%" align="center">
      <h3>138.8 ms</h3>
      <sub>Cold Start to First Frame</sub>
    </td>
    <td width="25%" align="center">
      <h3>17.2 MB</h3>
      <sub>Idle Private RAM · ~5.8 MiB Silent</sub>
    </td>
    <td width="25%" align="center">
      <h3>0.015 ms</h3>
      <sub>300-Item Pinyin Query</sub>
    </td>
  </tr>
</table>

| Metric | Measured Baseline | Key Mechanism |
| --- | ---: | --- |
| Release binary size | **12.46 MiB** | `opt-level = "z"` + `lto = "fat"` + `strip = true` + Slint component deduplication & SQLite trimming |
| Cold start to first frame | **138.8 ms** | Metadata-only startup; decodes visible viewport icons only (300 items / 2.98 MB real icons) |
| Idle Private memory | **17.2 MB** | CPU software renderer (zero resident GPU textures) + hidden cache shrink (~5.8 MiB on 300-item `--silent`) |
| Refresh all 300 entries | **0.27 ms** | `PRAGMA data_version` covering-index fast path; skips icon BLOBs and diffs item signatures |
| 300-item Pinyin query | **0.015 ms** | Lazy single-allocation NUL-arena tone-less index with `u64` fingerprint reuse (15.3 µs avg across 6 queries) |
| Idle polling / Always-on-top slide writes | **0 polls / 0 writes** | Zero polling while hidden & normal; zero window frame/style writes during always-on-top slide |

```mermaid
xychart-beta
    title "Core Path Latency Reduction (300 items / 7.34 MiB icons, %)"
    x-axis ["First Frame", "Full Table Read", "Startup DB", "List Refresh", "300-Entry Seed"]
    y-axis "Reduction (%)" 0 --> 100
    bar [45.2, 85.2, 87.9, 97.3, 99.0]
```

> Full before/after comparisons (including the 7.34 MiB synthetic icon fixture), icon pipeline budgeting, and tested/rejected optimizations are documented in [Performance & Boundaries](docs/en/PERFORMANCE.md).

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

## Quick Start

### Download Pre-built Binary

Download `Raptim-0.2.0-windows-x64.zip` and `SHA256SUMS.txt` from the same [GitHub release](https://github.com/KHWLGH/Raptim/releases). Run `Get-FileHash .\Raptim-0.2.0-windows-x64.zip -Algorithm SHA256` in the download folder. Compare the hash with the entry for that filename, ignoring case. If they match, extract the ZIP and run `raptim.exe`. By default, Raptim stores its data in `raptim.db` next to the executable.

Before upgrading from 0.1.6, back up your database and exit Raptim before replacing `raptim.exe`. Older builds do not recognize the new item types and settings fields. Use the pre-upgrade backup to roll back.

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
> Use **Settings → Data & About → Back up** to save a standalone `.db` snapshot while Raptim is running, including databases over 32 MiB. **Restore** also accepts legacy JSON v2 files. See [Usage Guide](docs/en/USAGE.md#backups-exportrestore-and-troubleshooting).

## Documentation

| Document | Contents |
| --- | --- |
| [Usage Guide](docs/en/USAGE.md) | CLI flags, daily interactions, shortcuts, all settings, database backups, legacy JSON restore, and troubleshooting |
| [Architecture](docs/en/ARCHITECTURE.md) | Module layout, threading & events, SQLite schema, `dup_key` deduplication, policy state machine, and Win32/DWM boundaries |
| [Development & Build](docs/en/DEVELOPMENT.md) | Environment setup, Cargo/SQLite build config, headless verification gate, preview generator, tests, and changelog workflow |
| [Performance & Boundaries](docs/en/PERFORMANCE.md) | Storage and startup benchmarks, icon cache budget, edge frame-write findings, and rejected optimizations |
| [Changelog](CHANGELOG.md) | Release index (`zh-CN` & `en-US`; latest [0.2.0](changelog/0.2.0/en-US.md)) |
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

## License & Repository

Copyright (C) 2026 KHWLGH

Released under the **GNU General Public License v3.0 (`GPL-3.0-only`)**. See [LICENSE](LICENSE) for full terms. This software is provided as-is without any warranty.

Slint 1.18.0 uses the `GPL-3.0-only` license path (with the official `AboutSlint` component displayed in **Settings → Data & About**), and all remaining dependencies use permissive licenses compatible with `GPL-3.0-only`. The bundled `ui/icons/rust.svg` logo is licensed under CC BY 4.0. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for the complete inventory.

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

<br />

<div align="center">

[![Last commit](https://img.shields.io/github/last-commit/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0D9488)](https://github.com/KHWLGH/Raptim/commits/main)
[![Repo size](https://img.shields.io/github/repo-size/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=475569)](https://github.com/KHWLGH/Raptim)
[![Top language](https://img.shields.io/github/languages/top/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=CE422B)](https://github.com/KHWLGH/Raptim)

</div>
