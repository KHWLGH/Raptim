# 0.3.10 - 2026-12-27

[简体中文](zh-CN.md) | **English**

> **Back up your database before upgrading.** Version 0.3.10 opens 0.3.9 databases directly. After you save Steam or other app links, 0.3.9 will reject that database. Use your pre-upgrade backup to [roll back](../../docs/en/USAGE.md#backups-exportrestore-and-troubleshooting).

## Added

- Drop one or more desktop shortcuts, including Steam games, onto a category or blank space. To edit a shortcut first, drop it into **Add Item**. Raptim follows plain `.lnk` shortcuts to local `.url` files, accepts a single virtual `.url` and prefers local game icons specified by disk shortcuts.
- **Link** supports Steam, VS Code and other app protocols, such as `steam://run/730`, `ms-settings:display` and `mailto:`. When adding an item, paste a link into the empty name field or the target field. Leave the name blank to generate one. Imports support dropped text, `.url` shortcuts, Rolan and Maye.
- Drop files or folders onto a program outlined in green in the main view to open them with it. With **Show edge strip** and **Hover to reveal** enabled, open the main window once, then drag files over its docked strip to reveal it after the configured delay.
- In search, use `Alt+1` through `Alt+9` to open a numbered result, `Ctrl+Enter` to reveal its location, `Ctrl+Shift+C` to copy its target and `Ctrl+K` to open its menu.

## Changed

- App links use locally associated application icons. The editor and launcher show distinct fallback icons for websites, Windows Settings and other app links. When Windows cannot find a handler, Raptim suggests checking the protocol's default app.
- The search card adapts to the result count. Short Chinese and English grid labels balance across two lines when the final character would wrap alone.

## Fixed

- Fixed the blue tint that covered the entire window during a drag. A green outline marks the program that will open the files, blue marks the destination category and red marks a read-only category. The action hint moves clear of drop targets near the bottom.
- Fixed a web request triggered by a missing local website icon during bulk import.
- Search now follows the top match as you type, preventing `Enter` from opening a result selected by an earlier query.
- Opening or clearing the search box leaves recent items unselected so pressing `Enter` alone cannot launch one by accident.
- Fixed an intermittent failure to apply topmost status to a newly created hidden window.

## Performance & Maintenance

- Parse dropped links in one pass, check single items against the category index and skip library refreshes for duplicate-only drops. The editor avoids repeated icon copies and link parsing on each frame.
- Indexed items by category and reused the grid layout during scrolling and hover. All-group searches scan the compact index directly, with fewer allocations for single-word queries.
- The verification script and CI now run `ui_flow` regression tests. Offscreen views and an in-memory database cover search, IME confirmation, shortcut recording, file and link drops, docking, and Game DND recovery. Hidden Win32 windows verify owner and child window layering and foreground state.
- Added offscreen previews of file drops and Steam links in both languages and themes.
- Removed the stale `unicode-properties` entry from the standalone `cpui-render` lockfile so its tests run with `--locked`.
