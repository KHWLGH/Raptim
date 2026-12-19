# Unreleased

## Performance & Maintenance

- Added the `scripts/perf-baseline.ps1` performance baseline script: in a separate target directory it measures cold/incremental build times, multi-run `perf_bench` hot paths, artifact sizes, and fixture-based silent/visible startup time, memory, handles and idle CPU, with optional JSON output for before/after refactor comparisons.
- Added the refactor baseline record `docs/refactor-baseline.md` (plus the English version and raw data in `docs/refactor-baseline.json`).
