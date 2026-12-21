[简体中文](zh-CN.md) | **English**

# 0.3.2 - 2026-12-21

## Fixed

- Fixed a possible opaque flash at the end of the floating window’s focus-loss fade, deferred `CollapsedAppearance::Normal` reset into `PostHideMain` until the native window is confirmed hidden, skipped redundant layered toggling when Windows animations are disabled, and defensively reset opacity before restoring a collapsed docked window (#15, #16).
- Fixed an unregistered/occupied global hotkey silently blocking saves of unrelated settings (such as switching **Appearance** from **Auto** to **Light** or **Dark**): hotkey registration now runs only when hotkey settings change or on explicit retry, preserves unrelated field errors on save, displays an inline warning with a **Retry** button on the **Summon & Window** tab, and syncs CPUI appearance from the resolved dark-mode polarity so **Auto** mode follows live system theme switches (#14).
- Fixed icon column lag and flicker when repeatedly resizing a docked window horizontally and collapsing/expanding it: computed titlebar and grid widths deterministically from the live surface width (removing stale `grid_area_rect.w` `< 24 DIP` overrides), latched `WM_EXITSIZEMOVE` (`Raptim.Sized`) while refreshing active work-area clip regions (`EdgeClip == 2`) during resize, removed duplicate post-resize bounds calls, kept `fully_collapsed` inactive during slide motion, requested a redraw before sliding open, and triggered redraws across the `0.60` progress boundary.
