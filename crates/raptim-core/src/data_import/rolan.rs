//! Rolan 1.x importer: decodes `Rolan.cfg`, whose `[Data]` rows map a GBK/UTF-8 category name to
//! comma-separated Base64 chunks (with swapped ASCII case) holding one item each.

use super::{
    DataImporter, ImportedCategory, ImportedData, ImporterDescriptor, MAX_IMPORT_BYTES,
    portable::{
        PortableSource, check_import_size, decode_bytes, entry_name, normalize_icon_source,
        portable_target, swap_ascii_case, trim_ascii, unquote_matched,
    },
};
use crate::{
    i18n,
    model::{Error, Result, validate_name},
};
use std::{collections::HashSet, path::Path, path::PathBuf};

pub const ROLAN_ID: &str = "rolan";

pub(super) static ROLAN_IMPORTER: RolanImporter = RolanImporter;

pub(super) struct RolanImporter;

impl DataImporter for RolanImporter {
    fn descriptor(&self) -> ImporterDescriptor {
        ImporterDescriptor {
            id: ROLAN_ID,
            name_zh: "Rolan 1.x",
            name_en: "Rolan 1.x",
            data_file_zh: "Rolan.cfg",
            data_file_en: "Rolan.cfg",
            location_zh: "Rolan 程序所在目录（通常与 Rolan.exe 同级）；支持 %rp%（该目录）、%rr%（所在分区根目录）便携路径",
            location_en: "Rolan program folder (usually next to Rolan.exe); portable %rp% (that folder) and %rr% (drive root) are supported",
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

fn build_rolan_entry(fields: RolanFields, cfg_dir: Option<&Path>) -> Result<super::ImportedEntry> {
    let source = PortableSource::Rolan;
    let expanded_path = source.path(&fields.path, cfg_dir);
    let path = unquote_matched(&expanded_path);
    if path.is_empty() {
        return Err(Error::Invalid(
            i18n::t("项目缺少路径", "Item has no path").into(),
        ));
    }
    // Arguments may embed portable placeholders too, but keep them as arguments (no
    // absolutisation of their own).
    let parm = source.vars(&fields.parm, cfg_dir);
    let target = portable_target(path, &parm, "", false)?;
    target.validate()?;
    let name = entry_name(&fields.title, &target);
    validate_name(&name)?;
    let icon_source = normalize_icon_source(&fields.ico_path, cfg_dir, source);
    Ok(super::ImportedEntry {
        name,
        target,
        aliases: String::new(),
        notes: String::new(),
        icon_source,
    })
}

fn parse_rolan_cfg(path: &Path) -> Result<ImportedData> {
    let meta = std::fs::metadata(path)?;
    check_import_size(meta.len(), MAX_IMPORT_BYTES)?;
    let bytes = std::fs::read(path)?;
    let has_utf8_bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    // Portable placeholders are relative to the config file itself.
    let cfg_dir = super::portable::data_dir(path);
    let cfg_dir = cfg_dir.as_deref();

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
    use crate::{
        data_import::{ImportedEntry, find_importer},
        i18n::Locale,
        model::Target,
    };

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
    fn portable_placeholders_resolve_to_absolute_paths() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("Rolan.cfg");
        // Each entry is one comma-separated chunk, as Rolan writes them.
        let payloads: [&[u8]; 5] = [
            br#"Title:"Portable",Path:"%rp%\bin\app.exe",IcoPath:"%rp%\icons\app.ico",Parm:"",Count:"0","#,
            br#"Title:"Root",Path:"%rr%\tool.exe",IcoPath:"%RR%\tool.exe",Parm:"",Count:"0","#,
            br#"Title:"Relative",Path:".\bin\rel.exe",IcoPath:"..\shared\rel.ico",Parm:"",Count:"0","#,
            br#"Title:"Parent",Path:"%rp%\..\up.exe",IcoPath:"",Parm:"",Count:"0","#,
            br#"Title:"Bare",Path:"bin\bare.exe",IcoPath:"bin\bare.ico",Parm:"",Count:"0","#,
        ];
        let chunks: Vec<String> = payloads
            .iter()
            .map(|payload| encode_rolan_chunk(payload))
            .collect();
        std::fs::write(
            &cfg_path,
            format!("[Data]\r\nTools={}\r\n", chunks.join(",")),
        )
        .unwrap();

        let data = parse_rolan_cfg(&cfg_path).unwrap();
        let entries = &data.categories[0].entries;
        assert_eq!(entries.len(), 5, "{:?}", data.warnings);
        let cfg_dir = dir.path();
        let drive = super::super::portable::drive_root(cfg_dir).expect("drive root");
        let program_path = |entry: &ImportedEntry| match &entry.target {
            Target::Program { path, .. } => PathBuf::from(path),
            other => panic!("expected program, got {other:?}"),
        };
        for path in entries.iter().map(program_path) {
            assert!(path.is_absolute(), "{path:?} should be absolute");
            assert!(!path.to_string_lossy().contains(".."), "{path:?}");
        }
        assert_eq!(
            program_path(&entries[0]),
            cfg_dir.join("bin").join("app.exe")
        );
        assert_eq!(
            entries[0].icon_source.as_deref(),
            Some(cfg_dir.join("icons").join("app.ico").as_path())
        );
        assert_eq!(program_path(&entries[1]), drive.join("tool.exe"));
        assert_eq!(
            program_path(&entries[2]),
            cfg_dir.join("bin").join("rel.exe")
        );
        assert_eq!(
            entries[2].icon_source.as_deref(),
            Some(
                cfg_dir
                    .parent()
                    .unwrap()
                    .join("shared")
                    .join("rel.ico")
                    .as_path()
            )
        );
        assert_eq!(
            program_path(&entries[3]),
            cfg_dir.parent().unwrap().join("up.exe")
        );
        assert!(entries[3].icon_source.is_none());
        assert_eq!(
            program_path(&entries[4]),
            cfg_dir.join("bin").join("bare.exe")
        );
        assert_eq!(
            entries[4].icon_source.as_deref(),
            Some(cfg_dir.join("bin").join("bare.ico").as_path())
        );
    }

    #[test]
    fn absolute_and_scheme_targets_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("Rolan.cfg");
        let payloads: [&[u8]; 4] = [
            br#"Title:"Abs",Path:"C:\Tools\app.exe",IcoPath:"C:\Tools\app.exe",Parm:"",Count:"0","#,
            br#"Title:"App",Path:"shell:AppsFolder\Example.App_1!Entry",IcoPath:"",Parm:"",Count:"0","#,
            br#"Title:"Site",Path:"https://example.com/a?b=1",IcoPath:"",Parm:"",Count:"0","#,
            br#"Title:"Game",Path:"steam://run/730//%20%2F/",IcoPath:"",Parm:"",Count:"0","#,
        ];
        let chunks: Vec<String> = payloads
            .iter()
            .map(|payload| encode_rolan_chunk(payload))
            .collect();
        std::fs::write(
            &cfg_path,
            format!("[Data]\r\nTools={}\r\n", chunks.join(",")),
        )
        .unwrap();

        let data = parse_rolan_cfg(&cfg_path).unwrap();
        let entries = &data.categories[0].entries;
        assert_eq!(entries.len(), 4, "{:?}", data.warnings);
        assert!(
            matches!(&entries[0].target, Target::Program { path, .. } if path == r"C:\Tools\app.exe")
        );
        assert_eq!(
            entries[0].icon_source.as_deref(),
            Some(Path::new(r"C:\Tools\app.exe"))
        );
        assert!(
            matches!(&entries[1].target, Target::App { aumid } if aumid == "Example.App_1!Entry")
        );
        assert!(
            matches!(&entries[2].target, Target::Url { url } if url == "https://example.com/a?b=1")
        );
        assert!(
            matches!(&entries[3].target, Target::Url { url } if url == "steam://run/730//%20%2F/")
        );
    }

    #[test]
    fn unsupported_schemes_are_skipped_with_a_warning() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("Rolan.cfg");
        let payloads: [&[u8]; 2] = [
            br#"Title:"Blocked",Path:"file:///C:/game.exe",IcoPath:"",Parm:"",Count:"0","#,
            br#"Title:"Folder",Path:"%rp%\docs",IcoPath:"",Parm:"",Count:"0","#,
        ];
        let chunks: Vec<String> = payloads
            .iter()
            .map(|payload| encode_rolan_chunk(payload))
            .collect();
        std::fs::write(
            &cfg_path,
            format!("[Data]\r\nTools={}\r\n", chunks.join(",")),
        )
        .unwrap();

        let data = parse_rolan_cfg(&cfg_path).unwrap();
        assert_eq!(data.entry_count(), 1);
        assert_eq!(data.warnings.len(), 1);
        assert_eq!(
            data.categories[0].entries[0].target,
            Target::Folder {
                path: dir.path().join("docs").to_string_lossy().into_owned()
            }
        );
    }

    #[test]
    fn expands_placeholders_inside_arguments_but_keeps_quoting() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_path = dir.path().join("Rolan.cfg");
        let payload = br#"Title:"Args",Path:"%rp%\bin\app.exe",IcoPath:"",Parm:"--config %rp%\conf\a.ini",Count:"0","#;
        let chunk = encode_rolan_chunk(payload);
        std::fs::write(&cfg_path, format!("[Data]\r\nTools={chunk}\r\n")).unwrap();

        let data = parse_rolan_cfg(&cfg_path).unwrap();
        let expected = format!(r#"--config {}\conf\a.ini"#, dir.path().display());
        match &data.categories[0].entries[0].target {
            Target::Program { arguments, .. } => assert_eq!(arguments, &expected),
            other => panic!("expected program, got {other:?}"),
        }
    }
}
