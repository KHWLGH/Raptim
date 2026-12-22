# Unreleased

## Added

- **Enhanced Editor Keystroke authoring**: Added a keycap shortcut recorder (pausing global summon hotkeys and suppressing `SC_KEYMENU` system menus/beeps during capture), a clear button, bi-directional `Win/Ctrl/Alt/Shift` modifier toggles, a grouped **Keys** picker modal (Control, Navigation, `F1–F24` & Numpad, Media), and gentle hints when a combo matches a built-in System Action. Added common Chinese and short key aliases (`ins`, `回车`, `退格`, `删除`, `截图`, arrow/media names) to `hotkey` parsing while keeping canonical labels unchanged.
- **Maye / Maye Lite data import**: Reads `JDB.json` (usually next to `Maye.exe`) with `%mp%` (data-file folder) and `%mr%` (drive/UNC root) portable placeholders plus environment expansion, preserving category names and `order`, item `o` ordering (numeric ID tie-break), arguments, working directory, elevation (`bool` or `0/1`), notes, and JSON `null` tolerance. Maps `shell:AppsFolder\…` (case-insensitive) to `App` targets and skips unsupported schemes with a warning. The import overlay now lists both Rolan 1.x and Maye / Maye Lite.
- **Native IME support for Type to search**: Added zero-allocation passive IME anchoring (`enable_passive_ime`) in vendored CPUI so **Type to search when focused** supports Chinese IME composition straight from the resting titlebar without stealing `Space` pin or grid navigation keys or adding visual clutter. Preedit renders subtly in the titlebar, committing opens search cleanly, and clearing typing-initiated search returns to the main grid (`Ctrl+F` and manual clicks keep Recents).

## Fixed

- **System menu & beep interference during shortcut recording**: Suppressed `WM_SYSCOMMAND(SC_KEYMENU)` while recording shortcuts in Settings or Editor (covering `Alt+Space`, `Alt+<letter>`, and bare `Alt`), and suppressed `Alt+Space` system menu activation on `MainWindow` only when `Alt+Space` is configured as the local pin shortcut.
- **Double-text replay in Type to search**: Added `clear_text` in vendored CPUI so programmatic focus handoff no longer replays the same frame's committed IME or ASCII text into the newly mounted search input (fixing `"笔记笔记"` / `"vv"` duplication).
- **Summon hotkey hide during search**: Pressing the global summon hotkey while the search overlay is open now clears search and hides or collapses the launcher, resetting transient flags including `search_input_focused` and `search_from_typing`.
- **Rolan 1.x portable paths & argument expansion**: Added `%rp%` (folder holding `Rolan.cfg`; legacy `%rolan%` still accepted) and `%rr%` (drive/UNC root) placeholders normalized to absolute paths while parsing. Fixed `push_placeholder` to check the following template separator (eliminating `D:\\` in arguments), preserved quotes and placeholder expansion inside arguments with colon prefixes, avoided joining nonexistent bare filenames (`notepad.exe`, `shell32.dll,21`) into broken launcher paths, and mapped `shell:AppsFolder\…` to `App` targets while warning and skipping unsupported schemes.

## Performance & Maintenance

- **Importer directory split**: Split `raptim_core::data_import` into `data_import/{mod,apply,portable,rolan,maye}.rs` (`mod`: registry and public types; `apply`: single-transaction write pipeline; `portable`: shared decoding, per-source placeholders, and target construction; `rolan`/`maye`: one file per launcher).
