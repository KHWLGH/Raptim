# Unreleased

## Changed

- Builds now support the GNU ABI (`x86_64-pc-windows-gnu`) with the Zig toolchain: on GNU targets `build.rs` compiles the resources plus an `RT_MANIFEST` entry with `zig rc` (falling back to MinGW `windres`) and links them in, so the icon and manifest are still embedded; the SQLite trim set in `.cargo/config.toml` is now target-scoped as `CFLAGS_x86_64_pc_windows_msvc` (cl syntax) and `CFLAGS_x86_64_pc_windows_gnu` (GCC/Clang syntax), with the same modules trimmed and the MSVC build path unchanged.

## Performance & Maintenance

- Added the `scripts/perf-baseline.ps1` performance baseline script: in a separate target directory it measures cold/incremental build times, multi-run `perf_bench` hot paths, artifact sizes, and fixture-based silent/visible startup time, memory, handles and idle CPU, with optional JSON output for before/after refactor comparisons.
- Added the refactor baseline record `docs/refactor-baseline.md` (plus the English version and raw data in `docs/refactor-baseline.json`).
- Simplified the native-menu protection check closure to clear the Rust 1.100 Clippy `needless_bool` lint (no behavior change).
