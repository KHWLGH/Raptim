[简体中文](zh-CN.md) | **English**

# Unreleased

### Added

- Undo the latest single, batch or broken-item removal within 8 seconds, with original category and duplicate checks.
- Search now shows session recents, name highlights, alias and note hints.
- Ctrl-click or Shift-click to select, review hidden selections, use Ctrl+wheel to size icons, and hold Ctrl while dragging across categories to copy. Optional gestures reveal file locations and add items from blank space.
- Waterfall categories can collapse and remember their state. Dragging supports automatic scrolling and duplicate previews.
- **Hide category sidebar & sectioned waterfall view**: Toggle **Hide Sidebar (Waterfall)** from **Settings → General → Appearance** or **More / Blank-area context menu → View** to keep only the top group bar. Single-category groups render as a clean flat grid, while multi-category groups display each subcategory as a titled waterfall section with:
  - **Tri-state subcategory checkboxes** in batch selection mode (unchecked / partial / all selected with `selected/total` counts);
  - **Seamless cross-category drag-and-drop** onto items, category headers, dedicated **empty-category drop zones**, **trailing blank space on partial rows**, or the **bottom blank area** (atomically appending with duplicate checks);
  - Header context menus, quick-add hover buttons, category drag-reordering, and section-aware external drops.
- **Corner docking**: Drag the launcher to a work-area corner. It slides away diagonally and reopens when you hover at the same corner. Shares edge docking settings, delays, pinning and Game DND rules, and remembers the dock across restarts.
- **New `System Action` and `Keystroke` item types**:
  - **System Action**: 42 built-in native Windows shortcuts (Show Desktop, Task View, Screenshot, Clipboard History, Emoji Panel, Lock Screen, Turn Off Display, Sleep/Hibernate, confirmed Sign Out/Restart/Shut Down, volume/media controls, File Explorer, Recycle Bin / Empty Recycle Bin, Task Manager, Calculator, Notepad, Command Prompt/PowerShell, Remote Desktop, On-Screen Keyboard, Magnifier, and common Windows Settings/admin tools).
  - **Keystroke**: Record or type key combinations (including single keys and function/media keys). Clicking hides Raptim to release focus back to the previous window before sending keys via `SendInput`, with extended-VK handling, key-release settling, global-hotkey loopback checks, and UIPI warning over elevated windows.
- **Customizable pin shortcut**: Added a toggleable, customizable **Pin shortcut** in **Settings → Edge & Window → Window behavior** (default `Space`) to quickly pin or unpin the main window.
- **Scroll-wheel tab cycling**: Added **Switch tabs with scroll wheel** in **Settings → General → Mouse & navigation** to cycle groups or categories when scrolling over the navigation bars, plus **New Category** in group context menus.

### Changed

- **Redesigned compact card-based Settings window**: Rebuilt Settings from a `620 × 500` six-tab split dialog into a `472 × 492` unified single-header, rounded grouped-card layout with a four-tab segmented switcher (**General / Window / DND / Data & About**, eliminating stacked header bars). Arranged all options directly across grouped cards without hidden foldouts, aligned segmented pills, sliders, dropdowns, shortcut rows, and the data folder row to a strict `210px` right-column grid (`28px` uniform control height) with equal-width full-row action buttons, kept the header **Saved** indicator, and removed the settings search box, static shortcut table, delay preview strip, redundant build-info card, and duplicate Close button in the legal modal while preserving `AboutSlint` attribution and removing the separate hot-corner mode and global corner listener.
- The item editor now opens at `400 × 448` and uses the same grouped layout as Settings. It shows launch options by item type, offers a segmented run mode selector, and keeps aliases and notes expanded. New items recognize explicit HTTP and HTTPS URLs.
- Aligned headings, lists, and actions across the category and app pickers, import scan, broken item check, path conversion, batch operations, and confirmation dialogs.
- Empty results offer a wider search, adding an item or scanning apps. Recent items require an explicit selection before Enter opens them.
- **Removed the hardcoded 3/4/5 column cap**: Grid columns now adapt freely to the window width based solely on the chosen Small / Medium / Large icon size, and raised the visible-band icon tracking cap to 512.
- **Streamlined the More dropdown and context menus**:
  - Consolidated icon sizes, list layouts, and the waterfall sidebar toggle under a single **View** submenu; reorganized **More** into crisp **Add**, **Select Multiple / Sort / View**, **Data & Tools** (backups, broken audit, path conversion, data folder), **Restore Window Position / Settings**, and **Quit** sections;
  - Grouped low-frequency maintenance actions on items under **More Actions**, omitted inapplicable disabled rows per target type (URL, App AUMID, System Action, Keystroke), and tailored the copy label (**Copy Path / Copy URL / Copy App ID**);
  - Added **Desktop / Power / Media / Tools / Settings** group prefixes to the Editor's System Action dropdown for faster scanning.

### Fixed

- Fixed single-edge snapping near two adjacent edges and adjusted window insets, resize handles and drop coordinates for corner docks.
- Fixed a waterfall heading that appeared in the middle of the item area. The original category heading and count now stay below the group tabs until the next heading pushes them up. Group tabs show only group names.
- Cleared stale focus after changing views or hiding the window, guarded against removing changed items from stale audit results, and aligned search scope with sidebar visibility.
- Preserved selections across filters and the current category when dismissing a blank-area menu. Conflicting pin shortcuts now show an error and revert.

### Performance & Maintenance

- Consolidated category counts and indexed menu, search scope and waterfall lookups. Added coverage for undo, copy conflicts, folded navigation and shortcut conflicts. Bilingual previews cover 23 scenes.
