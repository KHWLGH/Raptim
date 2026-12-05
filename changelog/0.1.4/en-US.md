[简体中文](zh-CN.md) | **English**

# 0.1.4 - 2026-12-05

## Added

- **Follow cursor on hotkey summon**: Added a **Follow cursor on hotkey** toggle under **Settings → Summon & Hide** (off by default); when enabled, summoning the main window via the global hotkey centers it on the cursor clamped to that display's work area (adapting scale across mixed-DPI monitors and cleanly detaching from a docked edge without flashing).

## Changed

- **Natural damped scaling for Settings**: Updated the Settings window to derive an automatic OS-DPI-anchored damping curve (`0.93×–1.18×`) directly from the existing **UI size** setting—matching dropdowns and context menus without adding a separate manual scale parameter, while keeping in-window dropdowns and tooltips free of double damping.

## Fixed

- Fixed vertical misalignment of the accent indicator bar and close button inside `ToastBar` (including update-check feedback toasts), aligned its right edge with Settings content cards, and vertically centered the Download button inside the new-release banner.
- Fixed `SettingRow` height calculation inside scrolling Settings tabs so multi-line wrapped descriptions (such as **Edge strip width**) no longer collide with row dividers or subsequent rows.
