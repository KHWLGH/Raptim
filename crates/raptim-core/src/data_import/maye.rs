//! Maye / Maye Lite importer: reads `JDB.json`, a JSON document whose `data` map holds
//! categories keyed by numeric id and whose `item` map holds items keyed by numeric id.
//!
//! Both applications share the file format, so one importer serves both. The compact field names
//! (`n`, `u`, `p`, …) are Maye's own; unknown fields are ignored because the launcher keeps
//! adding them.

use super::{
    DataImporter, ImportedCategory, ImportedData, ImportedEntry, ImporterDescriptor,
    MAX_IMPORT_BYTES,
    portable::{
        PortableSource, check_import_size, decode_bytes, entry_name, normalize_icon_source,
        portable_target, unquote_matched,
    },
};
use crate::{
    i18n,
    model::{Error, Result, validate_name},
};
use serde::Deserialize;
use std::{
    collections::HashSet,
    marker::PhantomData,
    path::{Path, PathBuf},
};

pub const MAYE_ID: &str = "maye";

pub(super) static MAYE_IMPORTER: MayeImporter = MayeImporter;

pub(super) struct MayeImporter;

impl DataImporter for MayeImporter {
    fn descriptor(&self) -> ImporterDescriptor {
        ImporterDescriptor {
            id: MAYE_ID,
            name_zh: "Maye / Maye Lite",
            name_en: "Maye / Maye Lite",
            data_file_zh: "JDB.json",
            data_file_en: "JDB.json",
            location_zh: "Maye 程序所在目录（通常与 Maye.exe 同级）；支持 %mp%（该目录）、%mr%（所在分区根目录）便携路径",
            location_en: "Maye program folder (usually next to Maye.exe); portable %mp% (that folder) and %mr% (drive root) are supported",
            extensions: &["json"],
            group_name: "Maye",
        }
    }

    fn detect_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for var in ["APPDATA", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                let base = PathBuf::from(base);
                paths.push(base.join("Maye").join("JDB.json"));
                paths.push(base.join("MayeLite").join("JDB.json"));
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            paths.push(cwd.join("JDB.json"));
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            paths.push(dir.join("JDB.json"));
        }
        let mut seen = HashSet::new();
        paths.retain(|path| seen.insert(path.to_string_lossy().to_lowercase()));
        paths
    }

    fn parse(&self, path: &Path) -> Result<ImportedData> {
        parse_maye_jdb(path)
    }
}

fn de_null_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn de_bool_or_int<'de, D>(deserializer: D) -> std::result::Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct BoolOrInt;
    impl<'de> serde::de::Visitor<'de> for BoolOrInt {
        type Value = bool;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a boolean, integer, or null")
        }

        fn visit_bool<E>(self, v: bool) -> std::result::Result<bool, E> {
            Ok(v)
        }

        fn visit_u64<E>(self, v: u64) -> std::result::Result<bool, E> {
            Ok(v != 0)
        }

        fn visit_i64<E>(self, v: i64) -> std::result::Result<bool, E> {
            Ok(v != 0)
        }

        fn visit_none<E>(self) -> std::result::Result<bool, E> {
            Ok(false)
        }

        fn visit_unit<E>(self) -> std::result::Result<bool, E> {
            Ok(false)
        }

        fn visit_some<D>(self, deserializer: D) -> std::result::Result<bool, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            deserializer.deserialize_any(self)
        }
    }
    deserializer.deserialize_any(BoolOrInt)
}

/// One `item` entry of a Maye category.
#[derive(serde::Deserialize)]
struct MayeItem {
    #[serde(default, deserialize_with = "de_null_default")]
    n: String,
    #[serde(default, deserialize_with = "de_null_default")]
    u: String,
    #[serde(default, deserialize_with = "de_null_default")]
    p: String,
    #[serde(default, deserialize_with = "de_null_default")]
    d: String,
    #[serde(default, deserialize_with = "de_bool_or_int")]
    ar: bool,
    #[serde(default, deserialize_with = "de_null_default")]
    ico: String,
    #[serde(default, deserialize_with = "de_null_default")]
    t: String,
    #[serde(default, deserialize_with = "de_null_default")]
    o: i64,
}

fn de_null_map_vec<'de, D, T>(deserializer: D) -> std::result::Result<Vec<(String, T)>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct MapVecVisitor<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for MapVecVisitor<T> {
        type Value = Vec<(String, T)>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map or null")
        }

        fn visit_unit<E>(self) -> std::result::Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_none<E>(self) -> std::result::Result<Self::Value, E> {
            Ok(Vec::new())
        }

        fn visit_some<D>(self, deserializer: D) -> std::result::Result<Self::Value, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            deserializer.deserialize_map(self)
        }

        fn visit_map<A>(self, mut map: A) -> std::result::Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            let mut out = Vec::with_capacity(map.size_hint().unwrap_or(0));
            while let Some((key, value)) = map.next_entry::<String, T>()? {
                out.push((key, value));
            }
            Ok(out)
        }
    }

    deserializer.deserialize_option(MapVecVisitor(PhantomData))
}

#[derive(serde::Deserialize)]
struct MayeCategory {
    #[serde(default, deserialize_with = "de_null_default")]
    name: String,
    #[serde(default, deserialize_with = "de_null_default")]
    order: i64,
    #[serde(default, deserialize_with = "de_null_map_vec")]
    item: Vec<(String, MayeItem)>,
}

#[derive(serde::Deserialize)]
struct MayeDatabase {
    #[serde(default, deserialize_with = "de_null_map_vec")]
    data: Vec<(String, MayeCategory)>,
}

fn parse_maye_jdb(path: &Path) -> Result<ImportedData> {
    let meta = std::fs::metadata(path)?;
    check_import_size(meta.len(), MAX_IMPORT_BYTES)?;
    let bytes = std::fs::read(path)?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    // Portable placeholders resolve against the folder holding `JDB.json`.
    let cfg_dir = super::portable::data_dir(path);
    let cfg_dir = cfg_dir.as_deref();

    // Auto-detect UTF-8 and fall back to Windows CP936/GBK (real JDB.json files are often GBK).
    let text = decode_bytes(bytes, std::str::from_utf8(bytes).is_ok());
    let database: MayeDatabase = serde_json::from_str(&text).map_err(|_| {
        Error::Invalid(
            i18n::t(
                "无法解析 JDB.json（不是有效的 Maye 数据库）",
                "Cannot parse JDB.json (not a valid Maye database)",
            )
            .into(),
        )
    })?;

    let mut categories: Vec<(i64, usize, ImportedCategory)> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    for (cat_idx, (_, category)) in database.data.into_iter().enumerate() {
        let category_name = category.name.trim();
        let category_name = if category_name.is_empty() {
            i18n::t("未命名分类", "Unnamed category").to_string()
        } else {
            category_name.to_string()
        };
        let mut items: Vec<(i64, usize, &str, &MayeItem)> = category
            .item
            .iter()
            .enumerate()
            .map(|(idx, (item_id, item))| (item.o, idx, item_id.as_str(), item))
            .collect();
        // Maye stores explicit timestamps or indexes in `o`; tie-break numeric string ids numerically.
        items.sort_unstable_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.2.parse::<u64>().ok().cmp(&b.2.parse::<u64>().ok()))
                .then_with(|| a.2.cmp(b.2))
                .then_with(|| a.1.cmp(&b.1))
        });

        let mut entries = Vec::new();
        for (_, _, item_id, item) in items {
            match build_maye_entry(item, cfg_dir) {
                Ok(entry) => entries.push(entry),
                Err(error) => warnings.push(format!("{category_name} [{item_id}]: {error}")),
            }
        }
        if !entries.is_empty() {
            categories.push((
                category.order,
                cat_idx,
                ImportedCategory {
                    name: category_name,
                    entries,
                },
            ));
        }
    }

    categories.sort_unstable_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.2.name.cmp(&b.2.name))
            .then_with(|| a.1.cmp(&b.1))
    });
    let data = ImportedData {
        source_id: MAYE_ID.to_string(),
        suggested_group_name: MAYE_IMPORTER.descriptor().group_name.to_string(),
        categories: categories
            .into_iter()
            .map(|(_, _, category)| category)
            .collect(),
        warnings,
    };
    if data.entry_count() == 0 {
        return Err(Error::Invalid(
            i18n::t(
                "未在该文件中找到可导入的 Maye 数据",
                "No importable Maye data was found in this file",
            )
            .into(),
        ));
    }
    Ok(data)
}

fn build_maye_entry(item: &MayeItem, cfg_dir: Option<&Path>) -> Result<ImportedEntry> {
    let source = PortableSource::Maye;
    let path = source.path(&item.u, cfg_dir);
    let path = unquote_matched(&path);
    if path.is_empty() {
        return Err(Error::Invalid(
            i18n::t("项目缺少路径", "Item has no path").into(),
        ));
    }
    // Arguments, working directory and icon may embed placeholders too; arguments keep their own
    // shape, `d` is expanded as a path.
    let arguments = source.vars(&item.p, cfg_dir);
    let work_dir = source.path(&item.d, cfg_dir);
    let target = portable_target(path, &arguments, unquote_matched(&work_dir), item.ar)?;
    target.validate()?;
    let name = entry_name(&item.n, &target);
    validate_name(&name)?;
    let icon_source = normalize_icon_source(&item.ico, cfg_dir, source);
    Ok(ImportedEntry {
        name,
        target,
        aliases: String::new(),
        notes: item.t.trim().to_string(),
        icon_source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_import::{find_importer, portable::drive_root};
    use crate::i18n::Locale;
    use crate::model::Target;

    /// One test category: `(order, name, [(item id, item JSON)])`.
    type TestCategory<'a> = (i64, &'a str, Vec<(u32, &'a str)>);

    /// Builds a minimal `JDB.json` body for tests.
    fn maye_jdb(categories: &[TestCategory<'_>]) -> String {
        let mut out = String::from(r#"{"CI":1005,"DI":1116,"data":{"#);
        for (index, (order, name, items)) in categories.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                r#""{order}":{{"order":{order},"fixed":false,"name":"{name}","item":{{"#
            ));
            for (item_index, (id, item)) in items.iter().enumerate() {
                if item_index > 0 {
                    out.push(',');
                }
                out.push_str(&format!(r#""{id}":{item}"#));
            }
            out.push_str(r#"},"view":{"size":0}}"#);
        }
        out.push_str("}}");
        out
    }

    #[test]
    fn registry_lists_maye_with_its_data_file_and_portable_hint() {
        let maye = find_importer(MAYE_ID).expect("maye registered");
        let desc = maye.descriptor();
        assert_eq!(desc.name_for(Locale::ZhCn), "Maye / Maye Lite");
        assert_eq!(desc.name_for(Locale::EnUs), "Maye / Maye Lite");
        assert_eq!(desc.data_file_name_for(Locale::ZhCn), "JDB.json");
        assert_eq!(desc.data_file_name_for(Locale::EnUs), "JDB.json");
        for locale in [Locale::ZhCn, Locale::EnUs] {
            assert!(desc.location_for(locale).contains("%mp%"));
            assert!(desc.location_for(locale).contains("%mr%"));
        }
        assert!(desc.extensions.contains(&"json"));
        assert_eq!(desc.group_name, "Maye");
    }

    #[test]
    fn parses_maye_jdb_categories_order_and_portable_paths() {
        let dir = tempfile::tempdir().unwrap();
        let jdb_path = dir.path().join("JDB.json");
        let body = maye_jdb(&[
            (
                5,
                "Second",
                vec![(
                    1100,
                    r#"{"o":1,"n":"Tool","u":"%mr%\\softwares\\tool.exe","p":"","d":"","pc":"0","t":"note","ico":"","key":""}"#,
                )],
            ),
            (
                1,
                "First",
                vec![
                    (
                        1099,
                        r#"{"o":0,"n":"Portable","u":"%mp%\\bin\\app.exe","p":"--flag","d":"%mp%\\bin","pc":"0","t":"","ico":"%mp%\\icons\\app.ico","key":""}"#,
                    ),
                    (
                        1101,
                        r#"{"o":2,"n":"Bare","u":"bin\\bare.exe","p":"","d":"","pc":"0","t":"","ico":"","key":""}"#,
                    ),
                ],
            ),
        ]);
        std::fs::write(&jdb_path, body).unwrap();

        let data = find_importer(MAYE_ID).unwrap().parse(&jdb_path).unwrap();
        assert!(data.warnings.is_empty(), "{:?}", data.warnings);
        assert_eq!(data.source_id, MAYE_ID);
        assert_eq!(data.suggested_group_name, "Maye");
        let names: Vec<_> = data.categories.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["First", "Second"], "categories follow `order`");

        let cfg_dir = dir.path();
        let first = &data.categories[0].entries;
        assert_eq!(first[0].name, "Portable");
        match &first[0].target {
            Target::Program {
                path,
                arguments,
                working_dir,
                elevated,
                ..
            } => {
                assert_eq!(PathBuf::from(path), cfg_dir.join("bin").join("app.exe"));
                assert_eq!(arguments, "--flag");
                assert_eq!(PathBuf::from(working_dir), cfg_dir.join("bin"));
                assert!(!elevated);
            }
            other => panic!("expected program, got {other:?}"),
        }
        assert_eq!(
            first[0].icon_source.as_deref(),
            Some(cfg_dir.join("icons").join("app.ico").as_path())
        );
        assert_eq!(first[1].name, "Bare", "`o` orders items inside a category");
        match &first[1].target {
            Target::Program { path, .. } => {
                assert_eq!(PathBuf::from(path), cfg_dir.join("bin").join("bare.exe"));
            }
            other => panic!("expected program, got {other:?}"),
        }
        match &data.categories[1].entries[0].target {
            Target::Program { path, .. } => {
                assert_eq!(
                    PathBuf::from(path),
                    drive_root(cfg_dir)
                        .unwrap()
                        .join("softwares")
                        .join("tool.exe")
                );
            }
            other => panic!("expected program, got {other:?}"),
        }
        assert_eq!(data.categories[1].entries[0].notes, "note");
    }

    #[test]
    fn maye_items_support_elevation_urls_apps_and_unsupported_schemes() {
        let dir = tempfile::tempdir().unwrap();
        let jdb_path = dir.path().join("JDB.json");
        let body = maye_jdb(&[(
            1,
            "Mixed",
            vec![
                (
                    1,
                    r#"{"o":0,"ar":true,"n":"Elevated","u":"%mp%\\elev.exe","p":"/x","d":"","pc":"0","t":"","ico":"","key":""}"#,
                ),
                (
                    2,
                    r#"{"o":1,"ar":false,"n":"Site","u":"https://example.com/a?b=1","p":"","d":"","pc":"0","t":"","ico":"","key":""}"#,
                ),
                (
                    3,
                    r#"{"o":2,"ar":false,"n":"App","u":"shell:AppsFolder\\Example.App_1!Entry","p":"","d":"","pc":"0","t":"","ico":"","key":""}"#,
                ),
                (
                    4,
                    r#"{"o":3,"ar":false,"n":"Custom","u":"myapp://open?id=1","p":"","d":"","pc":"0","t":"","ico":"","key":""}"#,
                ),
                (
                    5,
                    r#"{"o":4,"ar":false,"n":"Empty","u":"","p":"","d":"","pc":"0","t":"","ico":"","key":""}"#,
                ),
                (
                    6,
                    r#"{"o":5,"ar":false,"n":"RemoteIcon","u":"%mp%\\r.exe","p":"","d":"","pc":"0","t":"","ico":"https://example.com/a.png","key":""}"#,
                ),
                (
                    7,
                    r#"{"o":6,"ar":false,"n":"Unsupported","u":"javascript:alert(1)","p":"","d":"","pc":"0","t":"","ico":"","key":""}"#,
                ),
            ],
        )]);
        std::fs::write(&jdb_path, body).unwrap();

        let data = parse_maye_jdb(&jdb_path).unwrap();
        let entries = &data.categories[0].entries;
        assert_eq!(entries.len(), 5, "{:?}", data.warnings);
        assert_eq!(data.warnings.len(), 2, "{:?}", data.warnings);
        assert!(matches!(
            &entries[0].target,
            Target::Program {
                elevated: true,
                arguments,
                ..
            } if arguments == "/x"
        ));
        assert!(matches!(
            &entries[1].target,
            Target::Url { url } if url == "https://example.com/a?b=1"
        ));
        assert!(
            matches!(&entries[2].target, Target::App { aumid } if aumid == "Example.App_1!Entry")
        );
        assert!(matches!(
            &entries[3].target,
            Target::Url { url } if url == "myapp://open?id=1"
        ));
        // Remote icon URLs are ignored so backfill stays offline.
        assert_eq!(entries[4].name, "RemoteIcon");
        assert!(entries[4].icon_source.is_none());
    }

    #[test]
    fn maye_jdb_rejects_garbage_and_files_without_items() {
        let dir = tempfile::tempdir().unwrap();
        let jdb_path = dir.path().join("JDB.json");
        std::fs::write(&jdb_path, b"{not json").unwrap();
        assert!(parse_maye_jdb(&jdb_path).is_err());

        std::fs::write(&jdb_path, maye_jdb(&[(1, "Empty", Vec::new())])).unwrap();
        assert!(parse_maye_jdb(&jdb_path).is_err());
        assert!(check_import_size(MAX_IMPORT_BYTES + 1, MAX_IMPORT_BYTES).is_err());
    }

    #[test]
    fn maye_jdb_tolerates_null_fields_numeric_ar_and_numeric_id_order() {
        let dir = tempfile::tempdir().unwrap();
        let jdb_path = dir.path().join("JDB.json");
        let body = maye_jdb(&[(
            1,
            "Compat",
            vec![
                (
                    10,
                    r#"{"o":0,"ar":1,"n":"Ten","u":"%mp%\\ten.exe","p":null,"d":null,"t":null,"ico":null}"#,
                ),
                (
                    2,
                    r#"{"o":0,"ar":0,"n":"Two","u":"%mp%\\two.exe","p":"\"--a\" \"--b\"","d":"","t":"","ico":""}"#,
                ),
            ],
        )]);
        std::fs::write(&jdb_path, body).unwrap();

        let data = parse_maye_jdb(&jdb_path).unwrap();
        let entries = &data.categories[0].entries;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "Two");
        assert_eq!(entries[1].name, "Ten");
        assert!(matches!(
            &entries[0].target,
            Target::Program { elevated: false, arguments, .. } if arguments == r#""--a" "--b""#
        ));
        assert!(matches!(
            &entries[1].target,
            Target::Program { elevated: true, .. }
        ));
    }
}
