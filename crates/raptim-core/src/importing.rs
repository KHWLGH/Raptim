//! File classification runs off the event loop. Dropping never executes a target.
use crate::model::{Entry, Error, Result, ShowMode, Target, normalize_url};
use std::path::{Path, PathBuf};

pub const MAX_LINKED_FOLDER_ITEMS: usize = 500;

#[derive(Clone, Debug)]
pub struct ScannedFolder {
    pub entries: Vec<Entry>,
    pub truncated: bool,
}

fn is_skipped_linked_item(file_name: &str, metadata: &std::fs::Metadata) -> bool {
    let lower = file_name.to_ascii_lowercase();
    if matches!(lower.as_str(), "desktop.ini" | "thumbs.db" | ".ds_store")
        || lower.starts_with("~$")
    {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
        if metadata.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0 {
            return true;
        }
    }
    #[cfg(not(windows))]
    let _ = metadata;
    false
}

/// Scans direct children (folders, files, shortcuts, apps) of a linked folder without executing
/// anything or extracting icons synchronously. Shortcuts keep their own `.lnk`/`.url` path so
/// differential sync tracks disk additions/removals 1:1 without `dup_key` clashes.
pub fn scan_linked_folder(
    dir: &Path,
    collection_id: i64,
    relative_base: Option<&Path>,
) -> Result<ScannedFolder> {
    let reader = std::fs::read_dir(dir)?;
    let mut items: Vec<(bool, String, Entry)> = Vec::new();
    for entry in reader {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        let Some(file_name_os) = path.file_name() else {
            continue;
        };
        let file_name = file_name_os.to_string_lossy();
        if is_skipped_linked_item(&file_name, &metadata) {
            continue;
        }
        let Some(value) = path.to_str() else {
            continue;
        };
        let is_dir = metadata.is_dir();
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut target = if is_dir {
            Target::Folder {
                path: value.to_string(),
            }
        } else {
            match extension.as_str() {
                "exe" | "bat" | "cmd" | "msi" | "com" => Target::Program {
                    path: value.to_string(),
                    arguments: String::new(),
                    working_dir: String::new(),
                    elevated: false,
                    show: ShowMode::default(),
                },
                "lnk" | "url" => Target::Shortcut {
                    path: value.to_string(),
                    show: ShowMode::default(),
                },
                _ => Target::File {
                    path: value.to_string(),
                },
            }
        };
        if let Some(base) = relative_base
            && let Ok(converted) = crate::paths::convert_target(&target, base, true)
        {
            target = converted;
        }
        let strip_ext = !is_dir
            && matches!(
                extension.as_str(),
                "lnk" | "url" | "exe" | "bat" | "cmd" | "msi" | "com"
            );
        let raw_name = if strip_ext {
            path.file_stem()
                .filter(|stem| !stem.is_empty())
                .unwrap_or(file_name_os)
                .to_string_lossy()
        } else {
            file_name
        };
        let name: String = raw_name.chars().take(200).collect();
        let model_entry = Entry {
            icon: Vec::new(),
            id: 0,
            collection_id,
            name: name.clone(),
            target,
            aliases: String::new(),
            notes: String::new(),
            position: 0,
        };
        if model_entry.validate().is_err() {
            continue;
        }
        items.push((is_dir, name.to_lowercase(), model_entry));
    }
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_unstable_by(|&a, &b| {
        items[b]
            .0
            .cmp(&items[a].0)
            .then_with(|| items[a].1.cmp(&items[b].1))
            .then_with(|| items[a].2.target.value().cmp(items[b].2.target.value()))
            .then_with(|| a.cmp(&b))
    });
    let truncated = order.len() > MAX_LINKED_FOLDER_ITEMS;
    order.truncate(MAX_LINKED_FOLDER_ITEMS);
    let mut slots: Vec<Option<Entry>> =
        items.into_iter().map(|(_, _, entry)| Some(entry)).collect();
    Ok(ScannedFolder {
        entries: order.into_iter().filter_map(|i| slots[i].take()).collect(),
        truncated,
    })
}

pub fn file_entries(paths: Vec<(PathBuf, i64)>) -> Result<Vec<Entry>> {
    if paths.len() > 500 {
        return Err(Error::Invalid(
            crate::i18n::t(
                "每次最多添加 500 项",
                "You can add at most 500 items at once.",
            )
            .into(),
        ));
    }
    paths
        .into_iter()
        .map(|(path, collection_id)| {
            let metadata = std::fs::metadata(&path).map_err(|e| {
                Error::Invalid(format!(
                    "{}{}：{e}",
                    crate::i18n::t("无法读取 ", "Cannot read "),
                    path.display()
                ))
            })?;
            let value = path
                .to_str()
                .ok_or_else(|| {
                    Error::Invalid(
                        crate::i18n::t(
                            "路径包含无法表示的字符",
                            "Path contains unsupported characters.",
                        )
                        .into(),
                    )
                })?
                .to_string();
            let extension = path
                .extension()
                .and_then(|x| x.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let target = if metadata.is_dir() {
                Target::Folder { path: value }
            } else {
                match extension.as_str() {
                    "exe" | "bat" | "cmd" | "msi" | "com" => Target::Program {
                        path: value,
                        arguments: String::new(),
                        working_dir: String::new(),
                        elevated: false,
                        show: ShowMode::default(),
                    },
                    "url" => match crate::platform::resolve_url_file(&path) {
                        Some(url) => Target::Url { url },
                        None => Target::Shortcut {
                            path: value,
                            show: ShowMode::default(),
                        },
                    },
                    "lnk" => crate::platform::resolve_lnk_file(&path).unwrap_or(Target::Shortcut {
                        path: value,
                        show: ShowMode::default(),
                    }),
                    _ => Target::File { path: value },
                }
            };
            let name = if metadata.is_dir() {
                path.file_name()
            } else {
                path.file_stem()
            }
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .chars()
            .take(200)
            .collect();
            let entry = Entry {
                icon: crate::platform::shell_icon(&path),
                id: 0,
                collection_id,
                name,
                target,
                aliases: String::new(),
                notes: String::new(),
                position: 0,
            };
            entry.validate()?;
            Ok(entry)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classifies_without_executing_and_preserves_shortcuts() {
        let dir = tempfile::tempdir().unwrap();
        let mut paths = vec![(dir.path().to_path_buf(), 7)];
        for name in ["程序.EXE", "link.lnk", "web.url", "notes.txt"] {
            let path = dir.path().join(name);
            std::fs::write(&path, b"not executable").unwrap();
            paths.push((path, 7));
        }
        let entries = file_entries(paths).unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|e| e.target.kind_index())
                .collect::<Vec<_>>(),
            [2, 0, 4, 4, 1]
        );
        assert!(entries.iter().all(|e| e.collection_id == 7));
        assert!(file_entries(vec![(dir.path().join("missing"), 7)]).is_err());

        let resolved_url = dir.path().join("bookmark.url");
        std::fs::write(
            &resolved_url,
            "[InternetShortcut]\r\nURL=https://example.com\r\n",
        )
        .unwrap();
        let resolved_lnk = crate::platform::create_shortcut_in(
            dir.path(),
            "工具",
            &Target::Program {
                path: "C:\\Windows\\System32\\notepad.exe".into(),
                arguments: "--help".into(),
                working_dir: "C:\\Windows".into(),
                elevated: false,
                show: ShowMode::Normal,
            },
        )
        .unwrap();
        let resolved = file_entries(vec![(resolved_url, 7), (resolved_lnk, 7)]).unwrap();
        assert_eq!(resolved[0].target.kind_index(), 3);
        assert_eq!(resolved[0].target.value(), "https://example.com");
        assert_eq!(resolved[1].target.kind_index(), 0);
        assert_eq!(
            resolved[1].target.value(),
            "C:\\Windows\\System32\\notepad.exe"
        );
    }

    #[test]
    fn scan_linked_folder_loads_subfolders_files_and_preserves_shortcuts_skipping_noise() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("Projects");
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(dir.path().join("app.exe"), b"stub").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"hello").unwrap();
        std::fs::write(dir.path().join("desktop.ini"), b"[.ShellClassInfo]").unwrap();
        std::fs::write(dir.path().join("~$temp.docx"), b"lock").unwrap();
        let lnk = crate::platform::create_shortcut_in(
            dir.path(),
            "Notepad Link",
            &Target::Program {
                path: r"C:\Windows\System32\notepad.exe".into(),
                arguments: String::new(),
                working_dir: String::new(),
                elevated: false,
                show: ShowMode::Normal,
            },
        )
        .unwrap();

        let scanned = scan_linked_folder(dir.path(), 9, None).unwrap();
        assert!(!scanned.truncated);
        let summary: Vec<(String, i32)> = scanned
            .entries
            .iter()
            .map(|e| (e.name.clone(), e.target.kind_index()))
            .collect();
        // Folders come first, then files/programs/shortcuts alphabetically; noise skipped.
        assert_eq!(
            summary,
            vec![
                ("Projects".into(), 2),
                ("app".into(), 0),
                ("Notepad Link".into(), 4),
                ("notes.txt".into(), 1),
            ]
        );
        // Shortcuts keep their own `.lnk` path rather than resolving to notepad.exe.
        let lnk_entry = scanned
            .entries
            .iter()
            .find(|e| e.name == "Notepad Link")
            .unwrap();
        assert_eq!(
            lnk_entry.target.value().to_lowercase(),
            lnk.to_string_lossy().to_lowercase()
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExternalDrop {
    Files(Vec<PathBuf>),
    Text(String),
    BrowserUrl { url: String, title: String },
}

pub fn browser_url_entry(url: &str, title: &str, collection_id: i64) -> Result<Entry> {
    if url.len() > 1024 * 1024 || title.len() > 1024 * 1024 {
        return Err(Error::Invalid(
            crate::i18n::t("拖入文本过长", "Dropped text is too large.").into(),
        ));
    }
    let Some(normalized) = normalize_url(url) else {
        return Err(Error::Invalid(
            crate::i18n::t(
                "请拖入网址，可省略 https:// 直接写 example.com",
                "Drop a URL (you can omit https://, e.g. example.com).",
            )
            .into(),
        ));
    };
    let target = Target::Url { url: normalized };
    target.validate()?;
    let cleaned_title: String = title.chars().filter(|c| !c.is_control()).collect();
    let trimmed_title = cleaned_title.trim();
    let name: String = if trimmed_title.is_empty() {
        target.value().chars().take(200).collect()
    } else {
        trimmed_title.chars().take(200).collect()
    };
    let entry = Entry {
        id: 0,
        collection_id,
        target,
        name,
        aliases: String::new(),
        notes: String::new(),
        icon: vec![],
        position: 0,
    };
    entry.validate()?;
    Ok(entry)
}

pub fn url_entries(text: &str, collection_id: i64) -> Result<Vec<Entry>> {
    if text.len() > 1024 * 1024 {
        return Err(Error::Invalid(
            crate::i18n::t("拖入文本过长", "Dropped text is too large.").into(),
        ));
    }
    let lines: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
        .collect();
    let mut entries = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        // A dragged selection is "address\npage title", and the address may leave the scheme out.
        let Some(url) = normalize_url(line) else {
            continue;
        };
        let target = Target::Url { url };
        target.validate()?;
        let title = lines.get(i + 1).filter(|s| normalize_url(s).is_none());
        let cleaned_title: String = title
            .map(|t| t.chars().filter(|c| !c.is_control()).take(200).collect())
            .unwrap_or_default();
        let name: String = if cleaned_title.trim().is_empty() {
            line.chars().take(200).collect()
        } else {
            cleaned_title
        };
        let entry = Entry {
            id: 0,
            collection_id,
            target,
            name,
            aliases: String::new(),
            notes: String::new(),
            icon: vec![],
            position: 0,
        };
        entry.validate()?;
        entries.push(entry);
    }
    if entries.is_empty() {
        return Err(Error::Invalid(
            crate::i18n::t(
                "请拖入网址，可省略 https:// 直接写 example.com",
                "Drop a URL (you can omit https://, e.g. example.com).",
            )
            .into(),
        ));
    }
    if entries.len() > 500 {
        return Err(Error::Invalid(
            crate::i18n::t(
                "每次最多添加 500 项",
                "You can add at most 500 items at once.",
            )
            .into(),
        ));
    }
    Ok(entries)
}

#[cfg(test)]
mod url_tests {
    use super::*;
    #[test]
    fn browser_url_title_uri_lists_and_invalid_text() {
        let items = url_entries("https://example.com/路径\n网页标题", 2).unwrap();
        assert_eq!(items[0].name, "网页标题");
        assert_eq!(items[0].collection_id, 2);
        let bare = url_entries("example.com/路径\n网页标题", 2).unwrap();
        assert_eq!(
            bare[0].target.value(),
            "https://example.com/路径",
            "the scheme a browser tab leaves out is filled in"
        );
        assert_eq!(bare[0].name, "网页标题");
        assert_eq!(
            url_entries("www.example.com\nwww.example.com", 2)
                .unwrap()
                .len(),
            2,
            "two addresses are two items, not an address and its title"
        );
        assert_eq!(
            url_entries(
                "#comment\r\nhttps://example.com/a\r\nhttps://example.com/b",
                3
            )
            .unwrap()
            .len(),
            2
        );
        for invalid in [
            "javascript:alert(1)",
            "some text",
            "https://",
            "file:///c:/test",
        ] {
            assert!(url_entries(invalid, 2).is_err());
        }
    }

    #[test]
    fn browser_url_entry_preserves_dotted_and_hash_prefixed_titles() {
        for (url, title, expected_url, expected_name) in [
            (
                "https://nodejs.org/en",
                "Node.js",
                "https://nodejs.org/en",
                "Node.js",
            ),
            (
                "https://vuejs.org",
                "  Vue.js\r\n",
                "https://vuejs.org",
                "Vue.js",
            ),
            (
                "https://github.com/org/repo/blob/main/README.md",
                "README.md",
                "https://github.com/org/repo/blob/main/README.md",
                "README.md",
            ),
            (
                "https://github.com/org/repo/issues/42",
                "#42 Fix crash",
                "https://github.com/org/repo/issues/42",
                "#42 Fix crash",
            ),
            (
                "example.com/docs",
                "   \t\r\n",
                "https://example.com/docs",
                "https://example.com/docs",
            ),
        ] {
            let entry = browser_url_entry(url, title, 5).unwrap();
            assert_eq!(entry.collection_id, 5);
            assert_eq!(entry.target.value(), expected_url);
            assert_eq!(entry.name, expected_name);
        }
        for invalid in [
            "javascript:alert(1)",
            "https://example.com/?q=\"bad",
            "not a url",
        ] {
            assert!(browser_url_entry(invalid, "Node.js", 5).is_err());
        }
    }
}
