[简体中文](zh-CN.md) | **English**

# 0.2.2 - 2026-12-14

## Added

- **Option to hide icon labels in icon grid view**: Added a persistent **Show icon labels** toggle (enabled by default) under **Settings → General → Appearance** and the **View** submenu (automatically disabled while in list view to indicate grid-only scope). Disabling it hides label text across Small, Medium, and Large icon modes and compacts cell dimensions to eliminate excess whitespace while keeping hover tooltips intact and leaving list mode and search unaffected.
- **Option to disable edge hover reveal**: Upgraded **Reveal delay** under **Settings → Window → Edge auto-hide** into **Hover reveal** with an **Off (Manual only)** option alongside `24 / 120 / 240 / 400 ms` (enabled by default at `120 ms` and persisted separately via `edge_hover_reveal`, preserving the chosen delay when re-enabled). When disabled, moving the pointer into the collapsed edge region no longer expands the window while manual summoning (hotkey, middle-click, tray, or second instance) and edge auto-collapse continue working independently, and high-rate idle cursor polling stops while collapsed.

## Fixed

- **Fixed undersized icons when dragging `.vbs` files or their shortcuts directly**: Upgraded `IShellItemImageFactory` thumbnail frame detection and fallback cropping to dynamically strip Windows 10/11 multi-pixel translucent outer borders (5 px+ and thicker high-DPI borders) separated by a transparent moat, and rejected still-framed intermediate re-queries (such as 64 px) so native unframed 48 px icons are extracted cleanly.

## Performance & Maintenance

- Added unit tests covering multi-pixel / high-DPI translucent shell frame detection, live `.vbs` icon extraction, persistence and legacy backup compatibility for `show_icon_labels` and `edge_hover_reveal`, view submenu routing, and edge hover-reveal / idle polling gates. Expanded the offscreen preview generator to 29 scenes (adding `main-icon-only`) and refreshed the bilingual docs and preview screenshots.
