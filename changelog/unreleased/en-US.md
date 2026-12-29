# Unreleased

## Added

- Added the **Delete items without confirmation** setting under **Settings → General → Launch & system** (off by default, #28): single and batch item deletions skip the confirmation modal while preserving 8-second undo and switching the item context menu label to **Delete**; group and category deletion still asks to confirm.
- Added **Single-line icon labels (grid view)** (#27A): configurable globally in **Settings → General → View** and per category via the **View** menu, using uniform compact row heights with single-line ellipsis and full-name hover tooltips.
- Added custom icons for groups and categories (#27B): right-click a group or category and choose **Set Icon…** (24 curated presets or local images, `.ico`, or `.exe`/`.dll` containers downscaled to ≤ 32 px PNG), with **Clear Icon** shown when set; rendered across group tabs, the category rail, and waterfall headers while keeping SQLite `user_version = 2` and the 4-column `collections` schema unchanged.

## Fixed

- Fixed stale `HRGN` clips on resize and DPI changes for Windows 10 rounded corners (`RegionFallback`) and docked `WorkAreaRegion` windows (#29): refreshes cached `region_rect`/`clip_work` after `WM_SIZE` and genuine `WM_DPICHANGED` transitions via `refresh_frame_region`, keeping zero `SetWindowRgn` calls on Win11 `DwmRound` non-`WorkAreaRegion` windows.
- Fixed corner-dock hover reveal dead zones (#25): replaced single-rect hotzones with composite `RevealHotzone` pairing the corner tip (extended to physical monitor bounds) with a full-panel-height docked side-edge trigger strip, without expanding horizontally along top or bottom bars.
