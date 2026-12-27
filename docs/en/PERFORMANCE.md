← Back to [README](../../README.en.md) · [简体中文](../PERFORMANCE.md) | **English**

# Performance & Boundaries

This document records Raptim's measured binary/dependency footprint, storage and icon pipeline baselines, event scheduling, Win32 edge-frame write findings, and tested/rejected optimizations.

- [Post-CPUI Binary Size & Dependency Footprint](#post-cpui-binary-size--dependency-footprint)
- [Storage & Startup Benchmarks (Historical Baseline)](#storage--startup-benchmarks-historical-baseline)
- [Icon Pipeline & Memory Budget](#icon-pipeline--memory-budget)
- [Event Loop, Window Lifecycle & Render Scheduling](#event-loop-window-lifecycle--render-scheduling)
- [Edge Frame Writes & Compositor Boundaries](#edge-frame-writes--compositor-boundaries)
- [Tested & Rejected Optimizations](#tested--rejected-optimizations)

## Post-CPUI Binary Size & Dependency Footprint

The following artifact and dependency measurements come from headless `scripts/verify.ps1 -Release` builds (with dynamic `--remap-path-prefix`) of the `0.3.10` CPUI workspace on `x86_64-pc-windows-gnu` (Zig CC; `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, with `opt-level = 3` limited to `base64` and `serde_json`):

| Artifact / Metric | Reference | `0.3.10` CPUI Measured | Change |
| --- | ---: | ---: | --- |
| `raptim.exe` (vs. GNU Slint baseline) | 14,020,608 B (13.37 MiB) | **5,173,760 B (4.93 MiB)** | **↓ 63.1%** (-8.44 MiB) |
| `raptim.exe` (vs. `0.2.3` MSVC Slint release) | 13,393,920 B (12.77 MiB) | **5,173,760 B (4.93 MiB)** | **↓ 61.4%** (-7.84 MiB) |
| `raptim.exe` (vs. `0.3.9`) | 5,157,888 B (4.92 MiB) | **5,173,760 B (4.93 MiB)** | **+15.5 KiB (+15,872 B)** |
| Windows x64 ZIP (vs. `0.3.9`) | 2,639,973 B | **2,649,752 B (2.53 MiB)** | +9,779 B including the license and notices |
| PE `.text` section | — | **4,121,088 B (3.93 MiB)** | — |
| PE `.rdata` section | ~5.60 MiB | **848,896 B (829.0 KiB)** | Removed `unicode-properties`, packed vector table, `.rsrc` logo dedup & `--remap-path-prefix` |
| PE `.pdata` section | — | **103,936 B (101.5 KiB)** | Windows x64 unwind table |
| PE `.rsrc` section | 68,096 B (66.5 KiB) | **65,536 B (64.0 KiB)** | Losslessly recompressed `raptim.ico` PNG frames + embedded `raptim.manifest` |
| EXE alone, 7z (`-mx=9`) | ~4.71 MiB | **1,940,249 B (1.85 MiB)** | **↓ 60.7%** (`d2646b9` initial baseline was 1,838,339 B) |
| `Cargo.lock` total packages | 562 | **299** | **-263 packages (↓ 46.8%)** (89 Windows x64 third-party deps) |
| System Action vector icons (`raptim-icons-vec`) | Embedded SVG + `resvg` | Fixed-point stream (**6,301 B / 6.15 KiB** `.rodata`) | Down from 22.1 KiB `PathCmd` table, zero `resvg` |

Primary reduction drivers:

1. **CPUI 0.4.0 migration, vendored `cpui-render` trimming & `&mut dyn` de-monomorphization**: Replaced Slint 1.18.0 (~14.2 MB generated `app.rs` + `parley`/`resvg` stack) with vendored **CPUI 0.4.0** and **cpui-render 0.4.0**; delegated closures through stack `&mut dyn FnMut` / `&mut dyn App` adapters and concrete helpers in `crates/raptim-cpui/src/ui_helpers.rs` (`0.3.9` further de-monomorphizes `Renderer::draw_frame` / `draw_transparent`, 12× `CpuiApp::run_file_dialog` thread closures, and `Container` interaction looks while keeping zero steady-frame allocations verified by `zero_alloc`). Removed `i18n`, `cpui-icons`, `icu_segmenter*`, `png`, and `unicode-properties` (replaced with 2,452 B compact range tables + `char::is_alphanumeric()`), dropped 12 AVX2 scalar clones under `-Oz` in favor of explicit SSE2 blending, and bypassed `ScalerFont` via `read-fonts` for unhinted outlines (upstream `skrifa 0.50` keeps `glyf`/`cff` interpreters `pub(crate)`, so hinted paths retain `autohint` without vendoring `skrifa`).
2. **Core dependency replacements & sort convergence**: Replaced `image`/`png`/`zune-jpeg`/`fdeflate`/`flate2` with Windows native **WIC** (`Win32_Graphics_Imaging`) plus a pure-Rust SSE2 premultiplied-alpha resampler (`crates/raptim-core/src/icons/resample.rs`), replaced `pinyin` with an embedded ~56 KiB `mozillazg/pinyin-data` static table (`pinyin_table.rs` / `pinyin_plain.bin`), and replaced `url`/`idna` with a Win32 IDN URL normalizer (`url_norm.rs`); `0.3.9` also removes `HashMap` intermediates from the Maye importer and converges several `core::slice::sort` sites to unstable/index sorts.
3. **Fixed-point vector stream, `.rsrc` logo read & path remapping**: `crates/raptim-icons-vec/build.rs` lowers all 42 Lucide SVGs with pure `std` into `u8` ops + Q6.9 `i16` coordinates (**6,301 B / 6.15 KiB** `.rodata`); on Windows, `app_logo_bitmap()` reads the 64×64 PNG frame straight from `.rsrc` via `FindResourceW`/`LoadResource`/`LockResource` (eliminating the duplicate `app_logo.png` in `.rdata`, with disk fallback for test/`ui_preview` harnesses), and `raptim.ico` PNG frames are losslessly recompressed; `scripts/verify.ps1` injects `--remap-path-prefix` for release builds (stripping local absolute paths and saving ~10 KiB).
4. **SQLite compile-time trimming**: `.cargo/config.toml` continues omitting FTS3/FTS5/RTree/JSON1/loadable extensions identically across MSVC and GNU targets.

### Same-Machine Before/After Benchmark (`scripts/perf-baseline.ps1`)

Collected on the same AC-powered machine via `scripts/perf-baseline.ps1`: Slint baseline from [refactor-baseline.md](refactor-baseline.md) (`d19e7ea`, `x86_64-pc-windows-msvc`, `rustc 1.98.1`), initial CPUI baseline from `d2646b9` (`x86_64-pc-windows-gnu` / Zig CC, `rustc 1.100.1`), and `0.3.9` from isolated `target/perf-0.3.9` (`BenchRuns = 5`, headless `--silent` only, un-remapped binary `5,168,128 B`). `-Visible` rows were not re-run in `0.3.9`; `d2646b9` figures remain shown for reference:

| Category / Metric | Slint Baseline (`d19e7ea`) | Initial CPUI (`d2646b9`) | `0.3.9` Measured | vs. `d2646b9` |
| --- | ---: | ---: | ---: | --- |
| `--silent`: first window / `input_idle_ms` | 19.6 / 41.5 ms | 22.1 / 35.0 ms | 32.7 / 55.1 ms | +10.6 / +20.1 ms |
| `--silent`: Private RAM / Working Set | 4,570 / 22,584 KiB | 2,988 / 13,776 KiB | **2,996 / 13,928 KiB** | Parity (flat after 10 s idle) |
| `--silent`: handles / threads / GDI / USER | 256 / 14 / 11 / 19 | 173 / 8 / 7 / 12 | **173 / 8 / 7 / 12** | Parity |
| `--silent`: CPU to settled / 10 s idle CPU | 46.9 / 0 ms | 31.2 / 0 ms | 39.1 / **0 ms** | +7.9 / remains 0 ms |
| `-Visible`: window / visible / `input_idle_ms` | 24.3 / 25.3 / 50.0 ms | 27.1 / 28.9 / 39.6 ms | *not re-run* | — |
| `-Visible`: Private RAM / WS / Peak WS | 11,668 / 32,780 / 33,020 KiB | 6,702 / 25,644 / 28,988 KiB | *not re-run* | — |
| `-Visible`: handles / threads / GDI / USER / CPU | 281 / 18 / 16 / 28 / 164.1 ms | 284 / 18 / 13 / 28 / 101.6 ms | *not re-run* | — |
| `perf_bench`: `Store::open` (300 / 1,000) | 1.458 / 3.213 ms | 1.456 / 3.415 ms | **1.422 / 3.214 ms** | ↓ 2.3% / ↓ 5.9% |
| `perf_bench`: `entries_meta` (300 / 1,000) | 267.5 / 870.9 µs | 244.4 / 860.6 µs | 253.4 / **823.2 µs** | +3.7% / ↓ 4.3% |
| `perf_bench`: `search_sync_cold` (300 / 1,000) | 306.3 / 1,033 µs | 306.3 / 1,028 µs | **289.9 / 941.5 µs** | ↓ 5.4% / ↓ 8.4% |
| `perf_bench`: `search_sync_noop` (300 / 1,000) | 19.8 / 63.2 µs | 17.5 / 63.5 µs | **7.9 / 25.8 µs** | **↓ 54.9% / ↓ 59.4%** |
| `perf_bench`: `search_query` 6-query total (300 / 1,000) | 92.0 / 323.5 µs | 88.2 / 307.5 µs | **55.4 / 188.0 µs** | **↓ 37.2% / ↓ 38.9%** |
| `perf_bench`: 36-icon viewport decode 48 px (300 / 1,000) | 6.126 / 5.264 ms | 1.256 / 1.281 ms | 1.342 / **1.005 ms** | +6.8% / **↓ 21.5%** |
| `perf_bench`: 36-icon viewport decode 64 px (300 / 1,000) | 8.573 / 8.145 ms | 1.290 / 1.269 ms | 1.317 / **0.951 ms** | +2.1% / **↓ 25.0%** |
| `perf_bench`: row projection (300 / 1,000) | 27.6 / 92.6 µs | 4.2 / 13.9 µs | 4.6 / 14.8 µs | Parity |
| `perf_bench`: `add_entries` (300) / `export_validate` (1,000) | 42.98 / 174.68 ms | 2.46 / 4.63 ms | **2.30 / 4.60 ms** | ↓ 6.5% / ↓ 0.7% |

> Note: `perf_bench` generates fully opaque (`alpha = 255`) synthetic icons and recreates `Cache::new` per timed loop, so it does not exercise `0.3.9`'s translucent SSE2 unpremultiplication path or idle decode-worker exit. The large drop in `add_entries` and `export_validate` vs. Slint remains primarily from WIC PNG encoding shrinking the synthetic icon from `25,417 B` to `837 B` (`raptim.db` `7,823,360 B → 450,560 B`). `--silent` Private RAM remained flat at `2,996 KiB` after 10 s idle, and `runs_without_tray` was `0`.

> [!NOTE]
> **Real-machine acceptance boundary**: Same-machine 300-item fixture `--silent` and `perf_bench` probes were re-collected on `0.3.9`; **`0.3.9` `-Visible` desktop probes, flicker-free re-expand after >2 s edge-dock idle, real personal large-DB long-runs, live browser OLE drag-and-drop, mixed-DPI monitor hot-plug, Precision Touchpad pinch zoom, Narrator/high-contrast, and fullscreen game DND** still require manual real-machine verification.

### 0.3.10 Search and Waterfall Changes

The before and after measurements used synthetic data on the same Windows machine with `rustc 1.100.1`, `x86_64-pc-windows-gnu` and the Release profile.

| Scenario | Before | After |
| --- | ---: | ---: |
| 300 items, time per all-group query | 8.63 µs | 5.50–5.67 µs |
| 1,000 items, time per all-group query | 29.80 µs | 20.03–22.63 µs |
| 10,000 items in 50 populated categories, time per offscreen waterfall frame | 1.25–1.32 ms | 0.098–0.102 ms |
| Intermediate search build from `scripts/verify.ps1` | 5,157,888 B | 5,166,592 B |

- `cargo run --release --locked --example perf_bench` warms up three times, times 15 sets of six queries and divides the median set time by six. The table shows one baseline run and the range of four consecutive runs on the final code. All-group searches scan the compact index first. Single-word searches keep the first matcher on the stack and can immediately rank a complete name or alias hit.
- A temporary `ViewHarness` measurement used a fixed 396 × 540 DIP viewport at 100% scale and synthetic URL entries interleaved across categories. Each run warmed up for 24 frames and timed 31 batches of 10 frames. The table shows the range of median frame times across two runs. These timings cover repeated offscreen rendering. Desktop composition, cold startup and live scrolling require separate measurements.
- Each snapshot builds ordered ID lists per category at a cost of one `i64` per item plus container overhead. Repaints reuse the row layout and navigation order. Snapshot refreshes, scope changes, new column counts or row heights, folding and batch mode changes rebuild the layout. Initial icon prefetch stops iterating once it reaches the viewport budget.

### 0.3.10 Link Handling Changes

On the same Windows machine, `rustc 1.100.1` and `x86_64-pc-windows-gnu` ran `cargo run --release --locked --example perf_bench` three times per build. Each run used three warmups and 15 timed samples. The table shows the range of the three medians. System load affects these short measurements.

| Scenario | Before | After |
| --- | ---: | ---: |
| Parse 500 HTTPS links with queries and fragments | 1.523–1.794 ms | 0.652–0.675 ms |
| Add one existing link to a 300-item library | 80.6–102.9 µs | 8.0–14.2 µs |
| Add one existing link to a 1,000-item library | 282.0–305.6 µs | 8.2–9.7 µs |
| Intermediate build from `scripts/verify.ps1` (shortcut support, before the drag highlight fix) | 5,166,592 B | 5,174,272 B |

`url_drop_parse_500` measures text parsing and entry construction. `duplicate_link_300` and `duplicate_link_1000` measure `Store::add_entries` transactions on an open local SQLite library. A single drop probes the category and target key. Duplicate-only drops skip position calculation and UI refresh. Icon extraction, OLE interaction, client launches and desktop drawing require separate checks.

<a name="storage--startup-benchmarks"></a>

## Storage & Startup Benchmarks (Historical Baseline)

Raptim stores item icons in a dedicated `icon BLOB` column outside `entries.payload` JSON text, retains raw icon BLOBs in SQLite backups, reads Base64 icons from legacy JSON, and materializes `dup_key` on write so duplicate validation never scans and deserializes the entire table. This storage layout is preserved unchanged across the CPUI migration and locked down by `tests/compat_v023.rs`.

The storage, startup, and hot-path tables below were measured on the **pre-migration Slint builds** on the same machine and are preserved as storage/indexing reference baselines; their live desktop startup and Private RAM numbers do not represent new CPUI binary measurements.

Measured before vs. after the storage refactor on a **300-item / 7.34 MB synthetic icon fixture** (commit `764b608`):

| Metric | Before (JSON integer array inside `payload`) | After (`icon BLOB` + materialized `dup_key`) | Change |
| --- | ---: | ---: | --- |
| `Store::open` full-table read | 187.8 ms | 27.8 ms | ↓ 85.2% |
| Startup to first frame (historical Slint) | 294.6 ms | 161.4 ms | ↓ 45.2% |
| Seed/write 300 entries | 33.9 s | 0.35 s | ↓ 99.0% |
| Idle Private memory (historical Slint) | 23,970 KB | 19,466 KB | ↓ 18.8% |

On a **300-item / 2.98 MB real-world icon database**, the same historical Slint build measured **138.8 ms** startup-to-first-frame and **17.2 MB** idle Private memory.

### On-Demand Icon Reads & Lazy Search Index (Historical Baseline)

Building on the dedicated `icon BLOB` column, startup and list refreshes load **entry metadata and icon-presence flags only** (`Store::take_initial_state` / `entries_meta`), fetching BLOBs in batches via `icon_bytes_batch` / `icon_bytes` only on viewport cache misses or when opening the editor, while `SearchIndex` initializes lazily on the first non-empty search using a `u64` hash fingerprint.

Measured on a **300-entry / 7.34 MiB synthetic icon fixture** (release build, median of 15 runs, pre-migration):

| Metric | Previous (eager full BLOB read + startup index) | Optimized (lazy metadata + viewport BLOBs) | Change |
| --- | ---: | ---: | --- |
| Refresh all 300 entries | 21.14 ms (7.34 MiB icon BLOBs in RAM) | 0.57 ms (0 B icon BLOBs in RAM) | ↓ 97.3% |
| Startup store read + 16 visible icons / index | 24.76 ms (incl. 0.88 ms cold search sync) | 2.99 ms (`open` 2.74 ms + 16 icons 0.25 ms) | ↓ 87.9% |
| Unchanged `SearchIndex::sync` | — | 0.043 ms (`u64` fingerprint check) | — |
| Multi-word Pinyin `query` (300 entries) | — | 0.052 ms | — |

### Reproducible Headless Hot-Path History (`v0.1.4` vs. Pre-Migration `0.2.x`)

Measured via `cargo run --release --locked --example perf_bench` (300 and 1,000 entries covering target kinds, each with a deterministic 25,417 B 128×128 RGBA PNG icon; 3 warmups + 15 timed runs median; Intel Core Ultra 9 285H · Rust 1.98.1 · `x86_64-pc-windows-msvc`):

| Metric | `v0.1.4` median | Pre-migration `0.2.x` median | Change |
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

> After 3 s idle under `--silent` on the 300-entry fixture, historical Slint builds measured ~**5.75 MiB** (5,852–5,908 KiB; 4,570 KiB on the clean baseline capture in [refactor-baseline.md](refactor-baseline.md)). See [refactor-baseline.md](refactor-baseline.md) for the complete 5-run pre-refactor capture.

## Icon Pipeline & Memory Budget

- **Windows WIC codecs & downscaled storage (`STORE_MAX = 128`)**: Native icon extraction prioritizes the highest-resolution frame directly from PE (`RT_GROUP_ICON`) and `.ico` resources (including `.lnk` icon locations and embedded non-RGBA PNG frames), falls back to `IShellItemImageFactory` at 256 px (including packaged UWP/MSIX app logos), and finally falls back to `SHGetImageList(SHIL_JUMBO)` with automatic cropping of legacy top-left corner padding on 256 px canvases. All PNG/JPEG/ICO decoding and stored PNG encoding run through Windows native **WIC** (`crates/raptim-core/src/icons/wic.rs`), downscaling imports via the pure-Rust premultiplied-alpha `Lanczos3` resampler (`resample.rs`) to at most **128 px** PNG on the longest edge.
- **Separate metadata and dedup-index scans**: Startup validation reads `payload`, icon length, icon type, and `PRAGMA data_version` within a single `DEFERRED` read snapshot without selecting icon BLOBs or the trailing `dup_key` column, then validates dedup keys separately through the covering `entries_collection` index. When `PRAGMA data_version` is unchanged, metadata refresh takes the lightweight fast path; external writes trigger full validation, stale-key repair, and full icon cache invalidation. Viewport cache misses load icon BLOBs in batches and transfer owned vectors to decode workers via `request_owned_for`.
- **1:1 physical decode, multi-edge 16 MiB LRU cache & zero-copy `cpui::Bitmap` memoization**:
  - The main grid and search list request background decode only for the active viewport plus surrounding margin using `target_physical_edge` (initial prefetch tightened to **48–64 items**, keeping `decode_bucket` for compatibility); display resizing runs in premultiplied alpha (`Lanczos3` for >2× downscale, `CatmullRom` otherwise), and `0.3.9` adds 4-pixel SSE2 masked unpremultiplication plus a `v_taps`-sized L1d ring buffer for translucent icons while preferring WIC native `32bppBGRA` and division-free early-out jumbo corner trimming.
  - `raptim_core::icons::Cache` lazily starts 2–4 `256 KiB`-stack decode workers (each reusing a thread-local COM/WIC session) with a 64-job queue cap; **workers exit after 5 s idle with an empty queue**, freeing `decode_buf`/`ResampleScratch` and thread handles (respawned on demand). Changing display edge increments a monotonic `generation` token and clears stale queued jobs. The LRU cache is keyed by `(id, edge)` with a **16 MiB** byte cap.
  - `IconStore` (`crates/raptim-cpui/src/icons.rs`) wraps decoded `Arc<[u8]>` buffers into stable-key `cpui::Bitmap` handles without copying pixels and trims/clears `system_bitmaps` when the main window hides or finishes collapsing. Built-in `SystemAction` icons rasterize on demand from `raptim-icons-vec`'s **6,301 B (6.15 KiB)** fixed-point table through the font-free `VectorRasterizer` and memoize per `(action, edge)` (capped at 256 entries), with zero `resvg` and no thread-local `FontSystem`.

## Event Loop, Window Lifecycle & Render Scheduling

- **Lazy search index & single contiguous arena**: `SearchIndex` builds Pinyin/initial tokens lazily on the first non-empty query (zero startup cost). `SearchIndex::sync` uses a lightweight 64-bit chunked fingerprint and lazy `OnceCell` ID index to reuse unchanged entries, packing all documents into a single contiguous `String` arena with compact offsets (1,001 → 2 allocations on cold 1,000-entry sync), paired with hoisted SSE2 substring filtering and deferred `Entry` reads.
- **Zero-alloc CPUI steady frames, pixel-shift scrolling & cache purge**: `vendor/cpui` maintains zero steady-frame heap allocations (`zero_alloc`) and repaints damaged rectangles only; `0.3.9` enables shadow-free opaque scroll pixel shifting (decoupling the workspace's rounded frame from an inner square scroll clip), prunes whole clipped subtrees outside damage, uses explicit SSE2 blending with `0`/`255` coverage and transparent-pixel short-circuits in `cpui-render`, and virtualizes the in-window search overlay and path-conversion preview with `ui.list`. Multi-window input routes unchanged background windows through `request_app_frame(false)` to skip re-presenting; when every open window is hidden or occluded, shared `GlyphCache`/`LineCache`/`StrokeCache` are purged; closing Settings or Editor destroys its child window and legal text/tool buffers clear on close.
- **Lightweight threads, zero-scan fonts & two-phase flicker-free edge reveal**: Both `system_dark_mode()` and `system_locale()` cache in `AtomicU8` invalidated on `WM_SETTINGCHANGE` (`SystemThemeChanged`); `mouse_hook_proc`'s left-button path is allocation-free and skips UIPI token probes; `.lnk` parsing drops 80–128 KiB stack buffers and reuses one `IShellLinkW` across scans; startup opens `%SystemRoot%\Fonts` directly (`FontSpec::PathIndex` for `msyh.ttc`, `known_windows_siblings`); `--silent` defers `WINDOW_MAIN` creation and `WS_EX_TOOLWINDOW` avoids `winit`'s synchronous `CLSID_TaskbarList` IPC; `FrameClock` and `DirectManipulation` initialize lazily; `Scheduler` uses `AppControl::wake_at` (zero dedicated thread); `softbuffer` idle buffer release after 2 s now marks `stale`; and expanding after >2 s edge-dock idle synchronously pre-paints the full UI via `AppControl::paint_window_now` while parked/cloaked (cold wakes also skip the blank collapsed fast path on frame 1), then uncloaks/slides/focuses on the next turn. Pure wait threads (`FrameClock`, hotkey, single-instance listener, mouse hook, `EdgeWatcher`) use 128 KiB stacks; `Tray` uses a 256 KiB stack (safe for `TrackPopupMenuEx`); foreground watching and on-demand icon decoding use 256 KiB stacks.
- **Adaptive wakeups & zero-polling idle**:
  - When Main, Editor, and Settings windows are hidden and protection state is `Normal`, 500 ms periodic checks and interaction timers stop completely (`should_poll_tick` returns `false`), leaving `AppControl::wake_at` idle and second-instance wakeups blocked on OS signals with zero polling.
  - While docked and expanded at rest, pinned, or blocked by a dialog/child window, 62.5 Hz polling is disabled (pointer leave arms a single exact `wake_at` deadline; inside the window only a 250 ms fallback remains with zero redraws on no-op ticks, paired with `update_needs_redraw()` and `WM_MOUSELEAVE`). While collapsed to an edge, CPUI mounts zero interaction timers; strip-less (`strip == 0`) docks stop the 500 ms poll and mark `WINDOW_MAIN` occluded to free buffers, while visible strips keep a lightweight 500 ms fullscreen rect check without forcing renders. Edge hover detection runs independently inside the lazy `EdgeWatcher` (`edge-dock-watcher`, 128 KiB stack) via Win32 Raw Input `RIDEV_INPUTSINK` (0 Hz stationary, 12 ms throttle + 16 ms trailing sample; automatic 32 ms `SetTimer` fallback under RDP or registration failure).

## Edge Frame Writes & Compositor Boundaries

Investigations (commits `740ea15`, `9483e39`, `54457f0`, `e486eab`, preserved strictly in CPUI `shell.rs`) isolated and removed all redundant Win32 frame writes during edge collapse/expand:

1. `decorate()` and `topmost()` previously overwrote `GWL_EXSTYLE` unconditionally, called winit's `set_window_level` (wiping `WS_EX_TOOLWINDOW` and causing taskbar/Alt+Tab flashes), and called `SetWindowRgn(NULL)` repeatedly.
2. All style, region, DWM attribute, and z-order updates now inspect actual live HWND state before writing; `WM_STYLECHANGING` intercepts prevent winit from dropping `WS_EX_TOOLWINDOW`; and the hybrid docking architecture retains `DOCK_OVERHANG_DIP = 10.0`, `move_clipped`, `finish_edge_motion`, `set_collapsed_appearance`, and docked `WM_DPICHANGED` filtering (avoiding `SW_HIDE`/`SW_SHOWNOACTIVATE` during normal dock cycles) while delegating 0 Hz idle hover sensing to `EdgeWatcher`.

Measured Win32 frame-write counts on live hardware (historical hardware measurement):

| Window state | Collapse writes | Expand writes | Notes |
| --- | ---: | ---: | --- |
| Default z-order | 1 | 1 | Temporary topmost boost at animation start + level restore at animation end |
| "Always on top" enabled | **0** | **0** | Zero style, region, or z-order writes throughout collapse and expand motion |

With "Always on top" producing **0** process-side frame writes during sliding, occasional single-frame corner-mask flicker during fast frame-by-frame window moves is confirmed to originate inside the **Windows DWM compositor** synchronizing rounded corner masks with per-frame window moves. Raptim avoids fighting the compositor and guarantees zero unnecessary non-client frame rebuilds from application code.

## Tested & Rejected Optimizations

The following candidates were benchmarked on the same fixture (commit `764b608`) and intentionally rejected:

- **Raising the entire release profile to `opt-level = 2`**: Historically gained ~1.2 ms while bloating binary size by +6.45 MB and degrading single-frame timing. The default remains `opt-level = "z"`, with `opt-level = 3` limited to the 2 remaining hot-path dependencies (`base64` and `serde_json`).
- **Calling `EmptyWorkingSet` when hidden**: Only lowered Task Manager's Working Set display metric (~435 KB) while leaving real Private committed bytes untouched and causing extra page faults on wake.
- **Capping SQLite page cache (`PRAGMA cache_size = -4000`, 4 MiB)**: Because icon BLOBs exceed 4 MiB, shrinking page cache doubled `Store::open` full-table read time (27.8 → 56.5 ms); keep SQLite's ~12.5 MiB default.
- **Installing `SetWindowRgn` clips during animations**: Setting a custom HRGN on a window inside a single visible work area disables DWM anti-aliased corners and creates jagged high-DPI edges; only apply a clip region when multi-monitor docking would bleed across an adjacent display.
