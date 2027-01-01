← Back to [README](../../README.en.md) · [简体中文](../USAGE.md) | **English**

# Usage Guide

This guide covers Raptim 0.3.14, including its CLI flags, daily interactions, keyboard shortcuts, settings, and database backup and restore. For internal design details see [Architecture](ARCHITECTURE.md); for build and verify instructions see [Development & Build](DEVELOPMENT.md).

- [Getting Started and CLI Flags](#getting-started-and-cli-flags)
- [Window Layout & Browsing](#window-layout--browsing)
- [Organizing & Managing Items](#organizing--managing-items)
- [Search & Keyboard Shortcuts](#search--keyboard-shortcuts)
- [Menus & System Tray](#menus--system-tray)
- [Edge Auto-Hide & Window Controls](#edge-auto-hide--window-controls)
- [Game Do Not Disturb (DND)](#game-do-not-disturb-dnd)
- [Settings Reference](#settings-reference)
- [Backups, Export/Restore, and Troubleshooting](#backups-exportrestore-and-troubleshooting)
  - [Rolling back to an earlier version](#rolling-back-to-an-earlier-version)
- [File & Log Formats](#file--log-formats)
- [FAQ](#faq)

## Getting Started and CLI Flags

On first launch, Raptim creates `raptim.db` in the data directory with a starter group and category (**`Common / Default`** on English Windows systems, or **`常用 / 默认分类`** on Simplified Chinese systems). All files stay directly inside the data directory without writing app data under `%AppData%`.

Command-line flags control data location and startup behavior:

```powershell
# Default: read/write raptim.db in the same folder as raptim.exe
.\target\release\raptim.exe

# Portable mode: explicitly target the executable directory
.\target\release\raptim.exe --portable

# Custom data directory: isolate test or multi-profile setups
.\target\release\raptim.exe --data-dir C:\Temp\RaptimTrial

# Silent startup: used for Windows startup or background launch
.\target\release\raptim.exe --silent
```

- `--portable` and `--data-dir` cannot be combined. If the directory is read-only or contains an incompatible database, Raptim shows an error dialog and leaves existing files untouched.
- `--silent` applies on initial startup only: if **Auto-hide at screen edge** is enabled with a saved dock edge, the launcher settles silently at the edge without taking focus; otherwise it stays hidden in the system tray.
- Single-instance per data directory: launching `raptim.exe` again with the same data directory summons the existing instance (subject to Game DND rules) and exits the second process.

## Window Layout & Browsing

The main window uses a unified Fluent navigation shell (`palette.navigation`), a rounded inset workspace card without hard dividers, sliding selection pills and accent indicators for groups/categories, and Windows 11 rounded corners, keeping rename prompts and management confirmations as in-window overlays:

| Area | Behavior |
| --- | --- |
| Title bar | Compact search icon and drag region on narrow windows (`< 520 DIP`); centered adaptive Fluent search bar with drag space on both sides on wide windows (`≥ 520 DIP`); Add item, Pin, **More**, and Close buttons on the right. Expanding search keeps the input left-aligned with scope on the right on narrow windows, and expands in place with Add/Pin preserved and a centered bounded results card on wide windows. **Close collapses unpinned docked windows back to the docked edge and hides floating or pinned windows to the tray** (summon again via hotkey, edge hover, tray, or relaunch); there is no minimize button. |
| Top group bar | Horizontally scrollable top-level groups, plus a trailing **+** button to create a group (no background context menu); overflowing tabs reveal an auto-hiding slim scrollbar in the outer `6 DIP` gutter without overlapping labels or indicators. |
| Left category sidebar | Subcategories under the selected group with wrapping labels, vertical scrolling, and a bottom **+** button (no background context menu); overflowing lists reveal an auto-hiding slim scrollbar in the outer `6 DIP` gutter; can be toggled via **Hide category sidebar (waterfall)** so single-category groups render as a flat grid and multi-category groups display as titled waterfall sections. |
| Item view | Grid view (Small 26 px / Medium 34 px / Large 44 px, adapting columns freely to the window width with at least 2 cols on narrow windows), multi-column Tile Cards (24 px icon left + single-line label right), and two single-column list layouts: Standard shows name plus trimmed notes (falling back to target when notes are empty), and Compact shows icon and name on a single tight row. Waterfall mode supports titled category sections and cross-category drag reordering. Clicking shows focus outlines during keyboard navigation without sticky highlight boxes. |
| Hover tooltip & status bar | Hovering reveals name, full path or link, and up to 6 lines of notes. Bottom status messages auto-dismiss after 4.2 seconds (pausing while hovered) and coalesce identical messages. |

Empty categories offer direct **Add item** and **Scan & import** buttons plus drag-and-drop hints.

## Organizing & Managing Items

### Item Types & Editor

Click **+** or press `Ctrl+N` to open the editor window (`472 × 492` default, matching Settings):

| Type | Notes & Dedicated Fields |
| --- | --- |
| `Program` | Local executable with optional arguments, working directory, **Run as administrator**, and Run mode (`Normal` / `Maximized` / `Minimized`) |
| `File` | Any local or UNC file path |
| `Folder` | Local or network folder |
| `Link` | Accepts websites and app links. Raptim adds HTTPS to `example.com` and `localhost:8080`. Windows opens links like `steam://run/730`, `vscode://file/C:/Work/Main.rs:42`, `ms-settings:display` and `mailto:me@example.com` with the associated app. |
| `Shortcut` | A `.lnk` or `.url` file path with Run mode (`Normal` / `Maximized` / `Minimized`). Dropping a resolvable shortcut selects the underlying target type automatically. |
| `App AUMID` | Opens the in-window `shell:AppsFolder` app picker to select installed Store/UWP apps and extract their icons |
| `System Action` | 42 Windows actions including Show Desktop, screenshots, locking the screen, volume and media controls, settings and administration tools. Each has a distinct built-in icon. Sign out, restart and shut down require confirmation. |
| `Keystroke` | Click the keycap box to record, or compose with **Keys** and `Win/Ctrl/Alt/Shift` toggles. Raptim hides before sending keys to the previous window. UIPI can prevent input to elevated windows. |

- **System Action icons**: The picker and preview show each action's built-in icon. Use **Browse** or **EXE/DLL** to override it for one item. Your custom icon takes precedence even when switching actions. Choose **Reset** and save to follow the selected action again. Existing items pick up the defaults automatically.
- **Setting up a Keystroke item**: Uses a streamlined two-row layout—row 1 provides a keycap shortcut recorder, a searchable **Keys** picker (107 keys across Control, Navigation, Letters & Digits, Symbols, `F1–F24` & Numpad, and Media), and a clear button; row 2 provides bi-directional `Win`, `Ctrl`, `Alt`, and `Shift` toggles. Recording pauses global summon hotkeys and suppresses `Alt` system menu/beep activation until `Alt` is released. For OS-reserved combos (such as `Win+D` or `Alt+Tab`), pick the key in **Keys** and toggle the modifiers; selecting a single modifier with no primary key creates standalone `Win`/`Ctrl`/`Alt`/`Shift`.
- **Reserved combinations**: Keystroke items cannot simulate `Win+L` or `Ctrl+Alt+Delete`. To lock the screen, choose **System Action → Lock Screen**.

- **Category picker**: Keyboard-friendly group/category tree (`Enter` to select, `Esc` closes the tree overlay without losing form edits).
- **Adding and editing items**: Choose the type and category under **Basics**. The target fields change with the type. For programs, **Target & launch** shows arguments, working directory, run mode, and the administrator switch; **Keystroke** uses a streamlined two-row layout with a keycap recorder, searchable full-key picker, and bi-directional modifier toggles (while core parsing continues to accept Chinese and short key aliases). When adding a program, file or folder, paste a complete link into **Target path** to switch to **Link** automatically. To enter a bare domain, choose **Link** first.
- **Add a Steam game**  Press `Ctrl+N` and paste `steam://rungameid/730` into the empty **Name** field. Raptim fills in the link and keeps focus on the name. Type a game name or press `Ctrl+Enter` to save immediately. Leave the name blank to generate `Steam · 730` for either `steam://run/730` or `steam://rungameid/730`. Dropping a Steam `.url` shortcut keeps the file name. Other links can also use a generated name.
- **App protocols**  Use links in the form `scheme://content` or common forms such as `ms-settings:`, `mailto:`, `tel:`, `sms:`, `sip:`, `spotify:` and `magnet:`. Raptim preserves app paths, parameters and percent escapes. Encode spaces as `%20`. Links reject raw whitespace, quotes, angle brackets, backslashes, control characters and schemes such as `file:`, `javascript:`, `data:` and `shell:`. If a link fails to open, check the installed app and its protocol association under Windows **Default apps**.
- **Link icons**  Raptim prefers your custom icon or the icon from the shortcut. If an app link has no icon, Raptim looks up the local handler’s icon in the background after saving. Fallbacks include a globe for websites, sliders for Windows Settings and an external link arrow for other app links.
- **Search & notes**: Scroll down to enter aliases and notes without expanding a section. **Cancel** and **Add** or **Save** stay at the bottom of the window while you scroll.
- **Icons, EXE/DLL picker & file drop**: Extracts high-resolution icons from PE resources (including Windows 10/11 `SystemResources\*.mun`) and Shell providers, downscales to 128 px PNG, and automatically strips Explorer's 256 px thumbnail box around legacy 48 px icons (such as `.vbs`). Choose **Auto** to reload the handler’s icon for app links. See the [FAQ](#faq) for when Raptim fetches website icons. **Browse** and drag-drop onto the editor accept PNG, JPEG, ICO images (up to 16 MB, 4096×4096) as well as `.exe`, `.dll`, `.icl`, `.cpl`, `.scr`, `.ocx`, and `.mun` icon libraries; **EXE/DLL** opens the in-window Fluent icon grid with quick switches for the current target, `shell32.dll`, `imageres.dll`, or any custom PE binary; the third button (**Auto** / **App** / **Reset**) re-extracts or resets the icon for the current target type.
- **Unsaved changes guard**: Prompts before discarding modified fields; `Ctrl+Enter` saves immediately.

### Drag-and-Drop & Bulk Import

Drop one or more Steam or other desktop shortcuts on blank space in the main window or on a sidebar category. For a `.url` or a plain `.lnk` pointing directly to a local `.url`, Raptim saves the actual link, uses the dropped filename as the name and prefers the shortcut's local game icon. Repeated drops of the same link in one category add it only once.

To edit a shortcut first, press `Ctrl+N`. Leave the target, arguments and working directory empty and keep the default run mode and permissions. Drop one `.url`, `.lnk` or app link into **Add Item**. Raptim keeps a name or custom icon you already chose. Press `Ctrl+Enter` to save. Sources that supply virtual files can send one `.url` at a time.

When dragging files or folders from Explorer, check the outline and the hint showing the action and target name. The hint moves to the top when the pointer or target is near the bottom of the window.

- **Green “Open with”** marks an `.exe` program that can receive files in a writable category. Close search and leave batch mode before dragging files onto the program in the main view. Raptim appends the paths for this launch only, preserving the program’s arguments and working directory.
- **Blue “Add to”** marks the destination in the sidebar or on a waterfall section header. Drop on a category or blank space to add items. Batch files, shortcuts and common command interpreters also act as import areas.
- **Red “Read-only”** marks a linked folder. Choose a writable category or place the files directly in the linked folder.

With hover reveal and the edge strip enabled, hold the files over the visible strip of an existing main window for the configured delay, then move to a program. After a silent start, summon the main window once before using this gesture.

- **Explorer and browser drops** accept up to 500 files, folders, shortcuts, web links or app links at a time. Raptim supports link-only OLE sources, preserves browser tab titles such as `#topic` or `Node.js` and reports how many duplicates it skipped in the destination category.
- **Scan & import apps**: Open from **More → Scan Installed Apps…**, blank-space context menu, or the empty-category card. Scans Start Menu shortcuts (up to 4 levels deep, filtering uninstallers/readme/help entries) and `AppsFolder` packaged apps, lets you filter by keyword, and imports checked items excluding existing duplicates.

### Reordering, Collections & Batch Mode

- **Drag guard**: Holding left mouse button for **≥ 180 ms** and moving **≥ 12 DIP** starts drag-reordering with half-card/half-row insertion lines, preventing accidental triggers on quick flicks.
- **Groups & categories**: Support drag-reordering among siblings, `F2` inline rename, **Move to group** for categories, and safe **Move & delete** or **Delete items without moving** (at least one top-level group is always retained). When top-level groups or sidebar categories overflow, slim auto-hiding scrollbars appear inside their outer `6 DIP` gutters (hidden at rest, fading in at `3.5 DIP` on hover or scroll, expanding to `5.0 DIP` on track hover/drag, and fading out `500 ms` after scrolling stops; supporting thumb drag and track jump-click without blocking labels, indicators, or clicks; mouse-wheel horizontal panning works on the group bar when **Cycle tabs with wheel** is off, and newly created groups automatically scroll into view; with **Switch tabs with scroll wheel** enabled, scrolling over the left category rail cycles subcategories within the current group only, while scrolling over the top group bar switches groups).
- **Folder-linked subcategories**: Right-click any subcategory and choose **Link Folder…** to turn it into a **read-only mirror** of a local folder, loading direct subfolders (click to open), files, shortcuts, and apps (up to 500 items, skipping hidden/system files and noise like `desktop.ini`). Sync is strictly event-driven with no resident watcher: Raptim runs an async differential scan on startup, when switching into the category, when expanding it in waterfall view, or via **Refresh Linked Folder** (reflecting metadata-only changes such as case-only renames and relative-path updates), keeping cached icons for unchanged items and never wiping entries if the folder is temporarily offline. While linked, items cannot be edited, added, reordered, deleted, or dropped into the category (launch, Run as Administrator, Open File Location, Copy Path, Copy to a regular category, Windows Context Menu, and Refresh Icon remain available); **Unlink Folder** (requires closing the Editor window first) removes the link and clears the mirrored list (original files on disk are untouched).
- Use `Ctrl+wheel` over the grid to change icon size; icon size, icon labels, tile cards, and list modes in the **View** menu apply only to the current subcategory (or current group in waterfall mode). Each collection remembers its own view, while collections without a custom view follow the global defaults in **Settings → General → View** (default view mode, default icon size, and icon labels, with a one-click reset for overrides). Hold `Ctrl` while dragging an item across categories to copy it. Approach the top or bottom edge to scroll. Drop hints show the destination and batch duplicate conflicts. Icon grid cards use a `6 DIP` gap: left-dragging from card gaps or empty workspace space draws a marquee selection box (clipped to the visible workspace, excluding the scrollbar gutter and sticky waterfall header; hold `Ctrl` to add, `Esc` clears selection first, `Delete` opens batch delete confirmation, without entering checkbox batch mode). With multiple items selected, dragging any selected card onto a group tab, category tab, or card in another category batch-moves all selected items atomically (hold `Ctrl` to copy), rolling back unchanged with a reason on duplicate conflicts. Left-dragging the title bar or blank space on the group/category bars moves the window; resize edges and corners keep their normal behavior.
- In waterfall view, the current category heading and item count stay just below the group tabs until the next heading pushes them up. Click a heading to collapse or expand that category. **View** can expand or collapse all categories. Fold state is saved locally. Adding via a blank-space menu targets that section. Dismissing the menu keeps the current browsing position.
- Use `Ctrl+Click`, `Shift+Click` or **More → Select Multiple**. Click to toggle items or `Shift+Click` to select a range. Selections survive changes to the search or category. Click the count to review and deselect items. Move, Copy and Delete apply to the entire selection, including hidden items. Duplicate conflicts cancel the batch and keep your selection.
- Single, batch and broken-item removals leave original files intact. Undo the latest removal within **8 seconds**. Enabling **Delete items without confirmation** under **Settings → General → Launch & system** removes single and multi-selected items immediately without a confirmation modal (keeping 8-second undo and changing the item context menu label from `Delete…` to `Delete`; deleting groups or categories still asks to confirm). Another removal, deleting a group or category, restoring a backup or exiting clears undo. Group and category deletion cannot be undone.

### Path Conversion & Broken Item Audit

- **Batch path conversion**: **More → Convert paths** converts program paths and working directories relative to `raptim.db` (or back to absolute) with a tri-state scope tree and preview (`.\...` under the data dir, `..\...` up to 2 ancestor levels, and clean Windows drive-root-relative `\...` when climbing deeper or to the drive root). Cross-drive targets are skipped cleanly.
- **Check broken items**: **More → Data → Check broken items…** audits local paths, `PATH` executables, and installed AUMIDs (skipping links), offering **Relocate**, **Edit**, and **Remove** actions per broken entry.

## Search & Keyboard Shortcuts

Click the title-bar search box (or search icon on narrow windows) or press `Ctrl+F` to open the live search overlay. When **Type to search when focused** is enabled in General settings, typing printable characters or composing with a Chinese IME while the main window has focus opens search seamlessly (keeping the resting titlebar unchanged, preserving `Space` pin and arrow navigation, showing subtle preedit text while composing, and collapsing back to the grid when cleared).

- Filter by **All**, **Group**, or **Category**. Hiding the sidebar switches **Category** to **Group** and leaves only the first two scopes available. The overlay highlights matching text in names or shows a match source such as an alias, note or Pinyin. Empty results offer a wider search, adding an item or scanning apps.
- With a nonempty query, changing the text or scope selects the top match. Use `↑` / `↓` to choose another result and `Enter` to open the selection. Pressing `Esc` closes search and restores the previous grid selection if the item still exists.
- The results card grows with the list and scrolls when it runs out of room. Outside batch mode, the first nine items in search and recent lists show their shortcuts. Batch mode disables `Alt+number`, `Ctrl+Enter`, `Ctrl+Shift+C` and `Ctrl+K` in search.
- With **Show recent items** enabled, an empty search lists items you opened in the current scope during this session. Opening or clearing the search box leaves the recent list unselected. Use an arrow key to select an item before pressing `Enter`. **Clear** removes all recent history.
- **Matching**: Matches item names, aliases (split by spaces, commas, semicolons, `、`, or `|`), and notes (**target paths excluded**) with multi-keyword, Pinyin, initials, and camelCase scoring. Pressing `Enter` during IME composition commits composition text instead of launching an item.

| Shortcut | Scope | Action |
| --- | --- | --- |
| `Ctrl+Alt+Space` (default, toggleable) | Global | Summon main window, or collapse/hide if already expanded and focused |
| `Ctrl+F` | Main window | Open and focus search bar |
| Summon hotkey | Searching in the active main window | Clear search and hide the window, or collapse to the edge when docked and unpinned |
| `Ctrl+N` | Main window | Open Add item window |
| `Ctrl+,` | Main window | Open Settings window |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Main / Settings | Zoom in / zoom out by 5% (`80%–150%`) or reset UI size to `100%` and save |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Main window | Switch to next / previous category within the current group (never crosses groups; cycles groups when the category sidebar is hidden) |
| Left-drag in card gaps / blank grid space | Item grid | Marquee-select multiple icons (`Ctrl` adds, `Esc` clears first, `Delete` prompts to remove) |
| `Space` (default, customizable / toggleable) | Main window | Quickly pin or unpin the main window in normal view (does not hijack focused buttons, dropdowns, or nav controls) |
| `↑` `↓` `←` `→` / `Home` `End` | Main window | Navigate items or search results (does not override the focused search-scope dropdown) |
| `Enter` | Item / Search result | Launch item (or toggle checkbox in batch mode; focused nav items or buttons take precedence) |
| `Shift+Enter` | Item / Search result | Run as administrator |
| `Alt+Enter` | Item / Search result | Open Editor for selected item |
| `Alt+1` through `Alt+9` | Search results / Recent items | Open the numbered item. Destructive system actions still require confirmation |
| `Ctrl+Enter` | Search results / Recent items | Reveal the selected program, file, folder or shortcut in Explorer |
| `Ctrl+Shift+C` | Search results / Recent items | Copy the stored path, link or app ID |
| `Ctrl+K` | Search results / Recent items | Open the action menu beside the selected item |
| `F2` | Nav / Item | Inline-rename focused group/category, or open Editor for focused item |
| `Delete` | Item grid | Prompt to delete selected item (removes immediately with 8-second undo when **Delete items without confirmation** is on; ignored on read-only linked-folder items) |
| `Space` | Batch mode | Toggle selection on focused item |
| `Ctrl+A` | Batch mode | Select all items in the current view, keeping selections outside it. Text inputs take precedence |
| `Esc` | Main window (layered) | Dismiss dialogs, panels, menus or inline editing first, then close search, exit batch mode, clear focus; finally collapse back to the docked edge if docked (and unpinned), or hide to the tray if floating |
| `Esc` | Settings | Close legal overlay, cancel restore confirmation, or close Settings |
| `Ctrl+Enter` / `Esc` | Editor | Save item / close (prompts if dirty) |

## Menus & System Tray

All context menus are owner-drawn in Light/Dark theme with icons and semantic separators (skipped automatically during keyboard navigation):

- The title-bar **More** menu is grouped cleanly into **Add** (Add Item / Add Files / Scan Installed Apps / New Category in waterfall mode), **Select Multiple**, **Sort by Name**, and **View** (Small / Medium / Large icons · Show Icon Labels · Single-Line Icon Labels · Tile Cards · Standard / Compact list · Hide Sidebar) → **Data & Tools** (backups, import data, broken-item check, path conversion, data folder), **Restore Window Position**, and **Settings…** → **Quit**. The blank-area context menu puts Add actions directly at the top (and in waterfall mode targets the subcategory whose blank space or empty drop zone you right-clicked).
- **Item context menu**: Open / (programs & shortcuts) Run as Administrator / (file targets) Open File Location / Copy Path, Link, or App ID → Edit… / Move to / Copy to / Reorder → **More Actions** (Windows Context Menu, Relocate…, Create Desktop Shortcut (supports both `.lnk` and `.url`), Refresh Icon, path conversion; omitted for System Actions and Keystrokes) → Delete… (labeled **Delete** when **Delete items without confirmation** is enabled). Inapplicable items are omitted automatically per target type.
- **Group & category context menu**: New Group / New Category → Rename… / **Set Icon…** (choose from 24 curated presets or a local image, `.ico`, or `.exe`/`.dll` container downscaled to ≤ 32 px PNG; **Clear Icon** appears when set) / Reorder / (categories) Move to Group → (categories) Link Folder… (or Refresh / Open / Change / Unlink Linked Folder when linked) → Delete… (disabled on the last remaining group).
- **System tray menu**: Right-click exposes **Show Raptim** / **Restore Window Position**, session toggles (**Pause Auto-Hide**, **Pause Game DND** synced bi-directionally with pin & settings), **Settings**, and **Quit**. Left-clicking the tray icon shows the window. The tray tooltip shows the active global hotkey when enabled, falling back to **Middle-click**, **Double-click shell** / **desktop** / **taskbar**, or `Raptim`, and also reflects active fullscreen / Game DND protection state.

## Edge Auto-Hide & Window Controls

Enable **Settings → Window → Edge & corner auto-hide**. Drag the launcher within about 14 DIP of the left, right or top edge or any corner of the work area and release it. The middle of the bottom edge does not snap.

- **Corner docking & anti-hijack**: All four corners remain supported. Dragging the window deliberately into a corner (or flinging the pointer directly into a work-area corner) snaps it to that corner and slides it diagonally out of view; tall side-docked drags or slight taskbar overhang no longer hijack into top/bottom corners. With a bottom taskbar, lower corners sit directly above it, other corners never summon the launcher, and detaching a docked window requires moving past a ~**6 OS-DIP** drag threshold so clicking the title bar never detaches the dock accidentally.
- **Hover expand, edge resizing & collapse delay**: When **Hover to reveal** is enabled, resting the pointer in the docked edge or corner reveal zone for the configured delay (**Hover reveal delay** slider `0–1000 ms`, `20 ms` step, **120 ms** default, click value to reset; automatically suppressed while any mouse button is held down except when dragging external files onto the strip) expands the window; turning **Hover to reveal** off disables edge-hover expansion while keeping edge auto-collapse intact (summon via hotkey, middle-click, desktop/taskbar double-click, tray, or second instance). Moving out waits for the **Collapse delay** (`100–2000 ms` slider, `50 ms` step, default **250 ms**, click value to reset) before sliding shut (hovering the extended bottom-corner taskbar hotzone keeps the expanded panel open). Native `WM_NCHITTEST` provides wider resize edges and L-shaped corners; hovering a resize border, actively dragging to resize, just finishing a resize, or aiming within ~16 DIP outside a free edge pauses or gently extends auto-collapse so docked windows are easy to resize without immediately snapping shut (moving farther away still collapses at the exact configured delay). Locking, waking, taskbar toggles, and display/DPI changes preserve the dock anchor and realign the work area and reveal zone cleanly. Summoning via hotkey, middle-click, tray, or second instance keeps the window open until pointer/focus leaves so it doesn't collapse immediately.
- **Corner reveal area**  Enable **Hover to reveal** in **Settings → Window → Summon Position & Edge Docking**. New libraries use **Corner only**. For example, a panel docked at the top right opens on hover only at that corner once collapsed. With **Corner + side**, hovering along the section of the right edge previously occupied by the panel also opens it. Existing libraries and backups without this setting use **Corner + side**. Changes take effect immediately.
- **Edge strip, reveal hotzone & cloak**  Configure strip visibility and **1–12 physical pixels** width (default 1 px, applied consistently to both sides and corners). Disabling **Show edge strip** cloaks the hidden window with DWM. Visual strip width is decoupled from the hover reveal hotzone, which enforces DPI-scaled minimums (`>= max(strip, 6 OS-DIP)` on sides and `>= max(strip, 14 OS-DIP)` on corners) along the panel's aligned span and extends outward across taskbar gaps to physical `rcMonitor` bounds so bottom corners and taskbar-adjacent edges have no dead zones. Both the corner and the optional side strip stay on the docked monitor.
- **Close button, hide after launch & summon position**: Clicking the title-bar `×` (or pressing `Alt+F4`) on an unpinned docked window collapses back to the docked edge with edge sensing ready; floating or pinned windows hide to the system tray while remembering the active dock anchor for the next summon. When **Hide after launch** is enabled, launching from the main view, Search, or Recent items acts immediately: **collapsing back to the docked edge when docked, or hiding to the tray when floating** (and automatically re-showing if the launch fails). **Last** preserves edge docking and expands from the docked edge; by default, switching **Summon position** to **Center** / **Cursor** or summoning with it via hotkey/mouse triggers detaches edge docking and places the window at the chosen position (matching `v0.2.2`). When **Keep docked edge/corner position** is enabled, summoning to **Center** / **Cursor** floats temporarily; ordinary hiding (toggle trigger, `Esc`, close, or focus-loss hide) clears search/focus and returns to the remembered edge/corner through the `DisplayPolicy` gate. Launching focus-releasing **Keystroke** or **System Action** entries truly hides the window first to yield foreground focus, then restores the collapsed dock without activation once finished. Manually dragging away from the edge, docking to another edge/corner, clicking **Reset window position**, or disabling the switch updates or clears the saved anchor.
- **Explicit dismissal**: Closing an unpinned docked panel with its close button, Alt+F4, or Esc (after exiting search, editing, etc.) no longer immediately reveals the panel because the pointer stays at its old position. Move out and enter the configured hover zone again, or explicitly summon it via a hotkey or the tray. Passive auto-collapse still supports reversing the slide upon pointer re-entry.
- **Focus-loss hide, auxiliary guards & Always on top vs. Pin**: **Hide on focus loss** works in both modes—floating windows wait 100 ms and fade out over a 130 ms quadratic ease-out curve (VBlank-paced when Windows animations are on; instant hide at 100 ms when animations are off), while **docked windows collapse immediately back to their docked edge** when focus leaves (without fighting hover-reveal while the pointer stays inside). Launching a **Keystroke** or focus-releasing **System Action** while docked hides the window briefly to yield foreground and restores the collapsed edge strip without activation afterward. Opening Settings, Editor, inline rename, batch mode, file dialogs, or dragging external files onto the launcher pauses focus-loss hide, edge collapse, and normal fullscreen hiding (native file/folder pickers also temporarily clear topmost state on Raptim windows and restore it when closed), returning focus cleanly when an active child window closes. Title-bar **Pin** temporarily keeps the window visible without saving; **Always on top** in Settings persists independently in `local_state` and coexists with edge docking.
- **Reset position**: Recovers an offscreen window (e.g., after disconnecting a monitor) centered inside the nearest monitor's work area.

## Game Do Not Disturb (DND)

- **Fullscreen protection** (enabled by default): Combines fullscreen window geometry with `SHQueryUserNotificationState` (`D3D` fullscreen, presentation mode, busy) to ignore accidental hotkeys, middle-clicks, tray clicks, or edge hovers; it skips `NonRudeHWND` and `DWMWA_CLOAKED` surfaces, recognizes zoomed borderless windows (`IsZoomed`) as maximized even when `screen == work` (auto-hide taskbar or taskbar-less secondary monitors), and gates stale `QUNS_RUNNING_D3D_FULL_SCREEN` signals behind `windowed_foreground` so unambiguous desktop/shell/windowed foregrounds cannot silently block edge hover. Releases after a short debounce (900 ms normal, 3000 ms when `QUNS_BUSY`).
- **Strict protected apps**: Add up to 100 executable paths in **Settings → DND**. Matching foreground processes override temporary pin and auxiliary windows, block global hotkey response, and unhook the middle-click mouse hook.
- **Session pause & diagnostics**: Check **Pause Game DND** in tray/settings for the current run only, or enable **Log protection decisions** to inspect redacted entries in `protection-log.csv`.

## Settings Reference

Settings uses a compact single-header, grouped-card layout (`472 × 492` default) with a unified four-tab segmented switcher (**General / Window / DND / Data & About**). Options are arranged directly in grouped cards without hidden foldouts, and segmented controls, sliders, and shortcut controls align to a single consistent right-column grid. Changes apply immediately and the header briefly shows **Saved** after a successful write. Invalid paths and conflicting shortcuts show an error and revert; pin shortcuts cannot duplicate the enabled summon hotkey or reserved commands.

| Tab | Section & Setting | Description & Default |
| --- | --- | --- |
| **General** | **Appearance** · Theme / Language / UI size / Borderless workspace | Segmented controls for Theme (`Auto / Light / Dark`; **Auto** follows live Windows light/dark switches), Language (`Auto / 中文 / EN`), fine-grained `80%–150%` UI size slider + steppers (Main/Editor direct scale; Settings `0.80` OS-anchored damped scale `0.84×–1.40×`; optionally overridden via `RAPTIM_SCALE_FACTOR`, with `SLINT_SCALE_FACTOR` accepted as a fallback), and **Hide workspace border (seamless background)** (off by default) |
| | **Appearance** · UI font | The first time you open the picker, Raptim loads installed fonts in the background. Type to search and select a family to apply it immediately. Choose **Default** to reset. Raptim uses fallback fonts if the chosen family is missing on another PC. |
| | **Appearance** · Text size | Adjust text independently from **UI Scale** in `5%` steps from `80%` to `150%`. Release the slider to apply, use `−` / `+` for fine adjustments, or click the percentage to reset to `100%`. UI scale shortcuts adjust **UI Scale** only. |
| | **Appearance** · Category alignment | Choose **Left** (default) or **Center** for sidebar category names, including multi-line names and categories with icons. |
| | **View** · Default view / Icon size / Icon labels / Single-line labels / Waterfall | **Default view mode** (`Grid / Tile / List / Slim`), **Default icon size** (`Small / Medium / Large`, shown when default view is `Grid`), **Show icon labels (grid view)** (on by default; compacts tiles while preserving tooltips), **Single-line icon labels (grid view)** (off by default; uses uniform compact rows with ellipsis and full-name tooltips), and **Waterfall view (hide sidebar)** (off by default). Default view mode, icon size, icon labels, and single-line labels apply to collections without their own override (also toggleable per category from **View**), with a **Reset per-category views** button when overrides exist |
| | **Launch & system** · Launch click / Hide after launch / Delete confirm / Cursor screen / Startup | **Single click** (default) / **Double click**, **Hide after launch** (off; triggers immediately on launch from main view, Search, or Recent—collapses to docked edge when docked or hides to tray when floating, and re-shows on launch error), **Delete items without confirmation** (off; keeps 8-second undo while group/category deletes still confirm), **Open launched apps on cursor's screen** (native `SEE_MASK_HMONITOR` + short post-launch relocation for standard windows; off), and **Launch at startup** (writes HKCU `CurrentVersion\Run` with `--data-dir` & `--silent`; warns on mismatch) |
| | **Search & mouse** · Type to search / Recent items / Gestures & hover | **Type to search when focused** (off), **Show recent items** (on; last 10 launches this session), **Double-click blank space to add**, **Middle-click to show file location** (requires disabling middle-click summon), **Switch tabs with scroll wheel**, and **Switch categories on hover** (`100–2000 ms` slider, `50 ms` step, default `350 ms`, with `−`/`+` steppers and click-to-reset value) |
| **Window** | **Keyboard Summon** · Global hotkey | **Enable global hotkey** (on, `Ctrl+Alt+Space`; shows an inline warning with a **Retry** button if unregistered/occupied without blocking saving other settings) |
| | **Mouse Summon** · Middle-click / Double-click blank desktop / Double-click blank taskbar | All off by default. **Middle-click summon** exposes **Long-press** / **Single click** and **Anywhere** / **Desktop**. **Double-click blank desktop** and **Double-click blank taskbar** passively observe left clicks (never swallowing them, honoring Windows double-click time/distance) and verify blank background containers via a dedicated UI Automation worker thread so desktop icons, taskbar buttons, and tray icons continue to work normally. Hooks automatically unload during strict protection and shortcut recording |
| | **Summon Position & Edge Docking** · Summon position / Edge auto-hide / Keep docked position / Strip / Hover reveal / Corner reveal area / Collapse | **Summon position** applies to the hotkey, middle-click and desktop or taskbar double-click. **Last** opens from the docked edge. Switching to **Center** or **Cursor** or summoning to either position detaches the window by default. With **Keep docked edge/corner position** enabled, the window floats temporarily and returns when hidden. **Edge & corner auto-hide** (on by default) reveals **Keep docked edge/corner position** (off by default; updates on manual drag/undock), **Show edge strip**, **Edge strip width** (`1–12` physical px, default `1`), **Hover to reveal**, **Corner reveal area**, **Hover reveal delay** (`0–1000 ms`, `20 ms` step, default `120 ms`), and **Collapse delay** (`100–2000 ms`, `50 ms` step, default `250 ms`) |
| | **Window & pin** · Always on top / Focus hide / Pin shortcut / Restore position | **Always on top** (persisted independently in `local_state`, off), **Hide on focus loss** (off; fades floating windows to tray and immediately collapses docked windows back to their edge), toggleable/customizable **Pin shortcut** (default `Space`), and **Restore window position**, which centers the window in the nearest monitor’s work area |
| **DND** | **Protection** · Fullscreen / Pause / Log decisions | Toggles fullscreen protection (on by default), session-only DND bypass, and path-redacted `protection-log.csv` logging |
| | **Strict protected apps** | Up to 100 executable paths. Paths starting with `.\` or `..\` resolve against the current data directory |
| **Data & About** | **Data & Backup** · Data folder / Relative paths / Backups, import & logs | Displays the active data folder with an inline **Open data folder** button, toggles relative paths for new items (off), and offers equal-width **Backup database**, **Restore backup**, a full-width **Import data** button, and **View error log** (when present) actions |
| | **About** · Version, updates & legal | Shows version, manual **Check for updates** (read-only GitHub Releases query; when a new release has `Raptim-<ver>-windows-x64.zip` and `SHA256SUMS.txt`, **Update now** downloads directly over HTTPS with Windows system proxy, verifies SHA-256, extracts whitelisted root files, runs `--self-check`, writes a rolling `raptim-pre-update-backup.db` snapshot, and performs same-volume atomic rename-in-place restart with automatic rollback—never automatic or forced, keeping a **Release** link fallback), GitHub/Issues/Changelog/Copy env, offline `Apache-2.0` & third-party notices modal, and Rust & CPUI 0.4.0 (`Apache-2.0`) attribution |

## Backups, Export/Restore, and Troubleshooting

- **Before upgrading**  Back up the database in your current version and include the version number in the filename for [rollback](#rolling-back-to-an-earlier-version). In 0.3.5 through 0.3.12, go to **Settings → Data & About**, check for updates and select **Update now**. For a manual upgrade, quit Raptim from the tray before replacing `raptim.exe`.
- **Full folder backup**: Exit Raptim completely before copying your data folder (`raptim.db` + `raptim.db-wal` + `raptim.db-shm`) so WAL frames are preserved.
- **Backup database** in **Settings → Data & About** saves a standalone `.db` snapshot while Raptim is running. It includes committed WAL changes, original icon bytes and host state. The completed temporary file replaces the selected destination. SQLite backups can exceed 32 MiB. In addition, **Update now** automatically writes a rolling `raptim-pre-update-backup.db` snapshot in the data directory before replacing the executable.
- **Restore backup** checks the database and duplicate targets relative to the current data folder, then displays collection and item counts. Confirm to replace collections, entries, icons and settings in one transaction. Window position, dock edge and always-on-top settings stay local. A write failure rolls back. Create a backup first if you want to keep the previous library.
- **Migrate a legacy backup** by selecting a JSON v2 file (up to 32 MiB) under **Restore backup**. After restoring it, choose **Backup database** to save a `.db` file. Older JSON-only restore dialogs cannot read the new backups.
- **Import from other launchers**: open the embedded pure-text **Import Data** overlay from **More → Data & Tools → Import Data…** or **Settings → Data & About → Import Data**. It lists each supported launcher's name, data file, and storage location without bundling third-party icons. **Rolan 1.x** (`Rolan.cfg`) and **Maye / Maye Lite** (`JDB.json`) are supported with per-source portable placeholders and environment expansion (`%rp%` / legacy `%rolan%` and `%rr%` for Rolan; `%mp%` and `%mr%` for Maye), resolving `.\`, `..\`, and nested relative paths against the data-file folder and normalizing imported local paths to absolute ones without turning nonexistent bare filenames into broken paths. Rolan strips `IcoPath` resource indexes, preserves argument quoting, and maps `shell:AppsFolder\…` to `App` targets; Maye preserves category/item ordering, arguments, working directory, elevation, and notes while tolerating `null` fields. Both auto-detect UTF-8/GBK across group names and decoded payloads and enforce a 32 MiB limit. Imports run atomically in a single SQLite transaction on a background thread, create or reuse same-name groups (creating a writable subcategory when a group's default category is a read-only linked folder), skip duplicates, honor the relative-path preference, close automatically on completion, report results via the bottom status toast, and backfill local icons offline in the background.
- **Launch relocation**: Missing file/folder/shortcut targets, offline drives, or unreachable network paths open the in-window **Relocate** dialog, updating only the path while preserving arguments, working dir, and run mode.
- **Error log**: `error-log.txt` records launch errors, unrouted commands, and panics with redacted user/data paths and auto-truncates above 512 KiB.

### Rolling back to an earlier version

**Returning to 0.3.13**  Version 0.3.14 adds no database or settings fields. Back up the current library and quit from the tray before replacing the executable with 0.3.13.

**Returning to 0.3.12 or earlier**  Use a pre-upgrade backup or open a copy of your database in 0.3.14. Under **Settings → General → Appearance**, set **UI font** to **Default**, **Text size** to `100%` and **Category alignment** to **Left**. Saving these defaults removes the `font_family`, `text_scale_percent` and `center_category_names` fields that older versions reject.

**Returning to 0.3.11 or earlier**  **Corner only** saves a `corner_reveal_only` field that older versions reject. Use a pre-upgrade backup or open a copy of the library in 0.3.14. Under **Settings → Window**, set **Corner reveal area** to **Corner + side** to remove the field when the setting is saved. If the control is hidden or disabled, enable **Edge & corner auto-hide** and **Hover to reveal** first.

Version 0.3.14 opens 0.3.13, 0.3.12, 0.3.11 and 0.3.10 databases directly. When you roll back, the older version checks settings and items even though these versions all use SQLite `user_version = 2`. A single unsupported field or item can prevent both opening the database and restoring a backup.

| Target version | Data the older version rejects |
| --- | --- |
| 0.3.12 | A custom UI font, a text size other than 100%, or centered category names. |
| 0.3.11 | All of the above, plus **Corner reveal area** set to **Corner only**. |
| 0.3.10 | All of the above, plus **Delete items without confirmation** or **Single-line icon labels** enabled, a saved single-line label override for a group or category, or any group or category icon, including built-in presets and local images. |
| 0.3.9 | All of the above, plus app links such as `steam://`. This version accepts only HTTP(S) web links. |
| Earlier versions such as 0.1.6 | Newer item types and settings may also be incompatible. Use a backup created by the target version. |

**Use a pre-upgrade backup**

1. In 0.3.14, open **Settings → Data & About** and note your original data folder. Use **Backup database** to save the current library under a separate name so you keep any items added or edited since the upgrade. Quit from the system tray.
2. Find a `.db` backup made by the version you want to run. If you last used **Update now** to upgrade from that version, you can use `raptim-pre-update-backup.db` in the original data folder. Each in-place update replaces this snapshot. For manual upgrades, make your own backup.
3. **Copy** the pre-upgrade backup into a new, empty folder and name the copy `raptim.db`. Download the target version from GitHub Releases and extract it into a separate folder. Open PowerShell in the older executable’s folder and run the following command, replacing the example path with the folder containing the database copy.

   ```powershell
   .\raptim.exe --data-dir "D:\RaptimRollback"
   ```

4. Check your groups, items and settings. Relative paths resolve from the copy’s folder, so check target files and working directories. Keep using the same command to run the older version. If it fails to open the copy, quit any running instance from the tray and reopen the original data folder with 0.3.14.

**Use a copy of the current library with 0.3.10**

If you have no pre-upgrade backup or want to use newer items in 0.3.10, copy the current backup from step 1 into a new, empty folder as `raptim.db`. First run the command above from the **0.3.14** executable’s folder. Confirm that **Data & About** shows the copy’s folder before making any changes.

- Under **Settings → General → Appearance**, choose **Default** for the UI font, **100%** for text size and **Left** for category alignment.
- Under **Settings → Window**, set **Corner reveal area** to **Corner + side**.
- Under **Settings → General → Launch & System**, turn off **Delete items without confirmation**.
- Under **Settings → General → View**, turn off **Single-line icon labels (grid view)**. If the switch is disabled, turn on **Show icon labels** first. Clear any group or category override for single-line labels, even one saved as off. **Reset per-category views** clears all overrides, including view mode and icon size.
- Right-click each group and category with an assigned icon and choose **Clear Icon**.

Once the changes are saved, quit 0.3.14 from the tray. Run the same command from the **0.3.10** executable’s folder and check the edited copy as in step 4. Keep the original database and backup separate from the edited copy.

## File & Log Formats

### Legacy JSON restore format (`format_version = 2`)

```json
{
  "format_version": 2,
  "collections": [
    { "id": 1, "parent_id": null, "name": "Common", "position": 0 },
    { "id": 2, "parent_id": 1, "name": "Default", "position": 0 }
  ],
  "entries": [
    {
      "icon": "iVBORw0KGgo...",
      "id": 1,
      "collection_id": 2,
      "name": "Notepad",
      "aliases": "notepad text",
      "notes": "Quick text editor",
      "target": {
        "kind": "program",
        "path": "C:\\Windows\\System32\\notepad.exe",
        "arguments": "",
        "working_dir": "",
        "elevated": false,
        "show": "normal"
      },
      "position": 0
    }
  ],
  "settings": {
    "hotkey": "Ctrl+Alt+Space",
    "theme_mode": 0,
    "language": 0,
    "ui_scale_percent": 100,
    "edge_hide": true
  }
}
```

- `target.kind` supports `program` (`path`, `arguments`, `working_dir`, `elevated`, `show`), `file` (`path`), `folder` (`path`), `url` (`url` for both websites and app links), `shortcut` (`path`, `show`), `app` (`aumid`), `system_action` (`action`) and `keystroke` (`keys`). The `show` field accepts `normal`, `maximized` or `minimized`.
- Optional `settings` fields (`hotkey_enabled`, `summon_position`, `middle_click_summon`, `middle_click_long_press`, `middle_click_scope`, `double_click_desktop_summon`, `double_click_taskbar_summon`, `show_icon_labels`, `single_line_icon_labels`, `tile_view`, `hide_workspace_frame`, `keep_dock_on_summon`, `edge_hover_reveal`, `corner_reveal_only`, `edge_reveal_delay_ms`, `launch_on_cursor_screen`, `skip_entry_delete_confirm`, `linked_folders`, `collection_views`, `collection_icons`) preserve `format_version = 2`, and legacy `summon_at_cursor` exports map seamlessly.

### Diagnostic Logs

- `error-log.txt`: `<unix_ms> <category> <redacted_message>`
- `protection-log.csv`: CSV with header `elapsed,kind,source,protection,detail`

## FAQ

- **Why didn't clicking the top-right × close the process?** As a resident launcher, `×` hides the window cleanly. Use **Tray → Quit** or **More → Quit** to exit.
- **Why isn't the hotkey or middle-click responding (or blocked during a game)?** Make sure **Enable global hotkey** (or **Middle-click to show/hide**) is turned on; check for a hotkey conflict warning in Settings; in **Long-press (rec.)** mode, hold cleanly for ~`240 ms` within `6 px` (early release/drag replays the click; elevated admin windows pass straight through due to UIPI); check **Scope** if set to **Desktop & taskbar**; dragging `> 6 px`, scrolling the wheel, pressing L/R buttons, holding modifiers (`Ctrl`/`Alt`/`Shift`/`Win`), or releasing outside `600 ms` in single-click mode cancels the trigger; or Game DND blocked it (strict protection also unhooks the mouse hook). Use **Pause Game DND** in the tray for the current session or enable **Log protection decisions** to diagnose.
- **Why does the Settings window scale slightly less aggressively than the Main window?** Main and Editor windows scale directly by **UI size** (`80%–150%`), whereas the Settings window uses a `0.80` damped curve (`0.84×–1.40×`) anchored to OS DPI alongside damped dropdowns (`0.92×–1.35×`) and menus/tooltips (`0.92×–1.24×`) so text and controls stay crisp and well-proportioned across high scales without exceeding the work area.
- **Window lost after unplugging an external monitor?** Click **Restore Window Position** in Tray / More, or **Restore window position** under **Settings → Window → Window & pin**.
- **Startup red warning in Settings?** Your `.exe` moved, `--data-dir` changed, or startup was disabled in Windows Task Manager. Toggle **Launch at startup** off and on again (or re-enable in Task Manager).
- **When does Raptim fetch website icons?** Raptim fetches missing icons in the background when you save a new or changed web address or drop a new web link as text, a browser link or a virtual `.url`. Importing disk shortcuts in the main window, importing from other launchers, dropping duplicates and startup backfill all skip web requests. To fetch a missing icon, right-click the item and choose **Refresh Icon**.
