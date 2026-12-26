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

The following artifact and dependency measurements come from headless `scripts/verify.ps1` release builds of the CPUI workspace on `x86_64-pc-windows-gnu` (Zig CC; `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, with `opt-level = 3` limited to `base64` and `serde_json`):

| Artifact / Metric | Slint Baseline | Current CPUI Measured | Change |
| --- | ---: | ---: | --- |
| `target/release/raptim.exe` (vs. GNU Slint baseline) | 14,020,608 B (13.37 MiB) | **4,920,320 B (4.69 MiB)** | **↓ 64.9%** (-8.68 MiB) |
| `target/release/raptim.exe` (vs. `0.2.3` MSVC Slint release) | 13,393,920 B (12.77 MiB) | **4,920,320 B (4.69 MiB)** | **↓ 63.3%** (-8.08 MiB) |
| PE `.text` section | — | **3,837,440 B (3.66 MiB)** | — |
| PE `.rdata` section | ~5.60 MiB | **883,200 B (862.5 KiB)** | Removed `parley` `icu_segmenter`, `pinyin`, `url`/`idna` & `resvg` |
| PE `.rsrc` section | 68,096 B (66.5 KiB) | **67,584 B (66.0 KiB)** | Retains embedded `raptim.ico` & `raptim.manifest` |
| 7z (`-mx=9`) archive | ~4.71 MiB | **1,838,339 B (1.75 MiB)** | **↓ 62.8%** |
| `Cargo.lock` total packages | 562 | **300** | **-262 packages (↓ 46.6%)** (90 Windows x64 third-party deps) |
| System Action vector icons (`raptim-icons-vec`) | Embedded SVG + `resvg` | Static `PathCmd` table (~**22.1 KiB** `.rodata`) | Zero `resvg` / `usvg` / `roxmltree` |

Primary reduction drivers:

1. **CPUI 0.4.0 migration, vendored `cpui-render` trimming & `&mut dyn` de-monomorphization**: Replaced Slint 1.18.0 (~14.2 MB generated `app.rs` + `parley`/`resvg` stack) with vendored **CPUI 0.4.0** and **cpui-render 0.4.0**; delegated closures through stack `&mut dyn FnMut` / `&mut dyn App` adapters and concrete helpers in `crates/raptim-cpui/src/ui_helpers.rs` (preserving zero steady-frame allocations verified by `zero_alloc`), subset `cpui-icons` to 37 icons, replaced `icu_segmenter*` with a zero-alloc UAX#14/CJK breaker, disabled `skrifa` autohinting, deduplicated 4× `zeno::stroke` instantiations, and feature-gated `png.rs` off (removing `miniz_oxide`/`adler2`).
2. **Core dependency replacements**: Replaced `image`/`png`/`zune-jpeg`/`fdeflate`/`flate2` with Windows native **WIC** (`Win32_Graphics_Imaging`) plus a pure-Rust SSE2 premultiplied-alpha resampler (`crates/raptim-core/src/icons/resample.rs`), replaced `pinyin` with an embedded ~56 KiB `mozillazg/pinyin-data` static table (`pinyin_table.rs` / `pinyin_plain.bin`), and replaced `url`/`idna` with a Win32 IDN URL normalizer (`url_norm.rs`).
3. **Compile-time vector paths & 64×64 logo extraction**: `crates/raptim-icons-vec/build.rs` lowers all 42 Lucide SVGs with pure `std` into a ~22.1 KiB static `.rodata` path table; `crates/raptim-cpui/build.rs` extracts just the 64×64 PNG frame (4,204 B) from `ui/icons/raptim.ico` for UI branding instead of duplicating the 65.5 KiB 8-frame `.ico` into `.rdata`.
4. **SQLite compile-time trimming**: `.cargo/config.toml` continues omitting FTS3/FTS5/RTree/JSON1/loadable extensions identically across MSVC and GNU targets.

### Same-Machine Before/After Benchmark (`scripts/perf-baseline.ps1`)

Collected on the same AC-powered machine via `scripts/perf-baseline.ps1`: baseline from [refactor-baseline.md](refactor-baseline.md) (`d19e7ea`, `x86_64-pc-windows-msvc`, `rustc 1.98.1`), post-refactor from commit `d2646b9` (`x86_64-pc-windows-gnu` / Zig CC, `rustc 1.100.1`). Because the toolchain ABI and rustc version differ across runs, comparisons reflect the combined architectural and optimization changes:

| Category / Metric | Slint Baseline (`d19e7ea`) | CPUI Measured (`d2646b9`) | Change |
| --- | ---: | ---: | --- |
| `dev` cold / touch UI view / touch `storage.rs` | 71.45 / 39.01 / 36.72 s | **43.14 / 4.12 / 7.36 s** | ↓ 39.6% / **↓ 89.4%** / **↓ 80.0%** |
| `release` cold / touch `main.rs` | 216.72 / 77.56 s | **84.57 / 36.68 s** | **↓ 61.0%** / **↓ 52.7%** |
| `--silent`: first window / `input_idle_ms` | 19.6 / 41.5 ms | 22.1 / **35.0 ms** | +12.8% / **↓ 15.7%** |
| `--silent`: Private RAM / Working Set | 4,570 / 22,584 KiB | **2,988 / 13,776 KiB** | **↓ 34.6%** / **↓ 39.0%** |
| `--silent`: handles / threads / GDI / USER | 256 / 14 / 11 / 19 | **173 / 8 / 7 / 12** | Lower across the board |
| `--silent`: CPU to settled / 10 s idle CPU | 46.9 / 0 ms | **31.2 / 0 ms** | ↓ 33.5% / remains 0 ms |
| `-Visible`: window / visible / `input_idle_ms` | 24.3 / 25.3 / 50.0 ms | 27.1 / 28.9 / **39.6 ms** | +11.5% / +14.2% / **↓ 20.8%** |
| `-Visible`: Private RAM / WS / Peak WS | 11,668 / 32,780 / 33,020 KiB | **6,702 / 25,644 / 28,988 KiB** | **↓ 42.6%** / ↓ 21.8% / ↓ 12.2% |
| `-Visible`: handles / threads / GDI / USER / CPU | 281 / 18 / 16 / 28 / 164.1 ms | 284 / 18 / **13** / 28 / **101.6 ms** | GDI ↓ 3 · CPU **↓ 38.1%** |
| `perf_bench`: `Store::open` (300 / 1,000) | 1.458 / 3.213 ms | 1.456 / 3.415 ms | Parity / +6.3% |
| `perf_bench`: `entries_meta` (300 / 1,000) | 267.5 / 870.9 µs | **244.4 / 860.6 µs** | ↓ 8.6% / ↓ 1.2% |
| `perf_bench`: `search_sync_cold` (300 / 1,000) | 306.3 / 1,033 µs | 306.3 / 1,028 µs | Parity |
| `perf_bench`: `search_sync_noop` (300 / 1,000) | 19.8 / 63.2 µs | **17.5** / 63.5 µs | ↓ 11.6% / parity |
| `perf_bench`: `search_query` 6-query total (300 / 1,000) | 92.0 / 323.5 µs | **88.2 / 307.5 µs** | ↓ 4.1% / ↓ 4.9% |
| `perf_bench`: 36-icon viewport decode 48 px (300 / 1,000) | 6.126 / 5.264 ms | **1.256 / 1.281 ms** | **↓ 79.5% / ↓ 75.7%** |
| `perf_bench`: 36-icon viewport decode 64 px (300 / 1,000) | 8.573 / 8.145 ms | **1.290 / 1.269 ms** | **↓ 85.0% / ↓ 84.4%** |
| `perf_bench`: row projection (300 / 1,000) | 27.6 / 92.6 µs | **4.2 / 13.9 µs** | **↓ 84.8% / ↓ 85.0%** |

> Note: `add_entries` (`42.98 → 2.46 ms`) and `export_validate` (`52.81 / 174.68 → 1.34 / 4.63 ms`) dropped primarily because WIC PNG encoding compressed the deterministic synthetic fixture icon from `25,417 B` to `837 B` (`raptim.db` `7,823,360 B → 450,560 B`), not purely from faster SQLite writes. `--silent` Private RAM remained flat at `2,988 KiB` after 10 s idle, and `runs_without_tray` was `0` in both runs.

> [!NOTE]
> **Real-machine acceptance boundary**: Same-machine 300-item fixture runtime probes (`scripts/perf-baseline.ps1`) are recorded above; **real personal large-DB long-runs, live browser OLE drag-and-drop, mixed-DPI monitor hot-plug, Precision Touchpad pinch zoom, Narrator/high-contrast, and fullscreen game DND** still require manual real-machine verification.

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
- **Lightweight background threads, zero-scan fonts & lazy init**: `system_dark_mode()` is cached in an `AtomicU8` invalidated on `WM_SETTINGCHANGE` (`SystemThemeChanged`); `ensure_custom_frame` guards `SetWindowSubclass` with a window property; `classify_foreground` checks own PID before `GetClassNameW`; startup opens `%SystemRoot%\Fonts` directly (including `FontSpec::PathIndex` for `msyh.ttc`, `known_windows_siblings`, and deferred monospace italic lookup), eliminating all 683-file font directory scans; `--silent` lazily defers `WINDOW_MAIN` creation, `WS_EX_TOOLWINDOW` avoids winit's synchronous `CLSID_TaskbarList` COM IPC on window creation, and visible startup defers tray/hooks and OLE drop until after Frame 1; `FrameClock` and `DirectManipulation` touchpad support initialize lazily on first edge animation / `DM_POINTERHITTEST`; `Scheduler` uses `AppControl::wake_at` deadline wakeups (zero dedicated scheduler thread), and wakeups route through `request_app_frame` so `softbuffer` drops its idle DIB buffer after 2 s (and immediately on `set_occluded(true)`). Pure wait threads (`FrameClock`, hotkey, single-instance listener, mouse hook) use 128 KiB stacks; foreground watching and icon decoding use 256 KiB stacks.
- **Adaptive wakeups & zero-polling idle**:
  - When Main, Editor, and Settings windows are hidden and protection state is `Normal`, 500 ms periodic checks and interaction timers stop completely (`should_poll_tick` returns `false`), leaving `AppControl::wake_at` idle and second-instance wakeups blocked on OS signals with zero polling.
  - While collapsed to an edge, CPUI mounts zero interaction timers (keeping `WINDOW_MAIN` mapped to eliminate rounded-corner rebuilds). Edge hover detection runs independently inside the lazy `EdgeWatcher` (`edge-dock-watcher`, 128 KiB stack) via Win32 Raw Input `RIDEV_INPUTSINK` (0 Hz when stationary, 12 ms throttle + 16 ms trailing sample on movement; automatic 32 ms `SetTimer` fallback under RDP or registration failure). When Windows animations are enabled and `FrameClock` is available, edge slide transitions and un-docked focus-loss fade (`100 ms` delay + `130 ms` quadratic ease-out) are paced by `FrameClock` aligned to DWM VBlank timing (falling back to the **8 ms** interaction timer if `FrameClock` fails to start), stopping as soon as motion settles.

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
