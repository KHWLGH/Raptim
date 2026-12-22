# Unreleased

## Changed

- **Unified Fluent MainWindow styling & motion polish**: Unified the titlebar, group tab bar, and left category rail under the softer `palette.navigation` shell, removed hard divider lines, framed the entry area inside a rounded inset workspace card, and refined tile card styling; added smooth sliding selection pills and accent indicators for group tabs, category items, and the Settings header tabs; added subtle fade/offset entrance transitions for search, batch bar, tools overlays, main/editor inline modals, and toasts, synced with the Windows system animation setting (instant transitions when animations are disabled).
- **Refined edge dock spring & focus-hide fade**: Softened the critically damped dock slide spring and narrowed the collapsed strip fade-in band, upgraded focus-loss auto-hide to a quadratic ease-out curve with VBlank frame-clock pacing when system animations are enabled, and skipped mid-slide CPU redraws when no collapsed strip is shown.
- **Auto-hiding outer nav scrollbars**: Disabled CPUI's in-viewport overlay scrollbars on the group tab bar and narrow category rail, replacing them with slim outer scrollbars inside each strip's 6 DIP gutter (hidden at rest, fading in at `3.5 DIP` on hover/scroll, expanding to `5.0 DIP` on track hover/drag, and fading out `500ms` after scrolling stops) so tabs, accent indicators, and click targets are never occluded.

## Performance & Maintenance

- **Vendored CPUI animation primitives**: Added zero-steady-state-allocation pixel-length easing (`animate_length_with` / `snap_length`) and one-way entrance (`animate_enter`) helpers in vendored `vendor/cpui`, fully honoring `theme.motion == 0.0`.
