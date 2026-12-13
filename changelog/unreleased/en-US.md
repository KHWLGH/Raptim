# Unreleased

## Added

- **EXE / DLL icon resource picker**: Added an **EXE/DLL** icon library button in the Editor window and extended file selection / drag-drop to accept `.exe`, `.dll`, `.icl`, `.cpl`, `.scr`, `.ocx`, and `.mun` icon containers. Multi-icon binaries open an in-window Fluent icon grid overlay with quick switches for the current target, `shell32.dll`, `imageres.dll`, or browsing another file.
- **Folder-linked subcategories (read-only mirror, event-driven sync)**: Right-click any subcategory to link it to a local folder and automatically load subfolders (click to open), files, shortcuts, and apps. Instead of running a resident filesystem watcher, Raptim performs async differential scans on startup, when entering the category, when expanding it in waterfall view, or via **Refresh Linked Folder**, keeping cached icons for unchanged items. Linked categories operate as read-only mirrors (in-app editing, manual additions, deletions, and drops are disabled) and can be unlinked at any time.

## Fixed

- **Fixed waterfall layout glitch when collapsing lower categories**: Migrated the main item grid from Slint `ListView` to an exact-height `ScrollView` with Rust-side visible-row windowing, standalone `WaterfallSection` sticky headers, and scroll clamping/anchoring on fold/shrink, eliminating cases where top categories disappeared and scrollbars/wheel stopped working.
- **Fixed undersized icons for `.vbs` / legacy document types and `shell32.dll`**: Added Windows 10/11 `%SystemRoot%\SystemResources\*.mun` resource fallback to the PE icon parser, detected Explorer's 256 px framed box around legacy centered 48 px icons from `IShellItemImageFactory` to re-query crisp unframed icons, and expanded high-DPI `SHIL_JUMBO` corner trimming up to 96 px.
