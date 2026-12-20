use crate::model::{Error, Result, Target};
use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

#[inline]
pub fn is_clean_drive_absolute(value: &str) -> bool {
    let bytes = value.as_bytes();
    let len = bytes.len();
    if len < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return false;
    }
    if len == 3 {
        return true;
    }
    if bytes[len - 1] == b'\\' {
        return false;
    }
    let mut seg_start = 3;
    let mut i = 3;
    while i < len {
        let b = bytes[i];
        if b == b'/' {
            return false;
        }
        if b == b'\\' {
            let seg_len = i - seg_start;
            if seg_len == 0
                || (seg_len <= 2
                    && bytes[seg_start] == b'.'
                    && (seg_len == 1 || bytes[seg_start + 1] == b'.'))
            {
                return false;
            }
            seg_start = i + 1;
        }
        i += 1;
    }
    let tail_len = len - seg_start;
    !(tail_len <= 2 && bytes[seg_start] == b'.' && (tail_len == 1 || bytes[seg_start + 1] == b'.'))
}

pub fn normal_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{}", rest))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}
pub fn absolute(value: &str, base: &Path) -> PathBuf {
    if is_clean_drive_absolute(value) {
        return PathBuf::from(value);
    }
    absolute_normalized_base(value, &normal_path(base))
}

pub(crate) fn absolute_normalized_base(value: &str, base: &Path) -> PathBuf {
    if is_clean_drive_absolute(value) {
        return PathBuf::from(value);
    }
    let clean = normal_path(Path::new(value));
    let path = clean.as_path();
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    };
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            _ => out.push(part.as_os_str()),
        }
    }
    out
}
/// Tooltip 显示目标：网址、应用标识、系统功能与快捷键原样/语义显示，文件路径按数据库目录解析为绝对路径。
#[inline]
pub fn display_target<'a>(target: &'a Target, base: &Path) -> Cow<'a, str> {
    match target {
        Target::SystemAction { action } => Cow::Borrowed(action.label()),
        Target::Url { url } => Cow::Borrowed(url),
        Target::App { aumid } => Cow::Borrowed(aumid),
        Target::Keystroke { keys } => Cow::Borrowed(keys),
        Target::Program { path, .. }
        | Target::File { path }
        | Target::Folder { path }
        | Target::Shortcut { path, .. } => {
            if is_clean_drive_absolute(path) {
                Cow::Borrowed(path)
            } else {
                Cow::Owned(absolute(path, base).to_string_lossy().into_owned())
            }
        }
    }
}
/// Resolve portable protection rules once when applying settings. Input validation still
/// runs on the original spelling so a malformed rule cannot become valid by joining it.
pub fn resolve_protected_apps(settings: &mut crate::model::Settings, base: &Path) {
    for rule in &mut settings.protected_apps {
        *rule = absolute(rule, base).to_string_lossy().into_owned();
    }
}
pub fn convert(value: &str, base: &Path, relative: bool) -> Result<String> {
    if value.is_empty() {
        return Ok(String::new());
    }
    let target = absolute(value, base);
    if !relative {
        return Ok(target.to_string_lossy().into_owned());
    }
    let base = normal_path(base);
    let a: Vec<_> = base.components().collect();
    let b: Vec<_> = target.components().collect();
    let common = a
        .iter()
        .zip(&b)
        .take_while(|(a, b)| {
            a.as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
        })
        .count();
    if common == 0 {
        return Err(Error::Invalid(
            crate::i18n::t(
                "目标不在同一驱动器，保留绝对路径",
                "Target is on another drive; kept absolute path.",
            )
            .into(),
        ));
    }
    let up = a.len().saturating_sub(common);
    if up == 1 && common == b.len() {
        return Ok("..\\".into());
    }
    if up == 0 && common == b.len() {
        return Ok(".\\".into());
    }
    if up >= 2
        && (common <= 2 || up > 2)
        && matches!(b.as_slice(), [Component::Prefix(_), Component::RootDir, ..])
    {
        let mut out = PathBuf::from("\\");
        for part in &b[2..] {
            out.push(part.as_os_str());
        }
        return Ok(out.to_string_lossy().into_owned());
    }
    let mut out = if up == 0 {
        PathBuf::from(".")
    } else {
        PathBuf::new()
    };
    for _ in 0..up {
        out.push("..");
    }
    for part in &b[common..] {
        out.push(part.as_os_str());
    }
    Ok(out.to_string_lossy().into_owned())
}
pub fn convert_target(target: &Target, base: &Path, relative: bool) -> Result<Target> {
    let mut out = target.clone();
    match &mut out {
        Target::Program {
            path, working_dir, ..
        } => {
            *path = convert(path, base, relative)?;
            *working_dir = convert(working_dir, base, relative)?;
        }
        Target::File { path } | Target::Folder { path } | Target::Shortcut { path, .. } => {
            *path = convert(path, base, relative)?
        }
        _ => {
            return Err(Error::Invalid(
                crate::i18n::t("该类型没有文件路径", "This target type has no file path.").into(),
            ));
        }
    }
    Ok(out)
}
/// The target as the Shell should see it: path kinds resolved against the database directory,
/// Url and App passed through because they have no path to resolve. `convert_target(_, _, false)`
/// can only fail for those two kinds, so every caller that wanted "absolutise if there is a path"
/// used to spell this out with an `unwrap_or_else` that swallowed the error.
pub fn resolve_for_shell(target: &Target, base: &Path) -> Target {
    convert_target(target, base, false).unwrap_or_else(|_| target.clone())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clean_drive_fast_path_matches_absolute_path_normalization() {
        let base = Path::new(r"C:\Users\me\Raptim");
        for (value, expected_fast) in [
            (r"C:\", true),
            (r"C:\a", true),
            (r"C:\文档\测试.txt", true),
            (r"C:\a.b\c..d", true),
            (r"C:\a\", false),
            (r"C:/a", false),
            (r".\a", false),
            (r"..\a", false),
            (r"\a", false),
            (r"C:\a\.\b", false),
            (r"C:\a\..\b", false),
            (r"C:\a\.", false),
            (r"\\server\share\a", false),
            (r"\\?\C:\a", false),
            (r"C:\\a", false),
        ] {
            let fast = is_clean_drive_absolute(value);
            assert_eq!(fast, expected_fast, "{value:?}");
            assert_eq!(
                absolute(value, base),
                slow_absolute(value, base),
                "{value:?}"
            );
        }
    }

    fn slow_absolute(value: &str, base: &Path) -> PathBuf {
        let clean = normal_path(Path::new(value));
        let base = normal_path(base);
        let path = if clean.is_absolute() {
            clean
        } else {
            base.join(clean)
        };
        let mut output = PathBuf::new();
        for part in path.components() {
            match part {
                Component::CurDir => {}
                Component::ParentDir => {
                    output.pop();
                }
                _ => output.push(part.as_os_str()),
            }
        }
        output
    }

    #[test]
    fn display_target_borrows_passthrough_and_clean_absolute_values() {
        let base = Path::new(r"C:\data");
        for target in [
            Target::Url {
                url: "https://example.com/Path".into(),
            },
            Target::App {
                aumid: "Example.App_1!Entry".into(),
            },
            Target::File {
                path: r"C:\文档\app.exe".into(),
            },
        ] {
            let displayed = display_target(&target, base);
            assert!(matches!(displayed, Cow::Borrowed(_)));
        }
        let relative = Target::File {
            path: r".\app.exe".into(),
        };
        assert!(matches!(display_target(&relative, base), Cow::Owned(_)));
    }

    #[test]
    fn relative_conversion_roundtrips() {
        let base = Path::new(r"C:\Apps\Data");
        let parent = Target::Folder {
            path: r"C:\Apps".into(),
        };
        let relative = convert_target(&parent, base, true).unwrap();
        relative.validate().unwrap();
        assert_eq!(resolve_for_shell(&relative, base), parent);
        let cases = [
            (r"C:\Portable\Raptim", r"C:\Portable\Raptim", r".\"),
            (
                r"\\?\C:\Portable\Raptim",
                r"C:\Portable\Raptim\app.exe",
                r".\app.exe",
            ),
            (
                r"C:\Portable\Raptim",
                r"C:\Portable\Raptim\Tools\app.exe",
                r".\Tools\app.exe",
            ),
            (
                r"C:\Portable\Raptim",
                r"C:\Portable\Tools\app.exe",
                r"..\Tools\app.exe",
            ),
            (
                r"C:\Portable\Apps\Raptim",
                r"C:\Portable\Tools\app.exe",
                r"..\..\Tools\app.exe",
            ),
            (
                r"C:\Users\12046\Desktop\Raptim",
                r"C:\Program Files\Android\studio64.exe",
                r"\Program Files\Android\studio64.exe",
            ),
            (
                r"C:\Users\12046\Desktop\Codes\Raptim",
                r"C:\Users\12046\AppData\Local\app.exe",
                r"\Users\12046\AppData\Local\app.exe",
            ),
            (
                r"\\server\share\a\b\c",
                r"\\server\share\d\e.exe",
                r"\d\e.exe",
            ),
            (r"C:\a\b", r"C:\", r"\"),
            (r"\a\b\c", r"\tool.exe", r"..\..\..\tool.exe"),
        ];
        for (base, target, expected) in cases {
            let base = Path::new(base);
            let relative = convert(target, base, true).unwrap();
            assert_eq!(relative, expected, "{base:?} to {target:?}");
            assert_eq!(absolute(&relative, base), Path::new(target));
        }
    }
    #[test]
    fn absolute_resolves_root_relative_and_legacy_paths() {
        assert!(!Path::new(r"\foo").is_absolute());
        let base = Path::new(r"C:\Users\12046\Desktop\Raptim");
        for value in [
            r"\Program Files\Android\studio64.exe",
            r".\..\..\..\..\Program Files\Android\studio64.exe",
        ] {
            assert_eq!(
                absolute(value, base),
                Path::new(r"C:\Program Files\Android\studio64.exe")
            );
        }
        let unc_base = Path::new(r"\\server\share\a\b\c");
        for root in [r"\", r"\\", "/"] {
            assert_eq!(absolute(root, base), Path::new(r"C:\"));
            assert_eq!(absolute(root, unc_base), Path::new(r"\\server\share\"));
        }
    }
    #[test]
    fn conversion_handles_empty_paths_and_different_drives() {
        let base = Path::new("C:\\Portable\\Raptim");
        for relative in [false, true] {
            assert_eq!(convert("", base, relative).unwrap(), "");
        }
        assert_eq!(
            convert(r"\Tools\app.exe", base, false).unwrap(),
            r"C:\Tools\app.exe"
        );
        assert!(convert("D:\\app.exe", base, true).is_err());
        assert!(
            convert(
                r"\\server\other\app.exe",
                Path::new(r"\\server\share"),
                true
            )
            .is_err()
        );
    }
    #[test]
    fn shell_resolution_absolutises_paths_and_passes_the_rest_through() {
        let base = Path::new("C:\\Portable\\Raptim");
        for passthrough in [
            Target::Url {
                url: "https://example.com/A.png".into(),
            },
            Target::App {
                aumid: "Example.App_1.0!Entry".into(),
            },
        ] {
            assert_eq!(resolve_for_shell(&passthrough, base), passthrough);
        }
        assert_eq!(
            resolve_for_shell(
                &Target::Program {
                    path: ".\\Tools\\app.exe".into(),
                    arguments: "--flag".into(),
                    working_dir: ".\\Tools".into(),
                    elevated: false,
                    show: Default::default(),
                },
                base
            ),
            Target::Program {
                path: "C:\\Portable\\Raptim\\Tools\\app.exe".into(),
                arguments: "--flag".into(),
                working_dir: "C:\\Portable\\Raptim\\Tools".into(),
                elevated: false,
                show: Default::default(),
            }
        );
    }
    #[test]
    fn tooltip_targets_cover_six_kinds() {
        let base = Path::new("C:\\Portable\\Raptim");
        let cases = [
            (
                Target::Program {
                    path: ".\\Tools\\app.exe".into(),
                    arguments: String::new(),
                    working_dir: String::new(),
                    elevated: false,
                    show: Default::default(),
                },
                "C:\\Portable\\Raptim\\Tools\\app.exe",
            ),
            (
                Target::File {
                    path: "..\\Docs\\手册.pdf".into(),
                },
                "C:\\Portable\\Docs\\手册.pdf",
            ),
            (
                Target::Folder {
                    path: "Downloads".into(),
                },
                "C:\\Portable\\Raptim\\Downloads",
            ),
            (
                Target::Url {
                    url: "https://example.com/path?q=1".into(),
                },
                "https://example.com/path?q=1",
            ),
            (
                Target::Shortcut {
                    path: ".\\links\\tool.lnk".into(),
                    show: Default::default(),
                },
                "C:\\Portable\\Raptim\\links\\tool.lnk",
            ),
            (
                Target::App {
                    aumid: "Example.App_1.0!Entry".into(),
                },
                "Example.App_1.0!Entry",
            ),
        ];
        for (target, expected) in cases {
            let shown = display_target(&target, base);
            assert!(!shown.is_empty(), "名称与目标均不能为空");
            assert_eq!(shown, expected);
        }
    }
}
