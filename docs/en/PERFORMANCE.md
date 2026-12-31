← Back to [README](../../README.en.md) · [简体中文](../PERFORMANCE.md) | **English**

# Performance & Boundaries

**Raptim 0.3.13** · 2026-12-31 · Windows x64 · Rust 1.100.1 · GNU / Zig

[Release sizes](#release-sizes) · [Headless baseline](#headless-baseline) · [Development experiments](#development-experiments) · [Historical baselines](#historical-baselines) · [Implementation and limits](#implementation-and-limits)

<a name="post-cpui-binary-size--dependency-footprint"></a>

## Release sizes

Both versions used `scripts/verify.ps1 -Release` for `x86_64-pc-windows-gnu` with `--remap-path-prefix`. The table compares the published 0.3.12 ZIP with the local 0.3.13 verification build packaged by `scripts/package.ps1`. ZIP sizes reflect both the executable and the compression method. Both archives contain `raptim.exe`, `LICENSE` and `THIRD_PARTY_NOTICES.md`.

| Release file | 0.3.12 | 0.3.13 | Change |
| --- | ---: | ---: | ---: |
| `raptim.exe` | 5,218,304 B | **5,248,000 B (5.00 MiB)** | +29,696 B |
| Windows x64 ZIP | 2,668,997 B | **2,777,222 B (2.65 MiB)** | +108,225 B |

<details>
<summary>Where the extra 29 KiB in the EXE came from</summary>

| PE section on disk | 0.3.12 | 0.3.13 | Change |
| --- | ---: | ---: | ---: |
| `.text` | 4,156,928 B | 4,183,040 B | +26,112 B |
| `.rdata` | 856,064 B | 858,624 B | +2,560 B |
| `.pdata` | 104,960 B | 105,984 B | +1,024 B |
| `.rsrc` | 65,536 B | 65,536 B | 0 B |

</details>

In a separate 0.3.10 compression test, 7z `-mx=9` compressed the 0.3.10 EXE to **1,940,249 B (1.85 MiB)**.

`Cargo.lock` lists 299 packages across all platforms. `cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-pc-windows-gnu` resolves 93 packages, including 4 workspace packages and 89 third-party packages.

## Headless baseline

The 0.3.13 report uses the runtime measurements from 0.3.10 commit `2534d54`, collected on an Intel Core Ultra 9 285H with 31.4 GiB of RAM, Windows 11 build 26300 and AC power. `scripts/perf-baseline.ps1` invokes `cargo build --release --locked` in a separate target directory. The JSON field `binary.raptim_exe_bytes` records the size of this test build with the original paths (5,184,000 B).

See the [recorded data](../perf-0.3.10.json) for the five-run benchmark summary and six individual silent launches, and [Collecting Performance Baselines](DEVELOPMENT.md#collecting-performance-baselines) for the command.

### Silent startup

`perf_bench --export-fixture` created a temporary database with 300 items in 20 categories. Each item carried an opaque 128 × 128 pixel PNG of 837 B. The database occupied 450,560 B. The probe used `--data-dir` and `--silent`, discarded one warm-up launch and recorded six launches.

| Measurement | Median | Min–max |
| --- | ---: | ---: |
| Launch to first detected top-level window | 26.9 ms | 26.0–27.7 ms |
| Launch to first input idle | **41.4 ms** | 38.8–43.1 ms |
| Private memory 3 seconds after input idle | **3,008 KiB (2.94 MiB)** | 3,004–3,032 KiB |
| Working set at the same point | 13,972 KiB | 13,956–13,980 KiB |
| CPU time from launch through the settling period | 31.2 ms | 31.2–78.1 ms |
| Additional CPU time over the next 10 seconds | 0 ms | 0 ms in all six runs |
| Private memory after those 10 seconds | 3,008 KiB | 3,004–3,032 KiB |

All six runs found the tray host and recorded 8 threads, 178 handles, 7 GDI objects and 12 USER objects after settling. Windows process counters limit the resolution of CPU measurements.

`input_idle_ms` measures elapsed time from process launch until `WaitForInputIdle` returns. The first top-level window can be hidden. This run covered silent startup only. Timing the first visible frame requires a separate desktop measurement.

### Core operations

`perf_bench` ran five times. Each run included three warm-ups and 15 timed iterations per operation. Each cell gives the median of the five medians, recorded in microseconds in the `value` field of each `bench.*.p50_us` entry under `metrics`. Column headers indicate library size.

| Operation | 300 items | 1,000 items |
| --- | ---: | ---: |
| `Store::open` and take initial state | 1.699 ms | 3.397 ms |
| Refresh metadata with `entries_meta` | 249.3 µs | 832.2 µs |
| Build and sync a new search index | 278.8 µs | 937.4 µs |
| Sync an unchanged index | 7.7 µs | 25.6 µs |
| Search all groups, total for six queries | 34.5 µs | 126.5 µs |
| Search all groups, per query (total divided by six) | **5.75 µs** | **21.08 µs** |
| Read and decode 36 icons at 48 px | 1.260 ms | 1.226 ms |
| Read and decode 36 icons at 64 px | 1.274 ms | 1.246 ms |
| Generate list paths and details | 4.2 µs | 13.9 µs |
| Export, round-trip JSON and validate | 1.242 ms | 4.376 ms |
| Attempt to add one existing link | 8.3 µs | 8.1 µs |

- The search test used a ready index and ran `计算`, `jisuanqi`, `jsq`, `vsc`, `code 工具` and `zzzznomatch` in sequence.
- Each icon test created a fresh cache and timed BLOB reads, background decoding and the wait for results. Translucent icon resampling and idle worker shutdown require separate tests.
- Parsing 500 HTTPS links into entries (`url_drop_parse_500`) took **0.630 ms**. Inserting 300 items into a prepared empty library (`add_entries_300`) took **2.428 ms**. The duplicate-link test timed one `Store::add_entries` transaction on an open SQLite database.
- Visible startup, long sessions with personal libraries, browser OLE drops, external app launches, edge animations, mixed DPI, touchpads, accessibility and fullscreen protection need desktop testing. See [Testing & Regression Boundaries](DEVELOPMENT.md#testing--regression-boundaries).

## Development experiments

The 0.3.10 development builds used Rust 1.100.1 and the Windows GNU Release profile. “Before” and “after” refer to each individual change. Each experiment used its own run count.

<details>
<summary>Search across all groups · one run before and four after</summary>

Each `perf_bench` run used three warm-ups and 15 timed sets of six queries. Each result is the median set time divided by six. The last column gives the range across the four runs after the change.

| Scenario | Before | After |
| --- | ---: | ---: |
| 300 items, time per all-group query | 8.63 µs | 5.50–5.67 µs |
| 1,000 items, time per all-group query | 29.80 µs | 20.03–22.63 µs |

</details>

<details>
<summary>Text links and duplicate checks · three runs per build</summary>

Each `perf_bench` run used three warm-ups and 15 timed iterations. The table gives the range of the three medians on each side of the change.

| Scenario | Before | After |
| --- | ---: | ---: |
| Parse 500 HTTPS links with queries and fragments | 1.523–1.794 ms | 0.652–0.675 ms |
| Add one existing link to a 300-item library | 80.6–102.9 µs | 8.0–14.2 µs |
| Add one existing link to a 1,000-item library | 282.0–305.6 µs | 8.2–9.7 µs |

</details>

<details>
<summary>Repeated offscreen waterfall rendering · two runs per build</summary>

A temporary `ViewHarness` measurement used a fixed 396 × 540 DIP viewport at 100% scale and synthetic URL entries interleaved across categories. Each run warmed up for 24 frames and timed 31 batches of 10 frames. The table shows the range of median frame times across two runs.

| Scenario | Before | After |
| --- | ---: | ---: |
| 10,000 items in 50 populated categories, time per offscreen waterfall frame | 1.25–1.32 ms | 0.098–0.102 ms |

</details>

## Historical baselines

<details>
<summary>0.3.9 · 2026-12-26 · CPUI, GNU / Zig · silent startup and five benchmark runs</summary>

Rust 1.100.1, `scripts/perf-baseline.ps1 -BenchRuns 5`, `target/perf-0.3.9`. The test EXE with original paths measured 5,168,128 B. The 300-item database measured 450,560 B with 837 B per PNG.

The silent probe detected a top-level window after 32.7 ms and reached input idle after 55.1 ms. After settling it recorded 2,996 KiB private memory, a 13,928 KiB working set, 173 handles, 8 threads, 7 GDI objects, 12 USER objects and 39.1 ms of CPU time. After 10 more seconds it recorded 2,996 KiB private memory and 0 ms additional CPU time. All runs found the tray host.

| Operation | 300 items | 1,000 items |
| --- | ---: | ---: |
| Open and take initial state | 1.422 ms | 3.214 ms |
| Refresh metadata | 253.4 µs | 823.2 µs |
| Build search index | 289.9 µs | 941.5 µs |
| Sync unchanged index | 7.9 µs | 25.8 µs |
| Six queries combined | 55.4 µs | 188.0 µs |
| 36 icons at 48 px | 1.342 ms | 1.005 ms |
| 36 icons at 64 px | 1.317 ms | 0.951 ms |
| List paths and details | 4.6 µs | 14.8 µs |
| Batch insert | 2.30 ms | — |
| Export, round-trip JSON and validate | — | 4.60 ms |

</details>

<details>
<summary>Early CPUI · d2646b9 · GNU / Zig · silent and visible startup</summary>

Rust 1.100.1, `scripts/perf-baseline.ps1`, 300-item startup fixture, 837 B per PNG, 450,560 B database.

| Metric | Silent | Visible |
| --- | ---: | ---: |
| First top-level window | 22.1 ms | 27.1 ms |
| First visible window | — | 28.9 ms |
| First input idle | 35.0 ms | 39.6 ms |
| Private memory | 2,988 KiB | 6,702 KiB |
| Working set | 13,776 KiB | 25,644 KiB |
| Peak working set | — | 28,988 KiB |
| Handles / threads | 173 / 8 | 284 / 18 |
| GDI / USER objects | 7 / 12 | 13 / 28 |
| CPU time through settling | 31.2 ms | 101.6 ms |
| Additional CPU time over 10 seconds | 0 ms | — |

| Operation | 300 items | 1,000 items |
| --- | ---: | ---: |
| Open and take initial state | 1.456 ms | 3.415 ms |
| Refresh metadata | 244.4 µs | 860.6 µs |
| Build search index | 306.3 µs | 1,028 µs |
| Sync unchanged index | 17.5 µs | 63.5 µs |
| Six queries combined | 88.2 µs | 307.5 µs |
| 36 icons at 48 px | 1.256 ms | 1.281 ms |
| 36 icons at 64 px | 1.290 ms | 1.269 ms |
| List paths and details | 4.2 µs | 13.9 µs |
| Batch insert | 2.46 ms | — |
| Export, round-trip JSON and validate | 1.34 ms | 4.63 ms |

</details>

<details>
<summary>Early executable sizes and compression records</summary>

- MSVC release 0.2.3 (`cdd6279`) measured 13,393,920 B. The separate `target/perf` probe (`d19e7ea`) measured 13,394,432 B.
- The GNU Slint build recorded in `be18c29` measured 14,020,608 B.
- The CPUI migration notes in `ef5c8cc` record a 7z `-mx=9` compression test of 1,838,339 B for the 4,920,320 B build.

</details>

<a name="storage--startup-benchmarks"></a>

### Storage & Startup Benchmarks (Historical Baseline)

**Raptim 0.2.3 with Slint** used Rust 1.98.1 and MSVC. The 300-item fixture used 25,417 B per PNG and a 7,823,360 B database. Encoding changes affected the number of bytes read, written and serialized in later WIC runs. The original measurements, including build times and visible startup, are in the [pre-refactor archive](refactor-baseline.md).

<details>
<summary>0.1.4 and 0.1.5 · Slint / MSVC · core operations</summary>

Commit `14591a9` recorded this comparison on an Intel Core Ultra 9 285H with Rust 1.98.1 and `x86_64-pc-windows-msvc`. Each item had a 25,417 B PNG. The benchmark used three warm-ups and the median of 15 timed samples.

| Metric | `v0.1.4` median | `v0.1.5` median | Change |
| --- | ---: | ---: | --- |
| `Store::open` + initial state (300 / 1,000) | 1.803 ms / 4.169 ms | 1.578 ms / 3.912 ms | ↓ 12.5% / ↓ 6.2% |
| Warm metadata refresh `entries_meta` (300 / 1,000) | 0.322 ms / 1.026 ms | 0.274 ms / 0.892 ms | ↓ 14.9% / ↓ 13.1% |
| Batch insert 300 entries `add_entries` | 42.536 ms | 30.857 ms | ↓ 27.5% |
| Cold search-index `sync` (300 / 1,000) | 0.674 ms / 2.275 ms | 0.303 ms / 1.006 ms | ↓ 55.0% / ↓ 55.8% |
| No-op search-index `sync` (300 / 1,000) | 96.5 µs / 117.9 µs | 19.1 µs / 66.1 µs | ↓ 80.2% / ↓ 43.9% |
| 6-query search total `query` (300 / 1,000) | 235.9 µs / 828.7 µs | 91.8 µs / 315.6 µs | ↓ 61.1% / ↓ 61.9% |
| 36-icon viewport decode 48 px (300 / 1,000, legacy `image`) | 9.944 ms / 12.132 ms | 3.463 ms / 3.103 ms | ↓ 65.2% / ↓ 74.4% |
| 36-icon viewport decode 64 px (300 / 1,000, legacy `image`) | 9.873 ms / 12.659 ms | 2.521 ms / 2.425 ms | ↓ 74.5% / ↓ 80.8% |
| Row display target & detail projection (300 / 1,000) | 93.9 µs / 303.7 µs | 28.6 µs / 95.5 µs | ↓ 69.5% / ↓ 68.6% |
| 1,000-entry export JSON round-trip + validate | 187.085 ms | 179.087 ms | ↓ 4.3% |

After 3 seconds of silent operation with 300 items, private memory ranged from 5,784 to 5,832 KiB on 0.1.4 and from 5,852 to 5,908 KiB on 0.1.5.

</details>

<details>
<summary>On-demand icon reads and lazy indexing · e4aa54c · 300 items with 7.34 MiB of synthetic icons</summary>

Release build, median of 15 measurements.

| Metric | Previous (eager full BLOB read + startup index) | Optimized (lazy metadata + viewport BLOBs) | Change |
| --- | ---: | ---: | --- |
| Refresh all 300 entries | 21.14 ms (7.34 MiB icon BLOBs in RAM) | 0.57 ms (0 B icon BLOBs in RAM) | ↓ 97.3% |
| Startup store read + 16 visible icons / index | 24.76 ms (incl. 0.88 ms cold search sync) | 2.99 ms (`open` 2.74 ms + 16 icons 0.25 ms) | ↓ 87.9% |
| Unchanged `SearchIndex::sync` | — | 0.043 ms (`u64` fingerprint check) | — |
| Multi-word Pinyin `query` (300 entries) | — | 0.052 ms | — |

</details>

<details>
<summary>Storage refactor · 764b608 · 300 items with 7.34 MB of synthetic icons</summary>

The `store_export_ms` timer ran inside `Store::open` and covered only `store.export()`. Validation ran under a separate timer.

| Metric | Before (JSON integer array inside `payload`) | After (`icon BLOB` + materialized `dup_key`) | Change |
| --- | ---: | ---: | --- |
| `store_export_ms` full-table read | 187.8 ms | 27.8 ms | ↓ 85.2% |
| Startup to first frame (historical Slint) | 294.6 ms | 161.4 ms | ↓ 45.2% |
| Seed/write 300 entries | 33.9 s | 0.35 s | ↓ 99.0% |
| Idle Private memory (historical Slint) | 23,970 KB | 19,466 KB | ↓ 18.8% |

On a **300-item / 2.98 MB real-world icon database**, the same historical Slint build measured **138.8 ms** startup-to-first-frame and **17.2 MB** idle Private memory.

</details>

## Implementation and limits

[Icon Pipeline & Memory Budget](#icon-pipeline--memory-budget) · [Event Loop, Window Lifecycle & Render Scheduling](#event-loop-window-lifecycle--render-scheduling) · [Edge Frame Writes & Compositor Boundaries](#edge-frame-writes--compositor-boundaries) · [Tested & Rejected Optimizations](#tested--rejected-optimizations)

### Release configuration and dependencies

The Release profile uses `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"` and `strip = true`. Only `base64` and `serde_json` use `opt-level = 3`.

- Vendored CPUI 0.4.0 and `cpui-render` use `&mut dyn` adapters and shared UI helpers to limit duplicate machine code. The renderer uses SSE2 blending and `read-fonts` for unhinted outlines. Hinted text retains `autohint`.
- The core uses Windows WIC, a Rust resampler, a roughly 56 KiB Pinyin lookup table and Win32 IDN normalization. `.cargo/config.toml` applies the same SQLite feature cuts to MSVC and GNU.
- `raptim-icons-vec` packs 42 SVG icons into 6,301 B of fixed-point commands at build time. The app reads the 64 × 64 PNG logo from `.rsrc`. Tests and offscreen previews can read the icon from disk.

### Search and grid layout

- The first non-empty query builds the Pinyin and initials index. `SearchIndex::sync` uses a contiguous text buffer, 64-bit fingerprints and an on-demand ID index. The 0.3.9 measurements recorded a drop from 1,001 to 2 heap allocations for a cold sync of 1,000 entries.
- In 0.3.10, searches across all groups scan the compact index directly. Single-word queries keep the first matcher on the stack and can assign the top rank immediately for a full name or alias match.
- Each snapshot builds ordered ID lists per category at a cost of one `i64` per item plus container overhead. Repaints reuse the row layout and navigation order. Snapshot refreshes, scope changes, new column counts or row heights, folding and batch mode changes rebuild the layout. Initial icon prefetch stops iterating once it reaches the viewport budget.
- Link drops parse one line at a time. A single item uses the category and target key for deduplication. Duplicate-only drops skip position calculation and UI refresh.

### Icon Pipeline & Memory Budget

Raptim stores item icons in a dedicated `icon BLOB` column outside `entries.payload` JSON text, retains raw icon BLOBs in SQLite backups, reads Base64 icons from legacy JSON, and materializes `dup_key` on write so duplicate validation never scans and deserializes the entire table. This storage layout is preserved unchanged across the CPUI migration and locked down by `tests/compat_v023.rs`.

- **Windows WIC codecs & downscaled storage (`STORE_MAX = 128`)**: Native icon extraction prioritizes the highest-resolution frame directly from PE (`RT_GROUP_ICON`) and `.ico` resources (including `.lnk` icon locations and embedded non-RGBA PNG frames), falls back to `IShellItemImageFactory` at 256 px (including packaged UWP/MSIX app logos), and finally falls back to `SHGetImageList(SHIL_JUMBO)` with automatic cropping of legacy top-left corner padding on 256 px canvases. All PNG/JPEG/ICO decoding and stored PNG encoding run through Windows native **WIC** (`crates/raptim-core/src/icons/wic.rs`), downscaling imports via the pure-Rust premultiplied-alpha `Lanczos3` resampler (`resample.rs`) to at most **128 px** PNG on the longest edge.
- **Separate metadata and dedup-index scans**: Startup validation reads `payload`, icon length, icon type, and `PRAGMA data_version` within a single `DEFERRED` read snapshot without selecting icon BLOBs or the trailing `dup_key` column, then validates dedup keys separately through the covering `entries_collection` index. When `PRAGMA data_version` is unchanged, metadata refresh takes the lightweight fast path; external writes trigger full validation, stale-key repair, and full icon cache invalidation. Viewport cache misses load icon BLOBs in batches and transfer owned vectors to decode workers via `request_owned_for`.
- **1:1 physical decode, multi-edge 16 MiB LRU cache & zero-copy `cpui::Bitmap` memoization**:
  - The main grid and search list request background decode only for the active viewport plus surrounding margin using `target_physical_edge` (initial prefetch tightened to **48–64 items**, keeping `decode_bucket` for compatibility); display resizing runs in premultiplied alpha (`Lanczos3` for >2× downscale, `CatmullRom` otherwise), and `0.3.9` adds 4-pixel SSE2 masked unpremultiplication plus a `v_taps`-sized L1d ring buffer for translucent icons while preferring WIC native `32bppBGRA` and division-free early-out jumbo corner trimming.
  - `raptim_core::icons::Cache` lazily starts 2–4 `256 KiB`-stack decode workers (each reusing a thread-local COM/WIC session) with a 64-job queue cap; **workers exit after 5 s idle with an empty queue**, freeing `decode_buf`/`ResampleScratch` and thread handles (respawned on demand). Changing display edge increments a monotonic `generation` token and clears stale queued jobs. The LRU cache is keyed by `(id, edge)` with a **16 MiB** byte cap.
  - `IconStore` (`crates/raptim-cpui/src/icons.rs`) wraps decoded `Arc<[u8]>` buffers into stable-key `cpui::Bitmap` handles without copying pixels and trims/clears `system_bitmaps` when the main window hides or finishes collapsing. Built-in `SystemAction` icons rasterize on demand from `raptim-icons-vec`'s **6,301 B (6.15 KiB)** fixed-point table through the font-free `VectorRasterizer` and memoize per `(action, edge)` (capped at 256 entries), with zero `resvg` and no thread-local `FontSystem`.

### Event Loop, Window Lifecycle & Render Scheduling

- **Zero-alloc CPUI steady frames, pixel-shift scrolling & cache purge**: `vendor/cpui` maintains zero steady-frame heap allocations (`zero_alloc`) and repaints damaged rectangles only; `0.3.9` enables shadow-free opaque scroll pixel shifting (decoupling the workspace's rounded frame from an inner square scroll clip), prunes whole clipped subtrees outside damage, uses explicit SSE2 blending with `0`/`255` coverage and transparent-pixel short-circuits in `cpui-render`, and virtualizes the in-window search overlay and path-conversion preview with `ui.list`. Multi-window input routes unchanged background windows through `request_app_frame(false)` to skip re-presenting; when every open window is hidden or occluded, shared `GlyphCache`/`LineCache`/`StrokeCache` are purged; closing Settings or Editor destroys its child window and legal text/tool buffers clear on close.
- **Lightweight threads, zero-scan fonts & two-phase flicker-free edge reveal**: Both `system_dark_mode()` and `system_locale()` cache in `AtomicU8` invalidated on `WM_SETTINGCHANGE` (`SystemThemeChanged`); `mouse_hook_proc`'s left-button path is allocation-free and skips UIPI token probes; `.lnk` parsing drops 80–128 KiB stack buffers and reuses one `IShellLinkW` across scans; startup opens `%SystemRoot%\Fonts` directly (`FontSpec::PathIndex` for `msyh.ttc`, `known_windows_siblings`); `--silent` defers `WINDOW_MAIN` creation and `WS_EX_TOOLWINDOW` avoids `winit`'s synchronous `CLSID_TaskbarList` IPC; `FrameClock` and `DirectManipulation` initialize lazily; `Scheduler` uses `AppControl::wake_at` (zero dedicated thread); `softbuffer` idle buffer release after 2 s now marks `stale`; and expanding after >2 s edge-dock idle synchronously pre-paints the full UI via `AppControl::paint_window_now` while parked/cloaked (cold wakes also skip the blank collapsed fast path on frame 1), then uncloaks/slides/focuses on the next turn. Pure wait threads (`FrameClock`, hotkey, single-instance listener, mouse hook, `EdgeWatcher`) use 128 KiB stacks; `Tray` uses a 256 KiB stack (safe for `TrackPopupMenuEx`); foreground watching and on-demand icon decoding use 256 KiB stacks.
- **Adaptive wakeups & zero-polling idle**:
  - When Main, Editor, and Settings windows are hidden and protection state is `Normal`, 500 ms periodic checks and interaction timers stop completely (`should_poll_tick` returns `false`), leaving `AppControl::wake_at` idle and second-instance wakeups blocked on OS signals with zero polling.
  - While docked and expanded at rest, pinned, or blocked by a dialog/child window, 62.5 Hz polling is disabled (pointer leave arms a single exact `wake_at` deadline; inside the window only a 250 ms fallback remains with zero redraws on no-op ticks, paired with `update_needs_redraw()` and `WM_MOUSELEAVE`). While collapsed to an edge, CPUI mounts zero interaction timers; strip-less (`strip == 0`) docks stop the 500 ms poll and mark `WINDOW_MAIN` occluded to free buffers, while visible strips keep a lightweight 500 ms fullscreen rect check without forcing renders. Edge hover detection runs independently inside the lazy `EdgeWatcher` (`edge-dock-watcher`, 128 KiB stack) via Win32 Raw Input `RIDEV_INPUTSINK` (0 Hz stationary, 12 ms throttle + 16 ms trailing sample; automatic 32 ms `SetTimer` fallback under RDP or registration failure).

### Edge Frame Writes & Compositor Boundaries

Investigations (commits `740ea15`, `9483e39`, `54457f0`, `e486eab`, preserved strictly in CPUI `shell.rs`) isolated and removed all redundant Win32 frame writes during edge collapse/expand:

1. `decorate()` and `topmost()` previously overwrote `GWL_EXSTYLE` unconditionally, called winit's `set_window_level` (wiping `WS_EX_TOOLWINDOW` and causing taskbar/Alt+Tab flashes), and called `SetWindowRgn(NULL)` repeatedly.
2. All style, region, DWM attribute, and z-order updates now inspect actual live HWND state before writing; `WM_STYLECHANGING` intercepts prevent winit from dropping `WS_EX_TOOLWINDOW`; and the hybrid docking architecture retains `DOCK_OVERHANG_DIP = 10.0`, `move_clipped`, `finish_edge_motion`, `set_collapsed_appearance`, and docked `WM_DPICHANGED` filtering (avoiding `SW_HIDE`/`SW_SHOWNOACTIVATE` during normal dock cycles) while delegating 0 Hz idle hover sensing to `EdgeWatcher`.

The historical desktop test counted writes to the window frame during each motion.

| Window state | Collapse writes | Expand writes | Notes |
| --- | ---: | ---: | --- |
| Default z-order | 1 | 1 | Temporary topmost boost at animation start + level restore at animation end |
| "Always on top" enabled | **0** | **0** | Zero style, region, or z-order writes throughout collapse and expand motion |

The historical test still showed occasional single-frame corner-mask lag during fast window moves with “Always on top” enabled. The team attributed the remaining effect to Windows DWM composition. Raptim limits frame updates to necessary z-order changes during motion.

### Tested & Rejected Optimizations

Commit `764b608` documents these experiments on the early Slint build with 300 synthetic items.

- **Raising the entire release profile to `opt-level = 2`**: Historically gained ~1.2 ms while bloating binary size by +6.45 MB and degrading single-frame timing. The default remains `opt-level = "z"`, with `opt-level = 3` limited to the 2 remaining hot-path dependencies (`base64` and `serde_json`).
- **Calling `EmptyWorkingSet` when hidden**: Only lowered Task Manager's Working Set display metric (~435 KB) while leaving real Private committed bytes untouched and causing extra page faults on wake.
- The early fixture held over 4 MiB of icon BLOBs. **Limiting the SQLite page cache** with `PRAGMA cache_size = -4000` increased the full-table read time from 27.8 to 56.5 ms.
- **Installing `SetWindowRgn` clips during animations**: Setting a custom HRGN on a window inside a single visible work area disables DWM anti-aliased corners and creates jagged high-DPI edges; only apply a clip region when multi-monitor docking would bleed across an adjacent display.
