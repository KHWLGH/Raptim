← Back to [README](../../README.en.md) · [简体中文](../ARCHITECTURE.md) | **English**

# Technical Architecture

This document explains Raptim's multi-crate workspace layout, concurrency and event model, SQLite storage design, Windows integration, CPUI rendering and windowing bridge, and safety/compatibility boundaries. For day-to-day usage see [Usage Guide](USAGE.md); for build and verify instructions see [Development & Build](DEVELOPMENT.md).

- [Repository Layout & Module Roles](#repository-layout--module-roles)
- [Threading & Event Model](#threading--event-model)
- [Startup & Summon Sequence](#startup--summon-sequence)
- [Data Storage & Compatibility Boundaries](#data-storage--compatibility-boundaries)
- [Context Menus & Command Routing](#context-menus--command-routing)
- [Display Policy & Protection State Machine](#display-policy--protection-state-machine)
- [Windowing & CPUI Software Renderer Bridge](#windowing--cpui-software-renderer-bridge)
- [Unit & Compatibility Test Distribution](#unit--compatibility-test-distribution)
- [Security & Network Boundaries](#security--network-boundaries)

## Repository Layout & Module Roles

Raptim is a 4-crate Cargo workspace (plus vendored `vendor/cpui`): pure domain logic and Windows platform/storage infrastructure live in the zero-UI `crates/raptim-core` crate, all 42 `SystemAction` vector icons are compiled to static path tables in `crates/raptim-icons-vec`, the desktop frontend and offscreen preview bridge live in `crates/raptim-cpui`, and the thin root `raptim` crate re-exports both for the main binary, examples, and compatibility tests.

```mermaid
---
config:
  htmlLabels: false
  flowchart:
    wrappingWidth: 240
---
flowchart TB
  ROOT["Root crate raptim<br/>src/main.rs -> raptim_cpui::run()<br/>src/lib.rs re-exports core + cpui"]
  subgraph CPUI_LAYER["Desktop Frontend · crates/raptim-cpui"]
    SHELL["shell.rs · dock_loop.rs · state.rs<br/>Win32 bridge / 0xD1A6 subclass / state machine"]
    VIEWS["theme.rs · icons.rs · ui_helpers.rs<br/>views/{main,editor,settings,tools}_view<br/>offscreen headless renderer"]
    SHELL <--> VIEWS
  end
  VENDOR["vendor/cpui · CPUI 0.4.0 (Apache-2.0)<br/>CPU renderer · winit 0.30 · softbuffer · AccessKit<br/>4 Windows patches + &mut dyn de-monomorphization"]
  VEC["crates/raptim-icons-vec<br/>42 Lucide SVGs -> static path table (~22.1 KiB)"]
  subgraph CORE_LAYER["Zero-UI Core Library · crates/raptim-core"]
    CORE["model · storage · paths · search<br/>icons/{wic,resample,system} · i18n · menus<br/>policy · docking · gestures · hotkey<br/>importing · launch · session<br/>commands · diagnostics · windowing"]
    PLAT["platform/windows_impl.rs<br/>autostart · dialogs · discovery<br/>drop_target · fluent_menu · frame_clock<br/>hotkey_worker · launch_monitor · mouse_hook<br/>protection · release_check · shell_actions<br/>tray · web_icon"]
    CORE --> PLAT
  end
  DB[("raptim.db<br/>SQLite WAL<br/>error-log.txt<br/>protection-log.csv")]

  ROOT --> CPUI_LAYER
  CPUI_LAYER --> VENDOR
  CPUI_LAYER --> VEC
  CPUI_LAYER --> CORE_LAYER
  VEC --> CORE_LAYER
  CORE_LAYER --> DB
```

| Path | Responsibility |
| --- | --- |
| `src/main.rs` · `src/lib.rs` | Thin root binary entry (`raptim_cpui::run()`) and library re-export (`pub use raptim_core::*; pub use raptim_cpui;`) shared by `examples/{ui_preview,perf_bench}` and `tests/compat_v023.rs` |
| `crates/raptim-cpui/src/lib.rs` · `main.rs` | CLI parsing (`--data-dir` / `--portable` / `--silent`), single-instance lock, `CpuiApp` wiring, `cpui::run_in_background`, and `offscreen` headless rendering helpers |
| `crates/raptim-cpui/src/shell.rs` | Win32 HWND bridge, CPUI window option builders (disabling native drop target & frame hooks, per-window `window_zoom`), `RAPTIM_SCALE_FACTOR` (with `SLINT_SCALE_FACTOR` fallback), and lightweight `0xD1A6` subclass (`WM_GETMINMAXINFO`, collapsed-dock `WM_DPICHANGED` guard, `WM_MOVE`, `WM_SIZE`, `InvalidateRect`) |
| `crates/raptim-cpui/src/dock_loop.rs` | Main runtime coordinator: event flush, protection edge restore (`restore_dock_collapsed`), external OLE drop intake, multi-edge `(id, edge)` icon refresh, `save_window` phase guard, atomic settings reconciliation, context menu command dispatch, linked-folder async sync, and background workers |
| `crates/raptim-cpui/src/state.rs` | `CpuiApp` state, `EventSink` (`mpsc` + `cpui::Waker`), zero-idle `Scheduler`, `UiCommand`, and modular view state structs |
| `crates/raptim-cpui/src/theme.rs` · `ui_helpers.rs` · `icons.rs` | Fluent Light/Dark `Theme` and `FluentPalette` (`hairline`, concentric radii, `Segoe UI` / `Microsoft YaHei UI`), concrete non-generic `&mut dyn FnMut` UI helpers (preventing `.text` monomorphization bloat), and `IconStore` (memoizing zero-copy `cpui::Bitmap` handles over `raptim_core::icons::Cache` plus `raptim-icons-vec` rasterized bitmaps) |
| `crates/raptim-cpui/src/views/{main,editor,settings,tools}_view` | Main window (grid/icon-only/list/compact/waterfall/search/batch/inline overlays), Editor window (EXE/DLL icon picker, AUMID picker, unsaved guard), on-demand Settings window (`0.80` damped zoom, hotkey recording, online backup/restore, update check, lazy offline `LICENSE`/`THIRD_PARTY_NOTICES.md`, Rust & CPUI 0.4.0 attribution), and Tools overlays (app scan, broken audit, path conversion) |
| `crates/raptim-icons-vec/` | Pure-`std` build-time lowering of all 42 `ui/icons/system/*.svg` assets into static `PathCmd` tables (~22.1 KiB `.rodata`, zero `resvg`), rasterized via `cpui-render` |
| `vendor/cpui/` | Vendored **CPUI 0.4.0** (`Apache-2.0`, preserving `LICENSE` & `NOTICE`), patched via root `Cargo.toml` `[patch.crates-io]` with 4 Windows integration patches and `&mut dyn` de-monomorphization (unused optional `i18n` deps omitted) |
| `crates/raptim-core/src/model.rs` | Eight `Target` variants (including 42 `SystemAction`s and `Keystroke`), URL normalization & unsafe-char validation (`normalize_url` / `Target::Url::validate`), `Entry` (Base64 icons in JSON), 5% UI scale stepping, `Settings`, and `Export` |
| `crates/raptim-core/src/storage.rs` · `storage/backup.rs` | SQLite access, WAL transactions, `DEFERRED`-snapshot `PRAGMA data_version` & covering-index `dup_key` validation, lazy metadata & batched icon reads, `save_settings` DB-authoritative `linked_folders` filtering, independent `save_always_on_top`, online SQLite backup, and legacy JSON v2 restore |
| `crates/raptim-core/src/icons.rs` · `icons/{wic,resample,system}.rs` | Windows native **WIC** PNG/JPEG/ICO decode & PNG encode (zero `image` crate), pure-Rust separable 2-pass premultiplied-alpha resampler (`Lanczos3` / `CatmullRom`), `STORE_MAX = 128` encoder, 1:1 physical `target_physical_edge`, lazy multi-worker decode pool, monotonic `generation` ABA guard, and 16 MiB multi-edge `(id, edge)` LRU cache |
| `crates/raptim-core/src/{paths,search,i18n,menus,policy,docking,gestures,hotkey,importing,launch,session,commands,diagnostics,windowing}.rs` | Zero-UI domain modules: relative/absolute path conversion, lazy `pinyin` search index, lock-free bilingual `i18n`, pure-data menu trees & region routing, fullscreen/strict `DisplayPolicy`, edge/corner `DockAnchor` & damped motion, 180 ms/12 DIP drag & IME guards, hotkey/keystroke parsing, external drop classification, launch error mapping, `MainWindowPhase` state machine, redacted diagnostics, and pure layered scaling math in `windowing` |
| `crates/raptim-core/src/platform/` | Native Win32 layer: `windows_impl.rs` (`0xD1A5` `frame_proc` subclass, DWM, OS DPI, single-instance named event, clipboard, geometry) plus `autostart`, `dialogs`, `discovery`, `drop_target`, `fluent_menu`, `frame_clock`, `hotkey_worker`, `launch_monitor`, `mouse_hook`, `protection`, `release_check`, `shell_actions`, `tray`, and `web_icon` |
| `tests/compat_v023.rs` · `tests/fixtures/` | v0.2.3 backward-compatibility suite locking down SQLite v2, snapshot & legacy JSON v2 restore, strict `#[serde(deny_unknown_fields)]` wire mirrors, and path/instance/autostart contracts |
| `build.rs` · `.cargo/config.toml` | Manifest/icon embedding (MSVC `rc.exe` / GNU `zig rc`), `RAPTIM_RUST_VERSION`, and target-scoped SQLite `CFLAGS` trimming |

## Threading & Event Model

A single UI thread owns all mutable state (`CpuiApp`, driven inside `cpui::run_in_background`'s `winit` event loop). Blocking Shell calls, network requests, Win32 message pumps, and timers run on dedicated worker threads and post back via `EventSink` (`std::sync::mpsc::Sender<AppEvent>` + `cpui::Waker`):

```mermaid
---
config:
  htmlLabels: false
  flowchart:
    nodeSpacing: 65
    wrappingWidth: 180
---
flowchart LR
  subgraph BG["Background Threads & OS Hooks"]
    HK["hotkey_worker<br/>WM_HOTKEY message pump"]
    MH["mouse_hook<br/>Lazy WH_MOUSE_LL hook"]
    TRAY["tray<br/>Tray icon & native menu"]
    FG["ForegroundWatch<br/>WinEvent foreground<br/>& display changes"]
    INST["Instance<br/>Per-data-dir named event"]
    FC["FrameClock<br/>WaitableTimer<br/>+ DWM VBlank"]
    SCHED["Scheduler<br/>Zero-idle timer thread"]
    ICON["Icons / WebIcon / Discovery<br/>WIC + Shell · WinHTTP<br/>Broken audit"]
  end

  SINK["EventSink<br/>mpsc + cpui::Waker"]
  UI["UI Thread (CpuiApp)<br/>CPUI winit event loop<br/>SQLite I/O"]

  HK & MH & TRAY & FG & INST & FC & SCHED -->|"NativeSignal / AppEvent"| SINK
  ICON -->|"AppEvent (epoch guarded)"| SINK
  SINK --> UI
```

- **Monotonic staleness guards & non-dropping wakeups**: `EventSink` pushes events into an `mpsc` channel and signals `cpui::Waker` to wake the event loop cleanly. Async `NativeSignal`s carry the `policy.ticket()` captured when scheduled; if protection or bypass state changed before delivery, visibility-mutating signals are dropped. Background icon fetches, app discovery, and broken checks likewise check `data_epoch` / `icon_epoch` / `editor_generation` / `discover_generation`, and linked-folder scans carry `data_epoch` plus per-category monotonic `linked_sync_gen` (invalidated on re-bind, unlink, delete, or restore) so stale replies never clear `linked_sync_inflight` or corrupt live state.
- **Lazy middle-click mouse hook, synchronous install check & anti-conflict interception (`crates/raptim-core/src/platform/mouse_hook.rs`)**: `MouseHook` lazily spawns the `edge-mouse-hook` worker thread (`128 KiB` stack) on first enable, installing `WH_MOUSE_LL` (`SetWindowsHookExW`) on that thread's `GetMessageW` pump and confirming installation via `configure_checked` + atomic `installed` state (failed installs never poison the cached config, so retries succeed cleanly). It immediately unhooks (`UnhookWindowsHookEx`), kills timers, and resets state when disabled, recording hotkeys, or entering `Protection::Strict`. `hotkey_worker::Hotkey` likewise preserves the previous live binding on conflict and clears its attempted cache on disable so re-enabling or leaving Strict protection retries reliably. `mouse_hook_proc` drives the pure `MiddleClickMachine` state machine inside thread-local `HOOK_STATE`, passes through `RAPTIM_REPLAY_MAGIC` replays and `LLMHF_INJECTED` events immediately, and inspects `TargetKind` (`OwnWindow` / `DesktopOrTaskbar` / `ElevatedApp` UIPI check / `OtherApp`) on `WM_MBUTTONDOWN` to enforce `middle_click_scope`:
  - **Intercepting long-press (default)**: Except over `ElevatedApp` (where UIPI would block standard `SendInput` replay, so it passes straight through), swallows `WM_MBUTTONDOWN` and arms a `240 ms` `SetTimer` keyed by a monotonic generation; holding `>= 240 ms` within `6 px` immediately fires `MOUSE_HOOK_TRIGGER` and swallows `WM_MBUTTONUP` (preventing browser auto-scroll or tab close), whereas early release, dragging `> 6 px`, wheel scroll, L/R clicks, or modifier keys cancel the timer and replay the middle click/down via `SendInput` tagged with `RAPTIM_REPLAY_MAGIC`.
  - **Single-click mode**: Triggers on clean release within `<= 6 px` and `<= 600 ms`, swallowing clicks over Raptim, desktop, or taskbar while passing app clicks through; every trigger routes through `NativeSignal::MiddleClickSummon` → `toggle_summon_visibility(ShowSource::MiddleClick)` → `DisplayPolicy::allows`.
- **Zero-polling idle & adaptive timers**:
  - When all windows are hidden and protection is `Normal`, 500 ms periodic checks stop (`should_poll_tick() == false`) and `Scheduler` sleeps blocked on OS signals with zero polling. When `ForegroundChanged` or `DisplayChanged` arrives within the 120 ms cooldown, a one-shot trailing `EvaluateProtection` timer is armed so rapid transitions into Strict/Fullscreen apps are never silently dropped while polling is stopped. `protection::display_proc` also routes `WM_SETTINGCHANGE` (`wparam == SPI_SETWORKAREA`) to `NativeSignal::DisplayChanged` so taskbar resize/auto-hide/edge moves realign docked windows immediately.
  - While edge-hidden, pointer polling ticks at **32 ms** outside `APPROACH_MARGIN_PX` (96 px) and **16 ms** near the strip; edge expansion is gated through `docking::should_reveal_edge` using `settings.edge_reveal_delay_ms` (default `120 ms`), `platform::any_mouse_button_down()`, and `drop_hover`; focus-loss fade ticks at **8 ms**; `FrameClock` advances slides in sync with DWM composition timing.
  - `Edge` keeps IDs `0–2` for left, right and top, and `3–6` for top-left, top-right, bottom-left, and bottom-right. Docking state is unified under `MainWindowPhase` + `DockAnchor` (`Hidden { last_dock }`, `Floating`, `Docked { anchor, collapsed, waiting_hover_after_protection }`, `ProtectedSuspended { resume_anchor, last_dock }`). Visual strip width honors the configured `1–12 px` consistently across sides and corners, while `reveal_hotzone` independently guarantees OS-DPI-scaled minimums (`>= 4 OS-DIP` on sides, `>= 14 OS-DIP` on corners, clamped inside the docked monitor's work area). `tray.rs` also handles `WM_ENDSESSION` → `NativeSignal::SessionEnding` to flush window/dock state cleanly on shutdown/logoff.

## Startup & Summon Sequence

```mermaid
---
config:
  sequence:
    actorMargin: 35
    mirrorActors: false
---
sequenceDiagram
  participant CLI as Entry / 2nd Instance
  participant BG as Background Workers
  participant UI as UI Thread (CpuiApp)
  participant INST as Instance Named Event
  participant STORE as Store (SQLite)

  CLI->>INST: Acquire per-data-dir mutex
  alt Already running
    INST->>UI: Signal named event<br/>SecondaryInstanceSummon
    CLI-->>CLI: Exit second process
  else First instance
    CLI->>UI: Detect Windows UI locale<br/>(system mode)
    UI->>STORE: Store::open + ensure_categories
    STORE-->>UI: take_initial_state returns validated metadata and icon-presence flags
    UI->>UI: Apply language & scale<br/>Start cpui::run_in_background
    UI->>BG: Start Hotkey / Tray / MouseHook<br/>ForegroundWatch / FrameClock / Scheduler
    alt --silent and previously edge-docked
      UI->>UI: Restore collapsed edge strip<br/>without focus (SW_SHOWNOACTIVATE)
    else Normal startup
      UI->>UI: DisplayPolicy::allows(Startup)<br/>Show & paint window
    end
    UI->>BG: Backfill missing local/app icons<br/>(skips Target::Url)
    BG-->>UI: BatchIconsReady<br/>save_icon + update visible Bitmaps
  end
```

## Data Storage & Compatibility Boundaries

Data and settings live in `<data_dir>/raptim.db` (`WAL` mode, `synchronous = FULL`, `foreign_keys = ON`, `busy_timeout = 2s`), with full v0.2.3 on-disk and wire compatibility locked down by `tests/compat_v023.rs`.

### SQLite Schema

| Table | Columns & Role |
| --- | --- |
| `collections` | `id`, `parent_id` (self-referencing FK `ON DELETE RESTRICT`), `name`, `position` |
| `entries` | `id`, `collection_id`, `payload` (entry JSON without icon bytes), `position`, `icon BLOB`, `dup_key TEXT` |
| `settings` | Single-row config (`id=1`), JSON `Settings` (including `language`, `ui_scale_percent`, `hotkey_enabled`, `summon_position`, `middle_click_summon`, `middle_click_long_press`, `middle_click_scope`, `edge_reveal_delay_ms`, and `linked_folders` read-only mirror bindings); preserves `user_version = 2` / `format_version = 2`, defaults missing fields safely (`effective_summon_position()` preserves backward compatibility with `summon_at_cursor`), and rejects unknown fields |
| `local_state` | Single-row host state (`id=1`) with geometry, display name, dock edge, `always_on_top`, last group/category and collapsed waterfall category IDs. Snapshots include this table. Restore clears folds tied to the old library IDs |

Recent history keeps up to 10 IDs in process memory. Single, batch and broken-item removals save records, positions and icons in a connection-local SQLite `TEMP` table and delete the originals in the same `IMMEDIATE` transaction. Undo validates categories and duplicate targets and allocates fresh IDs if any have been reused. Only the latest removal is retained for 8 seconds. The temporary table is excluded from online backups. The persistent schema stays at v2.

### Unified `dup_key` & Indexing

1. **Materialized on write**: `Store::storage_key` resolves relative paths against the DB directory before computing `Target::duplicate_key()` (preserving URL path/query case; including arguments/working dir/elevation/show mode for `Program` and show mode for `Shortcut`).
2. **Single shared check**: Add, edit save, drag-drop, batch move/copy, **relocate & path conversion (`update_targets_checked`)**, and restore preflight all share `storage_key` / `slots_of` / `first_clash`.
3. **Non-unique index**: `entries_collection(collection_id, dup_key)` is intentionally a regular index rather than `UNIQUE` so transactional row swaps inside `batch_entries` don't abort mid-transaction and databases containing pre-existing duplicates still open normally ("prevent new clashes, never break opening old data").

### SQLite Backups and Legacy JSON Restore

- `crates/raptim-core/src/storage/backup.rs` takes an online SQLite backup from a read transaction. Restore preview pins its read snapshot through confirmation or cancellation and checks keys against the destination folder. Confirmation copies one icon at a time and replaces the business data in a single transaction; both `PreparedRestore::open` and `Store::replace_library` fold legacy `hot_corner_enabled` into `edge_hide` before serializing.
- `Store::save_settings` runs inside an `IMMEDIATE` transaction, preserving DB-authoritative `linked_folders` filtered against live subcategories (`parent_id IS NOT NULL`) so stale in-memory settings after deleting a linked category cannot write back dangling IDs; `Store::save_collection` prunes `linked_folders` when promoting a subcategory to top-level, and category deletion reloads `settings` and prunes runtime sync state. `sync_linked_folder_entries` reports `FolderSyncReport::updated` for metadata-only updates (such as case-only renames or `relative_paths` toggles) so the UI refreshes cleanly.
- Legacy JSON files carry `format_version = 2` with Base64-encoded `Entry.icon` strings and `#[serde(deny_unknown_fields)]`.
- Opening a DB checks `PRAGMA user_version == 2` and expected table layouts; incompatible files return an error without migrating, overwriting, or modifying bytes on disk.

## Context Menus & Command Routing

- `raptim_core::menus` builds localized pure-data menu trees (`0` More menu, `1` Entry, `2` Group, `3` Category, `4` Blank area) with explicit Fluent glyphs (never falling back to default icon glyphs).
- `raptim_core::menus::region(kind, command)` cross-checks command IDs against `crates/raptim-cpui/src/dock_loop.rs`. Blank-area manage actions (`BATCH_BASE = 30`, `VIEW_BASE = 40..=52`, plus linked-folder refresh/open `53..=54` on blank space) are reused in the title-bar More menu.
- `platform::fluent_menu` renders Win32 owner-drawn popup menus at physical screen coordinates using `Segoe UI` (English) or `Microsoft YaHei UI` (Simplified Chinese) and Light/Dark theme colors, scaling content with OS-DPI-anchored damping (`windowing::menu_scale_factor_for`) while keeping borders and dividers proportional to native OS DPI; menu separators set `MFT_OWNERDRAW | MFT_SEPARATOR` (omitting `MIIM_STRING`) so `TrackPopupMenuEx` skips them during keyboard arrow navigation. Windows Native Shell menu runs via `IContextMenu` / `IContextMenu2` / `IContextMenu3`.

## Display Policy & Protection State Machine

Every show or summon entry passes through `DisplayPolicy::allows(source, ticket)`:

1. `bypass == true` (session Game DND bypass) → `Normal`
2. `strict_rule == true` (foreground exe matches strict-protected list) → `Strict`
3. `auxiliary_open == true` (Settings, Editor, inline input, or file dialog open) → `Normal`
4. `fullscreen_geometry`, `SHQueryUserNotificationState` `PresentationMode`, or `RunningD3dFullScreen` when the foreground window is not a regular maximized window (`!signals.maximized_window`) → `Fullscreen`
5. Otherwise → `Normal`

Protection escalates immediately (bumping `generation` and invalidating stale `ticket`s) and requires the same relaxation candidate for the full debounce interval (3000 ms when `QUNS_BUSY` is active, 900 ms otherwise); when idle with polling stopped, a 120 ms trailing `EvaluateProtection` timer ensures rapid foreground/display bursts never bypass protection. `MainWindowPhase::ProtectedSuspended` saves the `DockAnchor` whenever an unpinned docked window is suspended by protection (including `--silent` startup during protection) and shares `restore_dock_collapsed` to restore the collapsed edge strip via `show_without_activation` (`SW_SHOWNOACTIVATE`) without taking focus. Automatic hiding is partitioned across three `AutoHideGuard` predicates: `blocks_edge_auto_collapse()` protects auxiliary windows, search, batch mode, drag-drop hover, and pin; `blocks_focus_loss_hide()` protects auxiliary windows, batch mode, drag-drop hover, and pin (allowing search-mode focus loss to collapse and dismiss search cleanly); and `blocks_launch_hide()` blocks only editor/settings/file-dialog/pin so **Hide after launch** executes immediately before spawning targets from main view, Search, or Recent (collapsing to the docked edge when docked, hiding to tray when floating, and re-showing via `DisplayPolicy` on launch failure). For focus-releasing `Target::Keystroke` and `SystemAction::needs_hide_before_run()` launches while docked and unpinned, Raptim records `restore_dock_after_launch`, hides to yield Win32 foreground before `SendInput`, and restores the collapsed edge strip via `DisplayPolicy::allows(ShowSource::Restore, ticket)` once the launch succeeds; worker `send_keystroke_target()` also aborts with `LaunchError` if `!is_global_shell_or_media` and foreground still belongs to Raptim's PID.

## Windowing & CPUI Software Renderer Bridge

- **Vendored CPUI 0.4.0, 4 Windows patches & `&mut dyn` de-monomorphization (`vendor/cpui/`, `crates/raptim-cpui/src/shell.rs`)**:
  - Root `Cargo.toml` patches `cpui = "0.4.0"` to `vendor/cpui/` (`Apache-2.0`, CPU software renderer on `winit` 0.30 + `softbuffer` + `AccessKit` + `cpui-render`/`harfrust`/`skrifa`/`zeno`, omitting unused optional `i18n` deps for clean offline locked builds) with 4 targeted Windows patches:
    1. **Opt-out native hooks**: `Options::native_drop_target(false)` and `Options::native_frame_hooks(false)` keep CPUI from registering its own `IDropTarget` or frame hooks so Raptim retains exclusive ownership of `RegisterDragDrop` and `frame_proc`/`shell_proc`.
    2. **Per-window zoom override**: `Options::window_zoom(f32)` / `Context::set_window_zoom(Option<f32>)` lets `SettingsWindow` run at `ScaleMode::Damped` (`0.80` OS-anchored curve, `[0.84, 1.40]`) while `MainWindow` and `EditorWindow` share `ScaleMode::Full`.
    3. **Unfocused show & reliable hide**: `AppControl::show_unfocused` (Win32 `SW_SHOWNOACTIVATE`) plus `ensure_hidden` and `focus_window` resyncing winit's cached `VISIBLE` flag guarantee non-activating edge strip restores and reliable subsequent focus.
    4. **Raw handle access**: `AppControl::window_handle(Window)` retrieves live Win32 `HWND`s (`raw-window-handle`) even while hidden or minimized without maintaining a global handle map.
  - In addition, `vendor/cpui/` and `crates/raptim-cpui/src/ui_helpers.rs` de-monomorphize container/overlay closures and repeated Fluent builders via stack `&mut dyn FnMut` / `&mut dyn App` adapters (zero API change, zero steady-frame allocations verified by `zero_alloc`).
- **Layered UI scaling & env override (`crates/raptim-core/src/windowing.rs`, `crates/raptim-cpui/src/shell.rs`, `crates/raptim-cpui/src/theme.rs`)**:
  - Atomic `ACTIVE_UI_SCALE_PERCENT` (`80%–175%` validated, `80%–150%` UI in `5%` steps) feeds `effective_scale_factor_for_mode` and `shell::window_zoom_for` (work-area capped, preserving un-clamped baselines via `reconcile_base_logical` with `work < 160` / `rect < 100` transient guards). `platform::fluent_menu` applies `0.45` OS-anchored damping (`0.92×–1.24×`) via `menu_scale_factor_for`, and `FluentPalette` keeps primary `hairline` dividers at 1 OS-DIP with concentric radii.
  - Setting **`RAPTIM_SCALE_FACTOR`** (preferred) or legacy **`SLINT_SCALE_FACTOR`** (fallback) overrides automatic DPI/UI scale computation via `shell::forced_scale_factor()` (clamped to `[0.5, 4.0]`).
- **Dual Win32 subclassing, borderless creation & cross-DPI consistency (`crates/raptim-cpui/src/shell.rs`, `crates/raptim-core/src/platform/windows_impl.rs`)**:
  - All windows open borderless with `decorations(false).skip_taskbar(true).visible(false).native_drop_target(false).native_frame_hooks(false)`.
  - `0xD1A5` (`raptim-core` `frame_proc`): intercepts `WM_STYLECHANGING` so winit cannot strip `WS_EX_TOOLWINDOW`; owns `WM_NCHITTEST` natively (`8 OS-DIP` side/bottom edges, `6 OS-DIP` top edge, `18 OS-DIP` L-shaped corner arms, dynamically masking docked/collapsed edges) and tracks `WM_ENTERSIZEMOVE` / `WM_EXITSIZEMOVE`; extends docked edges by `DOCK_OVERHANG_DIP = 10.0` to keep edge-side DWM corner rounding offscreen; and `decorate()` / `topmost()` check live HWND state before writing (never calling `winit::set_window_level` or CPUI `set_always_on_top`).
  - `0xD1A6` (`raptim-cpui` `shell_proc`): enforces dynamic physical minimums in `WM_GETMINMAXINFO`, blocks adjacent-monitor `WM_DPICHANGED` contamination while docked and collapsed/sliding (emitting `AppEvent::DockMonitorSync` instead of `ScaleChanged`), forwards `WM_MOVE` / `WM_SIZE` / `WM_EXITSIZEMOVE`, and calls `InvalidateRect` after uncloaking or opacity transitions.
  - While a native file/folder picker is open (`file_dialog_open()`), Win32 `WS_EX_TOPMOST` is temporarily lowered on Raptim windows and restored on close so pickers never open behind topmost windows.
- **WIC & zero-`resvg` icon pipeline (`crates/raptim-core/src/icons/`, `crates/raptim-icons-vec/`, `crates/raptim-cpui/src/icons.rs`)**:
  - PNG/JPEG/ICO decoding and PNG encoding run exclusively through Windows native **WIC** (`wic.rs`) paired with a pure-Rust separable 2-pass premultiplied-alpha resampler (`resample.rs`: `Lanczos3` for >2× downscale and 128 px import, `CatmullRom` otherwise), eliminating dark fringes and removing `image`/`png`/`zune-jpeg`/`fdeflate`/`flate2`.
  - `raptim_core::icons::Cache` maintains a 16 MiB `(id, edge)` LRU cache and lazy worker pool; `IconStore` wraps decoded `Arc<[u8]>` buffers into stable-key `cpui::Bitmap` handles with zero pixel copies so CPUI damage tracking skips unchanged icons. All 42 built-in `SystemAction` icons lower at build time in `raptim-icons-vec` (~22.1 KiB `.rodata`) and rasterize via `cpui-render`, with zero `resvg`.
- **Summon & cursor-screen target launch (`crates/raptim-core/src/platform/launch_monitor.rs`, `crates/raptim-cpui/src/dock_loop.rs`)**:
  - `ShowSource::Hotkey` / `ShowSource::MiddleClick` preserves active/remembered docks when `edge_hide` is enabled; floating windows reposition via `shell::move_to_cursor_screen` per `settings.effective_summon_position()` (`0` last / `1` screen center / `2` at cursor) with cross-DPI rescaling. Launched entries always attach `SEE_MASK_HMONITOR`, and when `launch_on_cursor_screen` is enabled on multi-monitor setups, `edge-launch-relocate` (`128 KiB` stack, `3.5 s` timeout, aborting on D3D fullscreen, excluding elevated/shell/protected windows) relocates newly mapped target windows with DPI scaling and maximize preservation.
- **Shell PIDL lifetime, shortcuts & OLE drop contract (`crates/raptim-core/src/platform/{shell_actions,drop_target,windows_impl}.rs`)**:
  - `SHBindToParent`'s `ppidlLast` is an interior pointer inside the parent `ITEMIDLIST`; Raptim never passes `child` to `CoTaskMemFree` and keeps the parent `Pidl` alive until `GetUIObjectOf` finishes.
  - `resolve_lnk_file()` and `effective_working_dir()` expand `%VAR%` environment variables (falling back to the executable's parent directory when invalid), and `create_shortcut_in()` exports `.url` `Target::Shortcut` entries as validated `.url` copies.
  - `drop_target` negotiates incoming `dwOKEffects` (`DROPEFFECT_COPY` → `DROPEFFECT_LINK` → `DROPEFFECT_NONE`, never `DROPEFFECT_MOVE`) and parses `text/x-moz-url` into `ExternalDrop::BrowserUrl { url, title }`.

## Unit & Compatibility Test Distribution

Across the workspace, **50 inline `#[cfg(test)]` modules** across **44 source files** plus the root compatibility integration suite **`tests/compat_v023.rs`** provide **261 automated tests** in `scripts/verify.ps1`, focused strictly on headless pure logic, offscreen rendering, and on-disk contracts:

| Scope | Tests | Module paths | Key verified invariants |
| --- | ---: | --- | --- |
| `crates/raptim-core` | **185** | 30 files (`model`, `paths`, `storage`, `search`, `icons`, `icons/{wic,system}`, `importing`, `launch`, `i18n`, `menus`, `policy`, `docking`, `windowing`, `gestures`, `hotkey`, `session`, `diagnostics`, `platform/*`) | URL normalization, show-mode in `dup_key`, SQLite CRUD/covering-index/online backup/legacy JSON restore/authoritative `linked_folders`, Pinyin & multi-word ranking, WIC decode/encode & premultiplied-alpha resampling, 16 MiB LRU cache, localized menu trees & `Region` routing, `DisplayPolicy` & three-way `AutoHideGuard`, `DockAnchor` anti-hijack & damped scaling, drag/IME/hotkey, redacted diagnostics, and Win32 pure logic (`IDataObject`, `MiddleClickMachine`, `launch_monitor`, `SPI_SETWORKAREA`) |
| `crates/raptim-cpui` | **52** | 10 files (`lib`, `shell`, `dock_loop`, `state`, `theme`, `icons`, `views/{main,editor,settings/logic,tools/logic}`) | CLI flag contract, `RAPTIM_SCALE_FACTOR`/`SLINT_SCALE_FACTOR` parsing, 4 Windows patch option flags & `0.80` Settings damping, Fluent palette tokens, zero-copy `IconStore`, main-window phase guard, 120 ms throttle & linked-sync generation guards, Settings/Editor/Tools pure logic, and `offscreen::render_rgb` smoke test |
| `examples/ui_preview` | **10** | 3 files (`main`, `compose`, `scenes`) | Offscreen preview CLI, frame composition, premultiplied Lanczos3 overview downscaling, and end-to-end CPUI offscreen render + WIC PNG encoding |
| `tests/compat_v023.rs` | **7** | `tests/compat_v023.rs` + `tests/fixtures/` | v0.2.3 SQLite v2 library loading, non-unique `dup_key` index, snapshot & legacy JSON v2 restore, strict `#[serde(deny_unknown_fields)]` backward-parse mirror, and path/instance/autostart contracts |
| `crates/raptim-icons-vec` | **7** | `crates/raptim-icons-vec/src/lib.rs` | Distinct geometry & badge RGB verification for all 42 `SystemAction` icons, `cpui-render` rasterization, complex-icon spatial feature checks, and static table size bound (< 32 KiB) |

## Security & Network Boundaries

- **Offline-first**: Beyond explicit user link clicks in About or clicking **Check updates** (read-only `GET https://api.github.com/repos/KHWLGH/Raptim/releases/latest`, 256 KiB cap, strictly validated against this repo's Releases URL namespace, never auto/forced-updating, with non-persistent notices that auto-clear on download/dismiss/tab switch/close/15 s timeout), the only outbound requests are `Target::Url` favicon fetches on add/drop/manual icon refresh via WinHTTP `GET`. Startup icon backfill explicitly skips `Target::Url`.
- **Web icon limits (`crates/raptim-core/src/platform/web_icon.rs`)**: Accepts only `http`/`https`, enforces HTTP `2xx`, caps HTML at 256 KiB, image download at 1 MiB, stored icon at 200 KiB, timeout at 10 s per URL, and dimensions within 16–4096 px (scaled and WIC-encoded to ≤ 128 px PNG).
- **URL sanitization & redacted logs (`crates/raptim-core/src/{model,platform/windows_impl,diagnostics}.rs`)**: Both `normalize_url()` and `Target::Url::validate()` reject whitespace, control characters, `"`, `<`, `>`, and `\`, and `launch_with_cursor_screen()` re-validates/canonicalizes URLs via `url::Url::parse` before `ShellExecuteExW`. `diagnostics::redact` applies raw, verbatim, and normalized `DATA_DIR` / `USERPROFILE` prefixes in descending length order so an ancestor `--data-dir` never breaks `<用户>` redaction in `error-log.txt` or `protection-log.csv`.
