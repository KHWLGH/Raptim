[简体中文](zh-CN.md) | **English**

# Unreleased

### Added

- **Hide category sidebar & sectioned waterfall view**: Toggle **Hide category sidebar (waterfall)** from **Settings → General → Appearance** or the **More** / blank-area context menu to keep only the top group bar. Single-category groups render as a clean flat grid, while multi-category groups display each subcategory as a titled waterfall section with header context menus, quick-add buttons, cross-category drag reordering, and section-aware external drops.
- **Hot corner direct summon (mutually exclusive with edge auto-hide)**: Switch **Edge trigger mode** in **Settings → Edge & Window** to **Hot corner summon**, with per-corner toggles (default top-left only) and dwell delay presets (`40 / 160 / 280 / 450 ms`, default `160 ms`). Powered by the lazy mouse hook with zero idle polling, mouse-button suppression, leave-to-rearm hysteresis, and `DisplayPolicy` Game DND gating.
- **New `System Action` and `Keystroke` item types**:
  - **System Action**: 42 built-in native Windows shortcuts (Show Desktop, Task View, Screenshot, Clipboard History, Emoji Panel, Lock Screen, Turn Off Display, Sleep/Hibernate, confirmed Sign Out/Restart/Shut Down, volume/media controls, File Explorer, Recycle Bin / Empty Recycle Bin, Task Manager, Calculator, Notepad, Command Prompt/PowerShell, Remote Desktop, On-Screen Keyboard, Magnifier, and common Windows Settings/admin tools).
  - **Keystroke**: Record or type key combinations (including single keys and function/media keys). Clicking hides Raptim to release focus back to the previous window before sending keys via `SendInput`, with extended-VK handling, key-release settling, global-hotkey loopback checks, and UIPI warning over elevated windows.
- **Customizable pin shortcut**: Added a toggleable, customizable **Pin shortcut** in **Settings → Edge & Window → Window behavior** (default `Space`) to quickly pin or unpin the main window.
- **Scroll-wheel tab cycling**: Added **Switch tabs with scroll wheel** in **Settings → General → Launch & browsing** to cycle groups or categories when scrolling over the navigation bars, plus **New Category** in group context menus.

### Changed

- **Removed the hardcoded 3/4/5 column cap**: Grid columns now adapt freely to the window width based solely on the chosen Small / Medium / Large icon size, and raised the visible-band icon tracking cap to 512.
