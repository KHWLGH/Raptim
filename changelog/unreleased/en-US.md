[简体中文](zh-CN.md) | **English**

# Unreleased

## Added

- **Global hotkey toggle & conflict-free middle-click summon/hide**: Added **Enable global hotkey** (on by default; disabling unregisters the hotkey and collapses the shortcut row) alongside **Middle-click to show/hide** (off by default), **Trigger mode** (**Long-press (rec.)** by default, or **Single click**), and **Scope** (**Anywhere** / **Desktop & taskbar**) under **Settings → Summon**. Driven by a lazily spawned `edge-mouse-hook` thread (`128 KiB` stack, `WH_MOUSE_LL`) and pure `MiddleClickMachine` state machine: intercepting long-press captures `WM_MBUTTONDOWN` and triggers cleanly at `240 ms` within `6 px` without triggering browser auto-scroll or closing tabs, while early releases or drag/wheel/L-R/modifier cancellations replay native input via `RAPTIM_REPLAY_MAGIC`-tagged `SendInput` (and pass straight through over elevated admin windows due to Windows UIPI); **Desktop & taskbar** leaves in-app middle-clicks untouched except when hiding an open Raptim window. Automatically unhooks during shortcut recording or strict Game DND (`Protection::Strict`), with tray tooltip fallback (`Middle-click` / `Raptim`).
- **Three-mode summon positioning**: Upgraded **Follow cursor on hotkey** to **Summon position** (**Last position** / **Cursor screen center** / **At cursor**), applying to both global hotkey and middle-click while cleanly detaching docked windows and adapting to mixed-DPI displays, with seamless backward compatibility for legacy `summon_at_cursor` configs via `effective_summon_position()`.
- **Configurable edge reveal delay & button-held suppression**: Added **Edge reveal delay** (`24 ms` / `120 ms` default / `240 ms` / `400 ms` presets, validated `0–1000 ms`) under **Settings → Edge & Window**, automatically suppressing edge reveal while mouse buttons are held down (except when dragging external files onto the strip).

## Changed

- **Six-tab Fluent card layout in Settings**: Reorganized Settings into **General / Summon / Edge & Window / Game DND / Data / About** using a reusable `SettingsSection` card component, collapsing dependent sub-options under global hotkey, middle-click, and edge auto-hide toggles, and updating command routing and preview scenes (`settings-edge`).
- **Settings damped scaling curve & pre-sizing**: Updated `settings_scale_ratio` to an OS-DPI-anchored `0.50` damping curve (`0.90×–1.25×`) and pre-sized new `SettingsWindow` instances via `initial_child_logical_size(..., ScaleMode::Damped)` so text and controls scale smoothly without an initial 100% size flash.

## Fixed

- **1:1 physical icon resampling & integer pixel font alignment**: Switched display icon sizing to 1:1 physical pixel targets (`target_physical_edge`) with premultiplied-alpha `Rgba<u16>` resampling (`Lanczos3` for `> 2×` downscales, `CatmullRom` otherwise including gentle upscales, shared with `36×36` drag ghosts) to eliminate dark alpha fringes and clipping; normalized all fractional Slint font sizes (`11.5px`/`12.5px`/`14.5px` → `12px`/`13px`/`14px`) and rounded `popup-font`/`tip-font`/`tip-title-font` to integer `1px` steps to prevent uneven software-renderer truncation.
- **Window shrink defense across dock/undock & DPI changes**: Set static `MainWindow` minimum bounds (`320px × 360px`) to eliminate dynamic `layout_constraints()` thrashing; updated `app_input.rs` `ScaleFactorChanged` to recompute target physical sizes via `dpi_changed_physical_size` + `inner_size_writer.request_inner_size` + `sync_logical_size`; guarded `reconcile_base_logical` and `save_window` against transient tiny/minimized geometries (`work < 160` or `rect < 100`); and switched `clamp_to_work_area` and `sync_dock_geometry_with` to live HWND bounds instead of stale `window.size()` (fixing `stay_hidden` docked geometry alignment).

## Performance & Maintenance

- **Multi-edge `(id, edge)` icon cache & schema compatibility**: Upgraded `icons::Cache` to `(i64, u32)` entries with a `16 MiB` LRU cap so grid icons and `24`-DIP search-list icons coexist cleanly without evicting each other; preserved `user_version = 2` / `format_version = 2` for all new `Settings` fields with unit tests covering `MiddleClickMachine` intercept/replay transitions, desktop/taskbar class matching, premultiplied resampling, multi-edge cache coexistence, shrink defense, and legacy config compatibility.
