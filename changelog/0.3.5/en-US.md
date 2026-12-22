[简体中文](zh-CN.md) | **English**

# 0.3.5 - 2026-12-23

## Added

- **Direct-connection in-place updates**: When a new GitHub Release includes both `Raptim-<ver>-windows-x64.zip` and `SHA256SUMS.txt`, **Settings → Data & About** now offers one-click **Update now** alongside the manual **Release** link fallback. Uses zero new crates and zero shell scripts: streams over existing `WinHTTP` (inheriting Windows system proxy, blocking HTTPS→HTTP redirects, and enforcing a `github.com` / `*.githubusercontent.com` final-URL allowlist), isolates each attempt inside its own `.raptim-update\run-<pid>-<seq>` staging folder (eliminating cancel-then-retry races), verifies SHA-256 in pure Rust, extracts whitelisted root files via pure-Rust `zip_read`, smoke-checks `--self-check`, writes a rolling `raptim-pre-update-backup.db` snapshot, and performs same-volume `MoveFileExW` atomic replacement and relaunch after event-loop exit with automatic rollback and exact-filename `--wait-pid` / `--cleanup-old` handoff (supporting renamed executables).

## Changed

- **Unified Fluent MainWindow styling & motion polish**: Unified the titlebar, group tab bar, and left category rail under the softer `palette.navigation` shell, removed hard divider lines, framed the entry area inside a rounded inset workspace card, and refined tile card styling; added smooth sliding selection pills and accent indicators for group tabs, category items, and the Settings header tabs; added subtle fade/offset entrance transitions for search, batch bar, tools overlays, main/editor inline modals, and toasts, synced with the Windows system animation setting (instant transitions when animations are disabled).
- **Refined edge dock spring & focus-hide fade**: Softened the critically damped dock slide spring and narrowed the collapsed strip fade-in band, upgraded focus-loss auto-hide to a quadratic ease-out curve with VBlank frame-clock pacing when system animations are enabled, and skipped mid-slide CPU redraws when no collapsed strip is shown.
- **Auto-hiding outer nav scrollbars**: Disabled CPUI's in-viewport overlay scrollbars on the group tab bar and narrow category rail, replacing them with slim outer scrollbars inside each strip's 6 DIP gutter (hidden at rest, fading in at `3.5 DIP` on hover/scroll, expanding to `5.0 DIP` on track hover/drag, and fading out `500ms` after scrolling stops) so tabs, accent indicators, and click targets are never occluded.

## Performance & Maintenance

- **Vendored CPUI animation primitives**: Added zero-steady-state-allocation pixel-length easing (`animate_length_with` / `snap_length`) and one-way entrance (`animate_enter`) helpers in vendored `vendor/cpui`, fully honoring `theme.motion == 0.0`.
