[简体中文](zh-CN.md) | **English**

# 0.2.0 - 2026-12-12

**Upgrading from 0.1.6:** Back up your database and exit Raptim before replacing `raptim.exe`. The database format marker remains v2, but older versions do not recognize the new item types and settings fields. To roll back, use the pre-upgrade backup instead of opening a database written by 0.2.0 with an older version. See [Backups and restore](../../docs/en/USAGE.md#backups-exportrestore-and-troubleshooting).

## Added

- **Waterfall view:** Hide the sidebar under **Settings → General → Appearance** or **View** to browse an entire group on one page. In groups with several categories, the current heading and item count stay visible as you scroll. Collapse sections, drag headings to reorder them, or add items directly from a heading. Raptim remembers which sections are expanded.
- **Corner docking:** Drag the window to any work-area corner. It slides out diagonally when the pointer leaves and reopens when you hover over that corner. Corner docks share edge delays, pinning and Game DND rules, and persist across restarts.
- **System Action and Keystroke items:** Choose from 42 Windows actions, including Show Desktop, screenshots, media controls and Windows settings. Select `Win`, `Ctrl`, `Alt` or `Shift` and enter a key, or paste text such as `Win+D`. A single modifier can be used on its own. Raptim hides before sending keys to the previous window and warns about conflicts with the global summon hotkey.
- **System Action icons:** Each of the 42 actions has a distinct built-in vector icon in the picker, editor, main window and search results. Choose a custom icon for an individual item or reset it to the selected action's default.
- **Batch organization:** Ctrl-click or Shift-click to select items, review hidden selections, or use a three-state checkbox to select a whole category. Hold `Ctrl` while dragging between categories to copy. Dragging supports auto-scroll, duplicate warnings and empty-category drop zones.
- **Undo removal:** Undo the most recent single, batch or broken-item removal within 8 seconds. Raptim checks the original category and looks for duplicate targets before restoring items.
- **Search and navigation:** An empty search shows recent items from the current session. Results highlight name matches and show matching aliases and notes. Use `Ctrl+wheel` to resize icons. Optional gestures cycle tabs with the wheel, add items by double-clicking blank space and reveal file locations with a middle click.
- **Pin shortcut:** Record, reset or disable the shortcut under **Settings → Window → Window & pin**. The default is `Space`.

## Changed

- Grid columns adjust to the window width and icon size without the previous 3/4/5-column limits. The **View** menu groups icon sizes, list layouts and waterfall view. Item menus show actions relevant to the target type.
- Settings now uses four compact tabs: General, Window, DND and Data & About. The header briefly shows **Saved** after a successful change.
- The item editor shows launch options by type and keeps aliases and notes visible. New items recognize URLs starting with `http://` or `https://`. Category and app pickers, import scans, broken-item checks, path conversion and confirmation dialogs share a consistent layout.
- When no results match, expand the search, add an item or scan installed apps. In an empty search, select a recent item before pressing Enter to launch it.

## Fixed

- Keystroke items no longer record physical keys, so configuring them no longer requires triggering Start or Show Desktop. Modifiers and the key field occupy separate rows without overlapping Search & notes.
- Cleared stale selections that could launch the wrong item after switching views or hiding the window. Search scope now respects sidebar visibility.
- Outdated scan results can no longer remove changed items. Changing filters preserves selections, and dismissing the blank-area menu no longer switches categories.
- Pin shortcuts that conflict with built-in commands or the enabled global hotkey now show an error and keep the previous setting.

## Performance & Maintenance

- Consolidated category counts and indexed menu items, search scopes and visible waterfall rows. Raised the visible icon tracking limit to 512.
- Added tests for undo, duplicate checks on copy, collapsed-section navigation, shortcut conflicts and text input, system icons and custom icon storage. Bilingual offscreen previews cover 26 scenes.
