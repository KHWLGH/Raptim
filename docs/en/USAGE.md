← Back to [README](../../README.en.md) · [简体中文](../USAGE.md) | **English**

# Usage Guide

This guide covers Raptim 0.1.6, including its CLI flags, daily interactions, keyboard shortcuts, settings, and database backup and restore. For internal design details see [Architecture](ARCHITECTURE.md); for build and verify instructions see [Development & Build](DEVELOPMENT.md).

- [Getting Started and CLI Flags](#getting-started-and-cli-flags)
- [Window Layout & Browsing](#window-layout--browsing)
- [Organizing & Managing Items](#organizing--managing-items)
- [Search & Keyboard Shortcuts](#search--keyboard-shortcuts)
- [Menus & System Tray](#menus--system-tray)
- [Edge Auto-Hide & Window Controls](#edge-auto-hide--window-controls)
- [Game Do Not Disturb (DND)](#game-do-not-disturb-dnd)
- [Settings Reference](#settings-reference)
- [Backups, Export/Restore, and Troubleshooting](#backups-exportrestore-and-troubleshooting)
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

The main window uses Fluent styling and Windows 11 rounded corners, keeping rename prompts and management confirmations as in-window overlays:

| Area | Behavior |
| --- | --- |
| Title bar | Drag region on the left; Search, Add item, Pin, **More**, and Close buttons on the right. **Close hides the window** (summon again via hotkey, tray, or relaunch); there is no minimize button. |
| Top group bar | Horizontally scrollable top-level groups, plus a trailing **+** button to create a group (no background context menu). |
| Left category sidebar | Subcategories under the selected group with wrapping labels, vertical scrolling, and a bottom **+** button (no background context menu); can be toggled via **Hide category sidebar (waterfall)** so single-category groups render as a flat grid and multi-category groups display as titled waterfall sections. |
| Item view | Grid view (Small 26 px / Medium 34 px / Large 44 px, adapting columns freely to the window width with at least 2 cols on narrow windows) and two single-column list layouts: Standard shows name plus trimmed notes (falling back to target when notes are empty), and Compact shows icon and name on a single tight row. Waterfall mode supports titled category sections and cross-category drag reordering. Clicking shows focus outlines during keyboard navigation without sticky highlight boxes. |
| Hover tooltip & status bar | Hovering reveals name, full target path/URL, and up to 6 lines of notes. Bottom status messages auto-dismiss after 4.2 seconds (pausing while hovered) and coalesce identical messages. |

Empty categories offer direct **Add item** and **Scan & import** buttons plus drag-and-drop hints.

## Organizing & Managing Items

### Item Types & Editor

Click **+** or press `Ctrl+N` to open the editor window:

| Type | Notes & Dedicated Fields |
| --- | --- |
| `Program` | Local executable with optional arguments, working directory, **Run as administrator**, and Run mode (`Normal` / `Maximized` / `Minimized`) |
| `File` | Any local or UNC file path |
| `Folder` | Local or network folder |
| `URL` | Scheme-less domains (e.g. `example.com`) auto-complete to `https://example.com`; only `http://` and `https://` allowed |
| `Shortcut` | `.lnk` shortcut path with Run mode (`Normal` / `Maximized` / `Minimized`) |
| `App AUMID` | Opens the in-window `shell:AppsFolder` app picker to select installed Store/UWP apps and extract their icons |
| `System Action` | 42 built-in native Windows quick actions (Show Desktop, Task View, Screenshot, Clipboard History, Emoji Panel, Lock Screen, Turn Off Display, Sleep/Hibernate, confirmed Sign Out/Restart/Shut Down, volume/media keys, File Explorer/Recycle Bin, Task Manager, and common Settings/admin tools) |
| `Keystroke` | Record or type single keys or key combos (e.g. `Win+D`, `Ctrl+Shift+S`, `PrintScreen`); clicking hides Raptim to release focus back to the previous window before sending keys via `SendInput` (use System Action for `Win+L`; shows a UIPI hint over elevated windows) |

- **Category picker**: Keyboard-friendly group/category tree (`Enter` to select, `Esc` closes the tree overlay without losing form edits).
- New items recognize URLs starting with `http://` or `https://`. Expand **Advanced options** for arguments, working directory and run mode. Aliases and notes have a separate section. Editing an existing item expands sections with custom values.
- **Icons & image drop**: Extracts up to 256 px Shell icons and downscales to 128 px PNG. Web URL favicons are fetched on save, external drop (only for newly added URLs), or manual **Refresh icon** (startup icon backfill never connects to the internet). Drag any PNG, JPEG, or ICO image (up to 16 MB, 4096×4096) onto the editor to use a custom icon.
- **Unsaved changes guard**: Prompts before discarding modified fields; `Ctrl+Enter` saves immediately.

### Drag-and-Drop & Bulk Import

- **Explorer / Browser drop**: Drop up to 500 local files/folders/shortcuts or browser URLs at once. Dropping onto a sidebar category imports directly into that category; duplicates within the destination category are skipped automatically.
- **Scan & import apps**: Open from **More → Scan Installed Apps…**, blank-space context menu, or the empty-category card. Scans Start Menu shortcuts (up to 4 levels deep, filtering uninstallers/readme/help entries) and `AppsFolder` packaged apps, lets you filter by keyword, and imports checked items excluding existing duplicates.

### Reordering, Collections & Batch Mode

- **Drag guard**: Holding left mouse button for **≥ 180 ms** and moving **≥ 12 DIP** starts drag-reordering with half-card/half-row insertion lines, preventing accidental triggers on quick flicks.
- **Groups & categories**: Support drag-reordering among siblings, `F2` inline rename, **Move to group** for categories, and safe **Move & delete** or **Delete items without moving** (at least one top-level group is always retained).
- Use `Ctrl+wheel` over the grid to change icon size. Hold `Ctrl` while dragging an item across categories to copy it. Approach the top or bottom edge to scroll. Drop hints show the destination and duplicate conflicts.
- In waterfall view, the current category heading and item count stay just below the group tabs until the next heading pushes them up. Click a heading to collapse or expand that category. **View** can expand or collapse all categories. Fold state is saved locally. Adding via a blank-space menu targets that section. Dismissing the menu keeps the current browsing position.
- Use `Ctrl+Click`, `Shift+Click` or **More → Select Multiple**. Click to toggle items or `Shift+Click` to select a range. Selections survive changes to the search or category. Click the count to review and deselect items. Move, Copy and Delete apply to the entire selection, including hidden items. Duplicate conflicts cancel the batch and keep your selection.
- Single, batch and broken-item removals leave original files intact. Undo the latest removal within **8 seconds**. Another removal, deleting a group or category, restoring a backup or exiting clears undo. Group and category deletion cannot be undone.

### Path Conversion & Broken Item Audit

- **Batch path conversion**: **More → Convert paths** converts program paths and working directories relative to `raptim.db` (or back to absolute) with a tri-state scope tree and preview (`.\...` under the data dir, `..\...` up to 2 ancestor levels, and clean Windows drive-root-relative `\...` when climbing deeper or to the drive root). Cross-drive targets are skipped cleanly.
- **Check broken items**: **More → Data → Check broken items…** audits local paths, `PATH` executables, and installed AUMIDs (skipping URLs), offering **Relocate**, **Edit**, and **Remove** actions per broken entry.

## Search & Keyboard Shortcuts

Click the search icon or press `Ctrl+F` to open the live search overlay. When **Type to search when focused** is enabled in General settings, typing any printable character while the main window has focus opens search automatically.

- Filter by **All**, **Group**, or **Category**. Hiding the sidebar switches **Category** to **Group** and leaves only the first two scopes available. The overlay highlights matching text in names or shows a match source such as an alias, note or Pinyin. Empty results offer a wider search, adding an item or scanning apps.
- An empty search can show recently opened items in the current scope. Use an arrow key to select one before pressing `Enter`. **Clear** removes all recent history.
- **Matching**: Matches item names, aliases (split by spaces, commas, semicolons, `、`, or `|`), and notes (**target paths excluded**) with multi-keyword, Pinyin, initials, and camelCase scoring. Pressing `Enter` during IME composition commits composition text instead of launching an item.

| Shortcut | Scope | Action |
| --- | --- | --- |
| `Ctrl+Alt+Space` (default, toggleable) | Global | Summon main window, or collapse/hide if already expanded and focused |
| `Ctrl+F` | Main window | Open and focus search bar |
| `Ctrl+N` | Main window | Open Add item window |
| `Ctrl+,` | Main window | Open Settings window |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Main / Settings | Zoom in / zoom out by 5% (`80%–150%`) or reset UI size to `100%` and save |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Main window | Switch to next / previous category (cycles groups when the category sidebar is hidden) |
| `Space` (default, customizable / toggleable) | Main window | Quickly pin or unpin the main window in normal view |
| `↑` `↓` `←` `→` / `Home` `End` | Main window | Navigate items or search results |
| `Enter` | Item / Search result | Launch item (or toggle checkbox in batch mode) |
| `Shift+Enter` | Item / Search result | Run as administrator |
| `Alt+Enter` | Item / Search result | Open Editor for selected item |
| `F2` | Nav / Item | Inline-rename focused group/category, or open Editor for focused item |
| `Delete` | Item grid | Prompt to delete selected item |
| `Space` | Batch mode | Toggle selection on focused item |
| `Ctrl+A` | Batch mode | Select all items in the current view, keeping selections outside it. Text inputs take precedence |
| `Esc` | Main window (layered) | Dismiss dialogs, panels, menus or inline editing first, then close search, exit batch mode, clear focus and hide the window |
| `Ctrl+F` / `Esc` | Settings | Focus settings search / clear the filter |
| `Ctrl+Enter` / `Esc` | Editor | Save item / close (prompts if dirty) |

## Menus & System Tray

All context menus are owner-drawn in Light/Dark theme with icons and semantic separators:

- The title-bar **More** menu is grouped cleanly into **Add** (Add Item / Add Files / Scan Installed Apps / New Category in waterfall mode), **Select Multiple**, **Sort by Name**, and **View** (Small / Medium / Large icons · Standard / Compact list · Hide Sidebar) → **Data & Tools** (backups, broken-item check, path conversion, data folder), **Restore Window Position**, and **Settings…** → **Quit**. The blank-area context menu puts Add actions directly at the top (and in waterfall mode targets the subcategory whose blank space or empty drop zone you right-clicked).
- **Item context menu**: Open / (programs & shortcuts) Run as Administrator / (file targets) Open File Location / Copy Path, URL, or App ID → Edit… / Move to / Copy to / Reorder → **More Actions** (Windows Context Menu, Relocate…, Create Desktop Shortcut, Refresh Icon, path conversion; omitted for System Actions and Keystrokes) → Delete…. Inapplicable items are omitted automatically per target type.
- **Group & category context menu**: New Group / New Category → Rename… / Reorder / (categories) Move to Group → Delete… (disabled on the last remaining group).
- **System tray menu**: Right-click exposes **Show Raptim** / **Restore Window Position**, session toggles (**Pause Auto-Hide**, **Pause Game DND** synced bi-directionally with pin & settings), **Settings**, and **Quit**. Left-clicking the tray icon shows the window. The tray tooltip shows the active global hotkey when enabled, falls back to **Middle-click** if enabled, or `Raptim`.

## Edge Auto-Hide & Window Controls

Choose **Settings → Edge & Window → Hot corners** and keep at least one corner selected. Close Settings and hover in a selected corner to reveal the launcher there without docking it first. The gap across the taskbar stays open on the way to the window. Moving away starts the collapse delay; returning before the fade ends cancels it. Pinning, searching, dragging items or opening a child window pauses auto-hide. Drag the window away or summon it normally to leave corner mode for that session.

With **Screen edge** selected, dragging the main window within ~14 DIP of the left, right, or top screen edge snaps it there:

- **Hover expand, edge resizing & collapse delay**: Resting the pointer on the edge strip for the **Edge reveal delay** (`24 / 120 / 240 / 400 ms` presets, **120 ms** default; automatically suppressed while any mouse button is held down except when dragging external files onto the strip) expands the window; moving out waits **150 / 250 / 450 ms** (default 250 ms) before sliding shut. Native `WM_NCHITTEST` provides wider resize edges and L-shaped corners; hovering a resize border, actively dragging to resize, just finishing a resize, or aiming within ~16 DIP outside a free edge pauses or gently extends auto-collapse so docked windows are easy to resize without immediately snapping shut (moving farther away still collapses at the exact configured delay). Summoning via hotkey, middle-click, tray, or second instance keeps the window open until pointer/focus leaves so it doesn't collapse immediately.
- **Edge strip & cloak**: Configure strip visibility and **1–12 physical pixels** width (default 1 px). Disabling **Show edge strip** cloaks the hidden window with DWM while still responding to hover at the edge (after the configured reveal delay), hotkeys, middle-click, or tray. At a shared screen edge, hover on the side of the monitor where you docked the launcher.
- **Auxiliary & focus protection**: Opening Settings, Editor, inline rename, or file dialogs pauses focus-loss hide, edge collapse, and normal fullscreen hiding, returning focus cleanly when an active child window closes.
- **Always on top vs. Pin**: Title-bar **Pin** temporarily keeps the window visible without saving; **Always on top** in Settings persists across restarts and coexists with edge docking.
- **Reset position**: Recovers an offscreen window (e.g., after disconnecting a monitor) centered inside the nearest monitor's work area.

## Game Do Not Disturb (DND)

- **Fullscreen protection** (enabled by default): Combines fullscreen window geometry with `SHQueryUserNotificationState` (`D3D` fullscreen, presentation mode, busy) to ignore accidental hotkeys, middle-clicks, tray clicks, or edge hovers. Releases after a short debounce (900 ms normal, 3000 ms when `QUNS_BUSY`).
- **Strict protected apps**: Add up to 100 executable paths in **Settings → Game DND**. Matching foreground processes override temporary pin and auxiliary windows, block global hotkey response, and unhook the middle-click mouse hook.
- **Session pause & diagnostics**: Check **Pause Game DND** in tray/settings for the current run only, or enable **Log protection decisions** to inspect redacted entries in `protection-log.csv`.

## Settings Reference

Use space-separated keywords in the title bar to find sections across the six tabs. `Ctrl+F` focuses search; `Esc` or the clear button returns to the previous tab. Changes apply immediately and the title bar briefly shows **Saved** after a successful write. Invalid paths and conflicting shortcuts show an error and revert. Pin shortcuts cannot duplicate the enabled summon hotkey or reserved commands. Live corner summons pause while Settings is open. Hover over **Delay preview** in **Edge & Window**, then move away to try both delays.

| Tab | Card & Setting | Description & Default |
| --- | --- | --- |
| **General** | **Appearance** · Theme | `Follow system` (default) / `Light` / `Dark` |
| | **Appearance** · Language | `Follow system` (default, matches Windows UI language) / `简体中文` / `English`; applies live without restarting |
| | **Appearance** · UI size | Fine-grained `80%–150%` slider and `−` / `+` steppers in `5%` increments (click percentage pill to reset to `100%`; validates `80%–175%`); scales Main and Editor windows directly with work-area fitting and non-destructive size recovery, while Settings automatically derives an OS-DPI-anchored `0.80` damped scale curve (`0.84×–1.40×`, with no separate manual parameter) so higher scales stay legible while remaining capped to the work area; context menus/tooltips (`0.92×–1.24×`) and dropdown popups (`0.92×–1.35×`) likewise use OS-anchored damping (with viewport-aware upward flip and right alignment for dropdowns) |
| | **Appearance** · Waterfall view (hide sidebar) | Hides the left category rail and keeps only top groups (off by default); single-category groups render as a clean flat grid while multi-category groups show titled waterfall sections with cross-category drag reordering |
| | **Launching items** · Launch click | `Single click` (default) / `Double click` |
| | **Launching items** · Hide after launch | Automatically hides main window after launching an item (off) |
| | **Launching items** · Open launched apps on cursor's screen | Every external launch passes native `SEE_MASK_HMONITOR` for the cursor's display; enabling this option (off by default) also briefly watches for newly created, visible standard top-level windows (matched by PID, resolved `.lnk` target, UWP `ApplicationFrameWindow` child PID, or Explorer window, while skipping elevated/existing/minimized/fullscreen/strict-protected windows) and relocates them onto the cursor's display with DPI-aware scaling, work-area clamping, and maximized-state preservation |
| | **Search** · Type to search when focused | Printable keystrokes open live search immediately (off) |
| | **Search** · Show recent items | Keeps the last 10 distinct successful launches in memory for this session. Enabled by default. Turning it off clears history |
| | **Mouse & navigation** · Double-click blank space to add | Opens the editor from an empty grid or list area (off) |
| | **Mouse & navigation** · Middle-click to show file location | Works for programs, files, folders and shortcuts (off). Disable global middle-click summon first |
| | **Mouse & navigation** · Switch tabs with scroll wheel | Cycles groups or categories when scrolling the wheel over the navigation bars (off) |
| | **Mouse & navigation** · Switch categories on hover / Hover delay | Auto-select hovered tabs after `200 ms` / `350 ms` (default) / `600 ms` (off) |
| | **System** · Launch at startup | Writes HKCU `CurrentVersion\Run` with `--data-dir` & `--silent` (off by default); warns if path moved or disabled in Task Manager |
| **Summon** | **Keyboard hotkey** · Enable global hotkey | Enabled by default; disabling unregisters the global hotkey and collapses the shortcut row (edge hover, tray, and middle-click remain usable) |
| | **Keyboard hotkey** · Global hotkey | Record shortcut or reset to `Ctrl+Alt+Space`; keeps previous shortcut on conflict (hotkey and middle-click hook pause while recording) |
| | **Middle-click** · Middle-click to show/hide | Off by default; toggles the main window with the middle mouse button. Automatically unhooks under strict Game DND (and blocked by fullscreen protection); ignores held modifier keys (`Ctrl`/`Alt`/`Shift`/`Win`) and synthesized input |
| | **Middle-click** · Trigger mode | Shown when **Middle-click to show/hide** is on; choose **Long-press (rec.)** (default) or **Single click**. Long-press intercepts `WM_MBUTTONDOWN` immediately and triggers at **240 ms** (consuming down/up cleanly so browsers never auto-scroll or close tabs); releasing early or dragging `> 6 px`, scrolling the wheel, or pressing L/R buttons cancels and replays the native middle-click/drag via tagged `SendInput` (and automatically passes straight through over elevated admin windows due to Windows UIPI). Single click triggers on release within `<= 6 px` and `<= 600 ms`, swallowing clicks only over Raptim, the desktop, or the taskbar |
| | **Middle-click** · Scope | Shown when **Middle-click to show/hide** is on; choose **Anywhere** (default) or **Desktop & taskbar**. Desktop & taskbar mode leaves middle-clicks inside browsers and other apps untouched while still hiding when Raptim is already open |
| | **Position** · Summon position | Choose `Last position` (`0`, default), `Cursor screen center` (`1`), or `At cursor` (`2`); applies to both global hotkey and middle-click, adapts to mixed-DPI work areas, and detaches if docked. Legacy `summon_at_cursor` configs map seamlessly (`true` → `At cursor`, `false` → `Last position`) |
| **Edge & Window** | **Auto-hide** | Choose `Off`, `Screen edge` (default) or `Hot corners` |
| | **Screen edge** | Strip visibility (on), width `1–12` physical px (default `1`), reveal delay `24 / 120 / 240 / 400 ms` (default `120 ms`) |
| | **Hot corners** | Top left by default. Select a new corner before clearing the last one. Reveal delay `40 / 160 / 280 / 450 ms` (default `160 ms`); leave the corner to rearm it |
| | **Collapse delay** | Shared by both modes: `150 / 250 / 450 ms` (default `250 ms`) |
| | **Window behavior** · Always on top | Persisted per machine in `local_state` (off) |
| | **Window behavior** · Hide on focus loss | Wait 100 ms + 100 ms fade out when undocked (off) |
| | **Window behavior** · Main window position | **Reset position** centers the window on the nearest display |
| | **Temporary pin** · Shortcut key | Enabled by default with `Space`; customizable key/combo or toggle off |
| **Game DND** | **Protection** · Fullscreen / Pause / Log decisions | Toggles fullscreen protection (on by default), session-only DND bypass, and path-redacted `protection-log.csv` logging |
| | **Strict protected apps** | Up to 100 executable paths. Paths starting with `.\` or `..\` resolve against the current data directory |
| **Data** | **Storage & paths** · Data directory / Relative paths | Displays active database folder and toggles storing new item paths relative to it for portable setups (off) |
| | **Backup & logs** · Backups and folders | **Back up database**, **Restore backup**, **Open data folder**, **View error log** (shown when log exists) |
| **About** | Version, updates & legal | Shows version/toolchain/engine/storage, manual **Check updates** (read-only GitHub Releases query with a dismissible, auto-expiring non-persistent banner that opens the matching Release URL in your browser—never forced or automatic), GitHub/Issues/Changelog/Copy env info, GPL-3.0-only & third-party notices viewer, Rust & `AboutSlint` links |

## Backups, Export/Restore, and Troubleshooting

- **Full folder backup**: Exit Raptim completely before copying your data folder (`raptim.db` + `raptim.db-wal` + `raptim.db-shm`) so WAL frames are preserved.
- **Back up database** in **Settings → Data** saves a standalone `.db` snapshot while Raptim is running. It includes committed WAL changes, original icon bytes and host state. The completed temporary file replaces the selected destination. SQLite backups can exceed 32 MiB.
- **Restore backup** checks the database and duplicate targets relative to the current data folder, then displays collection and item counts. Confirm to replace collections, entries, icons and settings in one transaction. Window position, dock edge and always-on-top settings stay local. A write failure rolls back. Create a backup first if you want to keep the previous library.
- **Migrate a legacy backup** by selecting a JSON v2 file (up to 32 MiB) under **Restore backup**. After restoring it, choose **Back up database** to save a `.db` file. Older JSON-only restore dialogs cannot read the new backups.
- **Launch relocation**: Missing file/folder/shortcut targets, offline drives, or unreachable network paths open the in-window **Relocate** dialog, updating only the path while preserving arguments, working dir, and run mode.
- **Error log**: `error-log.txt` records launch errors, unrouted commands, and panics with redacted user/data paths and auto-truncates above 512 KiB.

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

- Optional `settings` fields (`hotkey_enabled`, `summon_position`, `middle_click_summon`, `middle_click_long_press`, `middle_click_scope`, `edge_reveal_delay_ms`, `launch_on_cursor_screen`) preserve `format_version = 2`, and legacy `summon_at_cursor` exports map seamlessly.

### Diagnostic Logs

- `error-log.txt`: `<unix_ms> <category> <redacted_message>`
- `protection-log.csv`: CSV with header `elapsed,kind,source,protection,detail`

## FAQ

- **Why didn't clicking the top-right × close the process?** As a resident launcher, `×` hides the window cleanly. Use **Tray → Quit** or **More → Quit** to exit.
- **Why isn't the hotkey or middle-click responding (or blocked during a game)?** Make sure **Enable global hotkey** (or **Middle-click to show/hide**) is turned on; check for a hotkey conflict warning in Settings; in **Long-press (rec.)** mode, hold cleanly for ~`240 ms` within `6 px` (early release/drag replays the click; elevated admin windows pass straight through due to UIPI); check **Scope** if set to **Desktop & taskbar**; dragging `> 6 px`, scrolling the wheel, pressing L/R buttons, holding modifiers (`Ctrl`/`Alt`/`Shift`/`Win`), or releasing outside `600 ms` in single-click mode cancels the trigger; or Game DND blocked it (strict protection also unhooks the mouse hook). Use **Pause Game DND** in the tray for the current session or enable **Log protection decisions** to diagnose.
- **Why does the Settings window scale slightly less aggressively than the Main window?** Main and Editor windows scale directly by **UI size** (`80%–150%`), whereas the Settings window uses a `0.80` damped curve (`0.84×–1.40×`) anchored to OS DPI alongside damped dropdowns (`0.92×–1.35×`) and menus/tooltips (`0.92×–1.24×`) so text and controls stay crisp and well-proportioned across high scales without exceeding the work area.
- **Window lost after unplugging an external monitor?** Click **Restore Window Position** in Tray / More, or **Reset position** in Settings → Edge & Window.
- **Startup red warning in Settings?** Your `.exe` moved, `--data-dir` changed, or startup was disabled in Windows Task Manager. Toggle **Launch at startup** off and on again (or re-enable in Task Manager).
- **Web URL added without an icon on restart?** To keep startup offline-first, startup backfill skips URLs; right-click the item and choose **Refresh icon**.
