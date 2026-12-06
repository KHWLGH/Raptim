← Back to [README](../../README.en.md) · [简体中文](../ARCHITECTURE.md) | **English**

# Technical Architecture

This document explains Raptim's module layers, concurrency and event model, SQLite storage layout, Windows integration, and safety/compatibility boundaries. For day-to-day usage see [Usage Guide](USAGE.md); for build and verify instructions see [Development & Build](DEVELOPMENT.md).

- [Repository Layout & Module Roles](#repository-layout--module-roles)
- [Threading & Event Model](#threading--event-model)
- [Startup & Summon Sequence](#startup--summon-sequence)
- [Data Storage & Compatibility Boundaries](#data-storage--compatibility-boundaries)
- [Context Menus & Command Routing](#context-menus--command-routing)
- [Display Policy & Protection State Machine](#display-policy--protection-state-machine)
- [Windowing & Software Renderer Bridge](#windowing--software-renderer-bridge)
- [Unit Test Distribution](#unit-test-distribution)
- [Security & Network Boundaries](#security--network-boundaries)

## Repository Layout & Module Roles

Raptim is a single-crate workspace where pure core logic and platform/storage infrastructure live in library `raptim` (`src/lib.rs` centralizes `slint::include_modules!()`), while UI orchestration and state wiring live in the binary target and its submodules.

```mermaid
---
config:
  htmlLabels: false
  flowchart:
    wrappingWidth: 240
---
flowchart TB
  UI["ui/app.slint · ui/chrome.slint<br/>Slint 1.18.0 Fluent UI + I18n global"]
  subgraph BIN["Application Layer · src/main.rs & submodules"]
    APP["main.rs<br/>Event loop · Docking · Window lifecycle"]
    MODS["app_editor · app_events · app_input<br/>app_session · app_settings<br/>app_tools · ui_commands"]
    APP <--> MODS
  end
  subgraph LIB["Core Library · src/lib.rs"]
    CORE["model · storage · paths · search<br/>icons · i18n · menus · policy<br/>docking · gestures · hotkey<br/>importing · launch · session<br/>commands · diagnostics · windowing"]
    PLAT["platform/windows_impl.rs<br/>autostart · dialogs · discovery<br/>drop_target · fluent_menu · frame_clock<br/>hotkey_worker · protection · release_check<br/>shell_actions · tray · web_icon"]
    CORE --> PLAT
  end
  DB[("raptim.db<br/>SQLite WAL<br/>error-log.txt<br/>protection-log.csv")]

  UI <-->|"Slint models & callbacks"| APP
  MODS --> CORE
  CORE --> DB
  PLAT ~~~ DB
```

| Path | Responsibility |
| --- | --- |
| `src/lib.rs` | Exports core/platform modules and expands `slint::include_modules!()` once |
| `src/main.rs` | CLI parsing, single-instance lock, `App` state machine, Slint loop, `apply_language`, live UI scaling (`apply_ui_scale` / `step_ui_scale`), and 500 ms periodic checks |
| `src/app_editor.rs` | Add/Edit window session, async icon extraction generation checks, and unsaved-changes guard |
| `src/app_events.rs` | Strongly typed `AppEvent` dispatch between workers, native hooks, and UI thread (including `StepUiScale` / `ScaleChanged`) |
| `src/app_input.rs` | `winit` event hook, effective `ScaleFactorChanged` override, OS dirty-rect consumption, IME composition guard, drag guard, and keyboard shortcuts |
| `src/app_session.rs` | Protection edge resume, OLE drop-target setup, visible icon refresh, tree pickers, and batch ops |
| `src/app_settings.rs` | Lazy `SettingsWindow` creation, bilingual `notice_items`, settings sync/validation, and Windows autostart sync |
| `src/app_tools.rs` | Installed software discovery/import, broken-target checker, and in-place relocation |
| `src/ui_commands.rs` | Context/More menu snapshot building, command dispatch, and path-conversion preview |
| `src/i18n.rs` | `Locale::{ZhCn, EnUs}`, lock-free `ACTIVE_LOCALE`, BCP-47 tag parsing, and runtime `t()` helpers |
| `src/model.rs` | Six `Target` variants, URL normalization, `Entry` (Base64 icons in JSON), 5% UI scale stepping (`UI_SCALE_STEP_PERCENT` / `step_ui_scale_percent`), `Settings`, and `Export` |
| `src/storage.rs` | SQLite access, WAL transactions, `DEFERRED`-snapshot `PRAGMA data_version` & covering-index `dup_key` validation, lazy metadata & batched icon reads (`take_initial_state` / `entries_meta` / `icon_bytes_batch`), and JSON export/restore validation |
| `src/paths.rs` | Base-path normalization, long-path prefix stripping, zero-allocation clean-path/display-target formatting, and same-drive / drive-root-relative (`\...`) conversion |
| `src/search.rs` | Lazy-initialized incremental search index (single-allocation NUL string arena, lazy `OnceCell` ID lookup, `u64` fingerprint, `query_filtered`) powered by `pinyin` (tone-less) with multi-keyword, Pinyin, initials, and camelCase scoring |
| `src/icons.rs` | `STORE_MAX = 128` `Lanczos3` encoder, display-bucketed (`32/48/64/96/128 px`) lazy multi-worker decode pool, box-halving/bilinear display scaling, monotonic `generation` ABA guard, and 12 MiB LRU decode cache |
| `src/menus.rs` | Pure-data localized menu trees (`tree` / `tree_for_locale`) and region validation (`region`) |
| `src/policy.rs` | Fullscreen/strict app protection decision logic, debounced `DisplayPolicy`, and monotonic `ticket` |
| `src/docking.rs` | Screen-edge snapping, overhang (`DOCK_OVERHANG_DIP`), critically damped animation, and collapse appearance |
| `src/gestures.rs` | `DragGuard` (180 ms / 12 DIP) and `CompositionGuard` (IME preedit + cursor area) |
| `src/hotkey.rs` | Global shortcut parser and canonical formatter |
| `src/importing.rs` | File path classification and browser URL/URI-list parsing |
| `src/launch.rs` | OS launch error classification (`LaunchError`) and relocatability checks |
| `src/session.rs` | Per-machine `WindowState`, search scope, polling intervals, and `NoticeQueue` |
| `src/commands.rs` | Batch path-conversion preview and collection reorder helpers |
| `src/diagnostics.rs` | Always-on `error-log.txt` and opt-in `protection-log.csv` with path redaction and half-log truncation |
| `src/windowing.rs` | Slint 1.18.0 software renderer dirty-rect bridge, layered UI scaling (`ACTIVE_UI_SCALE_PERCENT` / `effective_scale_factor_for_work` / `menu_scale_factor` / `dropdown_scale_ratio` / `reconcile_base_logical` / `sync_logical_size` / `apply_window_scale` / `ChildScale`), `ToolTipImpl` border strip, and child focus return |
| `src/platform/windows_impl.rs` | Win32 HWND subclassing, DWM cloak/rounded-corner attributes, OS scale & min-size helpers (`os_scale_factor` / `set_min_physical_size`), registry locale detection, native clipboard, single-instance event, and platform re-exports (including `dialogs` and `tray`) |
| `ui/app.slint` · `ui/chrome.slint` | Fluent-styled Main, Editor, and Settings windows, `I18n` global (`Segoe UI` / `Microsoft YaHei UI`), and layered `Theme` scaling tokens (`ui-scale` / `popup-scale` / `tooltip-scale` / `hairline` / concentric radii) |
| `build.rs` · `.cargo/config.toml` | Manifest/icon embedding, `RAPTIM_RUST_VERSION`, and SQLite compile-time `CFLAGS` trimming |

## Threading & Event Model

A single UI thread owns all mutable state (`Rc<RefCell<App>>`). Blocking Shell calls, network requests, Win32 message pumps, and high-resolution timers run on dedicated worker threads and post back via `EventSink` (`std::sync::mpsc::Sender<AppEvent>` + `Weak<MainWindow>::upgrade_in_event_loop`):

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
    TRAY["tray<br/>Tray icon & native menu"]
    FG["ForegroundWatch<br/>WinEvent foreground<br/>& display changes"]
    INST["Instance<br/>Per-data-dir named event"]
    FC["FrameClock<br/>WaitableTimer<br/>+ DWM VBlank"]
    ICON["Icons / WebIcon / Discovery<br/>Shell · WinHTTP<br/>Broken audit"]
  end

  SINK["EventSink<br/>mpsc + flush_events"]
  UI["UI Thread (App)<br/>Slint winit event loop<br/>SQLite I/O"]

  HK & TRAY & FG & INST & FC -->|"NativeSignal + ticket"| SINK
  ICON -->|"AppEvent (epoch guarded)"| SINK
  SINK --> UI
```

- **Monotonic staleness guards & non-dropping wakeups**: `EventSink` coalesces redundant wakeups with `SeqCst` atomic ordering and retries on `App` borrow conflicts via a zero-delay timer without dropping queued events. Async `NativeSignal`s carry the `policy.ticket()` captured when scheduled; if protection or bypass state changed before delivery, visibility-mutating signals are dropped. Background icon fetches, app discovery, and broken checks likewise check `data_epoch` / `icon_epoch` / `editor_generation` / `discover_generation`.
- **Zero-polling idle & adaptive timers**:
  - When all windows are hidden and protection is `Normal`, 500 ms periodic checks stop (`should_poll_tick() == false`) and only OS wakeups run.
  - While edge-hidden, pointer polling ticks at **32 ms** outside `APPROACH_MARGIN_PX` (96 px) and **16 ms** near the strip; focus-loss fade ticks at **8 ms**; `FrameClock` advances slides in sync with DWM composition timing.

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
  participant UI as UI Thread (App)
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
    UI->>UI: Apply settings.language<br/>to I18n global & locale
    UI->>BG: Start Hotkey / Tray<br/>ForegroundWatch / FrameClock
    alt --silent and previously edge-docked
      UI->>UI: Restore collapsed edge strip<br/>without focus
    else Normal startup
      UI->>UI: DisplayPolicy::allows(Startup)<br/>Show window<br/>Mark whole frame dirty
    end
    UI->>BG: Backfill missing local/app icons<br/>(skips Target::Url)
    BG-->>UI: BatchIconsReady<br/>save_icon + update visible band
  end
```

## Data Storage & Compatibility Boundaries

Data and settings live in `<data_dir>/raptim.db` (`WAL` mode, `synchronous = FULL`, `foreign_keys = ON`, `busy_timeout = 2s`).

### SQLite Schema

| Table | Columns & Role |
| --- | --- |
| `collections` | `id`, `parent_id` (self-referencing FK `ON DELETE RESTRICT`), `name`, `position` |
| `entries` | `id`, `collection_id`, `payload` (entry JSON without icon bytes), `position`, `icon BLOB`, `dup_key TEXT` |
| `settings` | Single-row config (`id=1`), JSON `Settings` (including optional `language: u8` and `ui_scale_percent: u16`); missing fields default safely, unknown fields rejected |
| `local_state` | Single-row host state (`id=1`): window geometry, display name, dock edge, `always_on_top`, last group/category; **excluded from JSON exports** |

### Unified `dup_key` & Indexing

1. **Materialized on write**: `Store::storage_key` resolves relative paths against the DB directory before computing `Target::duplicate_key()` (preserving URL path/query case; including arguments/working dir/elevation/show mode for `Program` and show mode for `Shortcut`).
2. **Single shared check**: Add, edit save, drag-drop, batch move/copy, **relocate & path conversion (`update_targets_checked`)**, and restore preflight all share `storage_key` / `slots_of` / `first_clash`.
3. **Non-unique index**: `entries_collection(collection_id, dup_key)` is intentionally a regular index rather than `UNIQUE` so transactional row swaps inside `batch_entries` don't abort mid-transaction and databases containing pre-existing duplicates still open normally ("prevent new clashes, never break opening old data").

### JSON Export & Schema Versioning

- Exports carry `format_version = 2` with Base64-encoded `Entry.icon` strings and `#[serde(deny_unknown_fields)]`.
- Opening a DB checks `PRAGMA user_version == 2` and expected table layouts; incompatible files return an error without migrating, overwriting, or modifying bytes on disk.

## Context Menus & Command Routing

- `raptim::menus` builds localized pure-data menu trees (`0` More menu, `1` Entry, `2` Group, `3` Category, `4` Blank area) with explicit Fluent glyphs (never falling back to default icon glyphs).
- `raptim::menus::region(kind, command)` cross-checks command IDs against `src/ui_commands.rs`. Blank-area manage actions (`BATCH_BASE = 30`, `VIEW_BASE = 40..=48`) are reused identically in the title-bar More menu.
- `platform::fluent_menu` renders Win32 owner-drawn popup menus at physical screen coordinates using `Segoe UI` (English) or `Microsoft YaHei UI` (Simplified Chinese) and Light/Dark theme colors, scaling content with OS-DPI-anchored damping (`windowing::menu_scale_factor`) while keeping borders and dividers proportional to native OS DPI; Windows Native Shell menu runs via `IContextMenu` / `IContextMenu2` / `IContextMenu3`.

## Display Policy & Protection State Machine

Every show or summon entry passes through `DisplayPolicy::allows(source, ticket)`:

1. `bypass == true` (session Game DND bypass) → `Normal`
2. `strict_rule == true` (foreground exe matches strict-protected list) → `Strict`
3. `auxiliary_open == true` (Settings, Editor, inline input, or file dialog open) → `Normal`
4. `fullscreen_geometry`, `SHQueryUserNotificationState` `PresentationMode`, or `RunningD3dFullScreen` when the foreground window is not a regular maximized window (`!signals.maximized_window`) → `Fullscreen`
5. Otherwise → `Normal`

Protection escalates immediately (bumping `generation` and invalidating stale `ticket`s) and debounces relaxation (3000 ms when `QUNS_BUSY` is active, 900 ms otherwise). `ProtectionResume` only restores an unpinned, previously visible docked window back to its collapsed edge strip via `show_without_activation`.

## Windowing & Software Renderer Bridge

- **Slint 1.18.0 bridge & layered UI scaling (`src/windowing.rs`)**: `slint`, `i-slint-core`, and `slint-build` stay strictly pinned to `=1.18.0`. Because winit's software renderer on Windows may reuse stale buffers across hide/show and attribute transitions, `WindowInner::mark_dirty_region` marks logical dirty bounds on show, DPI/scale/DWM changes, and `WM_PAINT`. Global UI scaling uses a layered design driven by atomic `ACTIVE_UI_SCALE_PERCENT` (validates `80%–175%`, UI fine-grained `80%–150%` in `5%` steps): `effective_scale_factor_for_mode()` fits large scales to the monitor work area without shrinking below `os_scale`, closes stale popups, dispatches Slint `ScaleFactorChanged` followed by explicit `WindowEvent::Resized` (`sync_logical_size`) so clamped windows never retain stale logical bounds, and preserves un-clamped logical sizes via `reconcile_base_logical()`. Main and Editor windows follow `ScaleMode::Full`, while the Settings window automatically uses `ScaleMode::Damped` (`settings_scale_ratio`, `0.93×–1.18×` OS DPI with no separate manual scale setting) and computes in-window popup/tooltip scales from the global user percentage to avoid double damping. Transient surfaces stay anchored to OS DPI with bounded damping—`platform::fluent_menu` and `HintSurface` use `menu_scale_ratio` (`0.95×–1.12×` OS DPI), while `SettingsSelect` / `ScrollSelect` popups use `dropdown_scale_ratio` (`0.96×–1.16×` OS DPI) with viewport-aware upward flip and right alignment (`ScrollSelect` provides scroll overflow for dynamic lists). `Theme.hairline` and `chrome-ratio` keep primary dividers/elevated borders crisp at 1 OS-DIP and keep large-card radii/shadows concentric with Windows 11's 8-DIP DWM corners, while Settings adapts button rows cleanly at compact widths; setting `SLINT_SCALE_FACTOR` explicitly overrides this behavior. `prepare_tooltips` removes outer border artifacts on `ToolTipImpl`, and `close_child` restores focus to the main window only when closing an active child window.
- **Follow-cursor hotkey summon (`src/windowing.rs`, `src/platform/windows_impl.rs`, `src/main.rs`)**: When `settings.summon_at_cursor` is enabled, `show_main(ShowSource::Hotkey)` (after `DisplayPolicy` admission and when no auxiliary window/drag/resize is active) queries the pointer monitor's work area and effective DPI (`GetDpiForMonitor`) via `platform::move_to_cursor`, detaches any active edge-dock state cleanly without flashing at the old edge, centers the window at the pointer clamped inside `work` (`windowing::cursor_position`), and updates scale and min physical bounds across mixed-DPI displays.
- **Overhang docking, native resize hit-testing & frame preservation (`src/docking.rs`, `src/platform/windows_impl.rs`)**: Docked edges extend off-screen by `DOCK_OVERHANG_DIP = 10.0` computed from native OS scale (`os_scale_factor`) paired with Slint insets and native-DPI clip radii to hide Windows 11's fixed 8-DIP edge-side corner rounding. `frame_proc` intercepts `WM_STYLECHANGING` (stopping winit from stripping `WS_EX_TOOLWINDOW`), handles `WM_NCHITTEST` natively (`8 OS-DIP` side/bottom edges, `6 OS-DIP` top edge, `18 OS-DIP` L-shaped corner arms, dynamically masking docked/collapsed edges), and tracks `WM_ENTERSIZEMOVE` / `WM_EXITSIZEMOVE` so live resizing pauses edge collapse and dock-rect feedback while preserving new coordinates on release; expanded docked windows also add a `16 OS-DIP` outer edge-grab cushion before auto-collapsing. Neither `decorate()` nor `topmost()` ever calls `winit::set_window_level`; every native write checks current HWND state first.
- **Shell PIDL lifetime (`src/platform/shell_actions.rs`)**: `SHBindToParent`'s `ppidlLast` is an interior pointer inside the parent `ITEMIDLIST`; Raptim never passes `child` to `CoTaskMemFree` and keeps the parent `Pidl` alive until `GetUIObjectOf` finishes.

## Unit Test Distribution

Across the workspace, **34 inline `#[cfg(test)]` modules** across **32 source files** (29 files / 31 modules under `src/`, plus 3 under `examples/ui_preview/`) focus on pure logic and core data invariants that require no real desktop windows:

| Scope | Module paths | Key verified invariants |
| --- | --- | --- |
| Models, paths & storage | `src/model.rs`, `src/paths.rs`, `src/storage.rs` | URL normalization, show-mode in `dup_key`, UI scale preset stepping, non-I/O target validation, cross-drive & relative path roundtrips, CRUD/clash checks/covering-index & external `data_version` validation/batched icon lookup, transactional JSON export/restore, legacy duplicate DB loading |
| Search, import & launch | `src/search.rs`, `src/icons.rs`, `src/importing.rs`, `src/launch.rs` | Pinyin/initials/camelCase/multi-word & scoped ranking, path exclusion, 12 MiB LRU eviction, monotonic `generation` ABA rejection & queue clearing, file/URL classification, OS error mapping & relocatability |
| i18n, menus, policy & geometry | `src/i18n.rs`, `src/menus.rs`, `src/policy.rs`, `src/docking.rs`, `src/windowing.rs` | BCP-47 locale parsing & non-mutating resolution, bilingual menu uniqueness & `region()` routing, `bypass`/`Strict`/`Fullscreen` precedence & debounce, stale `ticket` drop, overhang docking & damping, L-shaped resize hit-testing & edge-grab cushion, physical dirty-rect conversion, damped transient scaling, work-area fitting & base logical size preservation |
| Input, session, events & tools | `src/gestures.rs`, `src/hotkey.rs`, `src/session.rs`, `src/diagnostics.rs`, `src/app_events.rs`, `src/app_tools.rs`, `src/main.rs` | 180 ms / 12 DIP drag guard & fast-flick cancellation, IME composition guard, hotkey validation, search scopes, polling intervals & `NoticeQueue`, log redaction & half-log truncation, `EventSink` wakeup coalescing, `shell:`/`::{`/`PATH` broken-target checks, printable-char search filter |
| Windows native & preview tools | `src/platform/{dialogs,discovery,drop_target,frame_clock,hotkey_worker,protection,release_check,shell_actions,web_icon,windows_impl}.rs`, `examples/ui_preview/{main,compose,scenes}.rs` | Atomic temp-file export replacement, installed-app discovery & icon extraction, mock `IDataObject` parsing, `FrameClock` idle/generation checks, hotkey conflict retry suppression & explicit retry, fullscreen/strict protection evaluation, GitHub Releases semver/URL validation, `.lnk`/`.url` roundtrip, `<link>` case-insensitive & HTTP `2xx` checks, working-dir fallback, Z-order/dirty rects, preview CLI & frame composition |

## Security & Network Boundaries

- **Offline-first**: Beyond explicit user link clicks in About or clicking **Check updates** (read-only `GET https://api.github.com/repos/KHWLGH/Raptim/releases/latest`, 256 KiB cap, strictly validated against this repo's Releases URL namespace, never auto/forced-updating, with non-persistent notices that auto-clear on download/dismiss/tab switch/close/15 s timeout), the only outbound requests are `Target::Url` favicon fetches on add/drop/manual icon refresh via WinHTTP `GET`. Startup icon backfill explicitly skips `Target::Url`.
- **Web icon limits (`src/platform/web_icon.rs`)**: Accepts only `http`/`https`, enforces HTTP `2xx`, caps HTML at 256 KiB, image download at 1 MiB, stored icon at 200 KiB, timeout at 10 s per URL, and dimensions within 16–4096 px (scaled to ≤ 128 px PNG).
- **Redacted logs (`src/diagnostics.rs`)**: Both `error-log.txt` and `protection-log.csv` automatically redact user home and data directory prefixes with `<用户>` / `<数据目录>`.
