//! Generic data importer framework for migrating external launcher data into Raptim.
//!
//! Third-party launchers can be supported by implementing [`DataImporter`] in their own module
//! under this directory and registering a static instance in [`IMPORTERS`]. Importers only
//! translate their source file into [`ImportedData`]; [`apply_import`] writes groups, categories,
//! and entries atomically in a single SQLite transaction using the same validation and `dup_key`
//! deduplication rules used everywhere else in Raptim.
//!
//! Layout:
//! - `apply.rs` — the single-transaction write pipeline (`apply_import`, `ImportSummary`, …).
//! - `portable.rs` — shared portable placeholders, text decoding and target building helpers.
//! - `rolan.rs` — Rolan 1.x (`Rolan.cfg`).
//! - `maye.rs` — Maye / Maye Lite (`JDB.json`).
//!
//! Adding a launcher means adding one file here, implementing [`DataImporter`] for a private
//! unit struct, and appending its static instance to [`IMPORTERS`].

mod apply;
mod maye;
mod portable;
mod rolan;

pub use apply::{
    ImportSnapshot, ImportSummary, apply_import, apply_import_in_database, import_file,
};
pub use maye::MAYE_ID;
pub use rolan::ROLAN_ID;

use crate::{
    i18n::{self, Locale},
    model::{Error, Result, Target},
    paths,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Maximum external launcher config file size accepted for parsing (32 MiB).
pub const MAX_IMPORT_BYTES: u64 = 32 * 1024 * 1024;

/// Pure-text metadata shown in the import overlay (no bundled third-party launcher icons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImporterDescriptor {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub data_file_zh: &'static str,
    pub data_file_en: &'static str,
    pub location_zh: &'static str,
    pub location_en: &'static str,
    /// File extensions accepted by the native file picker, without a leading dot.
    pub extensions: &'static [&'static str],
    /// Default top-level Raptim group name used by [`ImportPlacement::Group`].
    pub group_name: &'static str,
}

impl ImporterDescriptor {
    pub fn name(&self) -> &'static str {
        self.name_for(i18n::locale())
    }

    pub fn name_for(&self, locale: Locale) -> &'static str {
        i18n::t_for(locale, self.name_zh, self.name_en)
    }

    pub fn data_file_name(&self) -> &'static str {
        self.data_file_name_for(i18n::locale())
    }

    pub fn data_file_name_for(&self, locale: Locale) -> &'static str {
        i18n::t_for(locale, self.data_file_zh, self.data_file_en)
    }

    pub fn location(&self) -> &'static str {
        self.location_for(i18n::locale())
    }

    pub fn location_for(&self, locale: Locale) -> &'static str {
        i18n::t_for(locale, self.location_zh, self.location_en)
    }
}

/// One imported item before it is written to the database.
#[derive(Clone, Debug)]
pub struct ImportedEntry {
    pub name: String,
    pub target: Target,
    pub aliases: String,
    pub notes: String,
    /// Optional explicit icon file (`IcoPath` in Rolan) used during offline icon backfill.
    pub icon_source: Option<PathBuf>,
}

/// One source category/tab with its entries.
#[derive(Clone, Debug, Default)]
pub struct ImportedCategory {
    pub name: String,
    pub entries: Vec<ImportedEntry>,
}

/// Parsed contents of one external launcher's data file.
#[derive(Clone, Debug, Default)]
pub struct ImportedData {
    pub source_id: String,
    pub suggested_group_name: String,
    pub categories: Vec<ImportedCategory>,
    /// Non-fatal parser notices (malformed chunks or skipped items).
    pub warnings: Vec<String>,
}

impl ImportedData {
    pub fn entry_count(&self) -> usize {
        self.categories.iter().map(|c| c.entries.len()).sum()
    }

    /// Maps target `dup_key` to the best explicit icon source.
    pub fn icon_sources(&self) -> HashMap<String, PathBuf> {
        self.icon_sources_for(None)
    }

    /// Maps target `dup_key` (after applying the same `relative_base` conversion as
    /// [`apply_import`]) to the best explicit icon source.
    pub fn icon_sources_for(&self, relative_base: Option<&Path>) -> HashMap<String, PathBuf> {
        let mut map = HashMap::new();
        for category in &self.categories {
            for entry in &category.entries {
                if let Some(source) = &entry.icon_source {
                    let mut target = entry.target.clone();
                    if let Some(base) = relative_base
                        && let Ok(relative) = paths::convert_target(&target, base, true)
                    {
                        target = relative;
                    }
                    map.entry(target.duplicate_key())
                        .or_insert_with(|| source.clone());
                }
            }
        }
        map
    }
}

/// Implement this trait to add support for another launcher and register it in [`IMPORTERS`].
pub trait DataImporter: Send + Sync {
    fn descriptor(&self) -> ImporterDescriptor;

    /// Known default locations for this launcher's data file (may be empty).
    fn detect_paths(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// First detected path that currently exists on disk.
    fn detected_path(&self) -> Option<PathBuf> {
        self.detect_paths().into_iter().find(|path| path.is_file())
    }

    /// Parse `path` into source-independent [`ImportedData`].
    fn parse(&self, path: &Path) -> Result<ImportedData>;
}

pub type ImporterRef = &'static (dyn DataImporter + Send + Sync);

static IMPORTERS: &[ImporterRef] = &[&rolan::ROLAN_IMPORTER, &maye::MAYE_IMPORTER];

/// Returns every registered importer in display order.
pub fn importers() -> &'static [ImporterRef] {
    IMPORTERS
}

/// Looks up a registered importer by descriptor id.
pub fn find_importer(id: &str) -> Option<ImporterRef> {
    IMPORTERS
        .iter()
        .copied()
        .find(|importer| importer.descriptor().id == id)
}

/// Parses a file with the registered importer identified by `id`.
pub fn parse_import_file(id: &str, path: &Path) -> Result<ImportedData> {
    let importer = find_importer(id)
        .ok_or_else(|| Error::Invalid(i18n::t("未知的导入来源", "Unknown import source").into()))?;
    importer.parse(path)
}

/// Where imported groups/categories are written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportPlacement {
    /// Create (or reuse by case-insensitive name) a top-level group and map source categories
    /// to non-linked child categories under it.
    Group { name: String },
    /// Map every source category to its own top-level Raptim group, placing entries in a
    /// non-linked child category (default category when writable, otherwise a new import category).
    SourceGroups,
    /// Write every imported entry into an existing non-linked category.
    Category { id: i64 },
}

impl ImportPlacement {
    pub fn group(name: impl Into<String>) -> Self {
        Self::Group { name: name.into() }
    }
}

/// Options controlling how [`apply_import`] writes parsed data.
#[derive(Clone, Debug)]
pub struct ImportOptions<'a> {
    pub placement: ImportPlacement,
    /// When set, file targets are converted to paths relative to this directory when possible.
    pub relative_base: Option<&'a Path>,
}

impl<'a> ImportOptions<'a> {
    pub fn new(placement: ImportPlacement) -> Self {
        Self {
            placement,
            relative_base: None,
        }
    }

    pub fn relative_base(mut self, base: Option<&'a Path>) -> Self {
        self.relative_base = base;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ShowMode;
    use crate::storage::Store;

    #[test]
    fn apply_import_creates_groups_skips_linked_default_and_rejects_linked_category() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();
        store.ensure_categories().unwrap();

        // Create group "web" and turn its default category into a read-only linked folder.
        let web_group = store.save_collection(None, None, "web").unwrap();
        let web_default_cat = store
            .collections()
            .unwrap()
            .into_iter()
            .find(|c| c.parent_id == Some(web_group))
            .unwrap()
            .id;
        store
            .set_linked_folder(
                web_default_cat,
                Some(dir.path().to_string_lossy().into()),
                false,
            )
            .unwrap();

        let data = ImportedData {
            source_id: ROLAN_ID.into(),
            suggested_group_name: "Rolan".into(),
            categories: vec![ImportedCategory {
                name: "web".into(),
                entries: vec![ImportedEntry {
                    name: "Site".into(),
                    target: Target::Url {
                        url: "https://example.com".into(),
                    },
                    aliases: String::new(),
                    notes: String::new(),
                    icon_source: None,
                }],
            }],
            warnings: Vec::new(),
        };

        // Direct import into a linked category must fail cleanly.
        assert!(
            apply_import(
                &mut store,
                &data,
                &ImportOptions::new(ImportPlacement::Category {
                    id: web_default_cat,
                }),
            )
            .is_err()
        );

        // SourceGroups bypasses the read-only linked default category by creating a writable one.
        let summary = apply_import(
            &mut store,
            &data,
            &ImportOptions::new(ImportPlacement::SourceGroups),
        )
        .unwrap();
        assert_eq!(summary.entries_added, 1);
        assert_eq!(summary.categories_created, 1);
        assert_ne!(summary.first_category_id, Some(web_default_cat));

        // Re-importing skips the duplicate cleanly.
        let again = apply_import(
            &mut store,
            &data,
            &ImportOptions::new(ImportPlacement::SourceGroups),
        )
        .unwrap();
        assert_eq!(again.entries_added, 0);
        assert_eq!(again.entries_skipped, 1);
    }

    #[test]
    fn apply_import_supports_group_mode_relative_paths_and_background_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("raptim");
        std::fs::create_dir_all(&base).unwrap();
        let db = base.join("raptim.db");
        {
            let mut store = Store::open(&db).unwrap();
            store.ensure_categories().unwrap();
        }
        let data = ImportedData {
            source_id: ROLAN_ID.into(),
            suggested_group_name: "Rolan".into(),
            categories: vec![ImportedCategory {
                name: "Tools".into(),
                entries: vec![ImportedEntry {
                    name: "App".into(),
                    target: Target::Program {
                        path: base
                            .join("bin")
                            .join("app.exe")
                            .to_string_lossy()
                            .into_owned(),
                        arguments: String::new(),
                        working_dir: String::new(),
                        elevated: false,
                        show: ShowMode::Normal,
                    },
                    aliases: String::new(),
                    notes: String::new(),
                    icon_source: Some(base.join("bin").join("app.ico")),
                }],
            }],
            warnings: Vec::new(),
        };

        let mut store = Store::open(&db).unwrap();
        let summary = apply_import(
            &mut store,
            &data,
            &ImportOptions::new(ImportPlacement::group("Rolan")).relative_base(Some(&base)),
        )
        .unwrap();
        assert!(summary.group_created);
        assert_eq!(summary.categories_created, 1);
        assert_eq!(summary.entries_added, 1);
        let imported = store.entries().unwrap().pop().unwrap();
        assert!(matches!(
            imported.target,
            Target::Program { ref path, .. } if path == r".\bin\app.exe"
        ));
        drop(store);

        let snapshot =
            apply_import_in_database(&db, &data, ImportPlacement::SourceGroups, Some(&base))
                .unwrap();
        assert_eq!(snapshot.summary.entries_added, 1);
        assert_eq!(snapshot.icon_jobs.len(), 1);
        assert_eq!(
            snapshot.icon_jobs[0].2.as_deref(),
            Some(base.join("bin").join("app.ico").as_path())
        );
    }
}
