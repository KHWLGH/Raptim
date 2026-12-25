# Unreleased

## Added

- Independent views per group/category: switching icon size, icon labels, tile cards, or list modes from the View menu or `Ctrl+wheel` now applies only to the current subcategory (or current group in waterfall mode), with each collection remembering its own view. Collections without a custom view keep the defaults in Settings → Appearance, where all overrides can be reset in one click.
- Hold the left mouse button on non-grid blank space outside the title bar (blank parts of the group/category bars, and gaps between tabs) to drag the window using the same threshold and edge-docking behavior as title-bar dragging. Tabs, item cards, buttons, scrollbars, item grid blank space (reserved for marquee selection), and window resize edges are unaffected.
- Hold the middle mouse button on any non-item area to drag the window: everywhere except item icons/cards (including search result rows) — group and category tabs, toolbar buttons, title bar, and blank background — moves the window, without affecting the existing middle-click reveal-in-folder action on item cards.
- New Edge Docking switch "Keep docked edge/corner position" (off by default): when enabled, hiding after a hotkey summon returns the window to its remembered edge or corner dock and preserves that anchor even if Summon Position is set to Center or Cursor. The anchor is updated only by manually docking to a new edge/corner and cleared by Reset Window Position.

## Changed

- Wheel tab-cycling and `Ctrl+Tab` now cycle subcategories only within the current top-level group instead of jumping into neighboring groups, and do nothing when the current group has only one subcategory.
- Marquee selection and group dragging in the item grid: icon cards now have visible gaps between cells. Left-dragging from card gaps or blank workspace space draws a marquee box to select multiple icons (highlighted without entering checkbox batch mode; Ctrl+drag adds to selection, click blank to clear). Dragging any selected card onto a group tab or category tab batch-moves all selected items (Ctrl+drop copies), with atomic rollback and a reason toast on conflicts. Workspace left-drag now belongs to marquee; move the window by dragging the title bar, blank nav bars, or middle-dragging any non-item area.
- More robust middle-button window dragging: keeps retrying while the middle button stays held until the native drag engages, avoiding missed drags on transient frames (such as blank space in the group bar).
