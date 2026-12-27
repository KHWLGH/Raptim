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
  <a href="#documentation">Documentation</a> ·
  <a href="#community">Community</a>
</p>

<p>
  <a href="https://github.com/KHWLGH/Raptim/releases"><img src="https://img.shields.io/github/v/release/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=006EC8" alt="Release" /></a>
  <a href="#quick-start"><img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20x64-0078D4?style=flat-square&labelColor=1E293B&logo=windows11&logoColor=white" alt="Platform" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-334155?style=flat-square&labelColor=1E293B" alt="License" /></a>
  <a href="https://github.com/KHWLGH/Raptim/stargazers"><img src="https://img.shields.io/github/stars/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0284C7" alt="Stars" /></a>
  <a href="https://github.com/KHWLGH/Raptim/releases"><img src="https://img.shields.io/github/downloads/KHWLGH/Raptim/total?style=flat-square&labelColor=1E293B&color=006EC8" alt="Downloads" /></a>
  <a href="https://github.com/KHWLGH/Raptim/issues"><img src="https://img.shields.io/github/issues/KHWLGH/Raptim?style=flat-square&labelColor=1E293B&color=0284C7" alt="Issues" /></a>
  <a href="https://linux.do/"><img src="https://img.shields.io/badge/LINUX%20DO-Community-0F172A?style=flat-square&labelColor=1E293B&logo=linux&logoColor=white" alt="LINUX DO Community" /></a>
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

Raptim brings programs, files, folders, websites, app links and Windows Store apps together with 42 Windows actions and custom keystrokes. Dock the launcher at an edge or corner, bring it back with a hotkey or a hover, and find items by name, alias or Pinyin.

Each system action has its own built-in icon. Choose a custom icon per item or reset it to the default. To configure a keystroke, click the keycap box to record, or compose with **Keys** and the `Win/Ctrl/Alt/Shift` toggles (a lone modifier creates standalone `Win`/`Ctrl`/`Alt`/`Shift`) without triggering live system shortcuts.

Built natively with **Rust**, vendored **CPUI 0.4.0** (CPU software renderer), and embedded **SQLite**, Raptim requires no WebView or external runtime and never performs background whole-disk indexing. Settings, groups, entries and cached icons stay local. Raptim uses the network to fetch or refresh website icons and when you manually check for or install updates.

> [!NOTE]
> Ships with built-in **English** and **Simplified Chinese (`简体中文`)** UI and docs (auto-matching Windows UI language with live switching in **Settings → General**), plus live **`80%–150%` fine-grained UI size scaling** (`5%` steps, also accessible via `Ctrl+=` / `Ctrl+-` / `Ctrl+0` in Main and Settings windows).

## Core Features

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>🗂️ Groups, Linked Folders &amp; Flexible Views</strong><br />
      <sub><code>GRID · LIST · LINKED FOLDER</code></sub><br /><br />
      Organize items in groups and categories with drag-and-drop reordering, cross-group moves, and read-only folder-linked subcategories. Remembers independent views per collection (three grid sizes, tile cards, standard/compact list, or collapsible waterfall) with marquee multi-selection and atomic batch dragging.
    </td>
    <td width="50%" valign="top">
      <strong>🔍 Instant Search &amp; Full Keyboard Flow</strong><br />
      <sub><code>PINYIN · KEYBOARD</code></sub><br /><br />
      Search names, aliases and notes using multiple keywords, Chinese Pinyin or initials. Results highlight name matches and show matching aliases and notes. Press Enter to open the top match. In an empty search, use the arrow keys to select a recent item. Use Alt+1 through Alt+9 to open a result directly and Ctrl+K to see its actions.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>📥 Easy Import &amp; Batch Maintenance</strong><br />
      <sub><code>DRAG-DROP · BATCH</code></sub><br /><br />
      Drop files on a program to open them, or on a category or blank space to add them. A green outline marks the program, blue marks the destination category, and red marks a read-only category. Drop Steam game shortcuts directly, or press Ctrl+N to edit a single dropped shortcut or pasted link such as <code>steam://run/730</code> before saving with Ctrl+Enter. Scan installed apps or import groups and entries from <strong>Rolan 1.x</strong> or <strong>Maye / Maye Lite</strong>. Ctrl-click or Shift-click to select across categories, review hidden selections and undo removals within 8 seconds. Audit broken targets, relocate items and convert paths in bulk.
    </td>
    <td width="50%" valign="top">
      <strong>📌 Edge Auto-Hide &amp; Flexible Summon</strong><br />
      <sub><code>EDGE DOCK · HOTKEY</code></sub><br /><br />
      Drag the launcher to the left, right or top edge, or any corner of the work area, with optional <strong>Keep docked edge/corner position</strong> on summon. Summon via global hotkey (<code>Ctrl+Alt+Space</code> by default), middle-click, double-clicking blank desktop/taskbar space, edge hover, or tray.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <strong>🎮 Game Do Not Disturb (DND)</strong><br />
      <sub><code>FULLSCREEN DND</code></sub><br /><br />
      Automatically detects fullscreen geometry and <code>SHQueryUserNotificationState</code> plus up to 100 strict protected executables to block accidental popups while gaming, with an instant session bypass toggle.
    </td>
    <td width="50%" valign="top">
      <strong>💾 Portable Storage, Display &amp; Updates</strong><br />
      <sub><code>SQLITE WAL · UI SCALE · I18N · UPDATER</code></sub><br /><br />
      Stores everything in <code>raptim.db</code> beside the executable or under <code>--data-dir</code>, with online SQLite backup and restore, Light/Dark themes, live bilingual switching, <code>80%–150%</code> fine-grained UI scaling, and one-click direct-connection in-place updates from GitHub Releases.
    </td>
  </tr>
</table>

## UI Previews

<table>
  <tr>
    <td width="50%" align="center">
      <strong>Drop Files onto a Program</strong><br />
      <sub>The green outline shows which program will open the files</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-file-drop.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-file-drop.png" />
        <img src="docs/previews/en/light/main-file-drop.png" alt="VS Code highlighted as the drop target" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Add a Steam Game</strong><br />
      <sub>Drop a desktop shortcut or paste a link, then set a search alias</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/editor-app-link.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/editor-app-link.png" />
        <img src="docs/previews/en/light/editor-app-link.png" alt="Steam link and CS2 alias in Add Item" width="420" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>Waterfall View</strong><br />
      <sub>Hide the sidebar to browse, collapse, and organize multiple categories on one page</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-waterfall.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-waterfall.png" />
        <img src="docs/previews/en/light/main-waterfall.png" alt="Waterfall view" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Folder-Linked Subcategories</strong><br />
      <sub>Read-only mirror automatically loading direct subfolders, files, and shortcuts</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-linked-folder.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-linked-folder.png" />
        <img src="docs/previews/en/light/main-linked-folder.png" alt="Folder-linked subcategory" width="320" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>EXE / DLL Icon Library</strong><br />
      <sub>Pick icon resources from the current target, shell32.dll, imageres.dll, or custom binaries</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/editor-icon-picker.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/editor-icon-picker.png" />
        <img src="docs/previews/en/light/editor-icon-picker.png" alt="EXE / DLL icon resource picker" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Game Do Not Disturb</strong><br />
      <sub>Fullscreen detection, session bypass, and strict protected app list to block accidental popups</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/settings-protection.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/settings-protection.png" />
        <img src="docs/previews/en/light/settings-protection.png" alt="Game DND settings" width="420" />
      </picture>
    </td>
  </tr>
</table>

<details>
<summary>View More UI Screenshots (System Actions, Keystrokes, Batch Actions, Delay Sliders &amp; Data Import)</summary>

<table>
  <tr>
    <td width="50%" align="center">
      <strong>System Actions · Built-in Icons</strong><br />
      <sub>42 Windows actions with distinct vector icons and per-item custom icon support</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/editor-system-action.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/editor-system-action.png" />
        <img src="docs/previews/en/light/editor-system-action.png" alt="System Action editor" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Keystrokes · Recorder, Keys &amp; Modifiers</strong><br />
      <sub>Keycap recorder, searchable 107-key picker, and bi-directional modifier toggles</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/editor-keystroke.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/editor-keystroke.png" />
        <img src="docs/previews/en/light/editor-keystroke.png" alt="Keystroke editor" width="420" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>Batch Multi-Select</strong><br />
      <sub>Ctrl / Shift select across categories to move, copy, or remove from the floating bar</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-batch.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-batch.png" />
        <img src="docs/previews/en/light/main-batch.png" alt="Batch multi-select" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Settings · Summon &amp; Edge Auto-Hide</strong><br />
      <sub>Global hotkey, middle-click &amp; desktop/taskbar double-click, summon position, and edge/corner docking</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/settings-summon.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/settings-summon.png" />
        <img src="docs/previews/en/light/settings-summon.png" alt="Summon and window settings" width="420" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>Tile Cards · Multi-Column View</strong><br />
      <sub>Adaptive horizontal cards with left icon, clearer labels, and larger click targets</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-tiles.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-tiles.png" />
        <img src="docs/previews/en/light/main-tiles.png" alt="Tile cards view" width="420" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Centered Wide-Window Search</strong><br />
      <sub>Press Alt+1 through Alt+9 to open a result or Ctrl+K for more actions</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-search-wide.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-search-wide.png" />
        <img src="docs/previews/en/light/main-search-wide.png" alt="Centered wide-window search" width="420" />
      </picture>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center">
      <strong>Import External Data · Rolan / Maye</strong><br />
      <sub>Pure-text card overlay supporting Rolan 1.x and Maye / Maye Lite import with offline icon backfill</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/main-import.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/main-import.png" />
        <img src="docs/previews/en/light/main-import.png" alt="Import external data overlay" width="320" />
      </picture>
    </td>
    <td width="50%" align="center">
      <strong>Settings · Edge Auto-Hide &amp; Delay Sliders</strong><br />
      <sub>Dedicated hover-to-reveal switch paired with sliders, steppers, and click-to-reset values</sub><br /><br />
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/previews/en/dark/settings-edge.png" />
        <source media="(prefers-color-scheme: light)" srcset="docs/previews/en/light/settings-edge.png" />
        <img src="docs/previews/en/light/settings-edge.png" alt="Edge auto-hide and delay slider settings" width="420" />
      </picture>
    </td>
  </tr>
</table>

</details>

> [!TIP]
> Run `powershell -File scripts/preview.ps1 -Preset all -Lang en` to render all 34 scenes offscreen. To preview just the two examples above, add `-Scenes "main-file-drop,editor-app-link"`. See [Headless UI Preview Generator](docs/en/DEVELOPMENT.md#headless-ui-preview-generator).

## Performance & Lightweight Benchmarks

The `0.3.10` binary was built with `scripts/verify.ps1 -Release` on Windows x64 (GNU/Zig). Search, waterfall rendering and link imports were measured with synthetic data during this release cycle. The silent startup, memory and icon figures come from `0.3.9`, and the visible startup baseline from `d2646b9`. See [Performance & Boundaries](docs/en/PERFORMANCE.md).

<table width="100%">
  <tr>
    <td width="25%" align="center">
      <h3>4.93 MiB</h3>
      <sub>0.3.10 EXE · 2.53 MiB ZIP</sub>
    </td>
    <td width="25%" align="center">
      <h3>299 Crates</h3>
      <sub>Cargo.lock Total (down from 562, -46.8%)</sub>
    </td>
    <td width="25%" align="center">
      <h3>2.93 MiB</h3>
      <sub>0.3.9 · --silent Fixture Private RAM (0 ms idle CPU)</sub>
    </td>
    <td width="25%" align="center">
      <h3>5.50–5.67 µs</h3>
      <sub>All-group search per query (300 items)</sub>
    </td>
  </tr>
</table>

| Metric | Measured Baseline | Key Mechanism |
| --- | ---: | --- |
| Release EXE (`0.3.10` · GNU/Zig) | **4.93 MiB** (5,173,760 B) | Up 15.5 KiB from `0.3.9`. Built with size optimization, LTO, stripped symbols and path remapping. |
| Windows x64 ZIP | **2.53 MiB** (2,649,752 B) | Contains `raptim.exe`, `LICENSE` and `THIRD_PARTY_NOTICES.md`. |
| EXE compressed with 7z (`-mx=9`) | **1.85 MiB** (1,940,249 B) | Compression benchmark for the executable alone. See [PE section sizes](docs/en/PERFORMANCE.md#post-cpui-binary-size--dependency-footprint). |
| `Cargo.lock` package count | **299** (was 562) | **-46.8%** (-263 packages; 89 Windows x64 third-party deps); zero `slint`, `parley`, `resvg`, `image`, `png`, `flate2`, `url`, `idna`, `pinyin`, `cpui-icons`, `icu_segmenter*`, `unicode-properties`, `miniz_oxide`, or `adler2` |
| Silent startup & Private RAM (300-item fixture) | **2.93 MiB** (**55.1 ms** `input_idle_ms`) | `--silent` 2,996 KiB (8 threads, 173 handles, **0 ms** 10 s idle CPU, -34.4% vs. Slint 4,570 KiB); historical `d2646b9` visible settled **6.54 MiB** (6,702 KiB, -42.6% vs. 11,668 KiB) |
| 36-icon viewport decode (1,000 items, 48 / 64 px) & meta refresh | **1.01 / 0.95 ms** · **0.253 ms** | WIC + SSE2 translucent unpremul & L1 ring-buffer resampler, 5 s idle decode-worker exit; `entries_meta` uses the `PRAGMA data_version` covering-index fast path |
| All-group search, 300 / 1,000 items | **5.50–5.67 / 20.03–22.63 µs** per query | Four runs measuring sets of six queries. Searches scan the compact index and allocate less for single-word queries. |
| Waterfall rendering, 10,000 items in 50 categories | **0.098–0.102 ms** per offscreen frame | A fixed viewport reuses grid rows and per-category item lists. |
| Parse 500 HTTPS links | **0.652–0.675 ms** | Single-pass parsing. Adding an existing link to a 1,000-item library takes **8.2–9.7 µs** using the category index. |
| Idle expanded wake / hidden poll / always-on-top slide writes | **0 Hz / 0 polls / 0 writes** | Docked expanded idle/pinned state drops 62.5 Hz polling; strip-less collapsed/hidden state stays at zero polling and purges shared caches; zero frame/style writes during always-on-top slide |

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
[![CPUI](https://img.shields.io/badge/UI-CPUI%200.4%20Fluent-2379F4?style=for-the-badge&labelColor=1E293B)](https://cpui.io/)
[![SQLite](https://img.shields.io/badge/Storage-SQLite%20WAL-005EB0?style=for-the-badge&labelColor=1E293B&logo=sqlite&logoColor=white)](docs/en/ARCHITECTURE.md#data-storage--compatibility-boundaries)
[![Native](https://img.shields.io/badge/Native-Win32%20No%20WebView-334155?style=for-the-badge&labelColor=1E293B)](docs/en/ARCHITECTURE.md)
[![Portable](https://img.shields.io/badge/Mode-Offline--First-0D9488?style=for-the-badge&labelColor=1E293B)](docs/en/USAGE.md#getting-started-and-cli-flags)

</div>

```mermaid
flowchart LR
  TRIG["Global Hotkey · Edge Hover · Tray"] -->|"NativeSignal + ticket"| GATE{"DisplayPolicy<br/>Game DND Gate"}
  GATE -->|"Normal / Bypass"| UI["CPUI 0.4.0 Software UI<br/>Fluent Theme · Grid & Pinyin Search"]
  GATE -.->|"Fullscreen / Strict Block"| LOG["protection-log.csv<br/>(redacted paths)"]
  UI -->|"Launch / OLE Drop"| WIN["Win32 Shell & Extraction<br/>(background workers)"]
  UI <-->|"Lazy Meta / Viewport Icons"| DB[("raptim.db<br/>SQLite WAL Store")]
```

| Layer | Choice | Rationale |
| --- | --- | --- |
| Language & workspace | Rust 1.92+ (Edition 2024) multi-crate workspace | Split into thin root `raptim`, zero-UI `raptim-core`, compile-time vector icons `raptim-icons-vec`, and `raptim-cpui` frontend; release builds use `opt-level = "z"`, `lto = true`, `strip = true`, and `--remap-path-prefix` for a 4.93 MiB single `.exe`. |
| UI & renderer | Vendored CPUI 0.4.0 & `cpui-render 0.4.0` (`Apache-2.0`, CPU software renderer, `winit` 0.30, `softbuffer`, `AccessKit`, custom Fluent theme) | Pure-Rust immediate-mode CPU rendering with zero WebView/Electron overhead and no resident GPU VRAM/shader cache; `vendor/cpui` and `vendor/cpui-render` carry Windows integration patches, explicit SSE2 blending, pixel-shift scrolling, zero-scan font loading, idle DIB/cache purge, and `&mut dyn` de-monomorphization. |
| Icons & imaging | Windows native WIC + pure-Rust resampler + `raptim-icons-vec` | Decodes PNG/JPEG/ICO and encodes 128 px PNGs via Windows WIC without the `image` crate; all 42 Lucide `SystemAction` SVGs compile down to a fixed-point vector command stream (**6.15 KiB** `.rodata`, rasterized via font-free `VectorRasterizer`, zero `resvg`). |
| Local storage | `rusqlite` (embedded SQLite, WAL mode) | Single-file database holds all configuration, collections, and icons without external services; `.cargo/config.toml` trims unused FTS/RTree/JSON1 SQLite modules to keep binary size down. |
| Windows integration | `windows` 0.62 | Direct Win32 Shell, DWM, WIC, OLE drag-and-drop, global hotkeys, system tray, native dialogs, clipboard, and WinHTTP calls. |
| Minimal features | `serde` / `serde_json`, `base64`, `thiserror` + embedded Pinyin table & Win32 IDN URL normalizer | Embedded ~56 KiB `mozillazg/pinyin-data` static table and Win32 IDN replace `pinyin`/`url`/`idna`, with `unicode-properties` removed, trimming `Cargo.lock` to 299 packages (89 Windows x64 third-party deps) with heavy work offloaded to worker threads. |

For module layout, threading model, and Win32/DWM boundaries, see [Architecture](docs/en/ARCHITECTURE.md).

## Quick Start

### Download Pre-built Binary

Download `Raptim-0.3.10-windows-x64.zip` and `SHA256SUMS.txt` from the same [GitHub release](https://github.com/KHWLGH/Raptim/releases). Run `Get-FileHash .\Raptim-0.3.10-windows-x64.zip -Algorithm SHA256` in the download folder. Compare the hash with the entry for that filename, ignoring case. If they match, extract the ZIP and run `raptim.exe`. By default, Raptim stores its data in `raptim.db` next to the executable. Starting with 0.3.5, future releases can update in-place directly from **Settings → Data & About** (manual download remains available).

Before upgrading from 0.1.6, back up your database and exit Raptim before replacing `raptim.exe`. Older builds do not recognize the new item types and settings fields. Use the pre-upgrade backup to roll back.

### Build from Source

**Prerequisites:** Windows 10 / 11 (x64) · Rust 1.92+ (Edition 2024) · one C toolchain: Zig 0.17+ (`x86_64-pc-windows-gnu`, `zig cc` linking + `zig rc`) or Visual Studio C++ Build Tools & Windows SDK (`x86_64-pc-windows-msvc`, including `rc.exe`)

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
| [Changelog](CHANGELOG.md) | Release index (`zh-CN` & `en-US`; latest [0.3.10](changelog/0.3.10/en-US.md)) |
| [License (Apache-2.0)](LICENSE) · [Third-Party Notices](THIRD_PARTY_NOTICES.md) | Full Apache License 2.0 text, direct dependency license review, and asset attribution |

<details>
<summary>Development &amp; Headless Verification Gate</summary>

Run `ui_flow` for quick interaction checks using offscreen views and hidden windows. The full verification script and CI also run these tests automatically.

```powershell
cargo test --workspace --locked --lib ui_flow # search, shortcuts, drops, docking and Game DND
powershell -File scripts/verify.ps1           # fmt + clippy (-D warnings) + debug unit tests + release build
powershell -File scripts/verify.ps1 -Release  # runs clippy and unit tests in release profile
```

See [Development & Build](docs/en/DEVELOPMENT.md#quality-checks-and-verification-gate) for custom `-TargetDir` and `-Jobs` options.

</details>

## Community

- **LINUX DO**: Thanks to [**LINUX DO**](https://linux.do/) — discuss, share feedback, and connect with fellow users.
- **GitHub Issues**: Report bugs or share feature ideas in [GitHub Issues](https://github.com/KHWLGH/Raptim/issues).

## License & Repository

Copyright (C) 2026 KHWLGH

Starting with **0.3.0**, Raptim is released under the **Apache License 2.0 (`Apache-2.0`)** (`v0.2.3` and earlier releases remain under `GPL-3.0-only`). See [LICENSE](LICENSE) for full terms. This software is provided as-is without any warranty.

Vendored **CPUI 0.4.0** (`cpui` / `cpui-render`) is also licensed under `Apache-2.0` (retaining both `vendor/cpui/NOTICE` and `vendor/cpui-render/NOTICE`), and all remaining dependencies use permissive licenses compatible with `Apache-2.0`. The embedded static Pinyin table derives from `mozillazg/pinyin-data` v0.13.0 (`MIT`), System Action icons are adapted from Lucide 0.468.0 (`ISC`), the official Rust logo (`ui/icons/rust.svg`) is licensed under CC BY 4.0, and the official CPUI logo on **Settings → Data & About** is displayed solely for referential "Built with CPUI" attribution per upstream `TRADEMARKS.md`. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for the complete inventory.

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
