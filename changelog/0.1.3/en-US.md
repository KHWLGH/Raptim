[简体中文](zh-CN.md) | **English**

# 0.1.3 - 2026-12-05

## Added

- **Manual read-only GitHub Releases update check**: Added a **Check updates** button in **Settings → About** that performs an on-demand read-only query to `api.github.com/repos/KHWLGH/Raptim/releases/latest` (never runs on startup, never auto-updates or forces upgrades). When a newer stable release is found, it displays a strictly non-persistent inline notice bar with a browser link validated to this repository's Releases namespace that clears automatically on Download, Dismiss, switching tabs, closing Settings, or after 15 seconds.

## Changed

- **Fine-grained 5% UI scaling & sleeker Settings proportions**: Upgraded **UI size** from 5 coarse presets to fine-grained `80%–150%` scaling in `5%` increments via slider (live percentage preview, applies on release), `−` / `+` steppers, one-click `100%` reset pill, and `Ctrl+=` / `Ctrl+-` / `Ctrl+0` shortcuts in both Main and Settings windows. All windows scale uniformly with work-area fitting and preserved un-clamped base logical sizes, while tightening the Settings window default size to `520×400` (min `470×340`) so it stays well-proportioned when scaled up.
- **OS-DPI-anchored damped transient surfaces**: Owner-drawn context/"More" menus and hover tooltips now follow a bounded `0.95×–1.12×` OS-DPI damping curve, while in-window dropdown popups follow `0.96×–1.16×` with automatic upward flipping and right-edge alignment (with `ScrollSelect` providing scrollable overflow for dynamic lists)—keeping transient UI crisp at small scales without overflowing at large scales.
- **Native edge resizing & docked anti-collapse grace**: Switched frameless resizing to native Win32 `WM_NCHITTEST` (`8 OS-DIP` side/bottom edges, `6 OS-DIP` top edge, `18 OS-DIP` L-shaped corner arms with zero widget cursor fighting, plus subtle title-bar/Settings scrollbar clearance) and added `WM_ENTERSIZEMOVE` / `WM_EXITSIZEMOVE` tracking. Hovering a resize border, actively resizing, or just releasing a resize pauses docked auto-collapse, and a `16 OS-DIP` outer edge-grab cushion prevents docked windows from collapsing while aiming at the border.

## Fixed

- Fixed visual disharmony under large UI scales: crisp 1 OS-DIP primary dividers/elevated strokes, DWM-concentric large-card radii and balanced shadows, and OS-DPI calculation for docked edge overhangs and fallback/clip rounded regions.
- Fixed stale Slint logical bounds after work-area-clamped scale switches, lingering dropdown popups during rescaling/resizing, docked top/inner edge resizes snapping back to previous coordinates via `sync_dock_geometry`, and control height/vertical-alignment mismatches across the search bar, Game DND input row, Editor type/run-mode selectors, broken-items panel, and About version badge; added compact two-row wrapping for narrow Settings windows and slightly taller 2-line grid labels to prevent fractional-DPI clipping.

## Performance & Maintenance

- Separated non-scrolling `SettingsSelect` from single-instance `ScrollSelect`, hoisted shared popup/tooltip metric tokens into global `Theme`, and eliminated duplicate narrow-layout button trees in Settings to keep Slint codegen and the single-file release executable compact.
