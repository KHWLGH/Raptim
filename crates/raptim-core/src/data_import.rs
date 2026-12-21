//! Generic data importer framework for migrating launcher data into Raptim.
//!
//! Third-party launchers can be supported by implementing [`DataImporter`] and adding a static
//! instance to the registry. The framework is deliberately decoupled from the UI: importers only
//! translate their own file format into [`ImportedData`], while [`apply_import`] maps the parsed
//! groups, categories and entries into Raptim's [`Store`] with the same validation and `dup_key`
//! deduplication rules used everywhere else.

use crate::{
    i18n::{self, Locale},
    model::{Collection, Entry, Error, Result, ShowMode, Target, normalize_url, validate_name},
    paths,
    storage::Store,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

/// Human-readable metadata shown in the import source picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImporterDescriptor {
    pub id: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub data_file_zh: &'static str,
    pub data_file_en: &'static str,
    pub location_zh: &'static str,
    pub location_en: &'static str,
    /// File extensions accepted by the native picker, without a leading dot.
    pub extensions: &'static [&'static str],
    /// Default top-level Raptim group name used by [`ImportPlacement::Group`].
    pub group_name: &'static str,
    /// Launcher icon bundled at build time (PNG bytes), extracted once during development so the
    /// picker can show it even when the source launcher is not installed.
    pub icon_png: &'static [u8],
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
    /// Optional icon file (`IcoPath` in Rolan) used when filling icons after import.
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

    /// Maps target `dup_key` to the best explicit icon source. After importing and refreshing
    /// entries, the UI can look up each new entry's target key here and extract its icon.
    pub fn icon_sources(&self) -> HashMap<String, PathBuf> {
        let mut map = HashMap::new();
        for category in &self.categories {
            for entry in &category.entries {
                if let Some(source) = &entry.icon_source {
                    map.entry(entry.target.duplicate_key())
                        .or_insert_with(|| source.clone());
                }
            }
        }
        map
    }
}

/// Implement this trait to add support for another launcher. Register an instance in
/// [`IMPORTERS`] (or update [`importers`]) and the import picker will list it automatically.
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

/// Registry of all built-in importers.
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

/// Useful shorthand: parse a file with the registered importer identified by `id`.
pub fn parse_import_file(id: &str, path: &Path) -> Result<ImportedData> {
    let importer = find_importer(id)
        .ok_or_else(|| Error::Invalid(i18n::t("未知的导入来源", "Unknown import source").into()))?;
    importer.parse(path)
}

/// Where imported groups/categories are written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportPlacement {
    /// Create (or reuse by case-insensitive name) a top-level group and map source categories
    /// to child categories under it.
    Group { name: String },
    /// Map every source category to its own top-level Raptim group (matching the source
    /// launcher's groups), placing entries in that group's default category.
    SourceGroups,
    /// Write every imported entry into an existing category, discarding source category names.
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
    /// When set, file targets are converted to paths relative to this directory when possible
    /// (mirrors Raptim's "Prefer relative paths for new items" setting).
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

fn append_entries(
    store: &mut Store,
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
    let (ids, skipped) = store.add_entries_with_ids(&candidates)?;
    summary.entries_added += ids.len();
    summary.entries_skipped += skipped;
    summary.added_ids.extend(ids);
    Ok(())
}

/// Applies parsed data to `store`, creating/reusing collections as needed. Duplicate targets are
/// skipped atomically by the storage layer (`Store::add_entries_with_ids`).
pub fn apply_import(
    store: &mut Store,
    data: &ImportedData,
    options: &ImportOptions<'_>,
) -> Result<ImportSummary> {
    let mut summary = ImportSummary::default();
    match &options.placement {
        ImportPlacement::Group { name } => {
            let fallback = if data.suggested_group_name.trim().is_empty() {
                data.source_id.as_str()
            } else {
                data.suggested_group_name.as_str()
            };
            let group_name = collection_name(name, fallback);
            let collections = store.collections()?;
            let mut auto_category = None;
            let group_id = if let Some(existing) = collections
                .iter()
                .find(|c| c.parent_id.is_none() && c.name.trim().eq_ignore_ascii_case(&group_name))
            {
                existing.id
            } else {
                let existing_ids: HashSet<i64> = collections.iter().map(|c| c.id).collect();
                let id = store.save_collection(None, None, &group_name)?;
                let updated = store.collections()?;
                auto_category = updated
                    .iter()
                    .find(|c| c.parent_id == Some(id) && !existing_ids.contains(&c.id))
                    .map(|c| c.id);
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
                let collections = store.collections()?;
                let category_id = if let Some(existing) = collections.iter().find(|c| {
                    c.parent_id == Some(group_id)
                        && c.name.trim().eq_ignore_ascii_case(&category_name)
                }) {
                    existing.id
                } else {
                    let id = store.save_collection(None, Some(group_id), &category_name)?;
                    summary.categories_created += 1;
                    id
                };
                if auto_category == Some(category_id) {
                    used_auto_category = true;
                }
                if summary.first_category_id.is_none() {
                    summary.first_category_id = Some(category_id);
                }
                append_entries(
                    store,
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
                // `save_collection` auto-creates an empty default category for a new group; remove
                // it once the imported categories exist so the group is not cluttered.
                let _ = store.delete_collection(auto_id);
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
                let collections = store.collections()?;
                let mut auto_category = None;
                let group_id = if let Some(existing) = collections.iter().find(|c| {
                    c.parent_id.is_none() && c.name.trim().eq_ignore_ascii_case(&group_name)
                }) {
                    existing.id
                } else {
                    let existing_ids: HashSet<i64> = collections.iter().map(|c| c.id).collect();
                    let id = store.save_collection(None, None, &group_name)?;
                    let updated = store.collections()?;
                    auto_category = updated
                        .iter()
                        .find(|c| c.parent_id == Some(id) && !existing_ids.contains(&c.id))
                        .map(|c| c.id);
                    summary.group_created = true;
                    summary.groups_created += 1;
                    id
                };
                let collections = store.collections()?;
                let category_id = if let Some(auto) = auto_category {
                    auto
                } else if let Some(existing) = collections.iter().find(|c| {
                    c.parent_id == Some(group_id)
                        && (i18n::is_default_category_name(&c.name)
                            || c.name.trim().eq_ignore_ascii_case("Default"))
                }) {
                    existing.id
                } else {
                    let id = store.save_collection(
                        None,
                        Some(group_id),
                        i18n::default_category_name(),
                    )?;
                    summary.categories_created += 1;
                    id
                };
                summary.group_id.get_or_insert(group_id);
                summary.first_category_id.get_or_insert(category_id);
                append_entries(
                    store,
                    category_id,
                    &category.entries,
                    options.relative_base,
                    &mut summary,
                )?;
            }
        }
        ImportPlacement::Category { id } => {
            let collections = store.collections()?;
            if !collections
                .iter()
                .any(|c| c.id == *id && c.parent_id.is_some())
            {
                return Err(Error::Invalid(
                    i18n::t("目标分类不存在", "Target category does not exist").into(),
                ));
            }
            summary.first_category_id = Some(*id);
            for category in &data.categories {
                append_entries(
                    store,
                    *id,
                    &category.entries,
                    options.relative_base,
                    &mut summary,
                )?;
            }
        }
    }
    Ok(summary)
}

/// Reads `path`, parses it with the registered importer `id`, and writes it into `store`.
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

/// In-memory snapshot produced by applying an import on a background connection, ready to be
/// swapped into the UI state without any database reads on the UI thread.
pub struct ImportSnapshot {
    pub summary: ImportSummary,
    pub collections: Vec<Collection>,
    pub entries: Vec<Entry>,
    pub has_icon: HashSet<i64>,
    pub dirty_icons: HashSet<i64>,
    pub all_icons_dirty: bool,
    /// Newly added entries that still need their icons extracted in the background.
    pub icon_jobs: Vec<(i64, Target, Option<PathBuf>)>,
}

/// Applies `data` to the SQLite database at `db_path` using a dedicated background writer
/// connection and returns the resulting library snapshot. Intended to run off the UI thread so
/// import transactions and the metadata scan never block rendering.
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
    let (entries, has_icon, dirty_icons, all_icons_dirty) = store.entries_meta_trusted()?;
    let icon_sources = data.icon_sources();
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
// Rolan (v1.x .cfg) importer
// =============================================================================

pub const ROLAN_ID: &str = "rolan";

static ROLAN_IMPORTER: RolanImporter = RolanImporter;

struct RolanImporter;

impl DataImporter for RolanImporter {
    fn descriptor(&self) -> ImporterDescriptor {
        ImporterDescriptor {
            id: ROLAN_ID,
            name_zh: "Rolan",
            name_en: "Rolan",
            data_file_zh: "Rolan.cfg",
            data_file_en: "Rolan.cfg",
            location_zh: "Rolan 程序所在目录（通常与 Rolan.exe 同级，便携版配置文件）",
            location_en: "Rolan program folder (usually next to Rolan.exe; portable config file)",
            extensions: &["cfg", "ini"],
            group_name: "Rolan",
            icon_png: include_bytes!("../../../ui/icons/importers/rolan.png"),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceEncoding {
    Utf8,
    Gbk,
}

fn decode_source(bytes: &[u8], encoding: SourceEncoding) -> String {
    match encoding {
        SourceEncoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        SourceEncoding::Gbk => {
            decode_gbk(bytes).unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned())
        }
    }
}

#[cfg(windows)]
fn decode_gbk(bytes: &[u8]) -> Option<String> {
    use windows::Win32::Globalization::{MB_PRECOMPOSED, MultiByteToWideChar};
    if bytes.is_empty() {
        return Some(String::new());
    }
    let flags = MB_PRECOMPOSED;
    let len = unsafe { MultiByteToWideChar(936, flags, bytes, None) };
    if len <= 0 {
        return None;
    }
    let mut wide = vec![0u16; len as usize];
    let written = unsafe { MultiByteToWideChar(936, flags, bytes, Some(&mut wide)) };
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

fn build_rolan_entry(fields: RolanFields) -> Result<ImportedEntry> {
    let path = fields.path.trim().trim_matches('"');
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
    let ico = fields.ico_path.trim().trim_matches('"');
    let icon_source = if ico.is_empty() {
        None
    } else {
        Some(PathBuf::from(ico))
    };
    Ok(ImportedEntry {
        name,
        target,
        aliases: String::new(),
        notes: String::new(),
        icon_source,
    })
}

fn parse_rolan_cfg(path: &Path) -> Result<ImportedData> {
    let bytes = std::fs::read(path)?;
    let encoding = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) || std::str::from_utf8(&bytes).is_ok()
    {
        SourceEncoding::Utf8
    } else {
        SourceEncoding::Gbk
    };
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);

    let mut in_data_section = false;
    let mut categories: Vec<ImportedCategory> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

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
        let category_name = decode_source(raw_key, encoding);
        let mut entries = Vec::new();
        for raw_chunk in line[eq_pos + 1..].split(|&byte| byte == b',') {
            let chunk = trim_ascii(raw_chunk);
            if chunk.is_empty() {
                continue;
            }
            let Some(chunk_text) = std::str::from_utf8(chunk).ok() else {
                warnings.push(format!(
                    "{} {}",
                    category_name,
                    i18n::t("包含无法识别的数据块", "contains an unreadable chunk")
                ));
                continue;
            };
            let Some(decoded_bytes) = decode_rolan_chunk(chunk_text) else {
                warnings.push(format!(
                    "{} {}",
                    category_name,
                    i18n::t("包含无法解码的数据块", "contains an undecodable chunk")
                ));
                continue;
            };
            let decoded = decode_source(&decoded_bytes, encoding);
            let Some(fields) = parse_rolan_fields(&decoded) else {
                warnings.push(format!(
                    "{} {}",
                    category_name,
                    i18n::t("包含格式异常的记录", "contains a malformed record")
                ));
                continue;
            };
            match build_rolan_entry(fields) {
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
                "未在该文件中找到可导入的 Rolan 数据",
                "No importable Rolan data was found in this file",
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

    #[test]
    fn registry_lists_rolan_with_file_hint() {
        let rolan = find_importer(ROLAN_ID).expect("rolan registered");
        let desc = rolan.descriptor();
        assert_eq!(desc.data_file_name_for(Locale::ZhCn), "Rolan.cfg");
        assert_eq!(desc.data_file_name_for(Locale::EnUs), "Rolan.cfg");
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
    fn every_importer_ships_a_decodable_icon_asset() {
        for importer in importers() {
            let desc = importer.descriptor();
            let png = desc.icon_png;
            assert!(
                png.starts_with(b"\x89PNG\r\n\x1a\n"),
                "{} must embed a PNG icon",
                desc.id
            );
            let decoded = crate::icons::decode_rgba(png)
                .unwrap_or_else(|| panic!("{} icon must decode", desc.id));
            assert!(
                decoded.width >= 32 && decoded.height >= 32,
                "{} icon should be at least 32px, got {}x{}",
                desc.id,
                decoded.width,
                decoded.height
            );
            assert!(
                decoded.rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 0),
                "{} icon must not be fully transparent",
                desc.id
            );
        }
    }

    #[test]
    fn parses_rolan_cfg_groups_targets_and_quoted_arguments() {
        let mut cfg = Vec::new();
        cfg.extend_from_slice(b"[Config]\r\nVersion=1.3.6.1\r\n[Data]\r\n");
        // 常用 (GBK bytes b3 a3 d3 c3)
        cfg.extend_from_slice(&[0xB3, 0xA3, 0xD3, 0xC3]);
        cfg.push(b'=');
        cfg.extend_from_slice(ROLAN_CHUNK_PROGRAM.as_bytes());
        cfg.push(b',');
        cfg.extend_from_slice(ROLAN_CHUNK_QUOTED_PARM.as_bytes());
        cfg.extend_from_slice(b",\r\n");
        // 工具 (GBK bytes b9 a4 be df)
        cfg.extend_from_slice(&[0xB9, 0xA4, 0xBE, 0xDF]);
        cfg.push(b'=');
        cfg.extend_from_slice(ROLAN_CHUNK_FOLDER.as_bytes());
        cfg.push(b',');
        cfg.extend_from_slice(ROLAN_CHUNK_SHORTCUT.as_bytes());
        cfg.extend_from_slice(b",\r\n");
        // 资料 (GBK bytes d7 ca c1 cf)
        cfg.extend_from_slice(&[0xD7, 0xCA, 0xC1, 0xCF]);
        cfg.push(b'=');
        cfg.extend_from_slice(ROLAN_CHUNK_URL.as_bytes());
        cfg.push(b'\r');
        cfg.push(b'\n');

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Rolan.cfg");
        std::fs::write(&path, &cfg).unwrap();

        let data = find_importer(ROLAN_ID).unwrap().parse(&path).unwrap();
        assert_eq!(data.source_id, ROLAN_ID);
        assert_eq!(data.suggested_group_name, "Rolan");
        assert_eq!(data.entry_count(), 5);
        assert!(data.warnings.is_empty(), "{:?}", data.warnings);
        let names: Vec<_> = data.categories.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["常用", "工具", "资料"]);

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
        let quoted = &data.categories[0].entries[1];
        match &quoted.target {
            Target::Program { arguments, .. } => {
                assert_eq!(arguments, r#"/run "C:\Tools\目标 程序.exe""#)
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
    fn apply_import_creates_group_categories_and_skips_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();
        store.ensure_categories().unwrap();

        let data = ImportedData {
            source_id: ROLAN_ID.into(),
            suggested_group_name: "Rolan".into(),
            categories: vec![
                ImportedCategory {
                    name: "常用".into(),
                    entries: vec![
                        ImportedEntry {
                            name: "测试程序".into(),
                            target: Target::Program {
                                path: r"C:\Tools\test.exe".into(),
                                arguments: String::new(),
                                working_dir: String::new(),
                                elevated: false,
                                show: ShowMode::Normal,
                            },
                            aliases: String::new(),
                            notes: String::new(),
                            icon_source: Some(PathBuf::from(r"C:\Tools\test.exe")),
                        },
                        ImportedEntry {
                            name: "网址".into(),
                            target: Target::Url {
                                url: "https://example.com".into(),
                            },
                            aliases: String::new(),
                            notes: String::new(),
                            icon_source: None,
                        },
                    ],
                },
                ImportedCategory {
                    name: "资料".into(),
                    entries: vec![ImportedEntry {
                        name: "文件夹".into(),
                        target: Target::Folder {
                            path: r"D:\Data\Tools".into(),
                        },
                        aliases: String::new(),
                        notes: String::new(),
                        icon_source: None,
                    }],
                },
            ],
            warnings: Vec::new(),
        };

        let options = ImportOptions::new(ImportPlacement::group("Rolan"));
        let summary = apply_import(&mut store, &data, &options).unwrap();
        assert!(summary.group_created);
        assert_eq!(summary.categories_created, 2);
        assert_eq!(summary.entries_added, 3);
        assert_eq!(summary.entries_skipped, 0);
        assert_eq!(summary.added_ids.len(), 3);
        assert!(summary.first_category_id.is_some());

        let collections = store.collections().unwrap();
        let group = collections
            .iter()
            .find(|c| c.parent_id.is_none() && c.name == "Rolan")
            .expect("Rolan group");
        let children: Vec<_> = collections
            .iter()
            .filter(|c| c.parent_id == Some(group.id))
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(children, vec!["常用", "资料"]);

        // Re-importing the same data reuses the group/categories and skips duplicates.
        let again = apply_import(&mut store, &data, &options).unwrap();
        assert!(!again.group_created);
        assert_eq!(again.categories_created, 0);
        assert_eq!(again.entries_added, 0);
        assert_eq!(again.entries_skipped, 3);
        assert_eq!(store.entries().unwrap().len(), 3);
    }

    #[test]
    fn source_groups_placement_maps_source_groups_to_top_level_groups() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();
        store.ensure_categories().unwrap();
        let data = ImportedData {
            source_id: ROLAN_ID.into(),
            suggested_group_name: "Rolan".into(),
            categories: vec![
                ImportedCategory {
                    name: "工具".into(),
                    entries: vec![ImportedEntry {
                        name: "工具".into(),
                        target: Target::Folder {
                            path: r"D:\Data\Tools".into(),
                        },
                        aliases: String::new(),
                        notes: String::new(),
                        icon_source: None,
                    }],
                },
                ImportedCategory {
                    name: "资料".into(),
                    entries: vec![ImportedEntry {
                        name: "站点".into(),
                        target: Target::Url {
                            url: "https://example.com".into(),
                        },
                        aliases: String::new(),
                        notes: String::new(),
                        icon_source: None,
                    }],
                },
            ],
            warnings: Vec::new(),
        };
        let options = ImportOptions::new(ImportPlacement::SourceGroups);
        let summary = apply_import(&mut store, &data, &options).unwrap();
        assert_eq!(summary.groups_created, 2);
        assert_eq!(summary.entries_added, 2);
        let collections = store.collections().unwrap();
        for name in ["工具", "资料"] {
            let group = collections
                .iter()
                .find(|c| c.parent_id.is_none() && c.name == name)
                .unwrap_or_else(|| panic!("missing top-level group {name}"));
            assert!(collections.iter().any(|c| {
                c.parent_id == Some(group.id)
                    && (i18n::is_default_category_name(&c.name)
                        || c.name.eq_ignore_ascii_case("Default"))
            }));
        }
        let entries = store.entries().unwrap();
        for entry in &entries {
            let collection = collections
                .iter()
                .find(|c| c.id == entry.collection_id)
                .unwrap();
            assert!(collection.parent_id.is_some());
        }

        let again = apply_import(&mut store, &data, &options).unwrap();
        assert_eq!(again.groups_created, 0);
        assert_eq!(again.entries_added, 0);
        assert_eq!(again.entries_skipped, 2);
    }

    #[test]
    fn apply_import_in_database_returns_snapshot_and_icon_jobs() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("raptim.db");
        {
            let mut store = Store::open(&db).unwrap();
            store.ensure_categories().unwrap();
        }
        let data = ImportedData {
            source_id: ROLAN_ID.into(),
            suggested_group_name: "Rolan".into(),
            categories: vec![ImportedCategory {
                name: "资料".into(),
                entries: vec![
                    ImportedEntry {
                        name: "站点".into(),
                        target: Target::Url {
                            url: "https://example.com".into(),
                        },
                        aliases: String::new(),
                        notes: String::new(),
                        icon_source: None,
                    },
                    ImportedEntry {
                        name: "程序".into(),
                        target: Target::Program {
                            path: r"C:\Tools\app.exe".into(),
                            arguments: String::new(),
                            working_dir: String::new(),
                            elevated: false,
                            show: ShowMode::Normal,
                        },
                        aliases: String::new(),
                        notes: String::new(),
                        icon_source: Some(PathBuf::from(r"C:\Tools\app.ico")),
                    },
                ],
            }],
            warnings: Vec::new(),
        };
        let snapshot =
            apply_import_in_database(&db, &data, ImportPlacement::SourceGroups, None).unwrap();
        assert_eq!(snapshot.summary.entries_added, 2);
        assert!(
            snapshot
                .collections
                .iter()
                .any(|c| c.parent_id.is_none() && c.name == "资料")
        );
        assert_eq!(snapshot.entries.len(), 2);
        assert_eq!(snapshot.icon_jobs.len(), 2);
        assert!(!snapshot.all_icons_dirty);
        assert!(snapshot.dirty_icons.is_empty());
        assert!(
            snapshot
                .icon_jobs
                .iter()
                .any(
                    |(_, target, source)| matches!(target, Target::Program { .. })
                        && source.as_deref() == Some(Path::new(r"C:\Tools\app.ico"))
                )
        );
        // A regular UI store opening the same file sees the committed entries.
        let mut reopened = Store::open(&db).unwrap();
        let initial = reopened.take_initial_state().unwrap();
        assert_eq!(initial.entries.len(), 2);
    }

    #[test]
    fn apply_import_supports_existing_category_and_relative_paths() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("raptim");
        std::fs::create_dir_all(&base).unwrap();
        let mut store = Store::open(&base.join("raptim.db")).unwrap();
        store.ensure_categories().unwrap();
        let collections = store.collections().unwrap();
        let category = collections
            .iter()
            .find(|c| c.parent_id.is_some())
            .unwrap()
            .id;
        let data = ImportedData {
            source_id: ROLAN_ID.into(),
            suggested_group_name: "Rolan".into(),
            categories: vec![ImportedCategory {
                name: "常用".into(),
                entries: vec![ImportedEntry {
                    name: "程序".into(),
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
                    icon_source: None,
                }],
            }],
            warnings: Vec::new(),
        };
        let options = ImportOptions::new(ImportPlacement::Category { id: category })
            .relative_base(Some(&base));
        let summary = apply_import(&mut store, &data, &options).unwrap();
        assert_eq!(summary.entries_added, 1);
        let entries = store.entries().unwrap();
        let imported = entries.iter().find(|e| e.name == "程序").unwrap();
        assert_eq!(imported.collection_id, category);
        match &imported.target {
            Target::Program { path, .. } => assert_eq!(path, r".\bin\app.exe"),
            other => panic!("expected program, got {other:?}"),
        }
    }

    #[test]
    fn optional_env_rolan_cfg_parses_cleanly() {
        let Ok(path) = std::env::var("RAPTIM_TEST_ROLAND_CFG") else {
            return;
        };
        let data = parse_rolan_cfg(Path::new(&path)).unwrap();
        assert!(!data.categories.is_empty());
        assert!(data.entry_count() > 0);
        assert!(data.warnings.is_empty(), "{:?}", data.warnings);

        let mut store = Store::open(Path::new(":memory:")).unwrap();
        store.ensure_categories().unwrap();
        let summary = apply_import(
            &mut store,
            &data,
            &ImportOptions::new(ImportPlacement::SourceGroups),
        )
        .unwrap();
        assert_eq!(
            summary.entries_added + summary.entries_skipped,
            data.entry_count()
        );
        assert_eq!(store.entries().unwrap().len(), summary.entries_added);
        let collections = store.collections().unwrap();
        for category in &data.categories {
            assert!(
                collections.iter().any(|c| {
                    c.parent_id.is_none() && c.name.eq_ignore_ascii_case(&category.name)
                })
            );
        }
        eprintln!(
            "parsed {} groups / {} entries from {} -> added {} skipped {} (new groups {})",
            data.categories.len(),
            data.entry_count(),
            path,
            summary.entries_added,
            summary.entries_skipped,
            summary.groups_created
        );
    }
}
