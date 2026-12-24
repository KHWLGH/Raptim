# Unreleased

## Added

- Independent views per group/category: switching icon size, icon labels, tile cards, or list modes from the View menu or `Ctrl+wheel` now applies only to the current subcategory (or current group in waterfall mode), with each collection remembering its own view. Collections without a custom view keep the defaults in Settings → Appearance, where all overrides can be reset in one click.
- Hold the left mouse button on blank space anywhere in the main window (empty workspace background, blank parts of the group/category bars, and gaps between tabs) to drag the window using the same threshold and edge-docking behavior as title-bar dragging. Tabs, item cards, buttons, scrollbars, and window resize edges are unaffected.
- Hold the middle mouse button on any non-item area to drag the window: everywhere except item icons/cards (including search result rows) — group and category tabs, toolbar buttons, title bar, and blank background — moves the window, without affecting the existing middle-click reveal-in-folder action on item cards.

## Changed

- Wheel tab-cycling and `Ctrl+Tab` now cycle subcategories only within the current top-level group instead of jumping into neighboring groups, and do nothing when the current group has only one subcategory.
