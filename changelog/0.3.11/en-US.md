# 0.3.11 - 2026-12-29

[简体中文](zh-CN.md) | **English**

> **Back up your database before upgrading.** Version 0.3.11 opens 0.3.10 databases directly. If you enable any new 0.3.11 setting (**Delete items without confirmation**, **Single-line icon labels**) or assign a custom group/category icon, 0.3.10 will reject the unknown settings field on downgrade. Use your pre-upgrade backup to [roll back](../../docs/en/USAGE.md#backups-exportrestore-and-troubleshooting).

## Added

- Added the **Delete items without confirmation** setting under **Settings → General → Launch & system** (off by default, #28): single and batch item deletions skip the confirmation modal while preserving 8-second undo and switching the item context menu label to **Delete**; group and category deletion still asks to confirm.
- Added **Single-line icon labels (grid view)** (#27): configurable globally in **Settings → General → View** and per category via the **View** menu, using uniform compact row heights (`62 / 74 / 88`) with single-line ellipsis and full-name hover tooltips.
- Added custom icons for groups and categories (#27): right-click a group or category and choose **Set Icon…** (24 curated vector presets or local images, `.ico`, or `.exe`/`.dll` containers downscaled to `≤ 32 px` PNG), with **Clear Icon** shown when set; rendered across group tabs, the category rail (widening automatically to `92 DIP` when icons are present), and waterfall headers while keeping SQLite `user_version = 2` and the 4-column `collections` schema unchanged.

## Fixed

- Fixed stale `HRGN` clips on resize and DPI changes for Windows 10 rounded corners (`RegionFallback`) and docked `WorkAreaRegion` windows (#29): refreshes cached `region_rect` / `clip_work` after `WM_SIZE` (skipping minimized state) and genuine `WM_DPICHANGED` transitions via `refresh_frame_region`, keeping zero `SetWindowRgn` calls on Win11 `DwmRound` non-`WorkAreaRegion` windows.
- Fixed corner-dock hover reveal dead zones (#25): replaced single-rect hotzones with composite `RevealHotzone` pairing the `14 DIP` corner tip (extended to physical monitor bounds) with a full-panel-height `6 DIP` docked side-edge trigger strip, without expanding horizontally along top or bottom bars.
- Fixed busy/changed-selection errors being silently dropped by `set_active_batch_error` when skipping the batch delete confirmation modal (#28); they now surface via the status toast.

## Performance & Maintenance

- Added two offscreen preview scenes (`main-single-line-icons` and `main-collection-icon-picker`) in both languages and themes (34 → 36 scenes total).
- Synced bilingual usage, architecture, development, and performance documentation along with README preview screenshots; no new dependencies were added (`Cargo.lock` updates only the 4 workspace package versions).
