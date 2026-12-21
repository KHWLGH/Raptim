# Unreleased

## Added

- Added a generic external-launcher data importer framework (`raptim_core::data_import`) with an importer registry, a `DataImporter` parsing trait, and an `apply_import` store pipeline so new formats only need a small parser implementation.
- Added support for importing **Rolan** data from `Rolan.cfg` (stored in the Rolan program folder, usually next to `Rolan.exe`), creating Raptim groups with the same names as the source groups, skipping duplicate items, and filling icons afterwards.
- Added **Import Data** entries under **More → Data & Tools**, **Settings → Data & About → Data & Backup**, and an **Import from…** button on empty categories, opening a dedicated import window (same size as Settings) with a scrollable list of supported software, each showing its program icon, data file name, and location.
- The import window now closes automatically when the import finishes, and an in-app CPUI toast reports the result.
- Imported icons are extracted on background threads and saved directly through dedicated SQLite writer connections in batched transactions; a circular task-progress ring appears left of the title-bar `+` button while icons load, keeping the UI responsive.
- Import parsing, database application (background writer connection + in-memory snapshot swapped into UI) and icon backfill are fully off the UI thread, so importing never briefly stalls the window.
