[简体中文](zh-CN.md) | **English**

# 0.3.3 - 2026-12-22

## Added

- Added a generic external-launcher data importer framework (`raptim_core::data_import`) with a registry, `DataImporter` trait, and single-transaction atomic import pipeline, shipping initial support for **Rolan 1.x** (`Rolan.cfg`) with `%rolan%`/environment expansion, `IcoPath` resource-index stripping, UTF-8/GBK auto-detection across both group names and decoded Base64 payloads (fixing mojibake under ASCII-only group names), a 32 MiB file size cap, and read-only linked-folder safety (streamlined from #17).
- Added a pure-text **Import Data** overlay inside `tools_view`, reachable from **More → Data & Tools → Import Data…** and **Settings → Data & About → Import Data**, avoiding extra top-level windows or bundled third-party icons; parsing, database writes, and offline-first local icon backfill run on background threads (dedicated writer connection guarded by `data_epoch` and `dup_key`) and report completion through the existing status toast.

## Changed

- Unified all three Settings delay controls (**Hover delay**, **Hover reveal delay**, and **Collapse delay**) into slider + `−`/`+` stepper + click-to-reset millisecond value boxes, and split the former **Hover reveal** dropdown into a dedicated **Hover to reveal** switch paired with the **Hover reveal delay** slider (disabled when off so `0 ms` remains selectable): hover reveal delay spans `0–1000 ms` (`20 ms` step, default `120 ms`), while collapse delay and category hover switch delay span `100–2000 ms` (`50 ms` step, defaults `250 ms` and `350 ms`).
