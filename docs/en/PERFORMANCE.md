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

The following artifact and dependency measurements come from headless `scripts/verify.ps1` release builds of the 4-crate CPUI workspace on `x86_64-pc-windows-gnu` (Zig CC; `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, with `opt-level = 3` limited to `miniz_oxide`, `base64`, `serde_json`, and `pinyin`):

| Artifact / Metric | Slint Baseline | Current CPUI Measured | Change |
| --- | ---: | ---: | --- |
| `target/release/raptim.exe` (vs. GNU Slint baseline) | 14,020,608 B (13.37 MiB) | **5,458,432 B (5.21 MiB)** | **↓ 61.1%** (-8.16 MiB) |
| `target/release/raptim.exe` (vs. `0.2.3` MSVC Slint release) | 13,393,920 B (12.77 MiB) | **5,458,432 B (5.21 MiB)** | **↓ 59.3%** (-7.57 MiB) |
| PE `.text` section | — | **3,991,040 B (3.81 MiB)** | — |
| PE `.rdata` section | ~5.60 MiB | **1,258,496 B (1.20 MiB)** | Removed `parley` `icu_segmenter` tables & `resvg` |
| PE `.rsrc` section | 68,096 B (66.5 KiB) | **68,096 B (66.5 KiB)** | Retains embedded `raptim.ico` & `raptim.manifest` |
| 7z (`-mx=9`) archive | ~4.71 MiB | **1,957,236 B (1.87 MiB)** | **↓ 60.4%** |
| `Cargo.lock` total packages | 562 | **328** | **-234 packages (↓ 41.6%)** |
| System Action vector icons (`raptim-icons-vec`) | Embedded SVG + `resvg` | Static `PathCmd` table (~**22.1 KiB** `.rodata`) | Zero `resvg` / `usvg` / `roxmltree` |

Primary reduction drivers:

1. **CPUI 0.4.0 migration & `&mut dyn` de-monomorphization**: Replaced Slint 1.18.0 (~14.2 MB generated `app.rs` + `parley`/`resvg` stack) with vendored **CPUI 0.4.0**; delegated container/overlay closures through stack `&mut dyn FnMut` / `&mut dyn App` adapters inside `vendor/cpui/` and concrete Fluent helpers in `crates/raptim-cpui/src/ui_helpers.rs` (cutting `raptim-cpui.exe` alone by 1.66 MiB / 22.8% in Wave 4 while preserving zero steady-frame allocations verified by `zero_alloc`).
2. **Windows native WIC & zero `image` dependency**: Removed `image`, `png`, `zune-jpeg`, `fdeflate`, and `flate2` in favor of Windows native WIC (`Win32_Graphics_Imaging`) for PNG/JPEG/ICO decoding and PNG encoding, paired with a compact pure-Rust separable premultiplied-alpha resampler (`crates/raptim-core/src/icons/resample.rs`).
3. **Compile-time vector paths & 64×64 logo extraction**: `crates/raptim-icons-vec/build.rs` lowers all 42 Lucide SVGs with pure `std` into a ~22.1 KiB static `.rodata` path table; `crates/raptim-cpui/build.rs` extracts just the 64×64 PNG frame (4,204 B) from `ui/icons/raptim.ico` for UI branding instead of duplicating the 65.5 KiB 8-frame `.ico` into `.rdata`.
4. **SQLite compile-time trimming**: `.cargo/config.toml` continues omitting FTS3/FTS5/RTree/JSON1/loadable extensions identically across MSVC and GNU targets.

> [!NOTE]
> **Real-machine acceptance boundary**: The figures above come from headless automated verification and release builds. **Live desktop cold startup-to-first-frame, idle Private RAM, browser OLE drag-and-drop, mixed-DPI monitor hot-plug, Narrator/high-contrast, and fullscreen game DND** have not yet been re-benchmarked on the full CPUI binary and require manual real-machine verification (e.g., via `powershell -File scripts/perf-baseline.ps1 -Visible` on desktop hardware).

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
  - The main grid and search list request background decode only for the active viewport plus surrounding margin using `target_physical_edge` (keeping `decode_bucket` for compatibility); display resizing runs in premultiplied alpha (`Lanczos3` for >2× downscale, `CatmullRom` otherwise) to avoid dark fringes.
  - `raptim_core::icons::Cache` lazily starts 2–4 `256 KiB`-stack decode workers (each reusing a thread-local COM/WIC session) with a 64-job queue cap. Changing display edge increments a monotonic `generation` token and clears stale queued jobs before decode. The LRU cache is keyed by `(id, edge)` with a **16 MiB** byte cap, evicting offscreen entries first.
  - `IconStore` (`crates/raptim-cpui/src/icons.rs`) wraps decoded `Arc<[u8]>` buffers into stable-key `cpui::Bitmap` handles without copying pixels, allowing CPUI's dirty-rect damage tracker to skip unchanged icons across frames. Built-in `SystemAction` icons are rasterized on demand from `raptim-icons-vec`'s ~22.1 KiB `.rodata` path table and memoized per `(action, edge)` (capped at 256 entries), with zero `resvg`.

## Event Loop, Window Lifecycle & Render Scheduling

- **Lazy & compact search indexing**: `SearchIndex` builds Pinyin/initial tokens lazily on the first non-empty query (zero startup cost). `SearchIndex::sync` uses a length-prefixed `u64` fingerprint, sequential documents, and a lazy `OnceCell` ID index to reuse unchanged entries, returning immediately when the ordered input is unchanged. Each document packs names, romanizations, initials, and notes into a single NUL-delimited heap allocation (`[names]\0[full]\0[initials]\0[notes]`), paired with reusable build scratch buffers, ASCII romanization/dedup fast paths, single `str::find` early rejection, and scope-filtered queries.
- **Zero-alloc CPUI steady frames & transient buffer release**: `vendor/cpui` maintains zero steady-frame heap allocations (verified by its `zero_alloc` test suite) and repaints damaged rectangles only. Closing Settings or Editor destroys its CPUI child window and frees its framebuffer (Settings remembers the last active tab); `LICENSE` and `THIRD_PARTY_NOTICES.md` lines split lazily only when the legal dialog opens and clear via `shrink_to_fit()` on close; cancelling restore or closing tool panels/editor immediately releases transient buffers (`pending_import`, `discovered_apps`, `broken_items`, `installed_apps`, `conversion_preview`).
- **Lightweight background threads & syscall caching**: `system_dark_mode()` is cached in an `AtomicU8` invalidated on `WM_SETTINGCHANGE` (`SystemThemeChanged`); `ensure_custom_frame` guards `SetWindowSubclass` with a window property; `classify_foreground` checks own PID before `GetClassNameW`; `FrameClock` lazily creates its OS handles and worker thread on the first edge animation; pure wait threads (`FrameClock`, hotkey, single-instance listener, mouse hook, `Scheduler`) use compact 128 KiB stacks, while foreground watching and icon decoding use 256 KiB stacks.
- **Adaptive wakeups & zero-polling idle**:
  - When Main, Editor, and Settings windows are hidden and protection state is `Normal`, 500 ms periodic checks and interaction timers stop completely (`should_poll_tick` returns `false`), leaving `Scheduler` and second-instance wakeups blocked on OS signals with zero polling.
  - While edge-hidden with **Hover reveal** enabled, pointer polling runs at **32 ms** outside the 96 px approach zone and tightens to **16 ms** near the reveal strip; when **Hover reveal** is off, high-rate pointer polling stops while collapsed until a manual summon occurs. Un-docked focus-loss fade ticks at **8 ms**. Edge slide motion is paced by `FrameClock` aligned to DWM VBlank composition timing and stops as soon as the slide settles.

## Edge Frame Writes & Compositor Boundaries

Investigations (commits `740ea15`, `9483e39`, `54457f0`, `e486eab`, preserved strictly in CPUI `shell.rs`) isolated and removed all redundant Win32 frame writes during edge collapse/expand:

1. `decorate()` and `topmost()` previously overwrote `GWL_EXSTYLE` unconditionally, called winit's `set_window_level` (wiping `WS_EX_TOOLWINDOW` and causing taskbar/Alt+Tab flashes), and called `SetWindowRgn(NULL)` repeatedly.
2. All style, region, DWM attribute, and z-order updates now inspect actual live HWND state before writing; `WM_STYLECHANGING` intercepts prevent winit from dropping `WS_EX_TOOLWINDOW`; and `DOCK_OVERHANG_DIP = 10.0` extends the docked edge past the work area so its system corner rounding stays offscreen.

Measured Win32 frame-write counts on live hardware (historical hardware measurement):

| Window state | Collapse writes | Expand writes | Notes |
| --- | ---: | ---: | --- |
| Default z-order | 1 | 1 | Temporary topmost boost at animation start + level restore at animation end |
| "Always on top" enabled | **0** | **0** | Zero style, region, or z-order writes throughout collapse and expand motion |

With "Always on top" producing **0** process-side frame writes during sliding, occasional single-frame corner-mask flicker during fast frame-by-frame window moves is confirmed to originate inside the **Windows DWM compositor** synchronizing rounded corner masks with per-frame window moves. Raptim avoids fighting the compositor and guarantees zero unnecessary non-client frame rebuilds from application code.

## Tested & Rejected Optimizations

The following candidates were benchmarked on the same fixture (commit `764b608`) and intentionally rejected:

- **Raising the entire release profile to `opt-level = 2`**: Historically gained ~1.2 ms while bloating binary size by +6.45 MB and degrading single-frame timing. The default remains `opt-level = "z"`, with `opt-level = 3` limited to the 4 remaining hot-path dependencies (`miniz_oxide`, `base64`, `serde_json`, `pinyin`).
- **Calling `EmptyWorkingSet` when hidden**: Only lowered Task Manager's Working Set display metric (~435 KB) while leaving real Private committed bytes untouched and causing extra page faults on wake.
- **Capping SQLite page cache (`PRAGMA cache_size = -4000`, 4 MiB)**: Because icon BLOBs exceed 4 MiB, shrinking page cache doubled `Store::open` full-table read time (27.8 → 56.5 ms); keep SQLite's ~12.5 MiB default.
- **Installing `SetWindowRgn` clips during animations**: Setting a custom HRGN on a window inside a single visible work area disables DWM anti-aliased corners and creates jagged high-DPI edges; only apply a clip region when multi-monitor docking would bleed across an adjacent display.
