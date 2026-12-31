# 0.3.13 - 2026-12-31

[简体中文](zh-CN.md) | **English**

[Windows x64 portable](https://github.com/KHWLGH/Raptim/releases/download/v0.3.13/Raptim-0.3.13-windows-x64.zip) · [SHA-256 checksums](https://github.com/KHWLGH/Raptim/releases/download/v0.3.13/SHA256SUMS.txt) · [Source ZIP](https://github.com/KHWLGH/Raptim/releases/download/v0.3.13/Raptim-0.3.13-source.zip)

## Added

- Search and select installed UI fonts under **Settings → General → Appearance**. Raptim uses fallback fonts on computers where the selected font is unavailable (#31).
- Adjust **Text size** independently of **UI Scale** from 80% to 150% in 5% steps. Click the percentage to reset it to 100%.
- Left-align or center sidebar category names, including multi-line names and categories with icons.

[Main window](../../docs/previews/en/light/main-typography.png) · [Appearance settings](../../docs/previews/en/light/settings-typography.png) · [Compare versions](https://github.com/KHWLGH/Raptim/compare/v0.3.12...v0.3.13)

## Upgrading and rolling back

Version 0.3.13 opens 0.3.12 databases directly. Back up your library first. In versions 0.3.5 through 0.3.12, check for updates under **Settings → Data & About** and select **Update now**. For a manual upgrade, quit Raptim from the tray before replacing `raptim.exe`.

To roll back, use the pre-upgrade backup or open a copy in 0.3.13 and [restore the default font, 100% text size and left alignment](../../docs/en/USAGE.md#rolling-back-to-an-earlier-version).

## Performance & Maintenance

- Load the font list in the background on first use. At larger text sizes, settings and editor forms place labels above controls.
- Added a GitHub Actions release workflow. Manual runs produce test packages. Stable version tags trigger version checks, builds, package verification and publication with bilingual notes.
