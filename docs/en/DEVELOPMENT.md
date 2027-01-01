← Back to [README](../../README.en.md) · [简体中文](../DEVELOPMENT.md) | **English**

# Development & Build Guide

This guide covers Raptim's development environment, build configuration, headless verification scripts, preview generator, test boundaries, and changelog workflow.

- [Prerequisites](#prerequisites)
- [Building & Running](#building--running)
- [Quality Checks and Verification Gate](#quality-checks-and-verification-gate)
- [Headless UI Preview Generator](#headless-ui-preview-generator)
- [Testing & Regression Boundaries](#testing--regression-boundaries)
- [Commits & Delivery Checklist](#commits--delivery-checklist)
- [Versioning & Changelog Workflow](#versioning--changelog-workflow)
- [Third-Party Dependencies & License Compliance](#third-party-dependencies--license-compliance)

## Prerequisites

| Component | Requirement | Notes |
| --- | --- | --- |
| Operating system | Windows 10 / 11 (x64) | Windows-only target; application manifest enables PerMonitorV2 DPI |
| Rust toolchain | Rust 1.92+ (Edition 2024) | `Cargo.toml` sets `rust-version = "1.92"` (verified on Rust 1.98.1 MSVC and Rust 1.100.1 GNU/Zig) |
| C/C++ toolchain | GNU ABI: Zig 0.17+ (`zig cc` with cargo-zigbuild argument filtering); or MSVC ABI: Visual Studio C++ Build Tools + Windows SDK | `x86_64-pc-windows-gnu` compiles `libsqlite3-sys` and links with `zig cc`, and compiles `raptim.rc` with `zig rc` (falling back to MinGW `windres`); `x86_64-pc-windows-msvc` needs the MSVC linker and `rc.exe` |
| Lockfile | `Cargo.lock` (use `--locked`) | 299 resolved packages (89 Windows x64 third-party deps); `cpui = "0.4.0"` and `cpui-render = "0.4.0"` patched to vendored `vendor/cpui` and `vendor/cpui-render` via root `Cargo.toml` `[patch.crates-io]` (zero Slint / `image` / `resvg` / `pinyin` / `url` / `idna` / `cpui-icons` / `icu_segmenter*` / `unicode-properties` / `miniz_oxide`) |

## Building & Running

```powershell
git clone https://github.com/KHWLGH/Raptim.git
cd Raptim

# Run release build using the default executable directory for data
cargo run --release --locked

# Run with an isolated data directory so daily config stays untouched
cargo run --release --locked -- --data-dir C:\Temp\RaptimTrial
```

Build the release executable only:

```powershell
cargo build --release --locked
```

The release profile produces `target/release/raptim.exe` with `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, and `debug = false` (with `opt-level = 3` reserved for the 2 small hot-path crates `base64` and `serde_json`), plus MSVC linker flags `/OPT:REF`, `/OPT:ICF`, and `/DEBUG:NONE`; GNU targets rely on rustc's default `--gc-sections` and Cargo's `strip`.

To avoid oversized local incremental caches and dead MSVC `.pdb` files during daily development, `[profile.dev]` sets `debug = false`, `incremental = false`, and `strip = "debuginfo"` (with debuginfo disabled across dependencies and build overrides), and `.cargo/config.toml` passes `-C link-arg=/DEBUG:NONE` on `x86_64-pc-windows-msvc` (yielding zero `.pdb` files across build scripts, proc-macros, tests, and examples). Opt back in for a single debugging session via environment variables when needed:

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = 'line-tables-only'
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = ''
$env:CARGO_INCREMENTAL = '1'
```

Use `cargo test --locked` or `cargo build --release --locked` when working on a single profile. After verification succeeds, `scripts/verify.ps1 -Prune` removes the entire `debug/` and `tmp/` directories and selected release intermediates under the chosen target directory, keeping `release/raptim.exe`. Check for runtime data before pruning.

> **A run directory may contain more than build artifacts.** Raptim stores `raptim.db` next to the executable by default. Avoid a bare `cargo clean` if `target/` contains databases, logs or earlier `dist/` packages. Even `cargo clean --profile release` can remove data stored under `release/`. Use an [isolated clean build](#isolated-clean-build) for release checks.

### Build Configuration Notes

- **`.cargo/config.toml` (do not remove)**: Omits unused SQLite modules (FTS, RTree, JSON1, dynamic extensions) to keep binary size compact through target-scoped `[env] CFLAGS_x86_64_pc_windows_msvc` (cl syntax `/USQLITE_ENABLE_FTS5 ... /DSQLITE_OMIT_LOAD_EXTENSION`) and `CFLAGS_x86_64_pc_windows_gnu` (the same trim set in GCC/Clang `-U` / `-D` syntax). cc-rs merges `CFLAGS_<target>` with an unsuffixed `CFLAGS`, so each syntax must stay target-scoped; do not fold them back into a plain `CFLAGS`. It also passes `-C link-arg=/DEBUG:NONE` under `[target.x86_64-pc-windows-msvc]` to prevent hundreds of megabytes of dead `.pdb` files. Never remove or modify the trim set.
- **Root `build.rs` & workspace crate build scripts**:
  - Root `build.rs`: on MSVC targets, locates Windows SDK `rc.exe` to compile `raptim.rc` (embedding `ui/icons/raptim.ico`) and embeds `raptim.manifest` via linker arguments; on GNU targets, writes `raptim-gnu.rc` with an extra `RT_MANIFEST` entry into `OUT_DIR`, compiles it with `zig rc` (path overridable via `ZIG`, falling back to MinGW `windres`), and passes it to the linker; also injects `rustc --version` into `RAPTIM_RUST_VERSION` for the root crate and `perf_bench`.
  - `crates/raptim-cpui/build.rs`: injects `RAPTIM_RUST_VERSION` for the About page (starting with `0.3.9`, the UI logo reads the 64×64 PNG frame directly from `.rsrc` via Win32 `FindResourceW`, falling back to `ui/icons/raptim.ico` on disk in test/`ui_preview` binaries without embedding `app_logo.png` in `.rdata`; `raptim-cpui` is a library-only crate).
  - `crates/raptim-icons-vec/build.rs`: parses all 42 `ui/icons/system/*.svg` assets at build time using pure `std` into `OUT_DIR/system_icons_data.rs` as a fixed-point command stream (**6,301 B / 6.15 KiB** static `.rodata`, zero `resvg`).

## Quality Checks and Verification Gate

`scripts/verify.ps1` provides a fully headless (zero window popups) verification gate kept strictly ASCII-only for Windows PowerShell 5.1 compatibility:

```powershell
# Default gate: rustfmt + clippy (-D warnings) + debug unit tests + release build + exe size
powershell -File scripts/verify.ps1

# Same pipeline with clippy and unit tests built under release profile
powershell -File scripts/verify.ps1 -Release

# Only after checking that debug/ and tmp/ contain no runtime data
powershell -File scripts/verify.ps1 -Prune
```

> If your Windows PowerShell execution policy blocks unsigned local scripts, invoke `powershell -ExecutionPolicy Bypass -File scripts/verify.ps1`.

The gate prints Cargo output as it arrives and stops at the first failure, keeping its diagnostic visible. MSVC targets look for `rc.exe` in numeric SDK version order and fail if the resource compiler is missing; GNU targets fail if neither `zig` nor `windres` is available. The checks run in the following order.

1. `cargo fmt --check`
2. `cargo clippy --workspace --all-targets --locked -- -D warnings`
3. `cargo test --workspace --all-targets --locked`
4. `cargo build --release --locked` (prints `raptim.exe` size and timestamp)

### GitHub Actions CI

[.github/workflows/ci.yml](../../.github/workflows/ci.yml) runs three parallel Windows x64 jobs on `windows-2025` (triggered on `push`/`pull_request` to `main` and `workflow_dispatch`), reusing `scripts/verify.ps1`:

- **`verify-msvc`**: stable MSVC runs `scripts/verify.ps1 -Release`, `raptim.exe --self-check`, and a headless `ui_preview` smoke render into `$env:RUNNER_TEMP\ci-preview` (keeping Cargo caches lean).
- **`verify-gnu`**: `stable-x86_64-pc-windows-gnu` with runner-preinstalled MinGW (`gcc` / `windres`) runs `scripts/verify.ps1` and `raptim.exe --self-check` (stripping Strawberry Perl from `PATH` and ensuring `zig` is absent so GNU `ld.exe` links `windres` COFF `.o`).
- **`msrv`**: pins Rust `1.92.0` and runs `cargo check --workspace --all-targets --locked`.

> CI intentionally avoids byte-exact PNG diffing to prevent false positives from Windows Server vs. desktop font rasterization differences.

### Automatic publishing

The [Release workflow](../../.github/workflows/release.yml) uses Rust 1.100.1 GNU, Zig 0.17.1 and cargo-zigbuild 0.25.1 on Windows x64. It verifies the downloaded tools against pinned SHA-256 hashes. The read-only build job runs the release gate, `raptim.exe --self-check` and the updater’s real ZIP extraction test.

- **Test packages**  Choose a branch under **Actions → Release → Run workflow**. Download the files from **Artifacts** within 14 days.
- **Stable release**  Follow the [versioning steps](#versioning--changelog-workflow), push the release commit, then push a `vX.Y.Z` tag pointing to it. The workflow checks the four package versions, lockfile, manifest, both READMEs and usage guides, changelog index and archive dates. Both unreleased files must be reset.
- **Publishing and retries**  Only the stable tag publishing job has write access. It checks the tagged commit and uploads the Windows ZIP, source ZIP and `SHA256SUMS.txt` to a draft with bilingual notes. It checks filenames, sizes, SHA-256 digests and version order before publishing as Latest. A read-only job then downloads and checks the new version through the updater. If an upload is interrupted, choose **Re-run failed jobs** to reuse the artifacts from the same run and upload missing files. Inspect the logs and draft if a digest conflicts, another draft exists or the tag has moved.

To package locally with PowerShell 7.4+, run the following command from the repository root with a verified build directory and an empty output directory. The source ZIP reads the working copies of Git-tracked files. Add new files to version control before packaging.

```powershell
pwsh -NoProfile -File scripts/package.ps1 -TargetDir target/verify-0.3.14 -OutDir target/dist/0.3.14
```

### Isolated Clean Build

Run from the repository root. `-TargetDir` selects the Cargo build directory. `-OutDir` selects the preview output directory. Use separate outputs so one language does not overwrite the other.

```powershell
$build = 'target/verify-0.3.14'
if (Test-Path -LiteralPath $build) { throw 'Choose a new build directory' }
powershell -NoProfile -File scripts/verify.ps1 -Release -TargetDir $build
if ($LASTEXITCODE) { throw 'Release verification failed' }
foreach ($lang in 'zh', 'en') {
    powershell -NoProfile -File scripts/preview.ps1 -TargetDir $build -Preset all -Theme both -Lang $lang -OutDir "$build/preview-$lang" -NoGallery
    if ($LASTEXITCODE) { throw "Preview failed: $lang" }
}
```

1. Compare screenshots against `docs/previews/` and `docs/previews/en/`. Each language produces 38 scenes in two themes plus two overviews, or 78 images. Keep only the subset used by the READMEs (76 images total). Check documentation links, version numbers and `git diff --check`.
2. Prepare packages outside the build directory in `target/dist/<version>/`. The Windows x64 ZIP contains only the freshly built `$build/release/raptim.exe`, `LICENSE` and `THIRD_PARTY_NOTICES.md` at the root. The source ZIP uses a `Raptim-<version>/` prefix and includes the matching source, assets, `Cargo.lock`, `.cargo/config.toml` and bilingual docs. Exclude build outputs, runtime data and logs.
3. Reopen both ZIPs and compare their file lists and contents, especially the executable hash. Generate `SHA256SUMS.txt` for the two ZIPs and verify it. Keep the packages and any executable you need outside `$build`. Check its absolute path and contents before reclaiming that build with `cargo clean --locked --target-dir $build`. The verification script does not package, commit or publish anything.

After packaging, check the Windows ZIP with Raptim’s updater. Run this from the same PowerShell session as the clean build.

```powershell
$env:RAPTIM_TEST_ZIP = (Resolve-Path 'target/dist/0.3.14/Raptim-0.3.14-windows-x64.zip').Path
$env:RAPTIM_TEST_EXE = (Resolve-Path "$build/release/raptim.exe").Path
cargo test --target-dir $build --release --locked -p raptim-core --lib -- --ignored --exact zip_read::tests::real_release_zip_smoke_from_env

# Download, verify and unpack the current stable release from GitHub.
cargo test --target-dir $build --release --locked -p raptim-core --lib -- --ignored --exact platform::windows_impl::updater::tests::live_github_latest_release_download_smoke --nocapture
```

**0.3.14 release verification (2027-01-01, GNU/Zig, Rust 1.100.1)**

- `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.14` passed formatting, Clippy, tests and the release build. **470 tests passed** (279 in `raptim-core`, 164 in `raptim-cpui`, 11 in `ui_preview`, 9 in `raptim-icons-vec` and 7 in `compat_v023`), with 0 failures and 2 tests ignored by default. New regressions cover a stationary pointer after explicit dismissal, genuine leave/re-entry, both corner reveal modes and deliberate summons.
- The local verification build produced a **5,248,000 B (5.00 MiB)** executable with manifest version `0.3.14.0`; `--self-check` printed `raptim 0.3.14` and exited with code 0. The packaging script verified both ZIPs (Windows x64 ZIP **2,777,810 B / 2.65 MiB**). Running `zip_read::tests::real_release_zip_smoke_from_env` separately confirmed that the extracted executable matches the build byte for byte.
- This fix changes the window state machine, not the visual layout. All offscreen scene tests passed and existing documentation screenshots are retained. Physical Windows mouse interactions, mixed-DPI monitor transitions and OLE drag/drop still require real-machine verification.

**0.3.13 release verification (2026-12-31, GNU/Zig, Rust 1.100.1)**

- `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.13` passed formatting, Clippy, tests and the release build. **468 tests passed** (278 in `raptim-core`, 163 in `raptim-cpui`, 11 in `ui_preview`, 9 in `raptim-icons-vec` and 7 in `compat_v023`), including 30 `ui_flow` tests. There were 0 failures and 2 tests ignored by default.
- The local verification build produced a **5,248,000 B (5.00 MiB)** executable with manifest version `0.3.13.0`. Its `--self-check` printed `raptim 0.3.13` and exited with code `0`. The packaging script verified every file in both ZIPs. Running `zip_read::tests::real_release_zip_smoke_from_env` separately confirmed that the extracted executable matched the build byte for byte.
- The preview generator rendered 78 images per language. Of the 76 images in the two READMEs, 8 new examples show the font, text size and category alignment settings, and 4 overviews were refreshed. Moving between displays with different DPI settings and switching installed fonts at runtime still need desktop testing.

**0.3.12 release verification (2026-12-30, GNU/Zig, Rust 1.100.1)**

- `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.12` passed formatting, Clippy, tests and the release build. **464 tests passed** (277 in `raptim-core`, 160 in `raptim-cpui`, 11 in `ui_preview`, 9 in `raptim-icons-vec` and 7 in `compat_v023`), with 0 failures and 2 ignored by default. The 28 `ui_flow` tests include changing the corner reveal area, saving the preference and discarding a queued hover from the previous side trigger.
- The **5,218,304 B (4.98 MiB)** executable embeds manifest version `0.3.12.0`. Its `--self-check` printed `raptim 0.3.12` and exited with code `0`. The Windows x64 ZIP measures **2,668,997 B (2.55 MiB)**. Running `zip_read::tests::real_release_zip_smoke_from_env` separately confirmed that the extracted executable matches the release build byte for byte.
- Headless rendering produced 148 images across both languages and themes. Of the 68 images used in the two READMEs, the eight `settings-edge` and `settings-summon` previews changed. Physical mouse hover, accidental reveals near the taskbar and mixed-DPI monitor transitions still require hands-on Windows 10/11 testing.

**0.3.11 release verification (2026-12-29, GNU/Zig, Rust 1.100.1)**

- `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.11` passed formatting, Clippy, tests and the release build. **463 tests passed** including 27 `ui_flow` cases (4 in `raptim-core`, 23 in `raptim-cpui`), with 0 failures and 2 ignored by default. Counts by target were 277 for `raptim-core`, 159 for `raptim-cpui`, 11 for `ui_preview`, 9 for `raptim-icons-vec` and 7 for `compat_v023`.
- `raptim.exe` measures **5,214,720 B (4.97 MiB)** with manifest version `0.3.11.0` and `--self-check` printed `raptim 0.3.11` (exit code `0`). The Windows x64 release ZIP measures **2,667,934 B (2.54 MiB)** and passed `zip_read::tests::real_release_zip_smoke_from_env`. `Cargo.lock` updates only the 4 workspace package versions (**299** packages total, **89** Windows x64 third-party deps).
- Offscreen rendering produced 148 images across 36 scenes. The READMEs reference 68 images, adding 8 new screenshots for single-line labels and the category icon picker, updating 4 overviews, and leaving 56 byte-identical to the previous release. Visually inspected bilingual `overview-light.png`, light/dark `main-single-line-icons.png`, and bilingual light `main-collection-icon-picker.png` with no overlap, clipping, or missing icons.
- Real Windows 10 live resize/DPI and mixed-DPI multi-monitor checks (#29), Win10/11 four-corner edge-hover and taskbar non-interference (#25), skip-delete-confirm and 8 s undo (#28), high-DPI category rail and native custom icon picker (#27), and the other [hardware checks](#testing--regression-boundaries) require real-machine testing.

**0.3.10 release verification (2026-12-27, GNU/Zig, Rust 1.100.1)**

- `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.10 -Jobs 2` passed formatting, Clippy, tests and the release build. **452 tests passed** including 27 `ui_flow` cases, with 0 failures and 2 ignored by default. Counts by target were 269 for `raptim-core`, 156 for `raptim-cpui`, 11 for `ui_preview`, 9 for `raptim-icons-vec` and 7 for `compat_v023`.
- `cargo check --workspace --all-targets --locked` also passed on the minimum supported Rust version, 1.92.0 (Windows x64 GNU). A second release build in `target/release-check-0.3.10` matched the distribution executable except for the PE timestamp.
- Standalone checks with `cargo test --locked --offline` used each vendored crate’s own lockfile. `cpui` passed 157 unit tests and 6 `zero_alloc` tests. `cpui-render` passed 188 unit tests and 169 doc tests.
- Both tests skipped by default passed separately. The local test extracted `raptim.exe` from the 0.3.10 Windows x64 ZIP (2,649,752 B) and matched the distribution executable (5,173,760 B) byte for byte. Its manifest version is `0.3.10.0`. The executable printed `raptim 0.3.10` and exited with code 0 on `--self-check`. The live test downloaded the stable release at the time, `v0.3.9`, from GitHub, verified the SHA-256 checksum and extracted the allowed files.
- Offscreen rendering produced 140 images. The READMEs use 60, including 8 new screenshots for file drops and Steam links and 14 refreshed images. The remaining 38 matched the previous version byte for byte.
- An isolated rehearsal used the 0.3.9 updater, simulated GitHub release metadata and the local 0.3.10 package. It verified version detection, checksums, extraction, self-check, online backup, same-volume replacement and rollback after a simulated launch failure. The success path ran `--self-check` in place of a GUI restart. Version 0.3.10 opened a 0.3.9 test database and saved a Steam link. Version 0.3.9 opened the pre-upgrade backup. See the [rollback steps](USAGE.md#backups-exportrestore-and-troubleshooting).
- Desktop drag-and-drop, launching a Steam game, the full GUI update and the other [hardware checks](#testing--regression-boundaries) require real-machine testing.

**0.3.9 release verification (2026-12-26, `Apache-2.0`, GNU/Zig)**: On `x86_64-pc-windows-gnu` (Zig CC, Rust 1.100.1), `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.9` (with dynamic `--remap-path-prefix`) passed completely — `rustfmt`, `clippy --workspace --release --all-targets --locked -- -D warnings` (0 warnings), `test --workspace --release --all-targets --locked` with **417 passed, 0 failed, 2 ignored** (`raptim-core` 257 [+ 2 `#[ignore]`], `raptim-cpui` 133, `examples/ui_preview` 11, `raptim-icons-vec` 9, `tests/compat_v023` 7; plus standalone `vendor/cpui` **163** [157 unit + 6 `zero_alloc`] and `vendor/cpui-render` **188** unit), and release build producing `raptim.exe` at **5,157,888 B (4.92 MiB)** (`7z -mx=9`: `1,933,445 B`; `--self-check` printed `raptim 0.3.9`, exit `0`), with `Cargo.lock` dropping `unicode-properties` and updating the 4 workspace packages (**299** packages total, **89** Windows x64 third-party deps). Also collected fresh 300/1,000-item `perf_bench` and `--silent` baselines in isolated `target/perf-0.3.9` via `scripts/perf-baseline.ps1 -BenchRuns 5` (see [0.3.9 measurements](PERFORMANCE.md#historical-baselines)). Re-rendered all 66+66 bilingual scenes headlessly and refreshed the 52 README-referenced preview images (32 updated, 20 byte-identical to baseline; visually inspected bilingual `overview-light.png`, `overview-dark.png`, `settings-about.png`, plus `main-search-wide.png`, `main-tiles.png`, `main-waterfall.png`, `main-batch.png`, and `editor-system-action.png`, confirming logos, fixed-point vector icons, rounded workspace frame, and virtualized search list render cleanly with no overlap or clipping); flicker-free expansion after >2 s edge-dock idle, `0.3.9` `-Visible` probes, and [manual regression checks](#testing--regression-boundaries) require real-machine acceptance.

**0.3.8 release verification (2026-12-26, `Apache-2.0`, GNU/Zig)**: On `x86_64-pc-windows-gnu` (Zig CC, Rust 1.100.1), `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.8` passed completely — `rustfmt`, `clippy --workspace --release --all-targets --locked -- -D warnings` (0 warnings), `test --workspace --release --all-targets --locked` with **407 passed, 0 failed, 2 ignored** (`raptim-core` 253 [+ 2 `#[ignore]`], `raptim-cpui` 127, `examples/ui_preview` 11, `raptim-icons-vec` 9, `tests/compat_v023` 7), and release build producing `raptim.exe` at **5,238,784 B (5.00 MiB)** (`--self-check` printed `raptim 0.3.8`, exit `0`), with `Cargo.lock` updated only for the 4 workspace packages (**300** packages total). Re-rendered all 66+66 bilingual scenes headlessly and refreshed the 52 README-referenced preview images (4 overviews updated, 48 byte-identical to baseline; visually inspected bilingual `overview-light.png`, `overview-dark.png`, and both light `settings-general.png` renders confirming the split Appearance/View cards, dividers, and text have no overlap or abnormal clipping); [manual regression checks](#testing--regression-boundaries) require real-machine acceptance.

**0.3.7 release verification (2026-12-25, `Apache-2.0`, GNU/Zig)**: On `x86_64-pc-windows-gnu` (Zig CC, Rust 1.100.1), `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.7` passed completely — `rustfmt`, `clippy --workspace --release --all-targets --locked -- -D warnings` (0 warnings), `test --workspace --release --all-targets --locked` with **402 passed, 0 failed, 2 ignored** (`raptim-core` 252 [+ 2 `#[ignore]`], `raptim-cpui` 123, `examples/ui_preview` 11, `raptim-icons-vec` 9, `tests/compat_v023` 7; plus standalone `vendor/cpui` **162** [156 unit + 6 `zero_alloc`]), and release build producing `raptim.exe` at **5,224,960 B (4.98 MiB)** (`--self-check` printed `raptim 0.3.7`, exit `0`), with `Cargo.lock` updated only for the 4 workspace packages (**300** packages total). Re-rendered all 66+66 bilingual scenes headlessly and refreshed the 52 README-referenced preview images (28 updated, 24 byte-identical to baseline; visually inspected bilingual `overview-light.png`, `settings-summon.png`, `settings-edge.png`, and dark `settings-edge.png` with no clipping or overlap); [manual regression checks](#testing--regression-boundaries) require real-machine acceptance.

**0.3.6 release verification (2026-12-24, `Apache-2.0`, GNU/Zig)**: On `x86_64-pc-windows-gnu` (Zig CC, Rust 1.100.1), `scripts/verify.ps1 -Release` passed completely — `rustfmt`, `clippy --workspace --release --all-targets --locked -- -D warnings` (0 warnings), `test --workspace --release --all-targets --locked` with **364 passed, 0 failed, 2 ignored** (`raptim-core` 239 [+ 2 `#[ignore]`], `raptim-cpui` 98, `examples/ui_preview` 11, `raptim-icons-vec` 9, `tests/compat_v023` 7), and release build producing `raptim.exe` at **5,194,752 B (4.95 MiB)**, with `Cargo.lock` updated only for the 4 workspace packages (**300** packages total). Re-rendered all 66+66 bilingual scenes headlessly and refreshed the 52 README-referenced preview images (4 overview images updated with the new Settings toggle; the other 48 are byte-identical to baseline; visually inspected both `overview-light.png` files to confirm the new Settings toggle and divider render cleanly without clipping or overlap); [manual regression checks](#testing--regression-boundaries) require real-machine acceptance.

**0.3.5 release verification (2026-12-23, `Apache-2.0`, GNU/Zig)**: On `x86_64-pc-windows-gnu` (Zig CC, Rust 1.100.1), `scripts/verify.ps1 -Release` (plus prior isolated clean build `-TargetDir target/verify-0.3.5`, rebuilt after updating embedded `THIRD_PARTY_NOTICES.md`) passed completely — `rustfmt`, `clippy --workspace --release --all-targets --locked -- -D warnings` (0 warnings), `test --workspace --release --all-targets --locked` with **361 passed, 0 failed, 2 ignored** (`raptim-core` 238 [+ 2 `#[ignore]`], `raptim-cpui` 96, `examples/ui_preview` 11, `raptim-icons-vec` 9, `tests/compat_v023` 7; plus standalone `vendor/cpui` **162** [156 unit + 6 `zero_alloc`]), and release build producing `raptim.exe` at **5,193,728 B (4.95 MiB)**, with `Cargo.lock` unchanged (**300** packages total). Re-rendered all 66+66 bilingual scenes headlessly and refreshed the 52 README-referenced preview images (reflecting the unified Fluent shell, inset workspace card, and outer nav scrollbars); also completed a live download/SHA-256/extraction smoke check against GitHub Release `v0.3.4` and local `--self-check` / handoff cleanup smoke checks. The full GUI in-place update loop and [manual regression checks](#testing--regression-boundaries) require real-machine acceptance.

**0.3.4 release verification (2026-12-22, `Apache-2.0`, GNU/Zig)**: On `x86_64-pc-windows-gnu` (Zig CC, Rust 1.100.1), `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.4` passed completely — `rustfmt`, `clippy --workspace --release --all-targets --locked -- -D warnings` (0 warnings), `test --workspace --release --all-targets --locked` with **342 passed, 0 failed** (`raptim-core` 222, `raptim-cpui` 93, `examples/ui_preview` 11, `raptim-icons-vec` 9, `tests/compat_v023` 7; plus standalone `vendor/cpui` **162** [156 unit + 6 `zero_alloc`]), and release build producing `raptim.exe` at **5,047,808 B (4.81 MiB)**, with `Cargo.lock` updated only for the 4 workspace packages (**300** packages total). Re-rendered all 66+66 bilingual scenes headlessly and refreshed the 52 README-referenced preview images (including updated `editor-keystroke`, `main-import`, `472 × 492` editor scenes, and bilingual overviews); [manual regression checks](#testing--regression-boundaries) require real-machine acceptance.

**0.3.3 release verification (2026-12-22, `Apache-2.0`, GNU/Zig)**: On `x86_64-pc-windows-gnu` (Zig CC, Rust 1.100.1), `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.3` passed completely — `rustfmt`, `clippy --workspace --release --all-targets --locked -- -D warnings` (0 warnings), `test --workspace --release --all-targets --locked` with **319 passed, 0 failed** (`raptim-core` 205, `raptim-cpui` 87, `examples/ui_preview` 11, `raptim-icons-vec` 9, `tests/compat_v023` 7), and release build producing `raptim.exe` at **4,983,808 B (4.75 MiB)**, with `Cargo.lock` updated only for the 4 workspace packages (**300** packages total). Re-rendered all 66+66 bilingual scenes headlessly and refreshed the 52 README-referenced preview images (including new `main-import` and `settings-edge`); [manual regression checks](#testing--regression-boundaries) require real-machine acceptance.

**0.3.2 release verification (2026-12-21, `Apache-2.0`, GNU/Zig)**: On `x86_64-pc-windows-gnu` (Zig CC, Rust 1.100.1), `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.2` passed completely — `rustfmt`, `clippy --workspace --release --all-targets --locked -- -D warnings` (0 warnings), `test --workspace --release --all-targets --locked` with **310 passed, 0 failed** (`raptim-core` 197, `raptim-cpui` 86, `examples/ui_preview` 11, `raptim-icons-vec` 9, `tests/compat_v023` 7), and release build producing `raptim.exe` at **4,933,632 B (4.71 MiB)**, with `Cargo.lock` updated only for the 4 workspace packages (**300** packages total). Because this release focuses on interaction and stability fixes with no visual changes to the 44 README-referenced preview scenes, the screenshots were not re-rendered; [manual regression checks](#testing--regression-boundaries) require real-machine acceptance.

**0.3.1 release verification (2026-12-21, `Apache-2.0`, GNU/Zig)**: On `x86_64-pc-windows-gnu` (Zig CC, Rust 1.100.1), `scripts/verify.ps1 -Release -TargetDir target/verify-0.3.1` passed completely — `rustfmt`, `clippy --workspace --release --all-targets --locked -- -D warnings` (0 warnings), `test --workspace --release --all-targets --locked` with **305 passed, 0 failed** (`raptim-core` 196, `raptim-cpui` 82, `examples/ui_preview` 11, `raptim-icons-vec` 9, `tests/compat_v023` 7), and release build producing `raptim.exe` at **4,933,120 B (4.70 MiB)**, with `Cargo.lock` updated only for the 4 workspace packages (**300** packages total). Re-rendered all 64+64 bilingual scenes headlessly and refreshed the 44 README-referenced preview images (including new `main-tiles` and `main-search-wide`); [manual regression checks](#testing--regression-boundaries) require real-machine acceptance.

**0.3.0 release verification (2026-12-21, `Apache-2.0`, GNU/Zig)**: On `x86_64-pc-windows-gnu` (Zig CC, Rust 1.100.1), `scripts/verify.ps1 -Release` passed completely — `rustfmt`, `clippy --workspace --release --all-targets --locked -- -D warnings` (0 warnings), `test --workspace --release --all-targets --locked` with **301 passed, 0 failed** (`raptim-core` 195, `raptim-cpui` 79, `examples/ui_preview` 11, `raptim-icons-vec` 9, `tests/compat_v023` 7; plus standalone `vendor/cpui` **157** [151 unit + 6 `zero_alloc`] and `vendor/cpui-render` **184** unit [+ 169 doc-tests]), and release build producing `raptim.exe` at **4,923,392 B (4.70 MiB)**, with `Cargo.lock` at **300** packages (90 Windows x64 third-party deps). The [CPUI migration archive](PERFORMANCE.md#historical-baselines) covers the 300-item probes and the 7z sample from that period; real personal large-DB long-runs and the [manual regression checks](#testing--regression-boundaries) require real-machine acceptance.

**0.2.3 release verification (2026-12-16, historical Slint/MSVC release)**: Rust 1.98.1, Windows x64 MSVC. Formatting, Clippy (`-D warnings`), release unit tests and the release build passed, with all 199 tests passing (184 library, 6 binary, 9 preview tool) and `raptim.exe` measuring `13,393,920 B` (`12.77 MiB`). All 60+60 full-scene bilingual previews were re-rendered headlessly and the 36 README-referenced preview images were refreshed (20 updated across the editor dialog, batch action bar, and overviews after UI layout fixes; the other 16 are byte-identical to baseline). This was a headless run; the [manual regression checks](#testing--regression-boundaries) were not performed.

### Targeted Unit Tests

For fast iteration when editing a single workspace crate or module (still run `scripts/verify.ps1` before finishing):

```powershell
# Interaction checks included in verify.ps1 and CI
cargo test --workspace --locked --lib ui_flow

cargo test -p raptim-core --locked
cargo test -p raptim-core --locked storage::
cargo test -p raptim-core --locked menus::
cargo test -p raptim-core --locked i18n::
cargo test -p raptim-cpui --locked
cargo test -p raptim-icons-vec --locked
cargo test --test compat_v023 --locked

# Run the reproducible headless hot-path benchmark suite (300 / 1,000 entries)
cargo run --release --locked --example perf_bench
```

### Collecting Performance Baselines

Use `scripts/perf-baseline.ps1` on the same machine before and after a change. The script builds a Release probe with Cargo. Use `scripts/verify.ps1 -Release` with path remapping to measure the release package.

```powershell
# 0.3.10 baseline with five benchmark runs and six silent launches. The recorded build used CARGO_BUILD_JOBS=2.
powershell -NoProfile -File scripts/perf-baseline.ps1 -TargetDir target/perf-0.3.10 -BenchRuns 5 -StartupRuns 6 -SettleSeconds 3 -IdleSeconds 10 -OutFile target/perf-0.3.10.json

# Optional full run. Clears target/perf and includes build times and visible startup.
powershell -File scripts/perf-baseline.ps1 -Clean -BuildTimes -Visible -BenchRuns 5 -OutFile target/perf-full.json
```

- Runtime probes generate a 300-entry fixture with `perf_bench --export-fixture` and start `raptim.exe` with `--data-dir`, so **real data is never read or written**. The first launch in each group is a discarded warm-up; each probe ends by sending `WM_CLOSE` to the process's own `Raptim.TrayHost` window (removing the tray icon) and then terminating it.
- `-Visible` briefly shows the launcher and gives it focus (7 launches by default, about 4 s each); avoid using the keyboard or mouse while it runs.
- The JSON from `-OutFile` contains the environment, summary metrics and individual startup samples. Compare runs with the same build flags, fixtures, launch mode and sample counts. See the [current CPUI baseline](PERFORMANCE.md#headless-baseline) and the [0.2.3 Slint archive](refactor-baseline.md).

### Handling Windows Defender / Antivirus Locks

If compilation hits `os error 32` or `Access is denied` (commonly triggered by real-time scanning of `build-script-build.exe`), `scripts/verify.ps1` catches and reports it. Either:

- Exclude your repo `target`, `~/.cargo`, and `~/.rustup` folders from real-time scanning, or
- Use a separate target directory and single job concurrency:

```powershell
powershell -File scripts/verify.ps1 -TargetDir C:\Temp\raptim-target -Jobs 1
```

## Headless UI Preview Generator

`examples/ui_preview/` (wrapped by `scripts/preview.ps1`) renders screenshots directly into memory pixel buffers via `raptim_cpui::offscreen::render_rgb` (`cpui::Offscreen` software renderer) and encodes PNGs through Windows WIC without creating any Win32 HWND or stealing foreground focus:

```powershell
# Render showcase scenes (zh default, Light + Dark, 2x DPI, Windows corners + shadows) + HTML gallery
powershell -File scripts/preview.ps1

# Render all 38 scenes in both themes, including custom fonts and centered category names
powershell -File scripts/preview.ps1 -Preset all -Lang en -Theme both

# Use backdrop card framing or select specific scenes
powershell -File scripts/preview.ps1 -Lang en -Frame card -Scenes "main-typography,settings-typography"

# Render real items from an existing Raptim data dir or legacy JSON export (never creates an empty DB)
powershell -File scripts/preview.ps1 -Lang en -DataDir C:\Temp\RaptimTrial
powershell -File scripts/preview.ps1 -Lang en -ImportJson C:\Temp\raptim-export.json
```

Inspect all flags and scene IDs directly via Cargo:

```powershell
cargo run --release --locked --example ui_preview -- --list --lang en
cargo run --release --locked --example ui_preview -- --help
```

- Default output directory is `target/ui-previews` (git-ignored) containing `light/<scene>.png`, `dark/<scene>.png`, `overview-light.png` / `overview-dark.png`, `manifest.json`, and a self-contained `index.html` gallery (theme split/light/dark switcher, group tabs, lightbox preview, path/Markdown copy buttons).
- `scripts/preview.ps1` stays strictly pure ASCII and never opens a browser automatically unless `-Open` is explicitly passed.

## Testing & Regression Boundaries

Automated tests focus on **core pure logic and data invariants**, avoiding fragile UI pixel, coordinate, or static copy snapshots. Large test modules in `raptim-core` and `raptim-cpui` live in sibling `tests.rs` / `cache_tests.rs` / `scheduling_tests.rs` files, and `raptim-cpui` shares a test-only unified headless harness (`crates/raptim-cpui/src/test_harness.rs`) combining `cpui::Offscreen`, AccessKit semantic queries/actions, layout invariants, and `on_update` multi-window closed-loop pumping:

- **Covered by automated unit tests**:
  - Shortcut tests use temporary Steam `.url` files, a `.lnk` pointing at one of them, local icons and an in-memory virtual file descriptor and stream. They check destination categories, deduplication across formats and edits made while the editor is reading a shortcut.
  - `ui_flow` uses CPUI offscreen input, the app event queue and in-memory SQLite to check search selection and shortcuts, IME commits, recent items, shortcut recording, category switching and folding, URL deduplication and read-only categories. Keys go only to the test view. The tests inspect queued copy and reveal commands. The harness records the launch ID and resolved target, then queues completion for the next update.
  - `ui_flow` simulates a paste into the empty name field and uses AccessKit to enter a Steam link in the target field. It checks generated names, save and reopen, and the target selected from search. In-memory `IDataObject` tests cover three Unicode drop formats. Core tests cover `.url` round trips, missing protocol handlers, Rolan and Maye imports, v2 restores and per-category deduplication. Actual Windows delivery to an installed client requires desktop verification.
  - An in-memory `IDataObject` drives native OLE file drops. Offscreen tests use rendered item and category bounds for release points. They cover edge dwell and cancellation, moving between programs just before release, Unicode paths, spaces, trailing backslashes, existing arguments and imports.
  - `ui_flow` simulates display, taskbar, fullscreen, and Game DND signals to check docking, collapsed recovery, delayed summon events, and protection starting during a launch. Two hidden `WS_EX_NOACTIVATE` windows exercise Win32 topmost changes, owner and child layering, `WS_EX_TOOLWINDOW` preservation, and foreground state.
  - `model` / `paths` / `storage`: target validation, URL completion & unsafe-char rejection, UI scale preset stepping & `ui_scale_percent` validation, relative/absolute path roundtrips, unified `dup_key` checking, opening legacy duplicate DBs safely, authoritative `linked_folders` preservation & promotion pruning, `FolderSyncReport::updated` metadata sync, online SQLite backups over 32 MiB, transactional restore, legacy JSON compatibility (including `hot_corner_enabled` folding), and settings validation.
  - `search` / `importing`: target-path exclusion, Pinyin/initials/camelCase/multi-word ranking, incremental index sync, file classification, and `BrowserUrl` preservation of dotted/`#`-prefixed titles.
  - `i18n` / `menus`: BCP-47 locale tag parsing, lock-free locale resolution (tests never mutate global `ACTIVE_LOCALE`), menu command uniqueness & bidirectional `region()` routing across Chinese and English trees.
  - `docking` / `windowing` / `policy` / `session`: edge overhang geometry, critically damped motion, focus-loss fade, physical-to-logical dirty rect conversion & UI scale clamping/recentering math, protection rule precedence, polling intervals, and `NoticeQueue` coalescing.
  - `raptim-icons-vec` / `raptim-cpui` / `tests/compat_v023` / `examples/ui_preview`: compile-time vector geometry and `cpui-render` rasterization across all 42 `SystemAction` icons, CPUI shell zoom/patch configuration and offscreen smoke rendering, view/docking state tests, v0.2.3 SQLite v2 / legacy JSON v2 / strict `deny_unknown_fields` / OS path compatibility contracts, and headless preview CLI, WIC PNG encoding, and frame composition.
  - `gestures` / `diagnostics` / `platform` / `zip_read`: 180 ms / 12 DIP drag guard, IME composition guard, longest-prefix-first log redaction and half-log line-boundary truncation, WIC decode/encode and premultiplied-alpha resampling, pure-Rust ZIP/DEFLATE/CRC-32 whitelisted extraction, SHA-256 and in-place updater per-attempt staging isolation/rollback/exact-name cleanup, app discovery/icon extraction, `IDropTarget` effect negotiation & `text/x-moz-url` parsing, Fluent menu `MFT_SEPARATOR` flags, protection checks & `SPI_SETWORKAREA` → `DisplayChanged` routing, `.lnk` `%VAR%` working-dir expansion & `.url` shortcut export, `<link>` favicon tag parsing and HTTP status check, pre-`ShellExecuteExW` URL sanitization, `save_window` phase guard, 120 ms trailing protection-evaluation throttle, and linked-sync epoch/generation guard.
- **Requires manual testing on real hardware**:
  - Hybrid edge auto-hide & Raw Input hover reveal: verify zero rounded-corner jump and no strip flashes during normal collapse/reveal, docked unpinned `×` / `Alt+F4` collapsing back to edge, all four corners revealing at the tip in **Corner only** and also at the midpoint of the docked side in **Corner + side**, bottom-corner taskbar-adjacent hotzone (`14 OS-DIP` extended to `rcMonitor`) revealing reliably without premature collapse, `NonRudeHWND`/borderless maximized windows not triggering false DND blocks, RDP `32 ms` `SetTimer` fallback, and `--silent` fallback strip behavior.
  - Double-click blank desktop and blank taskbar summon: verify desktop icons, taskbar buttons, and tray icons remain unaffected, and the mouse hook unloads cleanly during strict protection and shortcut recording.
  - **Keep docked edge/corner position**: summon to **Center** / **Cursor** and hide normally to confirm return to the saved edge/corner through `DisplayPolicy`; launch focus-releasing **Keystroke** / **System Action** items while docked to confirm true foreground handoff and non-activating strip restore; confirm manual drag-off, re-dock, and disabling the switch update/clear the anchor.
  - Grid marquee selection, batch dragging, and per-collection views: left-drag from card gaps/blank grid space (`Ctrl` additive, `Esc` clear, `Delete` batch confirm, sticky waterfall header occlusion), atomic batch drag across groups/categories (`Ctrl` copy and duplicate rollback), non-grid blank-space window dragging clear of resize edges, and independent per-collection views + **Reset per-category views**.
  - End-to-end GUI in-place update loop (requires a higher-version test Release supporting `--self-check`): click **Update now** to verify progress reporting, cancel/retry, post-exit same-volume replacement, relaunch toast, and Windows Defender / SmartScreen behavior on the newly written binary, plus visual inspection of the `0.3.5` Fluent shell, motion transitions (including instant switching when OS animations are off), and outer auto-hiding nav scrollbars.
  - Live desktop first-frame timing and long-running resource use with personal libraries. The `--silent` fixture probe measures input idle, memory and process counters. `-Visible` also times the first visible window.
  - In the editor and Settings, check held `Alt+Space`, `Ctrl+Alt+*`, system menu suppression, and global hotkey registration. Compose standalone `Win` and `Win+D` with the **Keys** picker and modifier toggles, checking for accidental system actions. While docked, launch Keystroke, Screenshot, or Clipboard History items to verify actual key delivery, foreground handoff, strip recovery, and UAC/UIPI restrictions.
  - Topmost native file/folder pickers: with **Always on top** or **Pin** enabled, open Backup/Restore/Browse pickers from Settings, Editor, and MainWindow and verify dialogs open in front of Raptim and topmost restores on close/cancel.
  - Browser OLE drag-and-drop (Edge / Chrome / Firefox), including link-only (`DROPEFFECT_LINK`) sources and `text/x-moz-url` tabs with dotted or `#`-prefixed titles.
  - Multi-monitor interior-edge `HRGN` clipping, mixed-DPI monitor hotplug/unplug while collapsed, taskbar auto-hide/resize/edge-move realignment, and dock persistence across hide/protection/quit.
  - Windows Narrator, High Contrast themes, Fluent context menu keyboard traversal over separators, and Settings Apache-2.0 license horizontal scrolling.
  - Fullscreen Game DND trigger and release across exclusive fullscreen / borderless games (such as `osu!lazer`), including rapid `< 120 ms` Alt+Tab / launcher-to-game transitions while hidden to tray and `WH_MOUSE_LL` unhooking under anti-cheat games.

## Commits & Delivery Checklist

- **Commit prefixes**: `feat:`, `fix:`, `docs:`, `perf:`, `refactor:`, `test:`, `chore:`.
- **Before finishing**:
  - Review `git status` and `git diff` to ensure no stray test databases or temporary files sit outside `target/` (`.gitignore` only ignores `/target`).
  - Whenever behavior, settings, shortcuts, storage schema, or build/verify steps change, update the matching `docs/` & `docs/en/` pages and `changelog/unreleased/{zh-CN,en-US}.md`.
  - Clearly distinguish automated checks actually executed from scenarios requiring real-device manual verification.

## Versioning & Changelog Workflow

Raptim uses a single root index (`CHANGELOG.md`) pointing to per-version and unreleased files under `changelog/<version>/{zh-CN,en-US}.md`:

- **Everyday development**: Update [changelog/unreleased/zh-CN.md](../../changelog/unreleased/zh-CN.md) and [changelog/unreleased/en-US.md](../../changelog/unreleased/en-US.md) (`Added` / `Changed` / `Fixed` / `Performance & Maintenance`). Relative links inside those files resolve from their own folder (for example, `../../docs/en/USAGE.md`).
- **Preparing a release**:
  1. Finalize `changelog/unreleased/{zh-CN,en-US}.md` and archive them to `changelog/<version>/{zh-CN,en-US}.md` (top heading `# <version> - YYYY-MM-DD`).
  2. Insert the new version under `<!-- releases:start -->` in [CHANGELOG.md](../../CHANGELOG.md), keep `[Unreleased]`, and reset `changelog/unreleased/{zh-CN,en-US}.md`.
  3. Update the package version in the root [Cargo.toml](../../Cargo.toml), the three workspace manifests under `crates/` and [Cargo.lock](../../Cargo.lock), the `assemblyIdentity version` in [raptim.manifest](../../raptim.manifest), the version in both usage guides ([Chinese](../USAGE.md) / [English](USAGE.md)), and the download filenames and changelog links in both READMEs. **Settings → Data & About** and the environment report read `CARGO_PKG_VERSION` automatically.
  4. Run `powershell -File scripts/verify.ps1 -Release` and verify all documentation links before committing or tagging.

> Routine feature/docs work does not bump versions or archive releases.

## Third-Party Dependencies & License Compliance

- Starting with **0.3.0**, Raptim's own code and combined binaries are licensed under **Apache License 2.0 (`Apache-2.0`)** (`v0.2.3` and earlier releases remain under `GPL-3.0-only`), with the full license text in [LICENSE](../../LICENSE). Vendored **CPUI 0.4.0** (`vendor/cpui/` and `vendor/cpui-render/`, i.e. `cpui` / `cpui-render`) is also licensed under `Apache-2.0`; `LICENSE` and `NOTICE` in both directories must be retained, and **Settings → Data & About** displays Rust & CPUI 0.4.0 attribution.
- When adding or updating Cargo dependencies, verify transitive license compatibility offline via `cargo metadata --locked --offline --filter-platform x86_64-pc-windows-gnu` (and `x86_64-pc-windows-msvc`) and update [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md).
- Binary distributions must comply with Apache-2.0 Sections 4(a) and 4(d) by shipping [LICENSE](../../LICENSE) and [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md) (including the CPUI/Winc `NOTICE`); source distributions must retain `Cargo.lock`, `vendor/cpui/`, and `vendor/cpui-render/`.
