← Back to [README](../../README.en.md) · [简体中文](../PERFORMANCE.md) | **English**

# Performance & Boundaries

This document records Raptim's measured baselines, caching strategies, Win32 edge-frame write findings, and rejected optimizations across storage, icon decoding, event scheduling, and DWM compositing.

- [Storage & Startup Benchmarks](#storage--startup-benchmarks)
- [Icon Pipeline & Memory Budget](#icon-pipeline--memory-budget)
- [Event Loop, Window Lifecycle & Render Scheduling](#event-loop-window-lifecycle--render-scheduling)
- [Edge Frame Writes & Compositor Boundaries](#edge-frame-writes--compositor-boundaries)
- [Tested & Rejected Optimizations](#tested--rejected-optimizations)

## Storage & Startup Benchmarks

Raptim stores item icons in a dedicated `icon BLOB` column outside `entries.payload` JSON text, retains raw icon BLOBs in SQLite backups and reads Base64 icons from legacy JSON, and materializes `dup_key` on write so duplicate validation never has to scan and deserialize the entire table.

Measured before vs. after on the same machine using a **300-item / 7.34 MB synthetic icon fixture** (recorded in commit `764b608`):

| Metric | Before (JSON integer array inside `payload`) | Current (`icon BLOB` + materialized `dup_key`) | Change |
| --- | ---: | ---: | --- |
| `Store::open` full-table read | 187.8 ms | 27.8 ms | ↓ 85.2% |
| Startup to first frame | 294.6 ms | 161.4 ms | ↓ 45.2% |
| Seed/write 300 entries | 33.9 s | 0.35 s | ↓ 99.0% |
| Idle Private memory | 23,970 KB | 19,466 KB | ↓ 18.8% |

On a **300-item / 2.98 MB real-world icon database**, the same design measured **138.8 ms** startup-to-first-frame and **17.2 MB** idle Private memory.

### On-Demand Icon Reads, Lazy Search Index & Binary Size

Building on the dedicated `icon BLOB` column, startup and list refreshes now load **entry metadata and icon-presence flags only** (`Store::take_initial_state` / `entries_meta`), fetching individual BLOBs via `icon_bytes(id)` only on viewport cache misses or when opening the editor. Background decoding builds `SharedPixelBuffer` directly for zero-copy UI handoff, and `SearchIndex` initializes lazily on the first non-empty search using a `u64` hash fingerprint instead of cloning source strings.

Measured on the same machine on a **300-entry / 7.34 MiB synthetic icon fixture** (release build, median of 15 runs):

| Metric | Previous (eager full BLOB read + startup index) | Current (lazy metadata + viewport BLOBs) | Change |
| --- | ---: | ---: | --- |
| Refresh all 300 entries | 21.14 ms (7.34 MiB icon BLOBs in RAM) | 0.57 ms (0 B icon BLOBs in RAM) | ↓ 97.3% |
| Startup store read + 16 visible icons / index | 24.76 ms (incl. 0.88 ms cold search sync) | 2.99 ms (`open` 2.74 ms + 16 icons 0.25 ms) | ↓ 87.9% |
| Unchanged `SearchIndex::sync` | — | 0.043 ms (`u64` fingerprint check) | — |
| Multi-word Pinyin `query` (300 entries) | — | 0.052 ms | — |

Binary & asset footprint (`x86_64-pc-windows-msvc` release, after Slint 1.18 out-of-line component deduplication, lossless asset compression, removing direct `rfd`/`tray-icon`/`arboard` and redundant `backend-winit`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, and MSVC `/OPT:REF` `/OPT:ICF` `/DEBUG:NONE`):

For the `0.2.3` release build (Rust 1.98.1), `raptim.exe` measures **13,393,920 B (12.77 MiB)**, the generated Slint `app.rs` is 14,236,329 B (133,894 lines), and the 36 bilingual documentation screenshots total 3,717,798 B (3.55 MiB). The table preserves the earlier optimization measurements.

| Artifact | Earlier baseline | Historical result | Change |
| --- | ---: | ---: | --- |
| `target/release/raptim.exe` | 19,043,328 B (18.16 MiB) | 12,267,008 B (11.70 MiB) | ↓ 35.6% (-6.46 MiB; -500 KiB vs. `v0.1.4` 12.19 MiB) |
| Generated Slint `app.rs` | 12,533,017 B (116,914 lines) | 10,095,024 B (92,529 lines) | ↓ 19.5% (-2.44 MB / -24,385 lines) |
| `ui/icons/raptim.ico` (all 8 frames lossless) | 137,913 B | 65,537 B | ↓ 52.5% |
| `docs/` 52 doc PNGs (`0.1.5` re-rendered & lossless) | 7,474,388 B (7.13 MiB) | 5,526,326 B (5.27 MiB) | ↓ 26.1% (-1.86 MiB) |
| `Cargo.lock` resolved package count | 625 | 562 | -63 packages |

> In the `11.70 MiB` binary in the table, ~**3.65 MiB** of `.rdata` is the static `icu_segmenter` table bundled via locked `i-slint-core =1.18.0` → `parley`, and ~**2.6+ MiB** is core Slint/`parley`/`skrifa`/`harfrust`/`resvg` runtime code (including the SVG stack needed by `AboutSlint`). Moving root `animate`/`opacity`/`visible` bindings onto inner rectangles in `IconButton`, `SettingsSelect`, `ScrollSelect`, `BatchActionButton`, `SelectOption`, `Tile`, `NavNode`, and `ToastBar`, plus adding non-`@children` `SwitchRow`/`SelectRow` and single-line `SimpleHint`, prevented Slint 1.18 force-inlining bloat; applying `opt-level = 3` only to 8 small hot-path crates (`png`, `fdeflate`, `flate2`, `miniz_oxide`, `simd-adler32`, `base64`, `serde_json`, `pinyin`) adds only ~31 KiB.

### Reproducible Hot-Path Benchmark (`v0.1.4` vs. Current)

Measured via the built-in headless benchmark `cargo run --release --locked --example perf_bench` (300 and 1,000 entries covering all 6 target kinds, each with a deterministic 25,417 B 128×128 RGBA PNG icon; 3 warmups + 15 timed runs median; same machine: Intel Core Ultra 9 285H · Rust 1.98.1 · `x86_64-pc-windows-msvc`):

| Metric | `v0.1.4` median | Current median | Change |
| --- | ---: | ---: | --- |
| `Store::open` + initial state (300 / 1,000) | 1.803 ms / 4.169 ms | 1.578 ms / 3.912 ms | ↓ 12.5% / ↓ 6.2% |
| Warm metadata refresh `entries_meta` (300 / 1,000) | 0.322 ms / 1.026 ms | 0.274 ms / 0.892 ms | ↓ 14.9% / ↓ 13.1% |
| Batch insert 300 entries `add_entries` | 42.536 ms | 30.857 ms | ↓ 27.5% |
| Cold search-index `sync` (300 / 1,000) | 0.674 ms / 2.275 ms | 0.303 ms / 1.006 ms | ↓ 55.0% / ↓ 55.8% |
| No-op search-index `sync` (300 / 1,000) | 96.5 µs / 117.9 µs | 19.1 µs / 66.1 µs | ↓ 80.2% / ↓ 43.9% |
| 6-query search total `query` (300 / 1,000) | 235.9 µs / 828.7 µs | 91.8 µs / 315.6 µs | ↓ 61.1% / ↓ 61.9% |
| 36-icon viewport decode 48 px (300 / 1,000) | 9.944 ms / 12.132 ms | 3.463 ms / 3.103 ms | ↓ 65.2% / ↓ 74.4% |
| 36-icon viewport decode 64 px (300 / 1,000) | 9.873 ms / 12.659 ms | 2.521 ms / 2.425 ms | ↓ 74.5% / ↓ 80.8% |
| Row display target & detail projection (300 / 1,000) | 93.9 µs / 303.7 µs | 28.6 µs / 95.5 µs | ↓ 69.5% / ↓ 68.6% |
| 1,000-entry export JSON round-trip + validate | 187.085 ms | 179.087 ms | ↓ 4.3% |

> After 3 s idle under `--silent` on the same 300-entry fixture, live Private memory measures ~**5.75 MiB** (5,852–5,908 KiB, within ~56 KiB of `v0.1.4`'s 5,784–5,832 KiB due to validating the covering `entries_collection` index pages on startup, and well below the 6,664 KiB caused by reading trailing `dup_key` columns through icon BLOB overflow pages).

## Icon Pipeline & Memory Budget

- **Downscaled storage (`STORE_MAX = 128`)**: Native icon extraction prioritizes the highest-resolution frame directly from PE (`RT_GROUP_ICON`) and `.ico` resources (including `.lnk` icon locations and embedded non-RGBA PNG frames), falls back to `IShellItemImageFactory` at 256 px (including packaged UWP/MSIX app logos), and finally falls back to `SHGetImageList(SHIL_JUMBO)` with automatic cropping of legacy top-left corner padding on 256 px canvases. Before persistence, file extracts, dropped images, and fetched web icons are downscaled via `Lanczos3` to at most **128 px** PNG on the longest edge (grid icons reach 48 logical pixels, leaving ample headroom for high DPI).
- **Separate metadata and dedup-index scans**: Startup validation reads `payload`, icon length, icon type, and `PRAGMA data_version` within a single `DEFERRED` read snapshot without selecting icon BLOBs or the trailing `dup_key` column, then validates dedup keys separately through the covering `entries_collection` index. When `PRAGMA data_version` is unchanged, metadata refresh skips icon-type checks and key recomputation. Writes from another connection trigger full validation, stale-key repair, and full icon cache invalidation. JSON columns deserialize from borrowed `row.get_ref()?.as_str()?` slices, while `payload_of` borrows its fields and uses a static empty string for the separate icon column. Viewport cache misses load icon BLOBs in batches and transfer owned vectors to the decoder.
- **Display-bucketed decoding, row virtualization & 12 MiB decode cache**:
  - The main grid and search list request background decode only for the active viewport plus surrounding margin (at most 224 item IDs); scrolled-out items drop their Slint image handles to release pixel buffers.
  - `icons::decode_bucket` selects the smallest physical decode edge in `[32, 48, 64, 96, 128]` covering the active logical icon size × scale factor, avoiding keeping 128 px bitmaps resident and CPU-downscaling them on every software repaint at typical DPI. Whenever the decoded edge is `<= 48 px`, the drag thumbnail (`ghost`) reuses the refcounted `slint::Image` directly without allocating or resizing a second buffer.
  - `icons::Cache` starts 2–4 `256 KiB`-stack decode workers on its first request and bounds the queue at 64 jobs. Changing display edge increments a monotonic `generation` token and clears stale queued jobs so obsolete work is silently skipped before PNG decoding and never overwrites newer generations. Runtime resizing uses 2×2 box halving and direct bilinear interpolation, while Lanczos3 remains for import-time downscaling. The LRU cache has a **12 MiB** byte cap and evicts offscreen entries first.

## Event Loop, Window Lifecycle & Render Scheduling

- **Lazy & compact search indexing**: `SearchIndex` builds Pinyin/initial tokens lazily on the first non-empty query (zero startup cost). `SearchIndex::sync` uses a length-prefixed `u64` fingerprint, sequential documents, and a lazy `OnceCell` ID index to reuse unchanged entries, returning immediately when the ordered input is unchanged. Each document packs names, romanizations, initials, and notes into a single NUL-delimited heap allocation (`[names]\0[full]\0[initials]\0[notes]`), paired with reusable build scratch buffers, ASCII romanization/dedup fast paths, single `str::find` early rejection, and scope-filtered queries.
- **Signature-diffed updates & transient buffer release**: `ItemSignature` compares visible non-icon fields so unchanged refreshes skip resetting Slint `VecModel`s and redundant redraws, while selection and view-memory helpers scan `grid_ids`/`result_ids` directly instead of cloning row structs. Closing Settings drops `SettingsWindow` (freeing its item tree and software framebuffer while remembering the active page); GPL-3.0 `license_lines` and `notice_items` load lazily only when the legal dialog opens; and cancelling restore or closing overlays/editor immediately releases transient buffers (`pending_import`, `discovered_apps`, `broken_items`, `installed_apps`, `conversion_preview`).
- **Lightweight background threads & syscall caching**: `system_dark_mode()` is cached in an `AtomicU8` invalidated on `WM_SETTINGCHANGE` (`SystemThemeChanged`) to avoid repeated Registry reads; `enable_custom_frame` guards `SetWindowSubclass` with a window property; `classify_foreground` checks own PID before `GetClassNameW`; `FrameClock` lazily creates its OS handles and worker thread on the first edge animation; pure wait threads (`FrameClock`, hotkey, single-instance listener) use compact **128 KiB** stacks, while the foreground watcher and icon decode workers use **256 KiB** stacks.
- **Adaptive wakeups & zero-polling idle**:
  - When Main, Editor, and Settings windows are hidden and protection state is `Normal`, 500 ms periodic checks and interaction timers stop completely (`should_poll_tick` returns `false`), leaving second-instance wakeups to wait on an OS named event with zero polling.
  - While edge-hidden with **Hover reveal** enabled, pointer polling runs at **32 ms** outside the 96 px approach zone and tightens to **16 ms** near the reveal strip; when **Hover reveal** is off, high-rate pointer polling stops while collapsed until a manual summon occurs. Un-docked focus-loss fade ticks at **8 ms**. Edge slide motion is paced by `FrameClock` aligned to DWM VBlank composition timing and stops as soon as the slide settles.

## Edge Frame Writes & Compositor Boundaries

Investigations (commits `740ea15`, `9483e39`, `54457f0`, `e486eab`) isolated and removed all redundant Win32 frame writes during edge collapse/expand:

1. `decorate()` and `topmost()` previously overwrote `GWL_EXSTYLE` unconditionally, called winit's `set_window_level` (wiping `WS_EX_TOOLWINDOW` and causing taskbar/Alt+Tab flashes), and called `SetWindowRgn(NULL)` repeatedly.
2. All style, region, DWM attribute, and z-order updates now inspect actual live HWND state before writing; `WM_STYLECHANGING` intercepts prevent winit from dropping `WS_EX_TOOLWINDOW`; and `DOCK_OVERHANG_DIP = 10.0` extends the docked edge past the work area so its system corner rounding stays offscreen.

Measured Win32 frame-write counts on live hardware:

| Window state | Collapse writes | Expand writes | Notes |
| --- | ---: | ---: | --- |
| Default z-order | 1 | 1 | Temporary topmost boost at animation start + level restore at animation end |
| "Always on top" enabled | **0** | **0** | Zero style, region, or z-order writes throughout collapse and expand motion |

With "Always on top" producing **0** process-side frame writes during sliding, occasional single-frame corner-mask flicker during fast frame-by-frame window moves is confirmed to originate inside the **Windows DWM compositor** synchronizing rounded corner masks with per-frame window moves. Raptim avoids fighting the compositor and guarantees zero unnecessary non-client frame rebuilds from application code.

## Tested & Rejected Optimizations

The following candidates were benchmarked on the same fixture (commit `764b608`) and intentionally rejected:

- **Raising the entire release profile to `opt-level = 2`**: Gained ~1.2 ms while bloating binary size by +6.45 MB (due to `slint::include_modules!()` expanding inside the root crate) and degrading single-frame timing. The default remains `opt-level = "z"`, with `opt-level = 3` limited to 8 small PNG/compression, Base64, JSON, and Pinyin (`pinyin`) hot-path dependencies.
- **Calling `EmptyWorkingSet` when hidden**: Only lowered Task Manager's Working Set display metric (~435 KB) while leaving real Private committed bytes untouched and causing extra page faults on wake.
- **Capping SQLite page cache (`PRAGMA cache_size = -4000`, 4 MiB)**: Because icon BLOBs exceed 4 MiB, shrinking page cache doubled `Store::open` full-table read time (27.8 → 56.5 ms); keep SQLite's ~12.5 MiB default.
- **Installing `SetWindowRgn` clips during animations**: Setting a custom HRGN on a window inside a single visible work area disables DWM anti-aliased corners and creates jagged high-DPI edges; only apply a clip region when multi-monitor docking would bleed across an adjacent display.
