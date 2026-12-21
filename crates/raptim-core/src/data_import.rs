//! Generic data importer framework for migrating external launcher data into Raptim.
//!
//! Third-party launchers can be supported by implementing [`DataImporter`] and registering a
//! static instance in [`IMPORTERS`]. Importers only translate their source file into
//! [`ImportedData`]; [`apply_import`] writes groups, categories, and entries atomically in a
//! single SQLite transaction using the same validation and `dup_key` deduplication rules used
//! everywhere else in Raptim.

use crate::{
    i18n::{self, Locale},
    model::{Collection, Entry, Error, Result, ShowMode, Target, normalize_url, validate_name},
    paths,
    storage::{ImportTx, Store},
};
use std::{
    collections::{HashMap, HashSet},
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

static IMPORTERS: &[ImporterRef] = &[&ROLAN_IMPORTER];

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

/// Result of applying an [`ImportedData`] payload to the store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub group_id: Option<i64>,
    pub group_created: bool,
    pub groups_created: usize,
    pub first_category_id: Option<i64>,
    pub categories_created: usize,
    pub entries_added: usize,
    pub entries_skipped: usize,
    pub entries_failed: usize,
    pub added_ids: Vec<i64>,
}

fn collection_name(raw: &str, fallback: &str) -> String {
    let picked = {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            fallback.trim()
        } else {
            trimmed
        }
    };
    let cleaned: String = picked
        .chars()
        .filter(|ch| !ch.is_control() && *ch != '\0')
        .take(200)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Imported".to_string()
    } else {
        trimmed.to_string()
    }
}

fn entry_name(raw: &str, target: &Target) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|ch| !ch.is_control() && *ch != '\0')
        .collect();
    let trimmed = cleaned.trim();
    let picked = if trimmed.is_empty() {
        let value = target.value().trim();
        let path = Path::new(value);
        path.file_stem()
            .filter(|stem| !stem.is_empty())
            .or_else(|| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| value.to_string())
    } else {
        trimmed.to_string()
    };
    picked.chars().take(200).collect()
}

fn find_or_create_writable_category(
    tx: &mut ImportTx<'_>,
    group_id: i64,
    preferred_name: &str,
    summary: &mut ImportSummary,
) -> Result<i64> {
    let collections = tx.collections()?;
    let linked = tx.linked_set()?;
    if let Some(existing) = collections.iter().find(|c| {
        c.parent_id == Some(group_id)
            && !linked.contains(&c.id)
            && c.name.trim().eq_ignore_ascii_case(preferred_name)
    }) {
        return Ok(existing.id);
    }
    let candidate = if collections.iter().any(|c| {
        c.parent_id == Some(group_id) && c.name.trim().eq_ignore_ascii_case(preferred_name)
    }) {
        let mut idx = 2usize;
        loop {
            let alt = format!("{preferred_name} {idx}");
            if !collections
                .iter()
                .any(|c| c.parent_id == Some(group_id) && c.name.trim().eq_ignore_ascii_case(&alt))
            {
                break alt;
            }
            idx += 1;
        }
    } else {
        preferred_name.to_string()
    };
    let id = tx.create_category(group_id, &candidate)?;
    summary.categories_created += 1;
    Ok(id)
}

fn append_entries_in_tx(
    tx: &mut ImportTx<'_>,
    collection_id: i64,
    entries: &[ImportedEntry],
    relative_base: Option<&Path>,
    summary: &mut ImportSummary,
) -> Result<()> {
    let mut candidates = Vec::with_capacity(entries.len());
    for imported in entries {
        let mut target = imported.target.clone();
        if let Some(base) = relative_base
            && let Ok(relative) = paths::convert_target(&target, base, true)
        {
            target = relative;
        }
        let entry = Entry {
            id: 0,
            collection_id,
            name: entry_name(&imported.name, &target),
            aliases: imported.aliases.trim().to_string(),
            notes: imported.notes.trim().to_string(),
            target,
            position: 0,
            icon: Vec::new(),
        };
        if entry.validate().is_err() {
            summary.entries_failed += 1;
            continue;
        }
        candidates.push(entry);
    }
    if candidates.is_empty() {
        return Ok(());
    }
    let (ids, skipped) = tx.add_entries_with_ids(&candidates)?;
    summary.entries_added += ids.len();
    summary.entries_skipped += skipped;
    summary.added_ids.extend(ids);
    Ok(())
}

/// Applies parsed data atomically inside a single SQLite transaction. Duplicate targets are
/// skipped using the shared `dup_key` index; read-only linked folder categories are bypassed in
/// `Group` and `SourceGroups` modes and rejected in `Category` mode.
pub fn apply_import(
    store: &mut Store,
    data: &ImportedData,
    options: &ImportOptions<'_>,
) -> Result<ImportSummary> {
    store.in_import_transaction(|tx| {
        let mut summary = ImportSummary::default();
        match &options.placement {
            ImportPlacement::Group { name } => {
                let fallback = if data.suggested_group_name.trim().is_empty() {
                    data.source_id.as_str()
                } else {
                    data.suggested_group_name.as_str()
                };
                let group_name = collection_name(name, fallback);
                let collections = tx.collections()?;
                let mut auto_category = None;
                let group_id = if let Some(existing) = collections.iter().find(|c| {
                    c.parent_id.is_none() && c.name.trim().eq_ignore_ascii_case(&group_name)
                }) {
                    existing.id
                } else {
                    let (id, default_cat) = tx.create_group(&group_name)?;
                    auto_category = Some(default_cat);
                    summary.group_created = true;
                    summary.groups_created += 1;
                    id
                };
                summary.group_id = Some(group_id);
                let mut used_auto_category = false;

                for category in &data.categories {
                    if category.entries.is_empty() {
                        continue;
                    }
                    let fallback_name = if data.suggested_group_name.trim().is_empty() {
                        "Imported"
                    } else {
                        data.suggested_group_name.as_str()
                    };
                    let category_name = collection_name(&category.name, fallback_name);
                    let category_id =
                        find_or_create_writable_category(tx, group_id, &category_name, &mut summary)?;
                    if auto_category == Some(category_id) {
                        used_auto_category = true;
                    }
                    if summary.first_category_id.is_none() {
                        summary.first_category_id = Some(category_id);
                    }
                    append_entries_in_tx(
                        tx,
                        category_id,
                        &category.entries,
                        options.relative_base,
                        &mut summary,
                    )?;
                }

                if let Some(auto_id) = auto_category
                    && !used_auto_category
                    && summary.first_category_id.is_some()
                {
                    tx.delete_empty_category(auto_id)?;
                }
            }
            ImportPlacement::SourceGroups => {
                let fallback = if data.suggested_group_name.trim().is_empty() {
                    data.source_id.as_str()
                } else {
                    data.suggested_group_name.as_str()
                };
                for category in &data.categories {
                    if category.entries.is_empty() {
                        continue;
                    }
                    let group_name = collection_name(&category.name, fallback);
                    let collections = tx.collections()?;
                    let linked = tx.linked_set()?;
                    let mut auto_category = None;
                    let group_id = if let Some(existing) = collections.iter().find(|c| {
                        c.parent_id.is_none() && c.name.trim().eq_ignore_ascii_case(&group_name)
                    }) {
                        existing.id
                    } else {
                        let (id, default_cat) = tx.create_group(&group_name)?;
                        auto_category = Some(default_cat);
                        summary.group_created = true;
                        summary.groups_created += 1;
                        id
                    };
                    let category_id = if let Some(auto) = auto_category {
                        auto
                    } else if let Some(existing) = collections.iter().find(|c| {
                        c.parent_id == Some(group_id)
                            && !linked.contains(&c.id)
                            && (i18n::is_default_category_name(&c.name)
                                || c.name.trim().eq_ignore_ascii_case("Default"))
                    }) {
                        existing.id
                    } else if let Some(existing_writable) = collections
                        .iter()
                        .find(|c| c.parent_id == Some(group_id) && !linked.contains(&c.id))
                    {
                        existing_writable.id
                    } else {
                        let import_cat_name = i18n::t("导入", "Imported");
                        find_or_create_writable_category(
                            tx,
                            group_id,
                            import_cat_name,
                            &mut summary,
                        )?
                    };
                    summary.group_id.get_or_insert(group_id);
                    summary.first_category_id.get_or_insert(category_id);
                    append_entries_in_tx(
                        tx,
                        category_id,
                        &category.entries,
                        options.relative_base,
                        &mut summary,
                    )?;
                }
            }
            ImportPlacement::Category { id } => {
                let collections = tx.collections()?;
                let linked = tx.linked_set()?;
                if !collections
                    .iter()
                    .any(|c| c.id == *id && c.parent_id.is_some())
                {
                    return Err(Error::Invalid(
                        i18n::t("目标分类不存在", "Target category does not exist").into(),
                    ));
                }
                if linked.contains(id) {
                    return Err(Error::Invalid(
                        i18n::t(
                            "关联文件夹分类为只读镜像，无法导入到该分类",
                            "Linked folder category is a read-only mirror and cannot be imported into",
                        )
                        .into(),
                    ));
                }
                summary.first_category_id = Some(*id);
                for category in &data.categories {
                    append_entries_in_tx(
                        tx,
                        *id,
                        &category.entries,
                        options.relative_base,
                        &mut summary,
                    )?;
                }
            }
        }
        Ok(summary)
    })
}

/// Reads `path`, parses it with importer `id`, and writes it atomically into `store`.
pub fn import_file(
    store: &mut Store,
    id: &str,
    path: &Path,
    options: &ImportOptions<'_>,
) -> Result<(ImportedData, ImportSummary)> {
    let data = parse_import_file(id, path)?;
    let summary = apply_import(store, &data, options)?;
    Ok((data, summary))
}

/// In-memory snapshot returned after committing an import on a background writer connection.
pub struct ImportSnapshot {
    pub summary: ImportSummary,
    pub collections: Vec<Collection>,
    pub entries: Vec<Entry>,
    pub has_icon: HashSet<i64>,
    pub dirty_icons: HashSet<i64>,
    pub all_icons_dirty: bool,
    /// Newly added entries awaiting offline background icon extraction.
    pub icon_jobs: Vec<(i64, Target, Option<PathBuf>)>,
}

/// Applies `data` on a dedicated background writer connection and returns the resulting library
/// snapshot so the UI thread never blocks on import SQLite transactions.
pub fn apply_import_in_database(
    db_path: &Path,
    data: &ImportedData,
    placement: ImportPlacement,
    relative_base: Option<&Path>,
) -> Result<ImportSnapshot> {
    let mut store = Store::open_background_writer(db_path)?;
    let options = ImportOptions {
        placement,
        relative_base,
    };
    let summary = apply_import(&mut store, data, &options)?;
    let collections = store.collections()?;
    let (entries, has_icon, dirty_icons, all_icons_dirty) = store.entries_meta()?;
    let icon_sources = data.icon_sources_for(relative_base);
    let by_id: HashMap<i64, usize> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.id, index))
        .collect();
    let icon_jobs = summary
        .added_ids
        .iter()
        .filter_map(|&id| {
            let entry = entries.get(*by_id.get(&id)?)?;
            let source = icon_sources.get(&entry.target.duplicate_key()).cloned();
            Some((id, entry.target.clone(), source))
        })
        .collect();
    Ok(ImportSnapshot {
        summary,
        collections,
        entries,
        has_icon,
        dirty_icons,
        all_icons_dirty,
        icon_jobs,
    })
}

// =============================================================================
// Rolan 1.x (Rolan.cfg) importer
// =============================================================================

pub const ROLAN_ID: &str = "rolan";

static ROLAN_IMPORTER: RolanImporter = RolanImporter;

struct RolanImporter;

impl DataImporter for RolanImporter {
    fn descriptor(&self) -> ImporterDescriptor {
        ImporterDescriptor {
            id: ROLAN_ID,
            name_zh: "Rolan 1.x",
            name_en: "Rolan 1.x",
            data_file_zh: "Rolan.cfg",
            data_file_en: "Rolan.cfg",
            location_zh: "Rolan 程序所在目录（通常与 Rolan.exe 同级，便携版配置文件）",
            location_en: "Rolan program folder (usually next to Rolan.exe; portable config file)",
            extensions: &["cfg", "ini"],
            group_name: "Rolan",
        }
    }

    fn detect_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for var in ["APPDATA", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                paths.push(PathBuf::from(base).join("Rolan").join("Rolan.cfg"));
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            paths.push(cwd.join("Rolan.cfg"));
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            paths.push(dir.join("Rolan.cfg"));
        }
        let mut seen = HashSet::new();
        paths.retain(|path| seen.insert(path.to_string_lossy().to_lowercase()));
        paths
    }

    fn parse(&self, path: &Path) -> Result<ImportedData> {
        parse_rolan_cfg(path)
    }
}

/// Decodes raw bytes using the file-level encoding decision (UTF-8 when the file has a BOM or
/// every outer byte and decoded Base64 payload is valid UTF-8, otherwise Windows CP936 / GBK).
fn decode_bytes(bytes: &[u8], use_utf8: bool) -> String {
    if use_utf8 {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        decode_gbk(bytes).unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned())
    }
}

#[cfg(windows)]
fn decode_gbk(bytes: &[u8]) -> Option<String> {
    use windows::Win32::Globalization::{MB_PRECOMPOSED, MultiByteToWideChar};
    if bytes.is_empty() {
        return Some(String::new());
    }
    let len = unsafe { MultiByteToWideChar(936, MB_PRECOMPOSED, bytes, None) };
    if len <= 0 {
        return None;
    }
    let mut wide = vec![0u16; len as usize];
    let written = unsafe { MultiByteToWideChar(936, MB_PRECOMPOSED, bytes, Some(&mut wide)) };
    if written <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&wide[..written as usize]))
}

#[cfg(not(windows))]
fn decode_gbk(bytes: &[u8]) -> Option<String> {
    String::from_utf8(bytes.to_vec()).ok()
}

fn trim_ascii(mut bytes: &[u8]) -> &[u8] {
    while let Some((first, rest)) = bytes.split_first() {
        if first.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    while let Some((last, rest)) = bytes.split_last() {
        if last.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

fn swap_ascii_case(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .map(|&byte| match byte {
            b'a'..=b'z' => byte.to_ascii_uppercase(),
            b'A'..=b'Z' => byte.to_ascii_lowercase(),
            _ => byte,
        })
        .collect()
}

fn decode_rolan_chunk(chunk: &str) -> Option<Vec<u8>> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let mut swapped = swap_ascii_case(chunk.trim().as_bytes());
    while !swapped.len().is_multiple_of(4) {
        swapped.push(b'=');
    }
    STANDARD.decode(&swapped).ok()
}

/// Expands `%rolan%` (case-insensitive) against `cfg_dir`, expands `%VAR%` environment variables,
/// and resolves leading `.\` / `..\` paths relative to `cfg_dir`.
fn expand_rolan_path(raw: &str, cfg_dir: Option<&Path>) -> String {
    let trimmed = raw.trim().trim_matches('"');
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return trimmed.to_string();
    }
    let mut out = String::with_capacity(trimmed.len());
    let mut rest = trimmed;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let name = &after[..end];
            if name.eq_ignore_ascii_case("rolan") {
                if let Some(dir) = cfg_dir {
                    out.push_str(&dir.to_string_lossy());
                } else {
                    out.push('%');
                    out.push_str(name);
                    out.push('%');
                }
            } else if !name.is_empty()
                && let Some(val) = std::env::var_os(name)
            {
                out.push_str(&val.to_string_lossy());
            } else {
                out.push('%');
                out.push_str(name);
                out.push('%');
            }
            rest = &after[end + 1..];
        } else {
            out.push('%');
            rest = after;
        }
    }
    out.push_str(rest);

    if let Some(dir) = cfg_dir
        && (out.starts_with(r".\")
            || out.starts_with(r"..\")
            || out.starts_with("./")
            || out.starts_with("../"))
    {
        return paths::normal_path(&dir.join(&out))
            .to_string_lossy()
            .into_owned();
    }
    out
}

/// Expands variables in `IcoPath` and strips trailing `,N` / `,-N` icon resource index suffixes.
fn normalize_icon_source(raw: &str, cfg_dir: Option<&Path>) -> Option<PathBuf> {
    let expanded = expand_rolan_path(raw, cfg_dir);
    let trimmed = expanded.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let stripped = if let Some((path_part, idx_part)) = trimmed.rsplit_once(',') {
        let idx = idx_part.trim();
        let is_index = !idx.is_empty()
            && idx
                .strip_prefix('-')
                .unwrap_or(idx)
                .chars()
                .all(|c| c.is_ascii_digit());
        if is_index && !path_part.trim().is_empty() {
            path_part.trim().trim_matches('"')
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    (!stripped.is_empty()).then(|| PathBuf::from(stripped))
}

#[derive(Default)]
struct RolanFields {
    title: String,
    path: String,
    ico_path: String,
    parm: String,
}

fn parse_rolan_fields(decoded: &str) -> Option<RolanFields> {
    const KEYS: [&str; 5] = ["Title", "Path", "IcoPath", "Parm", "Count"];
    let bytes = decoded.as_bytes();
    let mut spans: Vec<(usize, &'static str)> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if index == 0 || bytes[index - 1] == b',' {
            for key in KEYS {
                let key_bytes = key.as_bytes();
                if bytes[index..].starts_with(key_bytes)
                    && bytes.get(index + key_bytes.len()) == Some(&b':')
                    && bytes.get(index + key_bytes.len() + 1) == Some(&b'"')
                {
                    spans.push((index, key));
                    break;
                }
            }
        }
        index += 1;
    }
    if spans.is_empty() {
        return None;
    }
    let mut fields = RolanFields::default();
    for (span_index, &(start, key)) in spans.iter().enumerate() {
        let value_start = start + key.len() + 2;
        let value_end = spans
            .get(span_index + 1)
            .map_or(decoded.len(), |(next, _)| *next);
        if value_start > value_end || value_start > decoded.len() {
            continue;
        }
        let mut value = &decoded[value_start..value_end];
        if let Some(stripped) = value.strip_suffix(',') {
            value = stripped;
        }
        if let Some(stripped) = value.strip_suffix('"') {
            value = stripped;
        }
        match key {
            "Title" => fields.title = value.to_string(),
            "Path" => fields.path = value.to_string(),
            "IcoPath" => fields.ico_path = value.to_string(),
            "Parm" => fields.parm = value.to_string(),
            _ => {}
        }
    }
    Some(fields)
}

fn rolan_target(path: &str, parm: &str) -> Result<Target> {
    let raw = path.trim().trim_matches('"');
    if raw.is_empty() {
        return Err(Error::Invalid("missing path".into()));
    }
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let url = normalize_url(raw)
            .ok_or_else(|| Error::Invalid(i18n::t("网址格式无效", "Invalid URL").into()))?;
        return Ok(Target::Url { url });
    }
    let extension = Path::new(raw)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if matches!(
        extension.as_str(),
        "exe" | "bat" | "cmd" | "msi" | "com" | "ps1"
    ) {
        return Ok(Target::Program {
            path: raw.to_string(),
            arguments: parm.trim().to_string(),
            working_dir: String::new(),
            elevated: false,
            show: ShowMode::default(),
        });
    }
    if extension == "lnk" || extension == "url" {
        return Ok(Target::Shortcut {
            path: raw.to_string(),
            show: ShowMode::default(),
        });
    }
    let path_buf = Path::new(raw);
    let is_dir = match std::fs::metadata(path_buf) {
        Ok(meta) => meta.is_dir(),
        Err(_) => {
            raw.ends_with('\\')
                || raw.ends_with('/')
                || path_buf
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| !name.contains('.'))
        }
    };
    if is_dir {
        Ok(Target::Folder {
            path: raw.to_string(),
        })
    } else {
        Ok(Target::File {
            path: raw.to_string(),
        })
    }
}

fn build_rolan_entry(fields: RolanFields, cfg_dir: Option<&Path>) -> Result<ImportedEntry> {
    let expanded_path = expand_rolan_path(&fields.path, cfg_dir);
    let path = expanded_path.trim().trim_matches('"');
    if path.is_empty() {
        return Err(Error::Invalid(
            i18n::t("项目缺少路径", "Item has no path").into(),
        ));
    }
    let mut target = rolan_target(path, &fields.parm)?;
    if let Target::Url { url } = &mut target {
        *url = normalize_url(url).unwrap_or_else(|| url.clone());
    }
    target.validate()?;
    let name = entry_name(&fields.title, &target);
    validate_name(&name)?;
    let icon_source = normalize_icon_source(&fields.ico_path, cfg_dir);
    Ok(ImportedEntry {
        name,
        target,
        aliases: String::new(),
        notes: String::new(),
        icon_source,
    })
}

fn check_import_size(len: u64, limit: u64) -> Result<()> {
    if len > limit {
        return Err(Error::Invalid(
            i18n::t(
                "导入文件过大（上限 32 MiB）",
                "Import file is too large (32 MiB limit)",
            )
            .into(),
        ));
    }
    Ok(())
}

fn parse_rolan_cfg(path: &Path) -> Result<ImportedData> {
    let meta = std::fs::metadata(path)?;
    check_import_size(meta.len(), MAX_IMPORT_BYTES)?;
    let bytes = std::fs::read(path)?;
    let has_utf8_bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    let cfg_dir = path.parent();

    enum RawChunk {
        Decoded(Vec<u8>),
        Unreadable,
        Undecodable,
    }
    struct RawRow<'a> {
        key: &'a [u8],
        chunks: Vec<RawChunk>,
    }

    let mut in_data_section = false;
    let mut raw_rows: Vec<RawRow<'_>> = Vec::new();

    for raw_line in bytes.split(|&byte| byte == b'\n') {
        let line = trim_ascii(raw_line);
        if line.is_empty() {
            continue;
        }
        if line.first() == Some(&b'[') && line.last() == Some(&b']') {
            let section = trim_ascii(&line[1..line.len() - 1]);
            in_data_section = section.eq_ignore_ascii_case(b"Data");
            continue;
        }
        if !in_data_section {
            continue;
        }
        let Some(eq_pos) = line.iter().position(|&byte| byte == b'=') else {
            continue;
        };
        let raw_key = trim_ascii(&line[..eq_pos]);
        if raw_key.is_empty() {
            continue;
        }
        let mut chunks = Vec::new();
        for raw_chunk in line[eq_pos + 1..].split(|&byte| byte == b',') {
            let chunk = trim_ascii(raw_chunk);
            if chunk.is_empty() {
                continue;
            }
            let Ok(chunk_text) = std::str::from_utf8(chunk) else {
                chunks.push(RawChunk::Unreadable);
                continue;
            };
            let Some(decoded_bytes) = decode_rolan_chunk(chunk_text) else {
                chunks.push(RawChunk::Undecodable);
                continue;
            };
            chunks.push(RawChunk::Decoded(decoded_bytes));
        }
        if !chunks.is_empty() {
            raw_rows.push(RawRow {
                key: raw_key,
                chunks,
            });
        }
    }

    let use_utf8 = has_utf8_bom
        || (std::str::from_utf8(bytes).is_ok()
            && raw_rows.iter().all(|row| {
                row.chunks.iter().all(|chunk| match chunk {
                    RawChunk::Decoded(decoded) => std::str::from_utf8(decoded).is_ok(),
                    RawChunk::Unreadable | RawChunk::Undecodable => true,
                })
            }));

    let mut categories: Vec<ImportedCategory> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    for row in raw_rows {
        let category_name = decode_bytes(row.key, use_utf8);
        let mut entries = Vec::new();
        for chunk in row.chunks {
            let decoded_bytes = match chunk {
                RawChunk::Decoded(bytes) => bytes,
                RawChunk::Unreadable => {
                    warnings.push(format!(
                        "{category_name} {}",
                        i18n::t("包含无法识别的数据块", "contains an unreadable chunk")
                    ));
                    continue;
                }
                RawChunk::Undecodable => {
                    warnings.push(format!(
                        "{category_name} {}",
                        i18n::t("包含无法解码的数据块", "contains an undecodable chunk")
                    ));
                    continue;
                }
            };
            let decoded = decode_bytes(&decoded_bytes, use_utf8);
            let Some(fields) = parse_rolan_fields(&decoded) else {
                warnings.push(format!(
                    "{category_name} {}",
                    i18n::t("包含格式异常的记录", "contains a malformed record")
                ));
                continue;
            };
            match build_rolan_entry(fields, cfg_dir) {
                Ok(entry) => entries.push(entry),
                Err(error) => warnings.push(format!("{category_name}: {error}")),
            }
        }
        if entries.is_empty() {
            continue;
        }
        if let Some(existing) = categories.iter_mut().find(|c| c.name == category_name) {
            existing.entries.extend(entries);
        } else {
            categories.push(ImportedCategory {
                name: category_name,
                entries,
            });
        }
    }

    let data = ImportedData {
        source_id: ROLAN_ID.to_string(),
        suggested_group_name: ROLAN_IMPORTER.descriptor().group_name.to_string(),
        categories,
        warnings,
    };
    if data.entry_count() == 0 {
        return Err(Error::Invalid(
            i18n::t(
                "未在该文件中找到可导入的 Rolan 1.x 数据",
                "No importable Rolan 1.x data was found in this file",
            )
            .into(),
        ));
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;

    const ROLAN_CHUNK_PROGRAM: &str = "vgL0Bgu6iRlIYTsZZndYiIXqyxrOoIjdoLXuB29SC1X0zxn0lMv4zsiSswnVugf0AdOIqZPCvg9VBhnCDgvZDc5LEguIlfbHCM06iI0TzMXHzYiSq291BNq6iJmIla==";
    const ROLAN_CHUNK_QUOTED_PARM: &str = "vgL0Bgu6iRt40V26XBloYV0IlfbHDgG6iKm6xfrVB2XZxhj1BM5LCI5LEguIleLJB1bHDgG6iKm6xfrVB2XZxhj1BM5LCI5LEguIlfbHCM06iI9YDw4GiKm6xfrVB2XZxms/SEOGS8Zq8I5LEguIiciSq291BNq6iJeIla==";
    const ROLAN_CHUNK_FOLDER: &str = "vgL0Bgu6iRMKVT/oXlZ+VnaIlfbHDgG6iKq6xerHDgfCvg9VBhmIleLJB1bHDgG6iIiSugfYBtOIiIXdB3vUDdOImciS";
    const ROLAN_CHUNK_SHORTCUT: &str = "vgL0Bgu6iR/SVD23VCQ9iIXqyxrOoIjfoLXmAw5RC1X0B29SlMXUAYiSswnVugf0AdOIrtPCtgLUA3nCDg9VBc5SBMSIlfbHCM06iIiSq291BNq6iJiIla==";
    const ROLAN_CHUNK_URL: &str = "vgL0Bgu6iSQ+Wp3n+nw+iIXqyxrOoIjODhrWCZOVl2v4yw1WBguUy29Tl3bHDgGIleLJB1bHDgG6iIiSugfYBtOIiIXdB3vUDdOImIiS";

    fn encode_rolan_chunk(raw_gbk: &[u8]) -> String {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let b64 = STANDARD.encode(raw_gbk);
        String::from_utf8(swap_ascii_case(b64.as_bytes())).unwrap()
    }

    #[test]
    fn registry_lists_rolan_1x_with_text_metadata_and_file_hint() {
        let rolan = find_importer(ROLAN_ID).expect("rolan registered");
        let desc = rolan.descriptor();
        assert_eq!(desc.name_for(Locale::ZhCn), "Rolan 1.x");
        assert_eq!(desc.name_for(Locale::EnUs), "Rolan 1.x");
        assert_eq!(desc.data_file_name_for(Locale::ZhCn), "Rolan.cfg");
        assert!(desc.location_for(Locale::ZhCn).contains("Rolan.exe"));
        assert!(desc.location_for(Locale::EnUs).contains("Rolan.exe"));
        assert!(desc.extensions.contains(&"cfg"));
        assert!(
            importers()
                .iter()
                .any(|imp| imp.descriptor().id == ROLAN_ID)
        );
    }

    #[test]
    fn parses_rolan_cfg_groups_targets_and_quoted_arguments() {
        let mut cfg = Vec::new();
        cfg.extend_from_slice(b"[Config]\r\nVersion=1.3.6.1\r\n[Data]\r\n");
        cfg.extend_from_slice(&[0xB3, 0xA3, 0xD3, 0xC3]); // 常用 (GBK)
        cfg.push(b'=');
        cfg.extend_from_slice(ROLAN_CHUNK_PROGRAM.as_bytes());
        cfg.push(b',');
        cfg.extend_from_slice(ROLAN_CHUNK_QUOTED_PARM.as_bytes());
        cfg.extend_from_slice(b",\r\n");
        cfg.extend_from_slice(&[0xC8, 0xA1, 0xD6, 0xA4]); // 取证 (GBK)
        cfg.push(b'=');
        cfg.extend_from_slice(ROLAN_CHUNK_FOLDER.as_bytes());
        cfg.push(b',');
        cfg.extend_from_slice(ROLAN_CHUNK_SHORTCUT.as_bytes());
        cfg.extend_from_slice(b",\r\nweb=");
        cfg.extend_from_slice(ROLAN_CHUNK_URL.as_bytes());
        cfg.extend_from_slice(b"\r\n");

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Rolan.cfg");
        std::fs::write(&path, &cfg).unwrap();

        let data = find_importer(ROLAN_ID).unwrap().parse(&path).unwrap();
        assert_eq!(data.entry_count(), 5);
        assert!(data.warnings.is_empty(), "{:?}", data.warnings);
        let names: Vec<_> = data.categories.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["常用", "取证", "web"]);

        let first = &data.categories[0].entries[0];
        assert_eq!(first.name, "测试程序");
        match &first.target {
            Target::Program {
                path, arguments, ..
            } => {
                assert_eq!(path, r"C:\Tools\test.exe");
                assert_eq!(arguments, "--flag");
            }
            other => panic!("expected program, got {other:?}"),
        }
        match &data.categories[0].entries[1].target {
            Target::Program { arguments, .. } => {
                assert_eq!(arguments, r#"/run "C:\Tools\目标 程序.exe""#);
            }
            other => panic!("expected program, got {other:?}"),
        }
        assert!(matches!(
            data.categories[1].entries[0].target,
            Target::Folder { .. }
        ));
        assert!(matches!(
            data.categories[1].entries[1].target,
            Target::Shortcut { .. }
        ));
        assert!(matches!(
            data.categories[2].entries[0].target,
            Target::Url { ref url } if url == "https://example.com/path"
        ));
    }

    #[test]
    fn ascii_group_name_still_decodes_gbk_chinese_payload_without_mojibake() {
        // Pure-ASCII outer file + GBK Base64 item payload previously fooled whole-file UTF-8 checks.
        let mut cfg = b"[Data]\r\nTools=".to_vec();
        cfg.extend_from_slice(ROLAN_CHUNK_PROGRAM.as_bytes());
        cfg.extend_from_slice(b"\r\n");

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Rolan.cfg");
        std::fs::write(&path, &cfg).unwrap();

        let data = find_importer(ROLAN_ID).unwrap().parse(&path).unwrap();
        assert_eq!(data.categories.len(), 1);
        assert_eq!(data.categories[0].name, "Tools");
        assert_eq!(data.categories[0].entries[0].name, "测试程序");
        assert!(!data.categories[0].entries[0].name.contains('\u{FFFD}'));
    }

    #[test]
    fn expands_rolan_var_and_strips_icon_index_suffix() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("Rolan.cfg");
        let payload = br#"Title:"Portable",Path:"%rolan%\bin\app.exe",IcoPath:"%rolan%\icons\shell32.dll,21",Parm:"",Count:"1""#;
        let chunk = encode_rolan_chunk(payload);
        let cfg = format!("[Data]\r\nTools={chunk}\r\n");
        std::fs::write(&cfg_path, cfg).unwrap();

        let data = parse_rolan_cfg(&cfg_path).unwrap();
        let entry = &data.categories[0].entries[0];
        let expected_exe = dir.path().join("bin").join("app.exe");
        let expected_ico = dir.path().join("icons").join("shell32.dll");
        match &entry.target {
            Target::Program { path, .. } => {
                assert_eq!(PathBuf::from(path), expected_exe);
            }
            other => panic!("expected program, got {other:?}"),
        }
        assert_eq!(entry.icon_source.as_deref(), Some(expected_ico.as_path()));
        assert!(check_import_size(MAX_IMPORT_BYTES + 1, MAX_IMPORT_BYTES).is_err());
        assert!(check_import_size(MAX_IMPORT_BYTES, MAX_IMPORT_BYTES).is_ok());
    }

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
