# Unreleased

## Added

- Drop Steam and other desktop shortcuts onto a category or blank space in bulk, or drop one into **Add Item** to edit it first. Raptim follows plain `.lnk` shortcuts to local `.url` files, accepts a single virtual `.url` and prefers local game icons specified by disk shortcuts.
- **Link** supports Steam, VS Code and other app protocols, including `ms-settings:` and `mailto:`. When adding an item, paste a link into the empty name field or the target field. Leave the name blank to generate one. Imports support dropped text, `.url` shortcuts, Rolan and Maye.
- Drop files or folders on a program to open them with it. Holding files over the visible strip of an existing main window reveals it after the configured delay.
- In search, use `Alt+1` through `Alt+9` to open a numbered result, `Ctrl+Enter` to reveal its location, `Ctrl+Shift+C` to copy its target and `Ctrl+K` to open its menu.

## Changed

- App links use locally associated application icons. The editor and launcher show distinct fallback icons for websites, Windows Settings and other app links. When Windows cannot find a handler, Raptim suggests checking the protocol's default app.
- The search card adapts to the result count. Short Chinese and English grid labels balance across two lines when the final character would wrap alone.

## Fixed

- Replaced the full-window blue tint during external drags with a green outline for opening files, blue for adding items, and red for read-only categories. The action hint moves clear of drop targets near the bottom.
- Fixed a web request triggered by a missing local website icon during bulk import.
- Search now follows the top match as you type, preventing `Enter` from opening a result selected by an earlier query.
- Opening or clearing the search box leaves recent items unselected so pressing `Enter` alone cannot launch one by accident.
- Fixed an intermittent failure to apply topmost status to a newly created hidden window.

## Performance & Maintenance

- Parse dropped links in one pass, check single items against the category index and skip library refreshes for duplicate-only drops. The editor avoids repeated icon copies and link parsing on each frame.
- Indexed items by category and reused the grid layout during scrolling and hover. All-group searches scan the compact index directly, with fewer allocations for single-word queries.
- Added `ui_flow` regression tests to the existing verification script and CI. Offscreen views and an in-memory database cover search, IME confirmation, shortcut recording, file and link drops, docking, and Game DND recovery. Hidden Win32 windows verify owner and child window layering and foreground state.
