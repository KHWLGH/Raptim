[简体中文](zh-CN.md) | **English**

# 0.3.7 - 2026-12-25

## Added

- Independent views per group/category: switching icon size, icon labels, tile cards, or list modes from the View menu or `Ctrl+wheel` now applies only to the current subcategory (or current group in waterfall mode). Collections without a custom view follow the global defaults in **Settings → Appearance**, which now exposes **Default view mode** and **Default icon size** controls alongside **Reset per-category views**.
- Hold the left mouse button on non-grid blank space outside the title bar (blank parts of the group/category bars and gaps between tabs) to drag the window using the same threshold and edge-docking behavior as title-bar dragging. Tabs, item cards, buttons, scrollbars, item grid blank space (reserved for marquee selection), and window resize edges are unaffected.
- Added **Double-click blank desktop to summon** and **Double-click blank taskbar to summon** (both off by default): passively observes left clicks without swallowing them, follows Windows double-click timing/distance metrics, and verifies blank background containers via UI Automation on a dedicated lazy background thread so desktop icons, taskbar buttons, and tray icons remain unaffected.
- New Edge Docking switch **Keep docked edge/corner position** (off by default): when enabled, summoning to **Center** or **Cursor** floats temporarily and ordinary hiding returns to the remembered edge/corner through the `DisplayPolicy` gate; manually dragging away/re-docking, clicking **Reset window position**, or disabling the switch updates or clears the saved anchor.

## Changed

- Refactored summoning into a four-layer pipeline (`SummonTrigger` → `DisplayPolicy` gate → placement / explicit `summon_return_anchor` → `hide_all` vs. `hide_for_focus_release`), and reorganized **Settings → Window** into four grouped cards (**Keyboard Summon**, **Mouse Summon**, **Summon Position & Edge Docking**, and **Window & Pin**). Both the mouse hook and UIA blank-hit-test worker start lazily only when enabled.
- Wheel tab-cycling and `Ctrl+Tab` now cycle subcategories only within the current top-level group instead of jumping into neighboring groups, and do nothing when the current group has only one subcategory.
- Unified icon grid column and row bottom gaps to `6 DIP` (matching tile card spacing) to balance card hit area and marquee drag gaps.
- Marquee selection and batch dragging in the item grid: left-dragging from card gaps or blank workspace space draws a marquee box (`Ctrl` adds to selection without entering checkbox batch mode). Dragging any selected card onto a group tab, category tab, or another category's card atomically batch-moves all selected items (`Ctrl` copies), rolling back unchanged with a reason on duplicate conflicts.

## Fixed

- Fixed marquee selection leaving stale keyboard focus so pressing `Enter` could launch a previously focused item; added `Esc` selection clearing, `Delete` batch-delete confirmation for non-batch multi-selections, and selection cleanup on group/category switches and search open.
- Fixed marquee selection hitting off-screen virtualized cards or cards occluded behind sticky waterfall headers, and prevented scrollbar drags in batch mode from clearing checked items.
- Fixed multi-selection drag preview missing duplicate clashes on sibling items or intra-batch duplicates, and routed cross-category card-slot drops through atomic `batch_entries` after checking read-only linked destinations first.
- Fixed `migrate_delete` (including dropped empty default categories) and `replace_library` backup restore leaving dangling per-collection view overrides that could leak onto newly created categories reusing the freed ID.
- Fixed **Keep docked edge/corner position** skipping true `SW_HIDE` focus handoff for focus-releasing `Keystroke`/system actions, bypassing `DisplayPolicy::allows`, and preventing manual drag-off undocking.
- Removed middle-button window dragging (which conflicted with global middle-click summon hook interception) and switched blank drag-zone tracking to double-buffered swap/clear to reuse vector capacity across frames.

## Performance & Maintenance

- Removed leftover frontend-migration dead code and all module-level `#[allow(dead_code)]` suppressions, consolidated native file/folder pickers onto `run_file_dialog`, and standardized background workers on named `spawn_bg` / `spawn_callback` helpers with diagnostic spawn-error logging.
- Replaced legacy integer menu and UI action protocols with strong types (`LayoutMode`, `MenuKind`, `MenuCommand`, `BuiltMenu`), unified mutually exclusive main-window dialogs into a single `MainModal` enum, and extracted a shared non-generic category-tree selector into `ui_helpers`.
- Modularized `dock_loop`, `settings_view`, and `platform/windows_impl` into focused submodules, unified `SettingsWindow` / `EditorWindow` lifecycle under `ChildWindowSlot`, and consolidated 15 scattered `Raptim.*` Win32 `SetPropW` window properties in `0xD1A5` `frame_proc` into a single `dwRefData`-backed `FrameState` freed deterministically on `WM_NCDESTROY` (eliminating hot-path `GetPropW` lookups and dead legacy `OS_DIRTY` tracking).
- Split oversized inline test modules into sibling files (`storage/tests.rs`, `icons/cache_tests.rs`, `session/{tests,scheduling_tests}.rs`, `dock_loop/tests.rs`, and `views/{main,editor,settings,tools}_view/tests.rs`), and added a test-only unified offscreen harness in `raptim-cpui` (`test_harness.rs`) combining AccessKit semantic queries/actions, layout invariants, and `on_update` multi-window closed-loop pumping; refactored existing UI tests onto the harness and added coverage for `tools_view` overlays, all 4 Settings tabs across sizes/scales, all 8 Editor target kinds & overlays, cross-window add/save and dirty-close confirmation flows, and all 32 `ui_preview` scenes.
- Added GitHub Actions CI workflow (`.github/workflows/ci.yml`) running three parallel jobs on `windows-2025`: `verify-msvc` (release gate, `--self-check`, and headless `ui_preview` smoke render), `verify-gnu` (MinGW GNU target gate and `--self-check`), and `msrv` (Rust `1.92.0` workspace check).
