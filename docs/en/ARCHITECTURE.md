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
    PLAT["platform/windows_impl.rs<br/>autostart · dialogs · discovery<br/>drop_target · fluent_menu · frame_clock<br/>hotkey_worker · launch_monitor · mouse_hook<br/>protection · release_check · shell_actions<br/>tray · web_icon"]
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
| `src/app_editor.rs` | Add/Edit window session, live non-linked subcategory validation, overlay guards on `save_editor`, URL validation before favicon fetch, and unsaved-changes guard |
| `src/app_events.rs` | Strongly typed `AppEvent` dispatch between workers, native hooks, and UI thread (including `StepUiScale`, `ScaleChanged`, `DockDpiChanged`, `DockMonitorSync`, `EvaluateProtection`, epoch/generation-guarded `LinkedFolderScanned`, and `NativeSignal::DisplayChanged` / `SessionEnding`) |
| `src/app_input.rs` | `winit` event hook, `ScaleFactorChanged` recomputation via `dpi_changed_physical_size` + `inner_size_writer.request_inner_size` (blocking adjacent-monitor DPI contamination while docked & collapsed/sliding via `DockMonitorSync`), OS dirty-rect consumption, IME composition guard, drag guard, and keyboard shortcuts (gated by `non-grid-control-focused` so non-grid controls are never hijacked; `Delete` skips linked items) |
| `src/app_session.rs` | Protection edge resume (unified via `restore_dock_collapsed`), OLE drop-target setup & `ExternalDrop::BrowserUrl` intake, multi-edge `(id, edge)` visible icon refresh (grid + 24-DIP search), `save_window` phase (`can_save_window_phase` skips `Hidden`/`ProtectedSuspended`), tiny work/rect & `position_restored` guards (persisting directly from `DockAnchor`), tree pickers, and batch ops |
| `src/app_settings.rs` | Lazy `SettingsWindow` creation with `initial_child_logical_size` damped pre-sizing, single-field typed callbacks (`set-bool-setting` / `set-int-setting`), idempotent runtime reconciler `reconcile_settings` (rebuilding rows/icons on view/size changes and shared with backup restore), independent `save_always_on_top` persistence, bilingual `notice_items`, tray tooltip fallback, atomic rollback, and pausing hotkey & mouse hook while recording |
| `src/app_tools.rs` | Installed software discovery/import, broken-target checker, and in-place relocation |
| `src/ui_commands.rs` | Context/More menu snapshot building, command dispatch, reloading `settings` & pruning linked-folder runtime state after category deletion, and path-conversion preview |
| `src/i18n.rs` | `Locale::{ZhCn, EnUs}`, lock-free `ACTIVE_LOCALE`, BCP-47 tag parsing, and runtime `t()` helpers |
| `src/model.rs` | Eight `Target` variants (including `SystemAction` with 42 built-in Windows actions and `Keystroke`), URL normalization & unsafe-char validation (`normalize_url` / `Target::Url::validate`), `Entry` (Base64 icons in JSON), 5% UI scale stepping (`UI_SCALE_STEP_PERCENT` / `step_ui_scale_percent`), `Settings` (with `hotkey_enabled`, `pin_shortcut_enabled`, `pin_shortcut`, `wheel_switch_tabs`, `hide_category_rail`, `hot_corner_enabled`, `hot_corners`, `hot_corner_delay_ms`, `summon_position`, `middle_click_summon`, `middle_click_long_press`, `edge_reveal_delay_ms`, and `effective_edge_hide()` / `effective_summon_position()` compatibility helpers), and `Export` |
| `src/storage.rs` | SQLite access, WAL transactions, `DEFERRED`-snapshot `PRAGMA data_version` & covering-index `dup_key` validation, lazy metadata & batched icon reads (`take_initial_state` / `entries_meta` / `icon_bytes_batch`), `save_settings` `IMMEDIATE` tx preserving DB-authoritative `linked_folders` & `save_collection` promotion pruning, `FolderSyncReport::updated` metadata sync count, independent `save_always_on_top` persistence, `validate_settings` (`summon_position <= 2`, `edge_reveal_delay_ms <= 1000`), and SQLite backup and legacy JSON restore validation (including `hot_corner_enabled` folding) |
| `src/paths.rs` | Base-path normalization, long-path prefix stripping, zero-allocation clean-path/display-target formatting, and same-drive / drive-root-relative (`\...`) conversion |
| `src/search.rs` | Lazy-initialized incremental search index (single-allocation NUL string arena, lazy `OnceCell` ID lookup, `u64` fingerprint, `query_filtered`) powered by `pinyin` (tone-less) with multi-keyword, Pinyin, initials, and camelCase scoring |
| `src/icons.rs` | `STORE_MAX = 128` `Lanczos3` encoder, 1:1 physical display target (`target_physical_edge`, retaining `decode_bucket` for compatibility), premultiplied-alpha `Rgba<u16>` resampling (`Lanczos3` for `> 2×` downscale, `CatmullRom` otherwise) + `36×36` drag ghost, lazy multi-worker decode pool, monotonic `generation` ABA guard, and multi-edge `(id, edge)` 16 MiB LRU decode cache |
| `src/menus.rs` | Pure-data localized menu trees (`tree` / `tree_for_locale`) and region validation (`region`) |
| `src/policy.rs` | Fullscreen/strict app protection decision logic, debounced `DisplayPolicy`, three-way `AutoHideGuard` (`blocks_edge_auto_collapse` / `blocks_focus_loss_hide` / `blocks_launch_hide`), `hotkey_enabled()` (`!= Strict`), `ShowSource` (including `MiddleClick` and `HotCorner`), and monotonic `ticket` |
| `src/docking.rs` | `DockAnchor` single source of truth, anti-hijack edge/corner snapping (`dock` / `dock_at_drag_end`), drag-detach threshold (`DRAG_THRESHOLD_DIP`), two-axis overhang (`DOCK_OVERHANG_DIP`), decoupled visual strip vs. DPI-scaled `reveal_hotzone` / `hotzone_thickness_px`, `should_reveal_edge` dwell and button-held gating, critically damped animation, and collapse appearance |
| `src/gestures.rs` | `DragGuard` (180 ms / 12 DIP) and `CompositionGuard` (IME preedit + cursor area) |
| `src/icons/system.rs` | Maps `SystemAction` to embedded Lucide SVGs cached on the UI thread. Only custom icons go into SQLite. Clearing the override restores the current action's default. |
| `src/hotkey.rs` | Global hotkey, pin shortcut and simulated keystroke parsers and extended-VK detection. `KeystrokeInput` converts between modifier buttons, key text and stored keystrokes. It reuses `parse_keystroke` without a keyboard hook. |
| `src/importing.rs` | File path classification, structured `ExternalDrop::BrowserUrl` (`browser_url_entry` preserving dotted/`#`-prefixed `text/x-moz-url` titles), and text URL/URI-list parsing |
| `src/launch.rs` | OS launch error classification (`LaunchError`) and relocatability checks |
| `src/session.rs` | Per-machine `WindowState`, explicit main-window lifecycle state machine (`MainWindowPhase` / `DragState`), pre-sliced waterfall/grid row layout & cross-section navigation (`GridLayout` / `GridNav`), search scope, polling intervals, and `NoticeQueue` |
| `src/commands.rs` | Batch path-conversion preview and collection reorder helpers |
| `src/diagnostics.rs` | Always-on `error-log.txt` and opt-in `protection-log.csv` with path redaction and half-log truncation |
| `src/windowing.rs` | Slint 1.18.0 software renderer dirty-rect bridge, layered UI scaling (`ACTIVE_UI_SCALE_PERCENT` / `ScaleMode` / `settings_scale_ratio` `0.80` damping `[0.84, 1.40]` / `initial_child_logical_size` / `dpi_changed_physical_size` / `work_center_position` / `effective_scale_factor_for_work` / `menu_scale_factor` / `dropdown_scale_ratio` / `reconcile_base_logical` / `sync_logical_size` / `clamp_to_work_area` / `apply_window_scale` / `ChildScale`), `ToolTipImpl` border strip, and child focus return |
| `src/platform/windows_impl.rs` | Win32 HWND subclassing, DWM cloak/rounded-corner attributes, OS scale, cursor-screen & min-size helpers (`os_scale_factor` / `move_to_cursor_screen` / `launch_with_cursor_screen` / `any_mouse_button_down` / `set_min_physical_size`), registry locale detection, native clipboard, single-instance event, and platform re-exports (including `launch_monitor`, `mouse_hook`, `dialogs`, and `tray`) |
| `ui/app.slint` · `ui/chrome.slint` | Fluent-styled Main (static `320px × 360px` min-size), Editor, and Settings (Page 1 summon controls) windows, `ModalScrim` focus fencing & `MainWindow.non-grid-control-focused` export, integer pixel-aligned font sizes (`12px`/`13px`/`14px` and `round(...) * 1px`), `I18n` global (`Segoe UI` / `Microsoft YaHei UI`), and layered `Theme` scaling tokens (`ui-scale` / `popup-scale` / `tooltip-scale` / `hairline` / concentric radii) |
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
    MH["mouse_hook<br/>Lazy WH_MOUSE_LL hook"]
    TRAY["tray<br/>Tray icon & native menu"]
    FG["ForegroundWatch<br/>WinEvent foreground<br/>& display changes"]
    INST["Instance<br/>Per-data-dir named event"]
    FC["FrameClock<br/>WaitableTimer<br/>+ DWM VBlank"]
    ICON["Icons / WebIcon / Discovery<br/>Shell · WinHTTP<br/>Broken audit"]
  end

  SINK["EventSink<br/>mpsc + flush_events"]
  UI["UI Thread (App)<br/>Slint winit event loop<br/>SQLite I/O"]

  HK & MH & TRAY & FG & INST & FC -->|"NativeSignal + ticket"| SINK
  ICON -->|"AppEvent (epoch guarded)"| SINK
  SINK --> UI
```

- **Monotonic staleness guards & non-dropping wakeups**: `EventSink` coalesces redundant wakeups with `SeqCst` atomic ordering and retries on `App` borrow conflicts via a zero-delay timer without dropping queued events. Async `NativeSignal`s carry the `policy.ticket()` captured when scheduled; if protection or bypass state changed before delivery, visibility-mutating signals are dropped. Background icon fetches, app discovery, and broken checks likewise check `data_epoch` / `icon_epoch` / `editor_generation` / `discover_generation`, and linked-folder scans carry `data_epoch` plus per-category monotonic `linked_sync_gen` (invalidated on re-bind, unlink, delete, or restore) so stale replies never clear `linked_sync_inflight` or corrupt live state.
- **Lazy middle-click mouse hook, synchronous install check & anti-conflict interception (`src/platform/mouse_hook.rs`)**: `MouseHook` lazily spawns the `edge-mouse-hook` worker thread (`128 KiB` stack) on first enable, installing `WH_MOUSE_LL` (`SetWindowsHookExW`) on that thread's `GetMessageW` pump and confirming installation via `configure_checked` + atomic `installed` state (failed installs never poison the cached config, so retries succeed cleanly). It immediately unhooks (`UnhookWindowsHookEx`), kills timers, and resets state when disabled, recording hotkeys, or entering `Protection::Strict`. `hotkey_worker::Hotkey` likewise preserves the previous live binding on conflict and clears its attempted cache on disable so re-enabling or leaving Strict protection retries reliably. `mouse_hook_proc` drives the pure `MiddleClickMachine` state machine inside thread-local `HOOK_STATE`, passes through `RAPTIM_REPLAY_MAGIC` replays and `LLMHF_INJECTED` events immediately, and inspects `TargetKind` (`OwnWindow` / `DesktopOrTaskbar` / `ElevatedApp` UIPI check / `OtherApp`) on `WM_MBUTTONDOWN` to enforce `middle_click_scope`:
  - **Intercepting long-press (default)**: Except over `ElevatedApp` (where UIPI would block standard `SendInput` replay, so it passes straight through), swallows `WM_MBUTTONDOWN` and arms a `240 ms` `SetTimer` keyed by a monotonic generation; holding `>= 240 ms` within `6 px` immediately fires `MOUSE_HOOK_TRIGGER` and swallows `WM_MBUTTONUP` (preventing browser auto-scroll or tab close), whereas early release, dragging `> 6 px`, wheel scroll, L/R clicks, or modifier keys cancel the timer and replay the middle click/down via `SendInput` tagged with `RAPTIM_REPLAY_MAGIC`.
  - **Single-click mode**: Triggers on clean release within `<= 6 px` and `<= 600 ms`, swallowing clicks over Raptim, desktop, or taskbar while passing app clicks through; every trigger routes through `NativeSignal::MiddleClickSummon` → `toggle_summon_visibility(ShowSource::MiddleClick)` → `DisplayPolicy::allows`.
- **Zero-polling idle & adaptive timers**:
  - When all windows are hidden and protection is `Normal`, 500 ms periodic checks stop (`should_poll_tick() == false`) and only OS wakeups run. When `ForegroundChanged` or `DisplayChanged` arrives within the 120 ms cooldown, `evaluate_suggested()` arms a one-shot trailing `eval_debounce_timer` (`AppEvent::EvaluateProtection`) so fast transitions into Strict/Fullscreen apps are never silently dropped while polling is stopped. `protection::display_proc` also routes `WM_SETTINGCHANGE` (`wparam == SPI_SETWORKAREA`) to `NativeSignal::DisplayChanged` so taskbar resize/auto-hide/edge moves realign docked windows immediately.
  - The hover timer stays scheduled if the UI is busy. While sliding or collapsed, the expanded rectangle identifies the docked monitor and its reveal strip. After the display policy admits a summon, Raptim checks native visibility and shows the window if Windows still marks it hidden.
  - While edge-hidden, pointer polling ticks at **32 ms** outside `APPROACH_MARGIN_PX` (96 px) and **16 ms** near the strip; both `tick_window` and `collapsed_probe` gate edge expansion through `docking::should_reveal_edge` using `settings.edge_reveal_delay_ms` (default `120 ms`), `platform::any_mouse_button_down()`, and `drop_hover`; focus-loss fade ticks at **8 ms**; `FrameClock` advances slides in sync with DWM composition timing.
  - `Edge` keeps IDs `0–2` for left, right and top. IDs `3–6` represent top left, top right, bottom left and bottom right. Docking state is unified under `MainWindowPhase` + `DockAnchor` (`Hidden { last_dock }`, `Floating`, `Docked { anchor, collapsed, waiting_hover_after_protection }`, `ProtectedSuspended { resume_anchor, last_dock }`). Visual strip width honors the configured `1–12 px` consistently across sides and corners, while `reveal_hotzone` independently guarantees OS-DPI-scaled minimums (`>= 4 OS-DIP` on sides, `>= 14 OS-DIP` on corners, clamped inside the docked monitor's work area). `tray.rs` also handles `WM_ENDSESSION` → `NativeSignal::SessionEnding` to flush window/dock state cleanly on shutdown/logoff. Corners use the same `EdgeHover` policy and delays without installing a global mouse hook. Former corner trigger fields are accepted for read compatibility only.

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
| `settings` | Single-row config (`id=1`), JSON `Settings` (including `language`, `ui_scale_percent`, `hotkey_enabled`, `summon_position`, `middle_click_summon`, `middle_click_long_press`, `middle_click_scope`, `edge_reveal_delay_ms`, and `linked_folders` read-only mirror bindings); preserves `user_version = 2` / `format_version = 2`, defaults missing fields safely (`effective_summon_position()` preserves backward compatibility with `summon_at_cursor`), and rejects unknown fields |
| `local_state` | Single-row host state (`id=1`) with geometry, display name, dock edge, `always_on_top`, last group/category and collapsed waterfall category IDs. Snapshots include this table. Restore clears folds tied to the old library IDs |

Recent history keeps up to 10 IDs in process memory. Single, batch and broken-item removals save records, positions and icons in a connection-local SQLite `TEMP` table and delete the originals in the same `IMMEDIATE` transaction. Undo validates categories and duplicate targets and allocates fresh IDs if any have been reused. Only the latest removal is retained for 8 seconds. The temporary table is excluded from online backups. The persistent schema stays at v2.

### Unified `dup_key` & Indexing

1. **Materialized on write**: `Store::storage_key` resolves relative paths against the DB directory before computing `Target::duplicate_key()` (preserving URL path/query case; including arguments/working dir/elevation/show mode for `Program` and show mode for `Shortcut`).
2. **Single shared check**: Add, edit save, drag-drop, batch move/copy, **relocate & path conversion (`update_targets_checked`)**, and restore preflight all share `storage_key` / `slots_of` / `first_clash`.
3. **Non-unique index**: `entries_collection(collection_id, dup_key)` is intentionally a regular index rather than `UNIQUE` so transactional row swaps inside `batch_entries` don't abort mid-transaction and databases containing pre-existing duplicates still open normally ("prevent new clashes, never break opening old data").

### SQLite backups and legacy JSON restore

- `src/storage/backup.rs` takes an online SQLite backup from a read transaction. Restore preview pins its read snapshot through confirmation or cancellation and checks keys against the destination folder. Confirmation copies one icon at a time and replaces the business data in a single transaction; both `PreparedRestore::open` and `Store::replace_library` fold legacy `hot_corner_enabled` into `edge_hide` before serializing.
- `Store::save_settings` runs inside an `IMMEDIATE` transaction, preserving DB-authoritative `linked_folders` filtered against live subcategories (`parent_id IS NOT NULL`) so stale in-memory settings after deleting a linked category cannot write back dangling IDs; `Store::save_collection` prunes `linked_folders` when promoting a subcategory to top-level, and `on_finish_delete` reloads `settings` and prunes runtime sync state. `sync_linked_folder_entries` reports `FolderSyncReport::updated` for metadata-only updates (such as case-only renames or `relative_paths` toggles) so the UI refreshes cleanly.
- Legacy JSON files carry `format_version = 2` with Base64-encoded `Entry.icon` strings and `#[serde(deny_unknown_fields)]`.
- Opening a DB checks `PRAGMA user_version == 2` and expected table layouts; incompatible files return an error without migrating, overwriting, or modifying bytes on disk.

## Context Menus & Command Routing

- `raptim::menus` builds localized pure-data menu trees (`0` More menu, `1` Entry, `2` Group, `3` Category, `4` Blank area) with explicit Fluent glyphs (never falling back to default icon glyphs).
- `raptim::menus::region(kind, command)` cross-checks command IDs against `src/ui_commands.rs`. Blank-area manage actions (`BATCH_BASE = 30`, `VIEW_BASE = 40..=52`, plus linked-folder refresh/open `53..=54` on blank space) are reused in the title-bar More menu.
- `platform::fluent_menu` renders Win32 owner-drawn popup menus at physical screen coordinates using `Segoe UI` (English) or `Microsoft YaHei UI` (Simplified Chinese) and Light/Dark theme colors, scaling content with OS-DPI-anchored damping (`windowing::menu_scale_factor`) while keeping borders and dividers proportional to native OS DPI; menu separators set `MFT_OWNERDRAW | MFT_SEPARATOR` (omitting `MIIM_STRING`) so `TrackPopupMenuEx` skips them during keyboard arrow navigation. Windows Native Shell menu runs via `IContextMenu` / `IContextMenu2` / `IContextMenu3`.

## Display Policy & Protection State Machine

Every show or summon entry passes through `DisplayPolicy::allows(source, ticket)`:

1. `bypass == true` (session Game DND bypass) → `Normal`
2. `strict_rule == true` (foreground exe matches strict-protected list) → `Strict`
3. `auxiliary_open == true` (Settings, Editor, inline input, or file dialog open) → `Normal`
4. `fullscreen_geometry`, `SHQueryUserNotificationState` `PresentationMode`, or `RunningD3dFullScreen` when the foreground window is not a regular maximized window (`!signals.maximized_window`) → `Fullscreen`
5. Otherwise → `Normal`

Protection escalates immediately (bumping `generation` and invalidating stale `ticket`s) and requires the same relaxation candidate for the full debounce interval (3000 ms when `QUNS_BUSY` is active, 900 ms otherwise); when idle with `poll_timer` stopped, `evaluate_suggested()` schedules a 120 ms trailing `eval_debounce_timer` so rapid foreground/display bursts never bypass protection. `MainWindowPhase::ProtectedSuspended` saves the `DockAnchor` whenever an unpinned docked window is suspended by protection (including `--silent` startup during protection) and shares `restore_dock_collapsed` to restore the collapsed edge strip via `show_without_activation` without taking focus. Automatic hiding is partitioned across three `AutoHideGuard` predicates: `blocks_edge_auto_collapse()` protects auxiliary windows, search, batch mode, drag-drop hover, and pin; `blocks_focus_loss_hide()` protects auxiliary windows, batch mode, drag-drop hover, and pin (allowing search-mode focus loss to collapse and dismiss search cleanly); and `blocks_launch_hide()` blocks only editor/settings/file-dialog/pin so **Hide after launch** executes immediately before spawning targets from main view, Search, or Recent (collapsing to the docked edge when docked, hiding to tray when floating, and re-showing via `DisplayPolicy` on launch failure). For focus-releasing `Target::Keystroke` and `SystemAction::needs_hide_before_run()` launches while docked and unpinned, Raptim records `restore_dock_after_launch`, calls `hide_all()` to immediately yield Win32 foreground before `SendInput`, and restores the collapsed edge strip via `restore_dock_collapsed(..., false)` (`show_without_activation`, gated by `DisplayPolicy::allows(ShowSource::Restore, ticket)`) once the launch succeeds; worker `send_keystroke_target()` also aborts with `LaunchError` if `!is_global_shell_or_media` and foreground still belongs to Raptim's PID.

## Windowing & Software Renderer Bridge

- **Slint 1.18.0 bridge, layered UI scaling & Settings damping (`src/windowing.rs`, `src/app_settings.rs`)**: `slint`, `i-slint-core`, and `slint-build` stay strictly pinned to `=1.18.0`. Because winit's software renderer on Windows may reuse stale buffers across hide/show and attribute transitions, `WindowInner::mark_dirty_region` marks logical dirty bounds on show, DPI/scale/DWM changes, and `WM_PAINT`. Global UI scaling uses a layered design driven by atomic `ACTIVE_UI_SCALE_PERCENT` (validates `80%–175%`, UI fine-grained `80%–150%` in `5%` steps): `effective_scale_factor_for_mode()` fits large scales to the monitor work area without shrinking below `os_scale`, closes stale popups, dispatches Slint `ScaleFactorChanged` followed by explicit `WindowEvent::Resized` (`sync_logical_size`) so clamped windows never retain stale logical bounds, and preserves un-clamped logical sizes via `reconcile_base_logical()` (which guards against `work < 160` or `rect < 100` transient/minimized geometries alongside `app_session::save_window`). Main and Editor windows follow `ScaleMode::Full`, while the Settings window uses `ScaleMode::Damped` (`settings_scale_ratio` `0.80` damping clamped to `[0.84, 1.40]` anchored to OS DPI with no separate manual scale setting), pre-sized on creation via `initial_child_logical_size` in `create_settings` so it never flashes at 100%, and computes in-window popup/tooltip scales from the global user percentage to avoid double damping. Transient surfaces stay anchored to OS DPI with bounded damping—`platform::fluent_menu` and `HintSurface` use `menu_scale_ratio` (`0.45` damping, `0.92×–1.24×` OS DPI), while `SettingsSelect` / `ScrollSelect` popups use `dropdown_scale_ratio` (`0.70` damping, `0.92×–1.35×` OS DPI) with viewport-aware upward flip and right alignment (`ScrollSelect` provides scroll overflow for dynamic lists). `Theme.hairline` and `chrome-ratio` keep primary dividers/elevated borders crisp at 1 OS-DIP and keep large-card radii/shadows concentric with Windows 11's 8-DIP DWM corners, while Settings adapts button rows cleanly at compact widths; setting `SLINT_SCALE_FACTOR` explicitly overrides this behavior. `prepare_tooltips` removes outer border artifacts on `ToolTipImpl`, and `close_child` restores focus to the main window only when closing an active child window.
- **Window shrink defense, borderless creation & cross-DPI consistency (`ui/app.slint`, `src/app_input.rs`, `src/windowing.rs`, `src/main.rs`)**: The Slint winit window-attribute hook sets `.with_decorations(false)` from creation so non-client decorations never skew initial bounds. `MainWindow` uses static `min-width: 320px; min-height: 360px;` rather than dynamic `inset`-dependent minimums, eliminating repeated `layout_constraints()` thrashing during dock/undock transitions, and `windowing::show_with_clamp(window, false)` skips work-area clamping when showing docked windows. On `WindowEvent::ScaleFactorChanged`, `app_input.rs` suppresses adjacent-monitor DPI contamination while docked and collapsed/sliding (emitting `AppEvent::DockMonitorSync` to realign against the dock anchor) and otherwise computes target physical dimensions via `dpi_changed_physical_size`, calling `inner_size_writer.request_inner_size`, `sync_logical_size`, and `set_min_physical_size`. `move_clipped` and `sync_dock_overhang_force` inspect live HWND dimensions (`platform::outer_size_of` / `platform::geometry`) instead of stale `window.size()`, and `NativeSignal::DisplayChanged` (including `SPI_SETWORKAREA`) drives `sync_dock_geometry_with()`, which delegates to `reconcile_dock_monitor_scale()` whenever `work`, `os_scale`, or effective Slint `scale_factor` drifts (`scale_drifted`) without detaching docks on minor coordinate drift. While a native file/folder picker is active (`file_dialog_open()`), `wants_topmost()`, `child_topmost()`, and `apply_main_topmost()` temporarily lower Win32 `WS_EX_TOPMOST` on `MainWindow` and visible `SettingsWindow`/`EditorWindow` and restore it when the dialog closes so pickers never open behind topmost windows.
- **Modal focus fencing & input boundary (`ui/app.slint`, `ui/chrome.slint`, `src/app_input.rs`, `src/app_editor.rs`, `src/main.rs`)**: All Main and Editor overlays are wrapped in `ModalScrim` with initial focus on open; `MainWindow` exports `non-grid-control-focused` so pre-Slint key routing in `app_input.rs` never hijacks `Enter`/`F2`/`Delete`, search arrows, or unmodified pin shortcuts from focused nav items, waterfall headers, search controls, or toolbar/batch buttons, while `on_add`, `on_edit`, `launch_entry`, and `save_editor` enforce modal/overlay guards.
- **Icon & text sharpness pipeline (`src/icons.rs`, `src/app_session.rs`, `src/main.rs`, `ui/chrome.slint`, `ui/app.slint`)**: `update_visible_icons` and `display_item` compute a 1:1 physical pixel target edge via `target_physical_edge(logical_px, scale_factor)` (grid `26/34/44` DIP, standard list `24` DIP, compact list `18` DIP, search results `24` DIP). `downscale_for_display` and `resample_premultiplied` convert decoded images into premultiplied-alpha `Rgba<u16>` buffers before resizing (`Lanczos3` when downscaling `> 2×`, `CatmullRom` otherwise, and sharing the same resampler for `36×36` drag ghosts), eliminating dark fringes and edge clipping. `icons::Cache` keys entries by `(id, edge)` with a `16 MiB` LRU budget (tracking up to 256 visible `(id, edge)` pairs) so grid and search-list icon sizes coexist without evicting each other. On the text side, `ui/chrome.slint` aligns `popup-font`, `tip-font`, and `tip-title-font` via `round(...) * 1px` and sets `SettingRow` descriptions to `12px`, while `ui/app.slint` normalizes all fractional font sizes (`11.5px`/`12.5px`/`14.5px`) to integer `12px`/`13px`/`14px` to eliminate uneven software-renderer truncation.
- **Summon & cursor-screen target launch (`src/windowing.rs`, `src/platform/windows_impl.rs`, `src/platform/launch_monitor.rs`, `src/main.rs`)**: When `ShowSource::Hotkey` or `ShowSource::MiddleClick` summons the main window without an active auxiliary window/drag/resize, an active dock (or a remembered dock restored from tray while `edge_hide` is enabled) stays docked and expands from its docked edge; `settings.effective_summon_position()` (`0` remember last position, `1` cursor screen center, `2` at cursor) repositions only floating windows via `position_main_for_summon` → `platform::move_to_cursor_screen`, querying the cursor monitor's work area and effective DPI (`GetDpiForMonitor`), positioning via `centered_position` or `windowing::cursor_position` clamped inside `work`, and updating scale and min physical bounds across mixed-DPI displays. For launched entries, the UI thread captures `platform::cursor()` and passes it to `platform::launch_with_cursor_screen`, always attaching `SEE_MASK_HMONITOR` for the cursor's display; when `settings.launch_on_cursor_screen` is enabled on multi-monitor setups (skipping minimized or explicitly elevated targets), it snapshots visible top-level windows and target hints beforehand and spawns `edge-launch-relocate` (`128 KiB` stack, generation-guarded via `LAUNCH_WATCH_GEN`, `3.5 s` timeout, aborting on `QUNS_RUNNING_D3D_FULL_SCREEN`), matching the PID, resolved `.lnk` executable, UWP `ApplicationFrameWindow` child PID, or an Explorer `CabinetWClass` for folder launches until the deadline, excluding system shells, borderless splash/fullscreen windows, and `protected_apps`, and moving the window via `compute_relocated_rect` with DPI scaling, work-area clamping, restored maximize state preservation, graceful UIPI bailout, and a single `180 ms` post-map settle check.
- **Overhang docking, native resize hit-testing & frame preservation (`src/docking.rs`, `src/platform/windows_impl.rs`)**: Docked edges extend off-screen by `DOCK_OVERHANG_DIP = 10.0` computed from native OS scale (`os_scale_factor`) paired with Slint insets and native-DPI clip radii to hide Windows 11's fixed 8-DIP edge-side corner rounding. `frame_proc` intercepts `WM_STYLECHANGING` (stopping winit from stripping `WS_EX_TOOLWINDOW`), handles `WM_NCHITTEST` natively (`8 OS-DIP` side/bottom edges, `6 OS-DIP` top edge, `18 OS-DIP` L-shaped corner arms, dynamically masking docked/collapsed edges), and tracks `WM_ENTERSIZEMOVE` / `WM_EXITSIZEMOVE` so live resizing pauses edge collapse and dock-rect feedback while preserving new coordinates on release; expanded docked windows also add a `16 OS-DIP` outer edge-grab cushion before auto-collapsing. Neither `decorate()` nor `topmost()` ever calls `winit::set_window_level`; `launcher_window()` and `refresh_geometry()` preserve active `Raptim.EdgeClip` regions (only explicit undock `decorate()` clears them), and docked show/reveal/realign paths call `launcher_window()`/`decorate()` before `move_clipped()`/`animate_edge()` so interior multi-monitor clipping stays intact.
- **Shell PIDL lifetime, shortcuts & OLE drop contract (`src/platform/shell_actions.rs`, `src/platform/drop_target.rs`, `src/platform/windows_impl.rs`)**: `SHBindToParent`'s `ppidlLast` is an interior pointer inside the parent `ITEMIDLIST`; Raptim never passes `child` to `CoTaskMemFree` and keeps the parent `Pidl` alive until `GetUIObjectOf` finishes. `resolve_lnk_file()` and `effective_working_dir()` expand `%VAR%` environment variables in working directories (falling back to the executable's parent directory when invalid), and `create_shortcut_in()` exports `.url` `Target::Shortcut` entries as validated `.url` copies instead of `CLSID_ShellLink::Load`. `drop_target` null-checks `effect`, negotiates incoming `dwOKEffects` (`DROPEFFECT_COPY` → `DROPEFFECT_LINK` → `DROPEFFECT_NONE`, never `DROPEFFECT_MOVE`), and parses `text/x-moz-url` into `ExternalDrop::BrowserUrl { url, title }`.

## Unit Test Distribution

Across the workspace, **38 inline `#[cfg(test)]` modules** across **34 source files** (31 files / 35 modules under `src/`, plus 3 under `examples/ui_preview/`) focus on pure logic and core data invariants that require no real desktop windows:

| Scope | Module paths | Key verified invariants |
| --- | --- | --- |
| Models, paths & storage | `src/model.rs`, `src/paths.rs`, `src/storage.rs` | URL normalization & unsafe-char rejection, show-mode in `dup_key`, UI scale preset stepping, summon-position/middle-click/edge-delay/`launch_on_cursor_screen` defaults & `summon_at_cursor` compatibility mapping, non-I/O target validation, cross-drive & relative path roundtrips, CRUD/clash checks/covering-index & external `data_version` validation/batched icon lookup, `save_settings` authoritative `linked_folders` filtering & promotion pruning, `FolderSyncReport::updated` metadata sync, independent `save_always_on_top` seeding & persistence, SQLite snapshots and transactional legacy JSON restore (including `hot_corner_enabled` folding), out-of-range settings rejection, legacy duplicate DB loading |
| Search, import & launch | `src/search.rs`, `src/icons.rs`, `src/importing.rs`, `src/launch.rs` | Pinyin/initials/camelCase/multi-word & scoped ranking, path exclusion, `target_physical_edge` 1:1 rounding, premultiplied-alpha white-edge resampling without dark fringes, multi-edge `(id, edge)` coexistence & 16 MiB LRU eviction, monotonic `generation` ABA rejection & queue clearing, file/`BrowserUrl` (dotted & `#`-prefixed titles)/URL classification, OS error mapping & relocatability |
| i18n, menus, policy & geometry | `src/i18n.rs`, `src/menus.rs`, `src/policy.rs`, `src/docking.rs`, `src/windowing.rs` | BCP-47 locale parsing & non-mutating resolution, bilingual menu uniqueness & `region()` routing, `bypass`/`Strict`/`Fullscreen` precedence & debounce, three-way `AutoHideGuard` gating, `ShowSource::MiddleClick` & stale `ticket` drop, `DockAnchor` alignment/overhang & damping, corner anti-hijack & cursor-corner docking, decoupled visual strip vs. DPI-scaled hotzone, drag-detach threshold, L-shaped resize hit-testing & edge-grab cushion, `should_reveal_edge` dwell & button-held gating, physical dirty-rect conversion, damped transient (`0.92–1.24` / `0.92–1.35`) & `0.84–1.40` Settings scaling, `work_center_position` / `initial_child_logical_size` / `dpi_changed_physical_size`, work-area fitting & `reconcile_base_logical` tiny-rect guard |
| Input, session, events & tools | `src/gestures.rs`, `src/hotkey.rs`, `src/session.rs`, `src/diagnostics.rs`, `src/app_events.rs`, `src/main.rs` | 180 ms / 12 DIP drag guard & fast-flick cancellation, IME composition guard, hotkey validation, `MainWindowPhase` lifecycle transitions & `save_window` phase guard, 120 ms trailing evaluation throttle & linked-sync epoch/generation guard, search scopes, polling intervals & `NoticeQueue`, longest-prefix-first log redaction & half-log truncation, `EventSink` wakeup coalescing, printable-char search filter |
| Windows native & preview tools | `src/platform/{discovery,drop_target,fluent_menu,frame_clock,hotkey_worker,launch_monitor,mouse_hook,protection,release_check,shell_actions,web_icon,windows_impl}.rs`, `examples/ui_preview/{main,compose,scenes}.rs` | Installed-app discovery & icon extraction, mock `IDataObject` parsing (`text/x-moz-url` & `dwOKEffects` negotiation), `fluent_menu` `MFT_SEPARATOR` flags, `FrameClock` idle/generation checks, hotkey conflict preservation & disable/re-enable retry, cross-DPI/work-area window rect relocation & class/style filtering, `MiddleClickMachine` long-press interception & `SendInput` replay transitions, desktop/taskbar class matching, 6 px drag/wheel/button/modifier cancel, wraparound & lazy `MouseHook` init / retry after install failure, fullscreen/strict protection evaluation & `SPI_SETWORKAREA` → `DisplayChanged` routing, GitHub Releases semver/URL validation, `.lnk` `%VAR%` working-dir expansion & `.url` shortcut export, `<link>` case-insensitive & HTTP `2xx` checks, URL sanitization before `ShellExecuteExW` & working-dir fallback, Z-order/dirty rects, preview CLI & frame composition |

## Security & Network Boundaries

- **Offline-first**: Beyond explicit user link clicks in About or clicking **Check updates** (read-only `GET https://api.github.com/repos/KHWLGH/Raptim/releases/latest`, 256 KiB cap, strictly validated against this repo's Releases URL namespace, never auto/forced-updating, with non-persistent notices that auto-clear on download/dismiss/tab switch/close/15 s timeout), the only outbound requests are `Target::Url` favicon fetches on add/drop/manual icon refresh via WinHTTP `GET`. Startup icon backfill explicitly skips `Target::Url`.
- **Web icon limits (`src/platform/web_icon.rs`)**: Accepts only `http`/`https`, enforces HTTP `2xx`, caps HTML at 256 KiB, image download at 1 MiB, stored icon at 200 KiB, timeout at 10 s per URL, and dimensions within 16–4096 px (scaled to ≤ 128 px PNG).
- **URL sanitization & redacted logs (`src/model.rs`, `src/platform/windows_impl.rs`, `src/diagnostics.rs`)**: Both `normalize_url()` and `Target::Url::validate()` reject whitespace, control characters, `"`, `<`, `>`, and `\`, and `launch_with_cursor_screen()` re-validates/canonicalizes URLs via `url::Url::parse` before `ShellExecuteExW`. `diagnostics::redact` applies raw, verbatim, and normalized `DATA_DIR` / `USERPROFILE` prefixes in descending length order so an ancestor `--data-dir` never breaks `<用户>` redaction in `error-log.txt` or `protection-log.csv`.
