[简体中文](zh-CN.md) | **English**

# 0.3.1 - 2026-12-21

## Added

- Added a **Tile Cards · Grid** view mode under **View** (24 px icon on the left, single-line label on the right, responsive multi-column elevated cards with larger click targets), mutually exclusive with Icon Grid and List views; `Settings::tile_view` defaults to `false` and is omitted when false to stay fully compatible with v0.2.3 on-disk contracts. **Show Icon Labels** is automatically disabled while Tile Cards is active, and waterfall sections, drag reordering, batch mode, and keyboard navigation all work seamlessly.
- Added `main-tiles` (`720×540`) and `main-search-wide` (`820×540`) offscreen preview scenes in `examples/ui_preview` (31 scenes total) and refreshed the 44 bilingual preview screenshots referenced by the READMEs.

## Changed

- Refined the main titlebar search bar: narrow windows (`< 520 DIP`) keep the clean magnifying-glass icon button on the left; wide windows (`≥ 520 DIP`) show a centered Fluent search bar (`260–540 DIP`, ~52% of window width, crisp surface/border with no inner `Ctrl+F` text and blank drag space on both sides). When expanded, narrow windows keep the search icon and input left-aligned with the scope selector on the right, while wide windows expand in the same centered slot, keep Add and Pin visible, and center a width-bounded search results card.
