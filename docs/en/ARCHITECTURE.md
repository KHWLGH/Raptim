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

Raptim is a multi-crate Cargo workspace (with vendored `vendor/cpui` and `vendor/cpui-render`): pure domain logic and Windows platform/storage infrastructure live in the zero-UI `crates/raptim-core` crate, all 42 `SystemAction` vector icons are compiled to static path tables in `crates/raptim-icons-vec` (alongside offline rasterizers for the official Rust and CPUI About logos), the desktop frontend and offscreen preview bridge live in `crates/raptim-cpui`, and the thin root `raptim` crate re-exports both for the main binary, examples, and compatibility tests.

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
    SHELL["shell.rs · dock_loop/{child_windows,window_ops,library_ops} · state.rs<br/>Win32 bridge / 0xD1A6 subclass / state machine & ChildWindowSlot"]
    VIEWS["theme.rs · icons.rs · ui_helpers.rs<br/>views/{main,editor,settings,tools}_view<br/>offscreen headless renderer"]
    SHELL <--> VIEWS
  end
  VENDOR["vendor/cpui · vendor/cpui-render<br/>CPUI 0.4.0 (Apache-2.0) · CPU renderer<br/>Windows patches · zero-scan fonts · &mut dyn"]
  VEC["crates/raptim-icons-vec<br/>42 Lucide SVGs -> fixed-point stream (6.15 KiB)<br/>+ official Rust / CPUI About logos"]
  subgraph CORE_LAYER["Zero-UI Core Library · crates/raptim-core"]
    CORE["model · storage · paths · search · pinyin_table<br/>url_norm · zip_read · icons/{wic,resample,system}<br/>i18n · menus · policy · summon · docking · gestures<br/>hotkey · importing · launch · session · commands<br/>diagnostics · windowing"]
    PLAT["platform/{windows_impl,clipboard,instance,executor,monitors,window_frame}<br/>autostart · dialogs · discovery · drop_target · edge_watcher<br/>fluent_menu · frame_clock · hotkey_worker · launch_monitor<br/>mouse_hook · protection · release_check · shell_actions<br/>tray · updater · web_icon"]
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
| `crates/raptim-cpui/src/lib.rs` | CLI parsing (`--data-dir` / `--portable` / `--silent` plus internal updater flags `--self-check` / `--wait-pid` / `--cleanup-old` / `--updated-from`), startup handoff/leftover cleanup (`finish_in_place_update_handoff` / `sweep_leftover_update_files`), single-instance lock, `CpuiApp` wiring, `cpui::run_in_background`, post-exit atomic swap & relaunch (`apply_staged_update_and_relaunch` / `relaunch_current_exe`), and `offscreen` headless rendering helpers |
| `crates/raptim-cpui/src/shell.rs` | Win32 HWND bridge, CPUI window option builders (disabling native drop target & frame hooks, per-window `window_zoom`), `RAPTIM_SCALE_FACTOR` (with `SLINT_SCALE_FACTOR` fallback), and lightweight `0xD1A6` subclass (`WM_GETMINMAXINFO`, `WM_SYSCOMMAND` `SC_KEYMENU` recording / `Alt+Space` pin suppression, collapsed-dock `WM_DPICHANGED` guard, `WM_MOVE`, `WM_SIZE`, `InvalidateRect`) |
| `crates/raptim-cpui/src/dock_loop.rs` · `dock_loop/{child_windows,window_ops,library_ops}.rs` | Runtime coordinator and domain submodules: top-level event/command pump (`dock_loop.rs`), unified secondary-window lifecycle & quit/update handoff (`child_windows.rs`), main-window edge docking/spring motion/DPI/protection policy/summon & `save_window` (`window_ops.rs`), and library hydration, search, multi-edge `(id, edge)` icon refresh, target launching, external OLE drops, and linked-folder async sync (`library_ops.rs`) |
| `crates/raptim-cpui/src/state.rs` | `CpuiApp` state, `EventSink` (`mpsc` + `cpui::Waker` + named worker spawner `spawn_bg`/`spawn_callback`), unified `run_file_dialog`, zero-thread `Scheduler` via `AppControl::wake_at`, `ChildWindowSlot` (`settings_window` / `editor_window` first-click open & damped/full scale tracking), strongly-typed `UiCommand` (`ViewChange` / `EntryAction` / `LinkedFolderOp`), and modular view state structs |
| `crates/raptim-cpui/src/theme.rs` · `ui_helpers.rs` · `icons.rs` | Fluent Light/Dark `Theme` and `FluentPalette` (`hairline`, concentric radii, `Segoe UI` / `Microsoft YaHei UI`), concrete non-generic `&mut dyn FnMut` UI helpers & shared category-tree selector across Main/Editor windows (preventing `.text` monomorphization bloat), and `IconStore` (memoizing zero-copy `cpui::Bitmap` handles over `raptim_core::icons::Cache` plus `raptim-icons-vec` rasterized bitmaps) |
| `crates/raptim-cpui/src/views/{main,editor,settings,tools}_view` | Main window (`chrome`/`grid`/`input`/`overlays` submodules with mutually exclusive `MainModal` enum), Editor window (`logic`/`modals` submodules, EXE/DLL icon picker, AUMID picker, unsaved guard), on-demand Settings window (`general`/`summon_window`/`dnd`/`data_about`/`logic` submodules, `0.80` damped zoom, hotkey recording, online backup/restore, update check & direct in-place update progress card, lazy offline `LICENSE`/`THIRD_PARTY_NOTICES.md`, Rust & CPUI 0.4.0 attribution), and Tools overlays (app scan, broken audit, path conversion, pure-text external-launcher `import_open` overlay) |
| `crates/raptim-icons-vec/` | Pure-`std` build-time lowering of all 42 `ui/icons/system/*.svg` assets into a static fixed-point command stream (**6,301 B / 6.15 KiB** `.rodata`, zero `resvg`), plus offline rasterizers for the official Rust logo (`ui/icons/rust.svg`) and CPUI isometric 3D "C" logo, output as unpremultiplied RGBA via the font-free `cpui-render` `VectorRasterizer` |
| `vendor/cpui/` · `vendor/cpui-render/` | Vendored **CPUI 0.4.0** and **cpui-render 0.4.0** (`Apache-2.0`, preserving `LICENSE` & `NOTICE` in both), patched via root `Cargo.toml` `[patch.crates-io]` with Windows integration patches, `wake_at` deadline wakeups, passive IME anchoring (`enable_passive_ime`) and single-frame text consumption (`clear_text`), zero-alloc animation primitives (`animate_length_with` / `snap_length` / `animate_enter`), zero-scan fonts, idle DIB release, `focus_visible()`, 14 DIP interactive scrollbar tracks, and `&mut dyn` de-monomorphization (`i18n`, `cpui-icons`, `icu_segmenter*`, and `png` removed) |
| `crates/raptim-core/src/model.rs` | Eight `Target` variants (including 42 `SystemAction`s and `Keystroke`), website and app link validation via `url_norm` (`normalize_url` / `Target::Url::validate`), `Entry` (Base64 icons in JSON), strongly-typed `LayoutMode` enum, 5% UI scale stepping, `Settings`, and `Export` |
| `crates/raptim-core/src/storage.rs` · `storage/backup.rs` | SQLite access, WAL transactions, `DEFERRED`-snapshot `PRAGMA data_version` & covering-index `dup_key` validation, lazy metadata & batched icon reads, `save_settings` DB-authoritative `linked_folders` filtering, independent `save_always_on_top`, online SQLite backup, and legacy JSON v2 restore |
| `crates/raptim-core/src/icons.rs` · `icons/{wic,resample,system}.rs` | Windows native **WIC** PNG/JPEG/ICO decode & PNG encode (zero `image` crate), pure-Rust SSE2 separable 2-pass premultiplied-alpha resampler (`Lanczos3` / `CatmullRom`), `STORE_MAX = 128` encoder, 1:1 physical `target_physical_edge`, lazy multi-worker decode pool, monotonic `generation` ABA guard, and 16 MiB multi-edge `(id, edge)` LRU cache |
| `crates/raptim-core/src/{paths,search,pinyin_table,url_norm,i18n,menus,policy,summon,docking,gestures,hotkey,importing,data_import/{mod,apply,portable,rolan,maye},launch,session,commands,diagnostics,windowing,zip_read}.rs` | Zero-UI domain modules: relative/absolute path conversion, lazy search index with embedded ~56 KiB plain-Pinyin table (`pinyin_plain.bin`, derived from `mozillazg/pinyin-data` v0.13.0, zero `pinyin` crate), Win32 IDN URL normalizer (zero `url`/`idna` crates), lock-free bilingual `i18n`, pure-data menu trees & region routing, fullscreen/strict `DisplayPolicy`, unified summon trigger semantics / double-click state machine / UIA blank-area predicates (`summon`), edge/corner `DockAnchor` & damped motion, 180 ms/12 DIP drag & IME guards, hotkey/keystroke parsing, external drop classification, generic external-launcher data importer (`DataImporter` registry; `data_import/` splits by role and source: `apply` transaction pipeline, `portable` decoding/placeholders/target builders, `rolan` `.cfg`, `maye` `JDB.json`), launch error mapping, `MainWindowPhase` state machine, redacted diagnostics, pure layered scaling math in `windowing`, and zero-`unsafe` pure-Rust ZIP/RFC 1951 DEFLATE/CRC-32 extractor `zip_read` |
| `crates/raptim-core/src/platform/` | Native Win32 layer: `windows_impl.rs` hub plus `clipboard`, `instance` (per-data-dir mutex & wakeup), `executor` (`ShellExecuteExW` / AUMID / 42 system actions / `SendInput`), `monitors` (monitor cache, DPI, OS dark/locale/animation prefs, restore planner), `window_frame` (`0xD1A5` `frame_proc` subclass with unified per-HWND `FrameState`, DWM corner/shadow/cloak deduplication, `topmost`), alongside `autostart`, `dialogs`, `discovery`, `drop_target`, `edge_watcher`, `fluent_menu`, `frame_clock`, `hotkey_worker`, `launch_monitor`, `mouse_hook`, `protection`, `release_check`, `shell_actions`, `tray`, `updater`, and `web_icon` |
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
    EW["edge_watcher<br/>Lazy Raw Input sensor<br/>+ RDP timer fallback"]
    TRAY["tray<br/>Tray icon & native menu"]
    FG["ForegroundWatch<br/>WinEvent foreground<br/>& display changes"]
    INST["Instance<br/>Per-data-dir named event"]
    FC["FrameClock<br/>WaitableTimer<br/>+ DWM VBlank"]
    SCHED["AppControl::wake_at<br/>Zero-thread deadline wakeup"]
    ICON["Icons / WebIcon / Discovery<br/>WIC + Shell · WinHTTP<br/>Broken audit"]
  end

  SINK["EventSink<br/>mpsc + cpui::Waker"]
  UI["UI Thread (CpuiApp)<br/>CPUI winit event loop<br/>SQLite I/O"]

  HK & MH & EW & TRAY & FG & INST & FC & SCHED -->|"NativeSignal / AppEvent"| SINK
  ICON -->|"AppEvent (epoch guarded)"| SINK
  SINK --> UI
```

- **Monotonic staleness guards & non-dropping wakeups**: `EventSink` pushes events into an `mpsc` channel and signals `cpui::Waker` to wake the event loop cleanly. Async `NativeSignal`s carry the `policy.ticket()` captured when scheduled; if protection or bypass state changed before delivery, visibility-mutating signals are dropped. Background icon fetches, app discovery, and broken checks likewise check `data_epoch` / `icon_epoch` / `editor_generation` / `discover_generation`, and linked-folder scans carry `data_epoch` plus per-category monotonic `linked_sync_gen` (invalidated on re-bind, unlink, delete, or restore) so stale replies never clear `linked_sync_inflight` or corrupt live state.
- **Four-layer summon architecture, lazy mouse hook & async UIA blank hit-testing (`crates/raptim-core/src/summon.rs`, `crates/raptim-core/src/platform/mouse_hook.rs`)**: Summoning is separated into Trigger (`SummonTrigger`) → `DisplayPolicy::allows` gate → Placement / explicit `summon_return_anchor` → Hide (`hide_all` vs. `hide_for_focus_release`). `MouseHook` is driven by a unified `MouseHookConfig`, lazily spawning `edge-mouse-hook` (`128 KiB` stack) only when at least one mouse trigger is enabled, confirming `SetWindowsHookExW` via `configure_checked` + atomic `installed` state, and unhooking immediately when disabled, recording shortcuts, or entering `Protection::Strict`. `hotkey_worker::Hotkey` likewise preserves the previous live binding on conflict and clears its attempted cache on disable. `mouse_hook_proc` skips `RAPTIM_REPLAY_MAGIC` and `LLMHF_INJECTED` events and classifies `TargetKind` (`OwnWindow` / `Desktop` / `Taskbar` / `ElevatedApp` / `OtherApp`):
  - **Middle-click intercepting long-press (default) / single-click**: Long-press passes through `ElevatedApp`, swallows down, arms a `240 ms` generation timer, swallows up on trigger, and replays canceled clicks/downs via `RAPTIM_REPLAY_MAGIC`; single-click triggers within `6 px` / `600 ms` (swallowing over Raptim/desktop/taskbar, passing app clicks through).
  - **Passive desktop/taskbar blank double-click + async UIA worker**: Left clicks are never swallowed; `DoubleClickMachine` performs only O(1) system double-click interval/distance and root-class checks on the hook callback, then enqueues candidates via non-blocking `try_send(4)` to a separate lazy `edge-blank-hittest` thread (STA COM reusing one `IUIAutomation::ElementFromPoint`, zero cross-process memory writes into `explorer.exe`, never blocking `WH_MOUSE_LL` or hitting `LowLevelHooksTimeout`, and joined only in `MouseHook::drop` after the hook thread exits to avoid UI-thread deadlocks). Every trigger posts `NativeSignal::Summon(trigger)` → `handle_summon` → `DisplayPolicy::allows`.
- **Zero-polling idle & adaptive timers**:
  - When all windows are hidden and protection is `Normal`, 500 ms periodic checks stop (`should_poll_tick() == false`) and `Scheduler` disarms its `AppControl::wake_at` deadline so there is no timer thread and zero polling. When `ForegroundChanged` or `DisplayChanged` arrives within the 120 ms cooldown, a one-shot trailing `EvaluateProtection` timer is armed so rapid transitions into Strict/Fullscreen apps are never silently dropped while polling is stopped. `protection::display_proc` also routes `WM_SETTINGCHANGE` (`wparam == SPI_SETWORKAREA`) to `NativeSignal::DisplayChanged` so taskbar resize/auto-hide/edge moves realign docked windows immediately.
  - While edge-hidden, the lazy `EdgeWatcher` (`edge-dock-watcher`, `128 KiB` stack) owns hover detection using Win32 Raw Input (`RIDEV_INPUTSINK` + `12 ms` throttle + `16 ms` trailing sample + `try_cursor()`) with 0 Hz idle wakeups and no `WH_MOUSE_LL` dependency (falling back to a `32 ms` `SetTimer` under `SM_REMOTESESSION` or registration failure), keeping CPUI interaction timers idle at 0 Hz while collapsed; edge expansion is gated through `docking::should_reveal_edge` using `settings.edge_reveal_delay_ms` (default `120 ms`), `platform::any_mouse_button_down()`, and `drop_hover`; when Windows animations are enabled (`platform::animations_enabled()`) and `FrameClock` is available, both edge slide motion and un-docked focus-loss fade (`100 ms` delay + `130 ms` quadratic ease-out) are paced by `FrameClock` (DWM VBlank), falling back to the **8 ms** interaction timer only when `FrameClock` is unavailable or animations are disabled, and mid-slide CPU redraws are skipped when `strip == 0`.
  - `Edge` keeps IDs `0–2` for left, right and top, and `3–6` for top-left, top-right, bottom-left, and bottom-right. Docking state is unified under `MainWindowPhase` + `DockAnchor` (`Hidden { last_dock }`, `Floating`, `Docked { anchor, collapsed, waiting_hover_after_protection }`, `ProtectedSuspended { resume_anchor, last_dock }`). Visual strip width honors the configured `1–12 px` consistently across sides and corners, while the composite `RevealHotzone { primary, secondary }` (`reveal_hotzone_region`) independently guarantees OS-DPI-scaled minimums (`>= 6 OS-DIP` on sides, `>= 14 OS-DIP` on corners). `DockAnchor::reveal_hotzone_for_scope` returns a single `primary` zone for plain edges and **Corner only**. The tip extends to physical `rcMonitor` bounds. **Corner + side** adds a `secondary` strip along the left or right edge spanning the panel’s height. Changing the area on a corner dock increments `edge_watch_gen` to discard delayed requests from the previous zone. `tray.rs` also handles `WM_ENDSESSION` → `NativeSignal::SessionEnding` to flush window/dock state cleanly on shutdown/logoff.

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
    UI->>BG: Backfill local and protocol handler icons<br/>(skip HTTP and HTTPS websites)
    BG-->>UI: BatchIconsReady<br/>save_icon + update visible Bitmaps
  end
```

## Data Storage & Compatibility Boundaries

Data and settings live in `<data_dir>/raptim.db`. SQLite uses WAL mode with `synchronous = FULL`, `foreign_keys = ON` and `busy_timeout = 2s`. `tests/compat_v023.rs` checks that current builds can read v0.2.3 databases, snapshots and legacy JSON, and verifies compatibility of serialized fields.

### SQLite Schema

| Table | Columns & Role |
| --- | --- |
| `collections` | `id`, `parent_id` (self-referencing FK `ON DELETE RESTRICT`), `name`, `position` |
| `entries` | `id`, `collection_id`, `payload` (entry JSON without icon bytes), `position`, `icon BLOB`, `dup_key TEXT` |
| `settings` | Single-row config (`id=1`), JSON `Settings` (including `language`, `ui_scale_percent`, `hotkey_enabled`, `summon_position`, `middle_click_summon`, `middle_click_long_press`, `middle_click_scope`, `double_click_desktop_summon`, `double_click_taskbar_summon`, `show_icon_labels`, `single_line_icon_labels`, `tile_view`, `hide_workspace_frame`, `keep_dock_on_summon`, `edge_hover_reveal`, `corner_reveal_only`, `edge_reveal_delay_ms`, `launch_on_cursor_screen`, `skip_entry_delete_confirm`, `linked_folders` read-only mirror bindings, `collection_views` per-collection view overrides, and `collection_icons` group/category icon map); preserves `user_version = 2` / `format_version = 2` and the 4-column `collections` table, defaults missing fields safely (`effective_summon_position()` preserves backward compatibility with `summon_at_cursor`), rejects unknown fields, and validates/prunes `collection_icons` (preset ID, 16 KiB PNG header, count cap, and dangling ID cleanup across delete/migrate/save/restore) |
| `local_state` | Single-row host state (`id=1`) with geometry, display name, dock edge, `always_on_top`, last group/category and collapsed waterfall category IDs. Snapshots include this table. Restore clears folds tied to the old library IDs |

Recent history keeps up to 10 IDs in process memory. Single, batch and broken-item removals save records, positions and icons in a connection-local SQLite `TEMP` table and delete the originals in the same `IMMEDIATE` transaction. Undo validates categories and duplicate targets and allocates fresh IDs if any have been reused. Only the latest removal is retained for 8 seconds. The temporary table is excluded from online backups. The persistent schema stays at v2.

### Unified `dup_key` & Indexing

1. **Materialized on write**: `Store::storage_key` resolves relative paths against the DB directory before computing `Target::duplicate_key()` (preserving web path/query case, folding only the scheme for app links, and including arguments/working dir/elevation/show mode for `Program` and show mode for `Shortcut`).
2. **Single shared check**: Add, edit save, drag-drop, batch move/copy, **relocate & path conversion (`update_targets_checked`)**, and restore preflight all share `storage_key` / `slots_of` / `first_clash`. Single inserts probe the covering index through `slot_taken`. Single-category batches read only that category's occupied keys. Multi-category batches and rewrites keep their full checks. Drops and imports share `ImportTx::add_entries_with_ids`.
3. **Non-unique index**: `entries_collection(collection_id, dup_key)` is intentionally a regular index rather than `UNIQUE` so transactional row swaps inside `batch_entries` don't abort mid-transaction and databases containing pre-existing duplicates still open normally ("prevent new clashes, never break opening old data").

### SQLite Backups and Legacy JSON Restore

- `crates/raptim-core/src/storage/backup.rs` takes an online SQLite backup from a read transaction. Restore preview pins its read snapshot through confirmation or cancellation and checks keys against the destination folder. Confirmation copies one icon at a time and replaces the business data in a single transaction; both `PreparedRestore::open` and `Store::replace_library` fold legacy `hot_corner_enabled` into `edge_hide` before serializing.
- `Store::save_settings` runs inside an `IMMEDIATE` transaction, preserving DB-authoritative `linked_folders` filtered against live subcategories (`parent_id IS NOT NULL`) so stale in-memory settings after deleting a linked category cannot write back dangling IDs; `Store::save_collection` prunes `linked_folders` when promoting a subcategory to top-level, and category deletion reloads `settings` and prunes runtime sync state. `sync_linked_folder_entries` reports `FolderSyncReport::updated` for metadata-only updates (such as case-only renames or `relative_paths` toggles) so the UI refreshes cleanly.
- Legacy JSON files carry `format_version = 2` with Base64-encoded `Entry.icon` strings and `#[serde(deny_unknown_fields)]`.
- In 0.3.13, missing `font_family`, `text_scale_percent` and `center_category_names` fields default to an empty string, 100 and `false`. Saving the defaults omits these fields so 0.3.12 can read the settings.
- `Settings::for_new_library()` sets `corner_reveal_only = true` for new databases. Missing fields in older libraries and JSON backups resolve to `false` for this setting, preserving the side trigger from 0.3.11. Saving `false` omits the field for compatibility.
- Both `Store::open` and `PreparedRestore::open` check `PRAGMA user_version`, table layouts, settings and item contents when reading an existing SQLite database. Version 0.3.11 supplies defaults for fields missing from 0.3.10 settings. On write, `Settings` omits `skip_entry_delete_confirm` and `single_line_icon_labels` when false and `collection_icons` when empty. In `collection_views`, `CollectionView.single_line_icon_labels` is omitted only for `None`, so even `Some(false)` is serialized. Both `Settings` and `CollectionView` in 0.3.10 use `deny_unknown_fields` and reject any of these new fields.
- Starting in 0.3.10, v2 `Target::Url` can store app links. In 0.3.9, `Target::validate` accepts only HTTP(S) web links, so a link such as `steam://` causes the entire library to fail validation. See [Rolling back to an earlier version](USAGE.md#rolling-back-to-an-earlier-version).

## Context Menus & Command Routing

- `raptim_core::menus::build(kind, &MenuContext) -> BuiltMenu` builds localized pure-data menu trees for `MenuKind` (`More`, `Entry`, `Group`, `Category`, `Blank`) with explicit Fluent glyphs (never falling back to default icon glyphs) and sequentially auto-assigns Win32 `u32` menu item IDs.
- Selected IDs map back via `BuiltMenu::resolve(raw_id) -> Option<MenuCommand>` into strongly-typed `MenuCommand` variants carrying `i64` collection/destination IDs and `LayoutMode` values (eliminating magic integer offset arithmetic), dispatched exhaustively in `crates/raptim-cpui/src/views/main_view/chrome.rs`. Blank-area and title-bar More menus share a single builder for batch entry, item creation, view switching, sorting, and linked-folder actions.
- `platform::fluent_menu` renders Win32 owner-drawn popup menus at physical screen coordinates using `Segoe UI` (English) or `Microsoft YaHei UI` (Simplified Chinese) and Light/Dark theme colors, scaling content with OS-DPI-anchored damping (`windowing::menu_scale_factor_for`) while keeping borders and dividers proportional to native OS DPI; menu separators set `MFT_OWNERDRAW | MFT_SEPARATOR` (omitting `MIIM_STRING`) so `TrackPopupMenuEx` skips them during keyboard arrow navigation. Windows Native Shell menu runs via `IContextMenu` / `IContextMenu2` / `IContextMenu3`.

## Display Policy & Protection State Machine

Every show or summon entry passes through `DisplayPolicy::allows(source, ticket)`:

1. `bypass == true` (session Game DND bypass) → `Normal`
2. `strict_rule == true` (foreground exe matches strict-protected list) → `Strict`
3. `auxiliary_open == true` (Settings, Editor, inline input, or file dialog open) → `Normal`
4. `fullscreen_geometry`, `SHQueryUserNotificationState` `PresentationMode`, or `RunningD3dFullScreen` when the foreground window is neither maximized nor unambiguously a desktop/shell/windowed app (`!signals.maximized_window && !signals.windowed_foreground`) → `Fullscreen`
5. Otherwise → `Normal`

Protection escalates immediately (bumping `generation` and invalidating stale `ticket`s) and requires the same relaxation candidate for the full debounce interval (3000 ms when `QUNS_BUSY` is active, 900 ms otherwise); when idle with polling stopped, a 120 ms trailing `EvaluateProtection` timer ensures rapid foreground/display bursts never bypass protection. Foreground classification skips `NonRudeHWND` and `DWMWA_CLOAKED` surfaces and recognizes zoomed borderless apps (`IsZoomed`) as `Maximized` when `screen == work` (auto-hide taskbar or taskbar-less secondary monitor). `MainWindowPhase::ProtectedSuspended` saves the `DockAnchor` whenever an unpinned docked window is suspended by protection (whether expanded, natively hidden while collapsed, or `--silent` startup during protection) and shares `restore_dock_collapsed` to keep `WINDOW_MAIN` hidden and re-arm `EdgeWatcher`. The tray tooltip reflects active protection and diagnostics logs `edge-hover-blocked` reasons. Automatic hiding is partitioned across three `AutoHideGuard` predicates: `blocks_edge_auto_collapse()` protects auxiliary windows, search, batch mode, drag-drop hover, and pin; `blocks_focus_loss_hide()` protects auxiliary windows, batch mode, drag-drop hover, and pin (allowing search-mode focus loss to collapse and dismiss search cleanly); and `blocks_launch_hide()` blocks only editor/settings/file-dialog/pin so **Hide after launch** executes immediately before spawning targets from main view, Search, or Recent (sliding back to edge when docked, hiding to tray when floating, and re-showing via `DisplayPolicy` on launch failure). For focus-releasing `Target::Keystroke` and `SystemAction::needs_hide_before_run()` launches, Raptim routes through the dedicated `hide_for_focus_release` path: it records `restore_dock_after_launch` (including any active `summon_return_anchor`), truly hides via `SW_HIDE` to yield Win32 foreground before `SendInput`, and restores the collapsed edge state via `DisplayPolicy::allows(ShowSource::Restore, ticket)` once finished. Closing (`×` / `Alt+F4`) an unpinned docked window collapses back to the docked edge. Since 0.3.14, explicit dismissal uses `edge_dismiss_wait_for_exit` to avoid treating a stationary pointer as re-entry mid-slide; at rest, `EdgeWatcher` uses `AwaitExit` to require actual departure from the current hover zone. Deliberate summons, new drag hovers and genuine re-entry still reveal the panel, and passive collapse can still reverse, while ordinary `hide_all` always clears search/focus/recording first and, when `keep_dock_on_summon` has an explicit `summon_return_anchor`, returns to the dock only after passing `self.allowed(ShowSource::Restore, app)`. Worker `send_keystroke_target()` also aborts with `LaunchError` if `!is_global_shell_or_media` and foreground still belongs to Raptim's PID.

## Windowing & CPUI Software Renderer Bridge

- **Vendored CPUI 0.4.0, `cpui-render 0.4.0`, Windows patches & `&mut dyn` de-monomorphization (`vendor/cpui/`, `vendor/cpui-render/`, `crates/raptim-cpui/src/shell.rs`)**:
  - Root `Cargo.toml` patches `cpui = "0.4.0"` and `cpui-render = "0.4.0"` to `vendor/cpui/` and `vendor/cpui-render/` (`Apache-2.0`, CPU software renderer on `winit` 0.30 + `softbuffer` + `AccessKit` + `harfrust`/`skrifa`/`zeno`, with unused `i18n`, `cpui-icons`, `icu_segmenter*`, and `png` removed) with the following targeted Windows patches and UX refinements:
    1. **Opt-out native hooks**: `Options::native_drop_target(false)` and `Options::native_frame_hooks(false)` keep CPUI from registering its own `IDropTarget` or frame hooks so Raptim retains exclusive ownership of `RegisterDragDrop` (installed on both `WINDOW_MAIN` and `WINDOW_EDITOR`, revoked prior to teardown with a `WM_DESTROY` `RevokeDragDrop` safety net) and `frame_proc`/`shell_proc`.
    2. **Per-window zoom override**: `Options::window_zoom(f32)` / `Context::set_window_zoom(Option<f32>)` lets `SettingsWindow` run at `ScaleMode::Damped` (`0.80` OS-anchored curve, `[0.84, 1.40]`) while `MainWindow` and `EditorWindow` share `ScaleMode::Full`.
    3. **Unfocused show & reliable hide**: `AppControl::show_unfocused` (Win32 `SW_SHOWNOACTIVATE`) plus `ensure_hidden` and `focus_window` resyncing winit's cached `VISIBLE` flag; secondary-window lifecycle is unified in `ChildWindowSlot` (`settings_window` / `editor_window` `open_pending` and `hwnd_initialized`) so end-of-turn `ensure_child_windows_decorated` never clears `open` before `Runner::apply` creates the HWND, guaranteeing first-click opens without stealing focus.
    4. **Raw handle access & deadline wakeups**: `AppControl::window_handle(Window)` retrieves live Win32 `HWND`s (`raw-window-handle`) even while hidden or minimized; `AppControl::wake_at` delivers zero-thread event-loop deadline wakeups.
    5. **Direct default fonts, idle DIB release & lazy touchpad**: `FontSpec::PathIndex` opens `%SystemRoot%\Fonts\msyh.ttc` face indices directly alongside `known_windows_siblings` and deferred monospace italic lookup (zero font-dir scans); Win32 `softbuffer::Surface` is created lazily on first frame and released on `set_occluded(true)` or 2 s idle after `request_app_frame` wakes; `DirectManipulation` touchpad support initializes lazily on first `DM_POINTERHITTEST`.
    6. **UX refinements & zero-alloc motion primitives**: `Response::focus_visible()` separates keyboard focus rings from mouse clicks (no lingering blue border on tab clicks); scrollbars provide a full-track `14 DIP` interactive grab/jump strip (`BAR_MIN = 32 DIP`, 0 steady-frame allocations) in dedicated gutters clear of resize borders (while the main window's group bar and narrow category rail disable CPUI's in-viewport scrollbar via `Scrollbar::None` in favor of outer `6 DIP` auto-hiding slim scrollbars); added zero-alloc animation helpers `animate_length_with` / `snap_length` / `animate_enter`, synced with the Windows system animation setting via `platform::animations_enabled()` (instant transitions when disabled); added `Ui::topmost_widget_at` hit-testing for blank-grid marquee selection; tooltips wait `600 ms` and are suppressed over scrollbars, during active drags, and within `300 ms` after scrolling.
    7. **UI font and text size**  The picker calls `installed_fonts()` on a background thread on first focus and caches the list. A saved `FontSpec::Name` precedes the default font stack. When the font or language changes, including during restore, `AppControl::set_fonts` replaces the shared glyph cache between frames and redraws all windows. `TextScale::Fixed` controls text size independently. Grid layout and icon prefetch share scaled row heights. At text sizes above 115%, settings and editor forms place labels above controls.
  - In addition, `vendor/cpui/` and `crates/raptim-cpui/src/ui_helpers.rs` de-monomorphize container/overlay closures and repeated Fluent builders via stack `&mut dyn FnMut` / `&mut dyn App` adapters (zero API change, zero steady-frame allocations verified by `zero_alloc`).
- **Layered UI scaling & env override (`crates/raptim-core/src/windowing.rs`, `crates/raptim-cpui/src/shell.rs`, `crates/raptim-cpui/src/theme.rs`)**:
  - Atomic `ACTIVE_UI_SCALE_PERCENT` (`80%–175%` validated, `80%–150%` UI in `5%` steps) feeds `effective_scale_factor_for_mode` and `shell::window_zoom_for` (work-area capped, preserving un-clamped baselines via `reconcile_base_logical` with `work < 160` / `rect < 100` transient guards). `platform::fluent_menu` applies `0.45` OS-anchored damping (`0.92×–1.24×`) via `menu_scale_factor_for`, and `FluentPalette` keeps primary `hairline` dividers at 1 OS-DIP with concentric radii.
  - Setting **`RAPTIM_SCALE_FACTOR`** (preferred) or legacy **`SLINT_SCALE_FACTOR`** (fallback) overrides automatic DPI/UI scale computation via `shell::forced_scale_factor()` (clamped to `[0.5, 4.0]`).
- **Dual Win32 subclassing, borderless creation & cross-DPI consistency (`crates/raptim-cpui/src/shell.rs`, `crates/raptim-core/src/platform/window_frame.rs`)**:
  - All windows open borderless with `decorations(false).skip_taskbar(false).visible(false).native_drop_target(false).native_frame_hooks(false)` (Raptim enforces `WS_EX_TOOLWINDOW` before first show to keep windows out of the taskbar while avoiding winit's synchronous `CLSID_TaskbarList` COM IPC on creation).
  - `0xD1A5` (`raptim-core` `frame_proc`): stores all per-HWND frame, dark-mode, rounding/HRGN-clip (including cached `region_rect` and `clip_work`), cloak, layered alpha, resize-mask, and drag state in a single `FrameState` attached via `SetWindowSubclass` `dwRefData` and freed deterministically on `WM_NCDESTROY` (zero `GetPropW` lookups in hot mouse/hit-test paths); after `WM_SIZE` (skipping `SIZE_MINIMIZED`), dispatches `size_region_action` to refresh `WorkAreaRegion` or Win10 `RegionFallback` rounded HRGNs (zero `SetWindowRgn` calls on Win11 `DwmRound` non-`WorkAreaRegion` windows) and exposes `refresh_frame_region` for DPI transitions; intercepts `WM_STYLECHANGING` so winit cannot strip `WS_EX_TOOLWINDOW`; owns `WM_NCHITTEST` natively (**`5 OS-DIP`** side/bottom/top borders and **`16 OS-DIP`** L-shaped corner arms, clear of dedicated scrollbar gutters, dynamically masking docked/collapsed edges), tracks `WM_ENTERSIZEMOVE` / `WM_EXITSIZEMOVE` (resetting `sizing` on `WM_CANCELMODE` and hide); keeps `DOCK_OVERHANG_DIP = 10.0` outside docked edges so compositor-rounded corners stay off-screen; and `decorate()` / `topmost()` check live HWND state before writing (never calling `winit::set_window_level` or CPUI `set_always_on_top`).
  - `0xD1A6` (`raptim-cpui` `shell_proc`): enforces dynamic physical minimums in `WM_GETMINMAXINFO`, intercepts `WM_DPICHANGED` while docked/sliding to swallow spurious neighbor-monitor DPI hijacks into `AppEvent::DockMonitorSync`, and on genuine anchored `WM_DPICHANGED` or floating/expanded `WM_DPICHANGED` calls `refresh_frame_region` after `DefSubclassProc` to keep `WorkAreaRegion`/`RegionFallback` HRGNs synchronized alongside `ScaleChanged` / `DockMonitorSync`; posts `WM_MOVE` / `WM_SIZE` / `WM_EXITSIZEMOVE`, and calls `InvalidateRect` after DWM uncloak or opacity resets.
  - **Hybrid native edge watcher & mapped slide pipeline (`crates/raptim-core/src/platform/edge_watcher.rs`)**: normal docked collapse/reveal cycles keep `WINDOW_MAIN` mapped and slide continuously using `DOCK_OVERHANG_DIP` + `move_clipped` + `finish_edge_motion` + `set_collapsed_appearance` with `MainView`'s built-in strip cross-fade (avoiding `SW_HIDE`/`SW_SHOWNOACTIVATE` DWM rounded-corner rebuilds and cross-window strip flashes). A lazy `edge-dock-watcher` thread (`128 KiB` stack) owns a hidden `Raptim.EdgeSensor` window (Win32 Raw Input `RIDEV_INPUTSINK` + 12 ms throttle + 16 ms trailing sample + `try_cursor()`, automatically falling back to a 32 ms `SetTimer` under `SM_REMOTESESSION` or registration failure) for 0 Hz idle hover detection in the selected corner or edge zones, extended outward to physical `rcMonitor` bounds. The click-through `Raptim.EdgeStrip` overlay displays only while `WINDOW_MAIN` is lazily unopened (`--silent`) or hidden after protection, with cold-wake motion deferred until `PostShowSync`.
  - While a native file/folder picker is open (`file_dialog_open()`), Win32 `WS_EX_TOPMOST` is temporarily lowered on Raptim windows and restored on close so pickers never open behind topmost windows.
- **WIC & zero-`resvg` icon pipeline (`crates/raptim-core/src/icons/`, `crates/raptim-icons-vec/`, `crates/raptim-cpui/src/icons.rs`)**:
  - PNG/JPEG/ICO decoding and PNG encoding run exclusively through Windows native **WIC** (`wic.rs`) paired with a pure-Rust separable 2-pass premultiplied-alpha resampler (`resample.rs`: `Lanczos3` for >2× downscale and 128 px import, `CatmullRom` otherwise), eliminating dark fringes and removing `image`/`png`/`zune-jpeg`/`fdeflate`/`flate2`.
  - `raptim_core::icons::Cache` maintains a 16 MiB `(id, edge)` LRU cache and lazy worker pool (workers exit after 5 s idle); `IconStore` wraps decoded `Arc<[u8]>` buffers into stable-key `cpui::Bitmap` handles with zero pixel copies and trims/clears system bitmaps when hidden or collapsed. All 42 built-in `SystemAction` icons lower at build time in `raptim-icons-vec` (**6,301 B / 6.15 KiB** `.rodata`) and rasterize via the font-free `VectorRasterizer`, with zero `resvg`.
- **Summon placement & cursor-screen target launch (`crates/raptim-core/src/platform/launch_monitor.rs`, `crates/raptim-cpui/src/dock_loop.rs`)**:
  - All toggleable triggers (`Hotkey`, `MiddleClick`, `DesktopDoubleClick`, `TaskbarDoubleClick`) flow through `SummonTrigger::applies_summon_position` and `dismisses_search_on_toggle`: `settings.effective_summon_position() == 0` preserves active/remembered docks; `1` (center) or `2` (at cursor) detaches edge docking and repositions via `shell::move_to_cursor_screen` with cross-DPI rescaling (matching `v0.2.2`), or stores the dock anchor in the explicit `summon_return_anchor` when `keep_dock_on_summon` is enabled (cleared immediately on manual drag/undock, Reset Window Position, or disabling the switch). Launched entries always attach `SEE_MASK_HMONITOR`, and when `launch_on_cursor_screen` is enabled on multi-monitor setups, `edge-launch-relocate` (`128 KiB` stack, `3.5 s` timeout, aborting on D3D fullscreen, excluding elevated/shell/protected windows) relocates newly mapped target windows with DPI scaling and maximize preservation.
- **Shell PIDL lifetime, shortcuts & OLE drop contract (`crates/raptim-core/src/platform/{shell_actions,drop_target,windows_impl}.rs`)**:
  - `SHBindToParent`'s `ppidlLast` is an interior pointer inside the parent `ITEMIDLIST`; Raptim never passes `child` to `CoTaskMemFree` and keeps the parent `Pidl` alive until `GetUIObjectOf` finishes.
  - `resolve_lnk_file()` and `effective_working_dir()` expand `%VAR%` environment variables (falling back to the executable's parent directory when invalid), and `create_shortcut_in()` exports `.url` `Target::Shortcut` entries as validated `.url` copies.
  - Web and app links share the v2 `Target::Url` representation. `normalize_url_input` distinguishes explicit links from bare domains that need HTTPS. `ShellExecuteExW` and `.url` export share `sanitized_url_for_shell`. It canonicalizes HTTP(S) URLs and passes app links as a single target with repeated slashes, parameters and percent escapes intact.
  - `drop_target` negotiates incoming `dwOKEffects` (`DROPEFFECT_COPY` → `DROPEFFECT_LINK` → `DROPEFFECT_NONE`, never `DROPEFFECT_MOVE`) and parses `text/x-moz-url` into `ExternalDrop::BrowserUrl { url, title }`.
  - A background worker reads disk shortcuts, follows a plain `.lnk` one level to a local `.url` and prefers the local resource specified by `IconFile` and `IconIndex`. Only newly added app links with missing icons need protocol icon lookup. On release, `FileGroupDescriptorW` and `FileContents` (`HGLOBAL` or `IStream`) can supply the name and link of a single virtual `.url`. Both sources share the 64 KiB limit and `parse_url_shortcut`.
  - `Registration::with_file_hint` queries the offered format on entry, reuses the hint during hover and checks the decoded payload and final point at release. A visible, eligible program card in a writable category receives individually quoted paths in a temporary launch target. The normal policy, hide and completion logic handles the launch. Categories and blank space route to the import queue.
  - Hover feedback and release share hit testing. The launcher outlines the visible part of the target card, sidebar category or waterfall header. Sticky headers take precedence. Scrolling updates the target even when the pointer stays still.
  - An OLE hover on the visible strip of an existing launcher window uses a one-shot deadline and the `ShowSource::EdgeHover` check for unfocused reveal. Leaving, dropping or hiding cancels the timer. A new docking generation invalidates pending requests.

## Unit & Compatibility Test Distribution

`scripts/verify.ps1` runs **464 tests** by default across 65 source files with unit tests and the `tests/compat_v023.rs` integration suite. The table counts these default tests. The local ZIP and live GitHub download checks run separately. The vendored crates have their own suites with 163 tests in `vendor/cpui` (157 unit and 6 `zero_alloc`) and 188 unit tests and 169 doc tests in `vendor/cpui-render`.

| Scope | Tests | Module paths | Key verified invariants |
| --- | ---: | --- | --- |
| `crates/raptim-core` | **277** | 45 files (`model`, `paths`, `storage/tests`, `search`, `pinyin_table`, `url_norm`, `zip_read`, `icons/{cache_tests,system}`, `importing`, `data_import/{mod,apply,portable,rolan,maye}`, `launch`, `i18n`, `menus`, `policy`, `summon`, `docking`, `windowing`, `gestures`, `hotkey`, `session/{tests,scheduling_tests}`, `diagnostics`, `platform/*`) | Web and app link validation, shortcut imports, pure-Rust ZIP/DEFLATE/CRC-32 extraction, static Pinyin table parity, `LayoutMode` & show-mode in `dup_key`, SQLite CRUD/covering-index/online backup/legacy JSON restore/authoritative `linked_folders`/single-transaction import & checked batch icon writes, external launcher data import & Rolan 1.x / Maye parsing, Pinyin & multi-word ranking, WIC decode/encode & SSE2 premultiplied-alpha resampling, 16 MiB LRU cache & idle worker exit, localized strongly-typed `BuiltMenu`/`MenuCommand` routing, `DisplayPolicy` & three-way `AutoHideGuard`, four-layer summon & double-click state machine, `DockAnchor` corner snapping, hover areas & damped scaling, drag/IME/hotkey & aliases, redacted diagnostics, SHA-256 & in-place updater staging/rollback/cleanup, and Win32 pure logic (`FrameState`, `IDataObject`, `MiddleClickMachine`, `launch_monitor`, `SPI_SETWORKAREA`) (plus 2 `#[ignore]` live/archive smoke tests) |
| `crates/raptim-cpui` | **160** | 16 files (`lib`, `shell`, `dock_loop/{tests,ui_flow}`, `state`, `theme`, `icons`, `ui_helpers`, `views/{mod,main_view/tests,editor_view/tests,settings_view/{tests,logic},tools_view/{tests,logic}}`, `offscreen`) | CLI flag contract (incl. `--self-check` / `--wait-pid` / `--cleanup-old` / `--updated-from`), `RAPTIM_SCALE_FACTOR`/`SLINT_SCALE_FACTOR` parsing, Windows patch option flags & `0.80` Settings damping, `SC_KEYMENU` filtering rules, `ChildWindowSlot` first-click child-window multi-turn tests, corner reveal area changes and stale event filtering, two-phase pre-paint edge reveal & 0 Hz idle plan, named `spawn_callback` worker delivery, Fluent palette tokens, sliding nav indicators & outer auto-hiding nav scrollbars, waterfall drop targets during scrolling, marquee selection & batch-drop conflict preflight, zero-copy `IconStore`, `.rsrc`/fallback logo loading, main-window phase guard, 120 ms throttle & linked-sync generation guards, `type_to_search` passive IME commit & clear collapse, Editor keystroke recorder & special-key catalog, update-install state machine, Settings/Editor/Tools pure logic, and `offscreen` smoke tests |
| `examples/ui_preview` | **11** | 3 files (`main`, `compose`, `scenes`) | Offscreen preview CLI, frame composition, premultiplied Lanczos3 overview downscaling, and end-to-end CPUI offscreen render + WIC PNG encoding |
| `tests/compat_v023.rs` | **7** | `tests/compat_v023.rs` + `tests/fixtures/` | v0.2.3 SQLite v2 library loading, non-unique `dup_key` index, snapshot & legacy JSON v2 restore, strict `#[serde(deny_unknown_fields)]` backward-parse mirror, and path/instance/autostart contracts |
| `crates/raptim-icons-vec` | **9** | `crates/raptim-icons-vec/src/lib.rs` | Distinct geometry & badge RGB verification for all 42 `SystemAction` icons, official Rust/CPUI logo rasterization, `cpui-render` output checks, and static table size bound (< 32 KiB) |

## Security & Network Boundaries

- **Offline-first**: Beyond explicit user link clicks in About, manual **Check for updates** (read-only `GET https://api.github.com/repos/KHWLGH/Raptim/releases/latest`, 256 KiB cap, strictly validated against this repo's Releases URL namespace, never auto/forced-updating), and user-initiated **Update now** (direct WinHTTP HTTPS only with `WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP` and `github.com` / `*.githubusercontent.com` final-URL allowlist; pure-Rust FIPS 180-4 SHA-256 verification against `SHA256SUMS.txt`; whitelisted `zip_read` extraction of `raptim.exe` / `LICENSE` / `THIRD_PARTY_NOTICES.md`; `--self-check` smoke check and rolling `raptim-pre-update-backup.db` snapshot; post-exit same-volume `MoveFileExW` atomic rename-in-place with automatic rollback), the only outbound requests are HTTP(S) website favicon fetches when saving new or changed addresses, dropping new web links or manually refreshing icons via WinHTTP `GET`. Startup backfill skips websites. App links use `AssocQueryStringW` to locate the local handler and share its fallback icon per protocol within each batch. The main window’s disk file import queue passes `fetch_favicons = false`. Browser links, text drops and virtual `.url` files trigger a favicon request only for newly added sites with missing icons. Bulk imports from other launchers use local resources only.
- **Web icon limits (`crates/raptim-core/src/platform/web_icon.rs`)**: Accepts only `http`/`https`, enforces HTTP `2xx`, caps HTML at 256 KiB, image download at 1 MiB, stored icon at 200 KiB, timeout at 10 s per URL, and dimensions within 16–4096 px (scaled and WIC-encoded to ≤ 128 px PNG).
- **URL sanitization & redacted logs (`crates/raptim-core/src/{model,url_norm,platform/windows_impl,diagnostics}.rs`)**: Both `normalize_url()` and `Target::Url::validate()` reject whitespace, control characters, `"`, `<`, `>`, and `\`, and `launch_with_cursor_screen()` checks protocol restrictions and canonicalizes web URLs via `url_norm` (Win32 IDN) before `ShellExecuteExW`. `diagnostics::redact` applies raw, verbatim, and normalized `DATA_DIR` / `USERPROFILE` prefixes in descending length order so an ancestor `--data-dir` never breaks `<用户>` redaction in `error-log.txt` or `protection-log.csv`.
