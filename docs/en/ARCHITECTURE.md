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
| `src/app_editor.rs` | Add/Edit window session, async icon extraction generation checks, and unsaved-changes guard |
| `src/app_events.rs` | Strongly typed `AppEvent` dispatch between workers, native hooks, and UI thread (including `StepUiScale` / `ScaleChanged`) |
| `src/app_input.rs` | `winit` event hook, `ScaleFactorChanged` recomputation via `dpi_changed_physical_size` + `inner_size_writer.request_inner_size`, OS dirty-rect consumption, IME composition guard, drag guard, and keyboard shortcuts |
| `src/app_session.rs` | Protection edge resume, OLE drop-target setup, multi-edge `(id, edge)` visible icon refresh (grid + 24-DIP search), `save_window` tiny work/rect guard, tree pickers, and batch ops |
| `src/app_settings.rs` | Lazy `SettingsWindow` creation with `initial_child_logical_size` damped pre-sizing, bilingual `notice_items`, tray tooltip fallback, settings sync/validation (including hotkey toggle, middle-click, summon position, edge reveal delay, and rollback), pausing hotkey & mouse hook while recording, and autostart sync |
| `src/app_tools.rs` | Installed software discovery/import, broken-target checker, and in-place relocation |
| `src/ui_commands.rs` | Context/More menu snapshot building, command dispatch, and path-conversion preview |
| `src/i18n.rs` | `Locale::{ZhCn, EnUs}`, lock-free `ACTIVE_LOCALE`, BCP-47 tag parsing, and runtime `t()` helpers |
| `src/model.rs` | Eight `Target` variants (including `SystemAction` with 42 built-in Windows actions and `Keystroke`), URL normalization, `Entry` (Base64 icons in JSON), 5% UI scale stepping (`UI_SCALE_STEP_PERCENT` / `step_ui_scale_percent`), `Settings` (with `hotkey_enabled`, `pin_shortcut_enabled`, `pin_shortcut`, `wheel_switch_tabs`, `hide_category_rail`, `hot_corner_enabled`, `hot_corners`, `hot_corner_delay_ms`, `summon_position`, `middle_click_summon`, `middle_click_long_press`, `edge_reveal_delay_ms`, and `effective_edge_hide()` / `effective_summon_position()` compatibility helpers), and `Export` |
| `src/storage.rs` | SQLite access, WAL transactions, `DEFERRED`-snapshot `PRAGMA data_version` & covering-index `dup_key` validation, lazy metadata & batched icon reads (`take_initial_state` / `entries_meta` / `icon_bytes_batch`), `validate_settings` (`summon_position <= 2`, `edge_reveal_delay_ms <= 1000`), and SQLite backup and legacy JSON restore validation |
| `src/paths.rs` | Base-path normalization, long-path prefix stripping, zero-allocation clean-path/display-target formatting, and same-drive / drive-root-relative (`\...`) conversion |
| `src/search.rs` | Lazy-initialized incremental search index (single-allocation NUL string arena, lazy `OnceCell` ID lookup, `u64` fingerprint, `query_filtered`) powered by `pinyin` (tone-less) with multi-keyword, Pinyin, initials, and camelCase scoring |
| `src/icons.rs` | `STORE_MAX = 128` `Lanczos3` encoder, 1:1 physical display target (`target_physical_edge`, retaining `decode_bucket` for compatibility), premultiplied-alpha `Rgba<u16>` resampling (`Lanczos3` for `> 2×` downscale, `CatmullRom` otherwise) + `36×36` drag ghost, lazy multi-worker decode pool, monotonic `generation` ABA guard, and multi-edge `(id, edge)` 16 MiB LRU decode cache |
| `src/menus.rs` | Pure-data localized menu trees (`tree` / `tree_for_locale`) and region validation (`region`) |
| `src/policy.rs` | Fullscreen/strict app protection decision logic, debounced `DisplayPolicy`, `hotkey_enabled()` (`!= Strict`), `ShowSource` (including `MiddleClick` and `HotCorner`), and monotonic `ticket` |
| `src/docking.rs` | Edge and corner snapping, two-axis overhang (`DOCK_OVERHANG_DIP`), `should_reveal_edge` dwell and button-held gating, critically damped animation, and collapse appearance |
| `src/gestures.rs` | `DragGuard` (180 ms / 12 DIP) and `CompositionGuard` (IME preedit + cursor area) |
| `src/icons/system.rs` | Maps `SystemAction` to embedded Lucide SVGs cached on the UI thread. Only custom icons go into SQLite. Clearing the override restores the current action's default. |
| `src/hotkey.rs` | Global hotkey, pin shortcut and simulated keystroke parsers and extended-VK detection. `KeystrokeInput` converts between modifier buttons, key text and stored keystrokes. It reuses `parse_keystroke` without a keyboard hook. |
| `src/importing.rs` | File path classification and browser URL/URI-list parsing |
| `src/launch.rs` | OS launch error classification (`LaunchError`) and relocatability checks |
| `src/session.rs` | Per-machine `WindowState`, pre-sliced waterfall/grid row layout & cross-section navigation (`GridLayout` / `GridNav`), search scope, polling intervals, and `NoticeQueue` |
| `src/commands.rs` | Batch path-conversion preview and collection reorder helpers |
| `src/diagnostics.rs` | Always-on `error-log.txt` and opt-in `protection-log.csv` with path redaction and half-log truncation |
| `src/windowing.rs` | Slint 1.18.0 software renderer dirty-rect bridge, layered UI scaling (`ACTIVE_UI_SCALE_PERCENT` / `ScaleMode` / `settings_scale_ratio` `0.80` damping `[0.84, 1.40]` / `initial_child_logical_size` / `dpi_changed_physical_size` / `work_center_position` / `effective_scale_factor_for_work` / `menu_scale_factor` / `dropdown_scale_ratio` / `reconcile_base_logical` / `sync_logical_size` / `clamp_to_work_area` / `apply_window_scale` / `ChildScale`), `ToolTipImpl` border strip, and child focus return |
| `src/platform/windows_impl.rs` | Win32 HWND subclassing, DWM cloak/rounded-corner attributes, OS scale, cursor-screen & min-size helpers (`os_scale_factor` / `move_to_cursor_screen` / `launch_with_cursor_screen` / `any_mouse_button_down` / `set_min_physical_size`), registry locale detection, native clipboard, single-instance event, and platform re-exports (including `launch_monitor`, `mouse_hook`, `dialogs`, and `tray`) |
| `ui/app.slint` · `ui/chrome.slint` | Fluent-styled Main (static `320px × 360px` min-size), Editor, and Settings (Page 1 summon controls) windows, integer pixel-aligned font sizes (`12px`/`13px`/`14px` and `round(...) * 1px`), `I18n` global (`Segoe UI` / `Microsoft YaHei UI`), and layered `Theme` scaling tokens (`ui-scale` / `popup-scale` / `tooltip-scale` / `hairline` / concentric radii) |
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

- **Monotonic staleness guards & non-dropping wakeups**: `EventSink` coalesces redundant wakeups with `SeqCst` atomic ordering and retries on `App` borrow conflicts via a zero-delay timer without dropping queued events. Async `NativeSignal`s carry the `policy.ticket()` captured when scheduled; if protection or bypass state changed before delivery, visibility-mutating signals are dropped. Background icon fetches, app discovery, and broken checks likewise check `data_epoch` / `icon_epoch` / `editor_generation` / `discover_generation`.
- **Lazy middle-click mouse hook & anti-conflict interception (`src/platform/mouse_hook.rs`)**: `MouseHook` lazily spawns the `edge-mouse-hook` worker thread (`128 KiB` stack) only when `set_enabled(true, ...)` is first requested (`settings.middle_click_summon && policy.hotkey_enabled() && !recording`), installing `WH_MOUSE_LL` (`SetWindowsHookExW`) on that thread's `GetMessageW` pump and immediately unhooking (`UnhookWindowsHookEx`), killing timers, and resetting state when disabled, recording hotkeys, or entering `Protection::Strict`. `mouse_hook_proc` drives the pure `MiddleClickMachine` state machine inside thread-local `HOOK_STATE`, passes through `RAPTIM_REPLAY_MAGIC` replays and `LLMHF_INJECTED` events immediately, and inspects `TargetKind` (`OwnWindow` / `DesktopOrTaskbar` / `ElevatedApp` UIPI check / `OtherApp`) on `WM_MBUTTONDOWN` to enforce `middle_click_scope`:
  - **Intercepting long-press (default)**: Except over `ElevatedApp` (where UIPI would block standard `SendInput` replay, so it passes straight through), swallows `WM_MBUTTONDOWN` and arms a `240 ms` `SetTimer` keyed by a monotonic generation; holding `>= 240 ms` within `6 px` immediately fires `MOUSE_HOOK_TRIGGER` and swallows `WM_MBUTTONUP` (preventing browser auto-scroll or tab close), whereas early release, dragging `> 6 px`, wheel scroll, L/R clicks, or modifier keys cancel the timer and replay the middle click/down via `SendInput` tagged with `RAPTIM_REPLAY_MAGIC`.
  - **Single-click mode**: Triggers on clean release within `<= 6 px` and `<= 600 ms`, swallowing clicks over Raptim, desktop, or taskbar while passing app clicks through; every trigger routes through `NativeSignal::MiddleClickSummon` → `toggle_summon_visibility(ShowSource::MiddleClick)` → `DisplayPolicy::allows`.
- **Zero-polling idle & adaptive timers**:
  - When all windows are hidden and protection is `Normal`, 500 ms periodic checks stop (`should_poll_tick() == false`) and only OS wakeups run.
  - The hover timer stays scheduled if the UI is busy. While sliding or collapsed, the expanded rectangle identifies the docked monitor and its reveal strip. After the display policy admits a summon, Raptim checks native visibility and shows the window if Windows still marks it hidden.
  - While edge-hidden, pointer polling ticks at **32 ms** outside `APPROACH_MARGIN_PX` (96 px) and **16 ms** near the strip; both `tick_window` and `collapsed_probe` gate edge expansion through `docking::should_reveal_edge` using `settings.edge_reveal_delay_ms` (default `120 ms`), `platform::any_mouse_button_down()`, and `drop_hover`; focus-loss fade ticks at **8 ms**; `FrameClock` advances slides in sync with DWM composition timing.
  - `Edge` keeps IDs `0–2` for left, right and top. IDs `3–6` represent top left, top right, bottom left and bottom right. Corner docks overhang, clip and slide on both axes. Only the docked work-area corner has a `12 × 12` physical pixel reveal zone. Corners use the same `EdgeHover` policy and delays without installing a global mouse hook. Former corner trigger fields are accepted for read compatibility only.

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

- `src/storage/backup.rs` takes an online SQLite backup from a read transaction. Restore preview pins its read snapshot through confirmation or cancellation and checks keys against the destination folder. Confirmation copies one icon at a time and replaces the business data in a single transaction.
- Legacy JSON files carry `format_version = 2` with Base64-encoded `Entry.icon` strings and `#[serde(deny_unknown_fields)]`.
- Opening a DB checks `PRAGMA user_version == 2` and expected table layouts; incompatible files return an error without migrating, overwriting, or modifying bytes on disk.

## Context Menus & Command Routing

- `raptim::menus` builds localized pure-data menu trees (`0` More menu, `1` Entry, `2` Group, `3` Category, `4` Blank area) with explicit Fluent glyphs (never falling back to default icon glyphs).
- `raptim::menus::region(kind, command)` cross-checks command IDs against `src/ui_commands.rs`. Blank-area manage actions (`BATCH_BASE = 30`, `VIEW_BASE = 40..=52`, plus linked-folder refresh/open `53..=54` on blank space) are reused in the title-bar More menu.
- `platform::fluent_menu` renders Win32 owner-drawn popup menus at physical screen coordinates using `Segoe UI` (English) or `Microsoft YaHei UI` (Simplified Chinese) and Light/Dark theme colors, scaling content with OS-DPI-anchored damping (`windowing::menu_scale_factor`) while keeping borders and dividers proportional to native OS DPI; Windows Native Shell menu runs via `IContextMenu` / `IContextMenu2` / `IContextMenu3`.

## Display Policy & Protection State Machine

Every show or summon entry passes through `DisplayPolicy::allows(source, ticket)`:

1. `bypass == true` (session Game DND bypass) → `Normal`
2. `strict_rule == true` (foreground exe matches strict-protected list) → `Strict`
3. `auxiliary_open == true` (Settings, Editor, inline input, or file dialog open) → `Normal`
4. `fullscreen_geometry`, `SHQueryUserNotificationState` `PresentationMode`, or `RunningD3dFullScreen` when the foreground window is not a regular maximized window (`!signals.maximized_window`) → `Fullscreen`
5. Otherwise → `Normal`

Protection escalates immediately (bumping `generation` and invalidating stale `ticket`s) and requires the same relaxation candidate for the full debounce interval (3000 ms when `QUNS_BUSY` is active, 900 ms otherwise). `ProtectionResume` only restores an unpinned, previously visible docked window back to its collapsed edge strip via `show_without_activation`.

## Windowing & Software Renderer Bridge

- **Slint 1.18.0 bridge, layered UI scaling & Settings damping (`src/windowing.rs`, `src/app_settings.rs`)**: `slint`, `i-slint-core`, and `slint-build` stay strictly pinned to `=1.18.0`. Because winit's software renderer on Windows may reuse stale buffers across hide/show and attribute transitions, `WindowInner::mark_dirty_region` marks logical dirty bounds on show, DPI/scale/DWM changes, and `WM_PAINT`. Global UI scaling uses a layered design driven by atomic `ACTIVE_UI_SCALE_PERCENT` (validates `80%–175%`, UI fine-grained `80%–150%` in `5%` steps): `effective_scale_factor_for_mode()` fits large scales to the monitor work area without shrinking below `os_scale`, closes stale popups, dispatches Slint `ScaleFactorChanged` followed by explicit `WindowEvent::Resized` (`sync_logical_size`) so clamped windows never retain stale logical bounds, and preserves un-clamped logical sizes via `reconcile_base_logical()` (which guards against `work < 160` or `rect < 100` transient/minimized geometries alongside `app_session::save_window`). Main and Editor windows follow `ScaleMode::Full`, while the Settings window uses `ScaleMode::Damped` (`settings_scale_ratio` `0.80` damping clamped to `[0.84, 1.40]` anchored to OS DPI with no separate manual scale setting), pre-sized on creation via `initial_child_logical_size` in `create_settings` so it never flashes at 100%, and computes in-window popup/tooltip scales from the global user percentage to avoid double damping. Transient surfaces stay anchored to OS DPI with bounded damping—`platform::fluent_menu` and `HintSurface` use `menu_scale_ratio` (`0.45` damping, `0.92×–1.24×` OS DPI), while `SettingsSelect` / `ScrollSelect` popups use `dropdown_scale_ratio` (`0.70` damping, `0.92×–1.35×` OS DPI) with viewport-aware upward flip and right alignment (`ScrollSelect` provides scroll overflow for dynamic lists). `Theme.hairline` and `chrome-ratio` keep primary dividers/elevated borders crisp at 1 OS-DIP and keep large-card radii/shadows concentric with Windows 11's 8-DIP DWM corners, while Settings adapts button rows cleanly at compact widths; setting `SLINT_SCALE_FACTOR` explicitly overrides this behavior. `prepare_tooltips` removes outer border artifacts on `ToolTipImpl`, and `close_child` restores focus to the main window only when closing an active child window.
- **Window shrink defense (`ui/app.slint`, `src/app_input.rs`, `src/windowing.rs`, `src/main.rs`)**: `MainWindow` uses static `min-width: 320px; min-height: 360px;` rather than dynamic `inset`-dependent minimums, eliminating repeated `layout_constraints()` thrashing during dock/undock transitions. `app_input.rs` handles winit's `WindowEvent::ScaleFactorChanged` by computing target physical dimensions via `dpi_changed_physical_size`, calling `inner_size_writer.request_inner_size`, and calling `sync_logical_size` + `set_min_physical_size`. Both `clamp_to_work_area` and `sync_dock_geometry_with` inspect live HWND geometry (`platform::geometry`) instead of stale `window.size()`, properly keeping `stay_hidden` docked windows aligned and synced.
- **Icon & text sharpness pipeline (`src/icons.rs`, `src/app_session.rs`, `src/main.rs`, `ui/chrome.slint`, `ui/app.slint`)**: `update_visible_icons` and `display_item` compute a 1:1 physical pixel target edge via `target_physical_edge(logical_px, scale_factor)` (grid `26/34/44` DIP, standard list `24` DIP, compact list `18` DIP, search results `24` DIP). `downscale_for_display` and `resample_premultiplied` convert decoded images into premultiplied-alpha `Rgba<u16>` buffers before resizing (`Lanczos3` when downscaling `> 2×`, `CatmullRom` otherwise, and sharing the same resampler for `36×36` drag ghosts), eliminating dark fringes and edge clipping. `icons::Cache` keys entries by `(id, edge)` with a `16 MiB` LRU budget (tracking up to 256 visible `(id, edge)` pairs) so grid and search-list icon sizes coexist without evicting each other. On the text side, `ui/chrome.slint` aligns `popup-font`, `tip-font`, and `tip-title-font` via `round(...) * 1px` and sets `SettingRow` descriptions to `12px`, while `ui/app.slint` normalizes all fractional font sizes (`11.5px`/`12.5px`/`14.5px`) to integer `12px`/`13px`/`14px` to eliminate uneven software-renderer truncation.
- **Summon & cursor-screen target launch (`src/windowing.rs`, `src/platform/windows_impl.rs`, `src/platform/launch_monitor.rs`, `src/main.rs`)**: When `ShowSource::Hotkey` or `ShowSource::MiddleClick` summons the main window without an active auxiliary window/drag/resize, `show_main_after_allowed` inspects `settings.effective_summon_position()` (`0` remember last position, `1` cursor screen center, `2` at cursor). Modes `1` and `2` call `detach_dock_for_reposition` without flashing at the old edge, then `position_main_for_summon` → `platform::move_to_cursor_screen` queries the cursor monitor's work area and effective DPI (`GetDpiForMonitor`), positions via `centered_position` or `windowing::cursor_position` clamped inside `work`, and updates scale and min physical bounds across mixed-DPI displays. For launched entries, the UI thread captures `platform::cursor()` and passes it to `platform::launch_with_cursor_screen`, always attaching `SEE_MASK_HMONITOR` for the cursor's display; when `settings.launch_on_cursor_screen` is enabled on multi-monitor setups (skipping minimized or explicitly elevated targets), it snapshots visible top-level windows and target hints beforehand and spawns `edge-launch-relocate` (`128 KiB` stack, generation-guarded via `LAUNCH_WATCH_GEN`, `3.5 s` timeout, aborting on `QUNS_RUNNING_D3D_FULL_SCREEN`), matching the PID, resolved `.lnk` executable, UWP `ApplicationFrameWindow` child PID, or an Explorer `CabinetWClass` for folder launches until the deadline, excluding system shells, borderless splash/fullscreen windows, and `protected_apps`, and moving the window via `compute_relocated_rect` with DPI scaling, work-area clamping, restored maximize state preservation, graceful UIPI bailout, and a single `180 ms` post-map settle check.
- **Overhang docking, native resize hit-testing & frame preservation (`src/docking.rs`, `src/platform/windows_impl.rs`)**: Docked edges extend off-screen by `DOCK_OVERHANG_DIP = 10.0` computed from native OS scale (`os_scale_factor`) paired with Slint insets and native-DPI clip radii to hide Windows 11's fixed 8-DIP edge-side corner rounding. `frame_proc` intercepts `WM_STYLECHANGING` (stopping winit from stripping `WS_EX_TOOLWINDOW`), handles `WM_NCHITTEST` natively (`8 OS-DIP` side/bottom edges, `6 OS-DIP` top edge, `18 OS-DIP` L-shaped corner arms, dynamically masking docked/collapsed edges), and tracks `WM_ENTERSIZEMOVE` / `WM_EXITSIZEMOVE` so live resizing pauses edge collapse and dock-rect feedback while preserving new coordinates on release; expanded docked windows also add a `16 OS-DIP` outer edge-grab cushion before auto-collapsing. Neither `decorate()` nor `topmost()` ever calls `winit::set_window_level`; every native write checks current HWND state first.
- **Shell PIDL lifetime (`src/platform/shell_actions.rs`)**: `SHBindToParent`'s `ppidlLast` is an interior pointer inside the parent `ITEMIDLIST`; Raptim never passes `child` to `CoTaskMemFree` and keeps the parent `Pidl` alive until `GetUIObjectOf` finishes.

## Unit Test Distribution

Across the workspace, **37 inline `#[cfg(test)]` modules** across **34 source files** (31 files / 34 modules under `src/`, plus 3 under `examples/ui_preview/`) focus on pure logic and core data invariants that require no real desktop windows:

| Scope | Module paths | Key verified invariants |
| --- | --- | --- |
| Models, paths & storage | `src/model.rs`, `src/paths.rs`, `src/storage.rs` | URL normalization, show-mode in `dup_key`, UI scale preset stepping, summon-position/middle-click/edge-delay/`launch_on_cursor_screen` defaults & `summon_at_cursor` compatibility mapping, non-I/O target validation, cross-drive & relative path roundtrips, CRUD/clash checks/covering-index & external `data_version` validation/batched icon lookup, SQLite snapshots and transactional legacy JSON restore, out-of-range settings rejection, legacy duplicate DB loading |
| Search, import & launch | `src/search.rs`, `src/icons.rs`, `src/importing.rs`, `src/launch.rs` | Pinyin/initials/camelCase/multi-word & scoped ranking, path exclusion, `target_physical_edge` 1:1 rounding, premultiplied-alpha white-edge resampling without dark fringes, multi-edge `(id, edge)` coexistence & 16 MiB LRU eviction, monotonic `generation` ABA rejection & queue clearing, file/URL classification, OS error mapping & relocatability |
| i18n, menus, policy & geometry | `src/i18n.rs`, `src/menus.rs`, `src/policy.rs`, `src/docking.rs`, `src/windowing.rs` | BCP-47 locale parsing & non-mutating resolution, bilingual menu uniqueness & `region()` routing, `bypass`/`Strict`/`Fullscreen` precedence & debounce, `ShowSource::MiddleClick` & stale `ticket` drop, overhang docking & damping, L-shaped resize hit-testing & edge-grab cushion, `should_reveal_edge` dwell & button-held gating, physical dirty-rect conversion, damped transient (`0.92–1.24` / `0.92–1.35`) & `0.84–1.40` Settings scaling, `work_center_position` / `initial_child_logical_size` / `dpi_changed_physical_size`, work-area fitting & `reconcile_base_logical` tiny-rect guard |
| Input, session, events & tools | `src/gestures.rs`, `src/hotkey.rs`, `src/session.rs`, `src/diagnostics.rs`, `src/app_events.rs`, `src/app_tools.rs`, `src/main.rs` | 180 ms / 12 DIP drag guard & fast-flick cancellation, IME composition guard, hotkey validation, search scopes, polling intervals & `NoticeQueue`, log redaction & half-log truncation, `EventSink` wakeup coalescing, `shell:`/`::{`/`PATH` broken-target checks, printable-char search filter |
| Windows native & preview tools | `src/platform/{dialogs,discovery,drop_target,frame_clock,hotkey_worker,launch_monitor,mouse_hook,protection,release_check,shell_actions,web_icon,windows_impl}.rs`, `examples/ui_preview/{main,compose,scenes}.rs` | Atomic backup file replacement, installed-app discovery & icon extraction, mock `IDataObject` parsing, `FrameClock` idle/generation checks, hotkey conflict retry suppression & explicit retry, cross-DPI/work-area window rect relocation & class/style filtering, `MiddleClickMachine` long-press interception & `SendInput` replay transitions, desktop/taskbar class matching, 6 px drag/wheel/button/modifier cancel, wraparound & lazy `MouseHook` init, fullscreen/strict protection evaluation, GitHub Releases semver/URL validation, `.lnk`/`.url` roundtrip, `<link>` case-insensitive & HTTP `2xx` checks, working-dir fallback, Z-order/dirty rects, preview CLI & frame composition |

## Security & Network Boundaries

- **Offline-first**: Beyond explicit user link clicks in About or clicking **Check updates** (read-only `GET https://api.github.com/repos/KHWLGH/Raptim/releases/latest`, 256 KiB cap, strictly validated against this repo's Releases URL namespace, never auto/forced-updating, with non-persistent notices that auto-clear on download/dismiss/tab switch/close/15 s timeout), the only outbound requests are `Target::Url` favicon fetches on add/drop/manual icon refresh via WinHTTP `GET`. Startup icon backfill explicitly skips `Target::Url`.
- **Web icon limits (`src/platform/web_icon.rs`)**: Accepts only `http`/`https`, enforces HTTP `2xx`, caps HTML at 256 KiB, image download at 1 MiB, stored icon at 200 KiB, timeout at 10 s per URL, and dimensions within 16–4096 px (scaled to ≤ 128 px PNG).
- **Redacted logs (`src/diagnostics.rs`)**: Both `error-log.txt` and `protection-log.csv` automatically redact user home and data directory prefixes with `<用户>` / `<数据目录>`.
