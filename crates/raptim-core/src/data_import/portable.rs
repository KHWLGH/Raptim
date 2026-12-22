//! Helpers shared by every importer: text decoding, portable placeholder expansion and target
//! construction.
//!
//! Each supported launcher writes paths in its own portable dialect (`%rp%`/`%rr%` for Rolan,
//! `%mp%`/`%mr%` for Maye). [`PortableSource`] captures that dialect so importers only declare the
//! token names while the expansion and absolute-path normalization live here once.

use crate::{
    i18n,
    model::{Error, Result, ShowMode, Target, normalize_url},
    paths,
};
use std::path::{Component, Path, PathBuf};

/// Decodes raw bytes using the file-level encoding decision (UTF-8 when the file has a BOM or
/// every outer byte and decoded payload is valid UTF-8, otherwise Windows CP936 / GBK).
pub(super) fn decode_bytes(bytes: &[u8], use_utf8: bool) -> String {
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

pub(super) fn trim_ascii(mut bytes: &[u8]) -> &[u8] {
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

pub(super) fn swap_ascii_case(bytes: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .map(|&byte| match byte {
            b'a'..=b'z' => byte.to_ascii_uppercase(),
            b'A'..=b'Z' => byte.to_ascii_lowercase(),
            _ => byte,
        })
        .collect()
}

/// Resolves the folder that holds the importer's data file, so portable placeholders never depend
/// on the launcher's own working directory. `path` may itself be relative when it came from the
/// command line.
pub(super) fn data_dir(path: &Path) -> Option<PathBuf> {
    path.parent().map(|dir| {
        let cwd = std::env::current_dir().unwrap_or_default();
        paths::absolute(&dir.to_string_lossy(), &cwd)
    })
}

/// Returns the root of the drive/UNC share that `path` lives on (`D:\`, `\\server\share\`).
pub(super) fn drive_root(path: &Path) -> Option<PathBuf> {
    let mut parts = path.components();
    let prefix = match parts.next() {
        Some(Component::Prefix(prefix)) => prefix.as_os_str().to_string_lossy().into_owned(),
        _ => return None,
    };
    Some(match parts.next() {
        Some(Component::RootDir) => PathBuf::from(format!("{prefix}\\")),
        _ => PathBuf::from(prefix),
    })
}

/// True for opaque targets that already carry their own scheme (`shell:AppsFolder\…`,
/// `steam://…`) and must not be treated as a filesystem path. A Windows drive prefix such as
/// `C:\` is not a scheme.
fn has_uri_scheme(value: &str) -> bool {
    let Some((scheme, _rest)) = value.split_once(':') else {
        return false;
    };
    scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Strips one pair of surrounding double quotes, leaving inner quotes untouched so that
/// arguments such as `/run "C:\Tools\x.exe"` survive.
pub(super) fn unquote_matched(value: &str) -> &str {
    let trimmed = value.trim();
    if let Some(inner) = trimmed.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        inner
    } else {
        trimmed
    }
}

/// Returns `true` for a single bare filename with no directory separator or leading dot
/// (for example `notepad.exe`, `cmd.exe`, or `shell32.dll`).
fn is_bare_single_filename(value: &str) -> bool {
    !value.is_empty()
        && !Path::new(value).is_absolute()
        && !value.contains('\\')
        && !value.contains('/')
        && !value.starts_with('.')
}

/// Expands a launcher's portable placeholders and `%VAR%` environment variables without altering
/// quotes, URI schemes, or path shape. `program_names` resolve to `program_dir` (the folder
/// holding the data file), `root_names` to the root of the drive/UNC share that folder lives on.
/// The flag reports whether a token could not be resolved at all.
fn expand_portable_vars(
    raw: &str,
    program_dir: Option<&Path>,
    program_names: &[&str],
    root_names: &[&str],
) -> (String, bool) {
    let trimmed = raw.trim();
    let mut out = String::with_capacity(trimmed.len());
    let mut rest = trimmed;
    let mut unresolved = false;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let name = &after[..end];
            let next_rest = &after[end + 1..];
            if name.is_empty()
                || name.contains(['\\', '/'])
                || name.chars().any(char::is_whitespace)
            {
                out.push('%');
                rest = after;
                continue;
            }
            // The launcher's own portable placeholders win over same-named environment variables.
            let placeholder = if program_names
                .iter()
                .any(|known| name.eq_ignore_ascii_case(known))
            {
                program_dir.map(Path::to_path_buf)
            } else if root_names
                .iter()
                .any(|known| name.eq_ignore_ascii_case(known))
            {
                program_dir.and_then(drive_root)
            } else {
                None
            };
            if let Some(dir) = placeholder {
                push_placeholder(&mut out, &dir, next_rest);
                rest = next_rest;
            } else if let Some(val) = std::env::var_os(name) {
                out.push_str(&val.to_string_lossy());
                rest = next_rest;
            } else if name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            {
                if out.is_empty()
                    || program_names
                        .iter()
                        .chain(root_names.iter())
                        .any(|known| name.eq_ignore_ascii_case(known))
                {
                    unresolved = true;
                }
                out.push('%');
                out.push_str(name);
                out.push('%');
                rest = next_rest;
            } else {
                out.push('%');
                rest = after;
            }
        } else {
            out.push('%');
            rest = after;
        }
    }
    out.push_str(rest);
    (out, unresolved)
}

/// Expands portable placeholders/environment variables and rewrites the result to a clean
/// absolute path resolved against `program_dir`, so imported items never depend on the launcher's
/// own working directory. Values with an unresolvable `%token%` or nonexistent bare single
/// filenames (`notepad.exe`, `cmd.exe`) are left untouched instead of being turned into bogus
/// paths.
fn expand_portable_path(
    raw: &str,
    program_dir: Option<&Path>,
    program_names: &[&str],
    root_names: &[&str],
) -> String {
    let trimmed = unquote_matched(raw);
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.is_empty()
        || lower.starts_with("http://")
        || lower.starts_with("https://")
        || has_uri_scheme(trimmed)
    {
        return trimmed.to_string();
    }
    let (expanded, unresolved) =
        expand_portable_vars(trimmed, program_dir, program_names, root_names);
    if expanded.is_empty() || unresolved || has_uri_scheme(&expanded) {
        return expanded;
    }
    let trailing_sep = expanded.ends_with('\\') || expanded.ends_with('/');
    let mut normalized = if let Some(dir) = program_dir {
        if is_bare_single_filename(&expanded) {
            let candidate = dir.join(&expanded);
            return if candidate.exists() {
                paths::absolute(&expanded, dir)
                    .to_string_lossy()
                    .into_owned()
            } else {
                expanded
            };
        }
        paths::absolute(&expanded, dir)
            .to_string_lossy()
            .into_owned()
    } else {
        paths::normal_path(Path::new(&expanded))
            .to_string_lossy()
            .into_owned()
    };
    if trailing_sep && !normalized.ends_with('\\') && !normalized.ends_with('/') {
        normalized.push('\\');
    }
    normalized
}

/// Portable-placeholder dialect of one supported launcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PortableSource {
    /// Rolan 1.x: `%rp%` (legacy `%rolan%`) is the config folder, `%rr%` the drive root.
    Rolan,
    /// Maye / Maye Lite: `%mp%` is the program folder, `%mr%` the drive root.
    Maye,
}

impl PortableSource {
    fn program_names(self) -> &'static [&'static str] {
        match self {
            Self::Rolan => &["rp", "rolan"],
            Self::Maye => &["mp"],
        }
    }

    fn root_names(self) -> &'static [&'static str] {
        match self {
            Self::Rolan => &["rr"],
            Self::Maye => &["mr"],
        }
    }

    /// Expands placeholders without changing the path shape (used for argument strings).
    pub(super) fn vars(self, raw: &str, dir: Option<&Path>) -> String {
        expand_portable_vars(raw, dir, self.program_names(), self.root_names()).0
    }

    /// Expands placeholders and normalizes the result to an absolute path.
    pub(super) fn path(self, raw: &str, dir: Option<&Path>) -> String {
        expand_portable_path(raw, dir, self.program_names(), self.root_names())
    }
}

/// Appends a placeholder value without doubling the separator the template supplies immediately
/// after it (`%rr%\tool.exe` → `D:\tool.exe`, `%rp%/bin` → `D:\Apps/bin`).
fn push_placeholder(out: &mut String, dir: &Path, next_rest: &str) {
    let text = dir.to_string_lossy();
    let ends_with_sep = text.ends_with('\\') || text.ends_with('/');
    // Only drop the placeholder's own trailing separator when the template immediately follows it
    // with one; a bare `%rr%` must stay `D:\` rather than collapse into drive-relative `D:`.
    let template_has_sep = next_rest.starts_with('\\') || next_rest.starts_with('/');
    if ends_with_sep && template_has_sep {
        out.push_str(text.trim_end_matches(['\\', '/']));
    } else {
        out.push_str(&text);
    }
}

/// Strips trailing `,N` / `,-N` Windows icon resource index suffixes from a path.
fn strip_icon_index(trimmed: &str) -> &str {
    if let Some((path_part, idx_part)) = trimmed.rsplit_once(',') {
        let idx = idx_part.trim();
        let is_index = !idx.is_empty()
            && idx
                .strip_prefix('-')
                .unwrap_or(idx)
                .chars()
                .all(|c| c.is_ascii_digit());
        if is_index && !path_part.trim().is_empty() {
            return unquote_matched(path_part);
        }
    }
    trimmed
}

/// Expands variables in an icon path and strips trailing `,N` / `,-N` icon resource index suffixes.
/// Remote (`http(s)` / data-URI) icons and nonexistent bare filenames (`shell32.dll,21`) are
/// dropped because icon backfill stays offline and should not target missing launcher-local files.
pub(super) fn normalize_icon_source(
    raw: &str,
    dir: Option<&Path>,
    source: PortableSource,
) -> Option<PathBuf> {
    let trimmed = unquote_matched(raw);
    if trimmed.is_empty() || has_uri_scheme(trimmed) {
        return None;
    }
    let stripped = strip_icon_index(trimmed);
    let expanded = source.path(stripped, dir);
    let cleaned = unquote_matched(&expanded);
    if cleaned.is_empty() || has_uri_scheme(cleaned) || is_bare_single_filename(cleaned) {
        return None;
    }
    Some(PathBuf::from(cleaned))
}

/// Parses `shell:AppsFolder\Package_1.0_x64!App` (case-insensitive) into the AUMID Raptim activates.
fn app_aumid(raw: &str) -> Option<&str> {
    let (scheme, rest) = raw.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("shell") {
        return None;
    }
    let prefix = b"AppsFolder";
    let bytes = rest.as_bytes();
    if bytes.len() <= prefix.len() + 1
        || !bytes[..prefix.len()].eq_ignore_ascii_case(prefix)
        || !matches!(bytes[prefix.len()], b'\\' | b'/')
    {
        return None;
    }
    let aumid = rest[prefix.len() + 1..].trim();
    aumid.contains('!').then_some(aumid)
}

/// Entry display name, falling back to the target's file stem when the source name is empty.
pub(super) fn entry_name(raw: &str, target: &Target) -> String {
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

/// Rejects source files above [`MAX_IMPORT_BYTES`](super::MAX_IMPORT_BYTES) before they are read
/// into memory.
pub(super) fn check_import_size(len: u64, limit: u64) -> Result<()> {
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

/// Builds a Raptim [`Target`] from a launcher item's already-expanded path, arguments, working
/// directory and elevation flag.
pub(super) fn portable_target(
    path: &str,
    parm: &str,
    work_dir: &str,
    elevated: bool,
) -> Result<Target> {
    let raw = unquote_matched(path);
    if raw.is_empty() {
        return Err(Error::Invalid(
            i18n::t("项目缺少路径", "Item has no path").into(),
        ));
    }
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let url = normalize_url(raw)
            .ok_or_else(|| Error::Invalid(i18n::t("网址格式无效", "Invalid URL").into()))?;
        return Ok(Target::Url { url });
    }
    if let Some(aumid) = app_aumid(raw) {
        return Ok(Target::App {
            aumid: aumid.to_string(),
        });
    }
    if has_uri_scheme(raw) {
        return Err(Error::Invalid(
            i18n::t(
                "不支持的链接协议，已跳过",
                "Unsupported link scheme; item skipped",
            )
            .into(),
        ));
    }
    let path_buf = Path::new(raw);
    let explicit_dir = raw.ends_with('\\') || raw.ends_with('/');
    let meta = std::fs::metadata(path_buf);
    if explicit_dir || meta.as_ref().is_ok_and(|m| m.is_dir()) {
        return Ok(Target::Folder {
            path: paths::absolute_normalized_base(raw, Path::new(""))
                .to_string_lossy()
                .into_owned(),
        });
    }
    let extension = path_buf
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
            working_dir: work_dir.trim().to_string(),
            elevated,
            show: ShowMode::default(),
        });
    }
    if extension == "lnk" || extension == "url" {
        return Ok(Target::Shortcut {
            path: raw.to_string(),
            show: ShowMode::default(),
        });
    }
    let is_dir = match meta {
        Ok(meta) => meta.is_dir(),
        Err(_) => path_buf
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| !name.contains('.')),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_expansion_without_dir_keeps_placeholders() {
        assert_eq!(
            PortableSource::Rolan.vars("%rp%\\bin\\a.exe", None),
            r"%rp%\bin\a.exe"
        );
        assert_eq!(
            PortableSource::Rolan.vars("%rr%\\a.exe", None),
            r"%rr%\a.exe"
        );
        assert_eq!(
            PortableSource::Maye.vars("%mp%\\bin\\a.exe", None),
            r"%mp%\bin\a.exe"
        );
        assert_eq!(
            PortableSource::Maye.vars("%mr%\\a.exe", None),
            r"%mr%\a.exe"
        );
        let dir = Path::new(r"D:\Apps");
        assert_eq!(
            PortableSource::Rolan.vars("%rp%\\bin\\a.exe", Some(dir)),
            r"D:\Apps\bin\a.exe"
        );
        // Separator deduplication checks what FOLLOWS the placeholder, including in `vars()`.
        assert_eq!(
            PortableSource::Rolan.vars("%rr%\\tool.exe", Some(dir)),
            r"D:\tool.exe"
        );
        assert_eq!(
            PortableSource::Rolan.vars("--file %rr%\\tool.exe", Some(dir)),
            r"--file D:\tool.exe"
        );
        assert_eq!(PortableSource::Rolan.vars("%rr%", Some(dir)), r"D:\");
        assert_eq!(
            PortableSource::Rolan.vars("--cfg %rp%\\a.ini", Some(Path::new(r"D:\"))),
            r"--cfg D:\a.ini"
        );
        // Argument expansion preserves quotes and expands placeholders even after URI-like prefixes.
        assert_eq!(
            PortableSource::Rolan.vars(r#""--foo" "--bar""#, Some(dir)),
            r#""--foo" "--bar""#
        );
        assert_eq!(
            PortableSource::Rolan.vars(r#""%rp%\my dir\a.ini""#, Some(dir)),
            r#""D:\Apps\my dir\a.ini""#
        );
        assert_eq!(
            PortableSource::Rolan.vars(r"profile:work %rp%\a.ini", Some(dir)),
            r"profile:work D:\Apps\a.ini"
        );
        assert_eq!(
            PortableSource::Rolan.path("%rr%\\a.exe", Some(dir)),
            r"D:\a.exe"
        );
        assert_eq!(
            PortableSource::Rolan.path("%Rr%\\a.exe", Some(dir)),
            r"D:\a.exe"
        );
        assert_eq!(PortableSource::Rolan.path("%rr%", Some(dir)), r"D:\");
        assert_eq!(
            PortableSource::Rolan.path("bin\\a.exe", Some(dir)),
            r"D:\Apps\bin\a.exe"
        );
        // Nonexistent bare single filenames stay literal instead of becoming broken launcher paths.
        assert_eq!(
            PortableSource::Rolan.path("notepad.exe", Some(dir)),
            "notepad.exe"
        );
        let temp = tempfile::tempdir().unwrap();
        let local_exe = temp.path().join("portable.exe");
        std::fs::write(&local_exe, b"").unwrap();
        assert_eq!(
            PathBuf::from(PortableSource::Rolan.path("portable.exe", Some(temp.path()))),
            local_exe
        );
        assert_eq!(
            PortableSource::Maye.path("%mp%\\bin\\a.exe", Some(dir)),
            r"D:\Apps\bin\a.exe"
        );
        assert_eq!(
            PortableSource::Maye.path("%Mr%\\a.exe", Some(dir)),
            r"D:\a.exe"
        );
        // Each launcher's placeholders stay literal for the other.
        assert_eq!(
            PortableSource::Maye.path("%rp%\\a.exe", Some(dir)),
            r"%rp%\a.exe"
        );
        assert_eq!(
            PortableSource::Rolan.path("%mp%\\a.exe", Some(dir)),
            r"%mp%\a.exe"
        );
        assert!(has_uri_scheme("steam://run/1"));
        assert!(has_uri_scheme(r"shell:AppsFolder\App"));
        assert!(!has_uri_scheme(r"D:\a.exe"));
        assert!(!has_uri_scheme(r".\a.exe"));
    }

    #[test]
    fn portable_targets_classify_schemes_urls_and_paths() {
        assert!(matches!(
            portable_target("C:\\Tools\\app.exe", "", "", false),
            Ok(Target::Program { .. })
        ));
        assert!(matches!(
            portable_target("shell:AppsFolder\\Example.App_1!Entry", "", "", false),
            Ok(Target::App { aumid }) if aumid == "Example.App_1!Entry"
        ));
        assert!(matches!(
            portable_target("shell:appsfolder/Example.App_2!Main", "", "", false),
            Ok(Target::App { aumid }) if aumid == "Example.App_2!Main"
        ));
        assert!(matches!(
            portable_target("https://example.com/a?b=1", "", "", false),
            Ok(Target::Url { url }) if url == "https://example.com/a?b=1"
        ));
        assert!(portable_target("myapp://open?id=1", "", "", false).is_err());
        assert!(portable_target("", "", "", false).is_err());
        // Non-ASCII shell URI must not panic on byte index 10.
        assert_eq!(app_aumid("shell:My文档夹a"), None);
        assert_eq!(app_aumid("shell:aaaaaaaaaéx"), None);
        // Custom URI ending in executable extension must still be rejected as unsupported scheme.
        assert!(portable_target("steam://run/game.exe", "", "", false).is_err());
        // Trailing slash marks offline dotted directory as Folder and normalizes stored path.
        assert!(matches!(
            portable_target(r"E:\Archive\v1.2\", "", "", false),
            Ok(Target::Folder { path }) if path == r"E:\Archive\v1.2"
        ));
        assert!(matches!(
            portable_target(r"D:\Sites\example.com\", "", "", false),
            Ok(Target::Folder { path }) if path == r"D:\Sites\example.com"
        ));
        // Existing directory ending with `.com` is classified as Folder, not Program.
        let temp = tempfile::tempdir().unwrap();
        let com_dir = temp.path().join("example.com");
        std::fs::create_dir(&com_dir).unwrap();
        assert!(matches!(
            portable_target(&com_dir.to_string_lossy(), "", "", false),
            Ok(Target::Folder { .. })
        ));
        // Literal `%` in args/paths must not swallow later placeholders or drop relative paths.
        let dir = Path::new(r"D:\Rolan");
        assert_eq!(
            PortableSource::Rolan.vars(
                "--url https://example.com/my%20doc --cfg %rp%\\a.ini",
                Some(dir)
            ),
            r"--url https://example.com/my%20doc --cfg D:\Rolan\a.ini"
        );
        assert_eq!(
            PortableSource::Rolan.vars("--fmt %Y-%m-%d %rp%\\out.log", Some(dir)),
            r"--fmt %Y-%m-%d D:\Rolan\out.log"
        );
        assert_eq!(
            PortableSource::Rolan.path(r"docs\50% to 100%\report.pdf", Some(dir)),
            r"D:\Rolan\docs\50% to 100%\report.pdf"
        );
        assert_eq!(
            PortableSource::Rolan.path(r"docs\file%20name%201.pdf", Some(dir)),
            r"D:\Rolan\docs\file%20name%201.pdf"
        );
        assert_eq!(
            PortableSource::Rolan.path(r"%rp%\Raptim-0.3.3\", Some(dir)),
            r"D:\Rolan\Raptim-0.3.3\"
        );
    }

    #[test]
    fn icon_sources_strip_indexes_and_drop_remote_urls() {
        let dir = Path::new(r"D:\Apps");
        assert_eq!(
            normalize_icon_source(
                "%rp%\\icons\\shell32.dll,21",
                Some(dir),
                PortableSource::Rolan
            )
            .as_deref(),
            Some(Path::new(r"D:\Apps\icons\shell32.dll"))
        );
        assert_eq!(
            normalize_icon_source("https://example.com/a.png", Some(dir), PortableSource::Maye),
            None
        );
        assert_eq!(
            normalize_icon_source("", Some(dir), PortableSource::Maye),
            None
        );
        assert_eq!(
            normalize_icon_source("shell32.dll,21", Some(dir), PortableSource::Rolan),
            None
        );
    }
}
