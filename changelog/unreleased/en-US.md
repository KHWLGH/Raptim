# Unreleased

## Added

- Added a generic external-launcher data importer framework (`raptim_core::data_import`) with a registry, `DataImporter` trait, and single-transaction atomic import pipeline, shipping initial support for **Rolan 1.x** (`Rolan.cfg`) with `%rolan%`/environment expansion, `IcoPath` resource-index stripping, UTF-8/GBK auto-detection across both group names and decoded Base64 payloads (fixing mojibake under ASCII-only group names), a 32 MiB file size cap, and read-only linked-folder safety.
- Added a pure-text **Import Data** overlay inside `tools_view`, reachable from **More → Data & Tools → Import Data…** and **Settings → Data & About → Import Data**, avoiding extra top-level windows or bundled third-party icons; parsing, database writes, and offline-first local icon backfill run on background threads (dedicated writer connection guarded by `data_epoch` and `dup_key`) and report completion through the existing status toast.
