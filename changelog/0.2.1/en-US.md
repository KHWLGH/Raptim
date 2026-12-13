[简体中文](zh-CN.md) | **English**

# 0.2.1 - 2026-12-13

## Added

- **EXE / DLL icon resource picker**: Added an **EXE/DLL** icon library button in the Editor window and extended file selection / drag-drop to accept `.exe`, `.dll`, `.icl`, `.cpl`, `.scr`, `.ocx`, and `.mun` icon containers. Multi-icon binaries open an in-window Fluent icon grid overlay with quick switches for the current target, `shell32.dll`, `imageres.dll`, or browsing another file.
- **Folder-linked subcategories (read-only mirror, event-driven sync)**: Right-click any subcategory to link it to a local folder and automatically load direct subfolders (click to open), files, shortcuts, and apps (up to 500 items, skipping hidden/system files and noise like `desktop.ini`). Instead of running a resident filesystem watcher, Raptim performs async differential scans on startup, when entering the category, when expanding it in waterfall view, or via **Refresh Linked Folder**, keeping cached icons for unchanged items. Linked categories operate as read-only mirrors (in-app editing, manual additions, deletions, and drops are disabled); unlinking clears the mirrored list while keeping all original files on disk untouched.

## Fixed

- **Fixed waterfall layout glitch when collapsing lower categories**: Migrated the main item grid from Slint `ListView` to an exact-height `ScrollView` with Rust-side visible-row windowing, standalone `WaterfallSection` sticky headers, and scroll clamping/anchoring on fold/shrink, eliminating cases where top categories disappeared and scrollbars/wheel stopped working.
- **Fixed undersized icons for `.vbs` / legacy document types and `shell32.dll`**: Added Windows 10/11 `%SystemRoot%\SystemResources\*.mun` resource fallback to the PE icon parser, detected Explorer's 256 px framed box around legacy centered 48 px icons from `IShellItemImageFactory` to re-query crisp unframed icons, and expanded high-DPI `SHIL_JUMBO` corner trimming up to 96 px.
- **Fixed group bar jumping and drop misplacement when moving groups**: Distinguished navigation drop modes so the 350 ms spring-load timer only runs when dragging items into another group/category (never while reordering groups or subcategories), updated group/category `VecModel`s in place so Slint repeaters no longer recreate nodes or reset horizontal scroll to `0`, switched active group scrolling to minimal reveal-into-view with proper 28 px `ScrollView` height, and computed drop half directly from release coordinates.
- **Fixed missing horizontal scrollbar when top-level groups overflow**: Added a dedicated slim Fluent horizontal scrollbar directly beneath the group tabs whenever groups exceed the visible width (without overlapping tabs or drag targets, supporting thumb drag and track jump-click), enabled mouse-wheel horizontal panning over the group bar when **Cycle tabs with wheel** is off, and auto-scrolled newly created groups into view.

## Performance & Maintenance

- Added unit tests covering waterfall fold scroll anchoring and row windowing, PE / `.mun` icon extraction and legacy shell frame detection, linked-folder scanning and read-only mirror storage (including unlink clear), group reordering, and navigation drop / minimal tab scroll math. Streamlined the README preview showcase to a curated, zero-duplication set of 36 bilingual screenshots while expanding the offscreen preview tool to 28 scenes (adding the icon library picker and folder-linked subcategory scenes).
