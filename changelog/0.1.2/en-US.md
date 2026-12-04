[简体中文](zh-CN.md) | **English**

# 0.1.2 - 2026-12-04

## Added

- Added a **UI size** scaling selector under **Settings → General** (`90% Compact`, `100% Default`, `115% Comfort`, `125% Large`, `150% X-Large`) plus `Ctrl+=` / `Ctrl+-` / `Ctrl+0` live zoom shortcuts in the main window, scaling all windows, controls, and owner-drawn context menus proportionally.
- Added a single-line **Compact · 1 Line** list layout under **List View** (in both the title-bar **More** menu and blank-area context menu) for higher item density, plus the matching `main-list-compact` headless UI preview scene.

## Changed

- Standard two-line list view now shows each entry's trimmed single-line remarks on the second line, falling back to the target path or URL only when notes are empty.
- Tightened proportions across the main window (default `396×540`, min `320×360`), title bar (`34 px`), group strip, category sidebar (`76 px`), editor (`430×510`), settings (`560×420`), and in-window overlays for a more compact desktop-utility footprint.
- Replaced direct `rfd`, `tray-icon`, and `arboard` dependencies with native Win32 COM dialogs, `Shell_NotifyIconW` tray integration (loading `raptim.ico` directly from executable resources and removing `ui/icons/raptim-tray.png`), and native clipboard APIs; release panics log diagnostics and show a native message box before aborting.

## Fixed

- Eliminated redundant `.\..\..\..` dot prefixes in relative path conversion: climbing multiple ancestors or reaching the drive root now emits clean Windows drive-root-relative paths (e.g., `\Program Files\...`) while staying backward-compatible with legacy relative paths and `Target::validate()`.
- Fixed vertical icon misalignment in standard list, compact list, and search result rows.
- Relocating an item now clears its stale icon and re-extracts for the new target, while single and batch path conversions preserve existing stored icons.

## Performance & Maintenance

- Startup and metadata refreshes now load entry metadata and icon-presence flags only (`Store::take_initial_state` / `entries_meta` / `icon_bytes`), fetching icon BLOBs lazily for the visible viewport and editor instead of keeping every icon BLOB in RAM; background icon decode constructs `SharedPixelBuffer` directly for zero-copy UI handoff; `SearchIndex` now initializes lazily on the first non-empty search and tracks changes via `u64` fingerprints instead of cloning source strings.
- Reduced Slint generated component duplication, losslessly PNG-compressed high-resolution frames in `ui/icons/raptim.ico`, and enabled `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, and MSVC `/OPT:REF` `/OPT:ICF` `/DEBUG:NONE`, shrinking the single-file release executable from `18.16 MiB` to `12.11 MiB` (-33.3%).
- Configured `[profile.dev]` with `debug = false` and `incremental = false` (plus `debug = false` for dependencies and build overrides) to dramatically reduce local `target/` development disk usage, and losslessly recompressed tracked `docs/previews/` screenshots.
