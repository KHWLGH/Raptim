//! Release-visible failure record. `metrics.rs` is the automated-test oracle and stays numeric,
//! so human-diagnosable text belongs here. Release builds attach no console, which makes the
//! `eprintln!` path invisible without this file.
use std::{
    borrow::Cow,
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    sync::{OnceLock, atomic::AtomicBool},
};

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
static RULES_BEFORE_ATTACH: OnceLock<Vec<(String, &'static str)>> = OnceLock::new();
static RULES_AFTER_ATTACH: OnceLock<Vec<(String, &'static str)>> = OnceLock::new();
static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());
static PROTECTION_LOG: AtomicBool = AtomicBool::new(false);
const CSV_HEADER: &[u8] = b"elapsed,kind,source,protection,detail\n";
const LIMIT: u64 = 512 * 1024;

/// Called once the data directory is resolved; records before this are only reportable in a dialog.
pub fn attach(data_dir: &Path) {
    let _ = DATA_DIR.set(data_dir.to_path_buf());
}

fn truncate_log_bytes(all: &[u8]) -> &[u8] {
    let half = all.len() / 2;
    let cut = all[half..]
        .iter()
        .position(|&b| b == b'\n')
        .map(|offset| half + offset + 1)
        .or_else(|| {
            all[..half]
                .iter()
                .rposition(|&b| b == b'\n')
                .map(|pos| pos + 1)
        })
        .unwrap_or_else(|| {
            let mut idx = half;
            while idx < all.len() && (all[idx] & 0b1100_0000) == 0b1000_0000 {
                idx += 1;
            }
            idx
        });
    &all[cut.min(all.len())..]
}

fn append(name: &str, text: &str) {
    let Some(dir) = DATA_DIR.get() else {
        return;
    };
    let path = dir.join(name);
    let Ok(_guard) = WRITES.lock() else { return };
    if std::fs::metadata(&path)
        .map(|m| m.len() > LIMIT)
        .unwrap_or(false)
        && let Ok(all) = std::fs::read(&path)
    {
        let tail = truncate_log_bytes(&all);
        if name == "protection-log.csv" {
            let _ = std::fs::write(&path, [CSV_HEADER, tail].concat());
        } else {
            let _ = std::fs::write(&path, tail);
        }
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(text.as_bytes());
    }
}

pub fn error(kind: &str, text: &str) {
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    append("error-log.txt", &format!("{at} {kind} {}\n", redact(text)));
}

fn protection_log_enabled() -> bool {
    PROTECTION_LOG.load(std::sync::atomic::Ordering::Relaxed)
}

fn csv_cell(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if matches!(c, '\r' | '\n') { ' ' } else { c })
        .collect();
    if clean.contains([',', '"']) {
        format!("\"{}\"", clean.replace('"', "\"\""))
    } else {
        clean
    }
}

/// Opt-in only: rows carry foreground paths, so nothing is written until the user asks.
pub fn set_protection_log(enabled: bool) {
    let was = PROTECTION_LOG.swap(enabled, std::sync::atomic::Ordering::Relaxed);
    if enabled && !was {
        let Some(dir) = DATA_DIR.get() else {
            return;
        };
        let path = dir.join("protection-log.csv");
        let Ok(_guard) = WRITES.lock() else { return };
        let empty = std::fs::metadata(&path)
            .map(|m| m.len() == 0)
            .unwrap_or(true);
        if empty && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
            let _ = file.write_all(CSV_HEADER);
        }
    }
}

pub fn protection(kind: &str, source: &str, protection: &str, detail: &str) {
    if !protection_log_enabled() {
        return;
    }
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    append(
        "protection-log.csv",
        &format!(
            "{at},{kind},{source},{protection},{}\n",
            csv_cell(&redact(detail))
        ),
    );
}

pub fn error_log_path() -> Option<PathBuf> {
    DATA_DIR.get().map(|dir| dir.join("error-log.txt"))
}

#[inline]
fn eq_ascii_path_byte(actual: u8, expected: u8) -> bool {
    (matches!(actual, b'/' | b'\\') && matches!(expected, b'/' | b'\\'))
        || actual.eq_ignore_ascii_case(&expected)
}

fn replace_path_cow<'a>(text: &'a str, path: &str, replacement: &str) -> Cow<'a, str> {
    if path.is_empty() {
        return Cow::Borrowed(text);
    }
    if text.is_ascii() && path.is_ascii() {
        let tb = text.as_bytes();
        let pb = path.as_bytes();
        if tb.len() < pb.len() {
            return Cow::Borrowed(text);
        }
        let mut i = 0usize;
        let mut output: Option<String> = None;
        let mut last_copied = 0usize;
        while i + pb.len() <= tb.len() {
            if tb[i..i + pb.len()]
                .iter()
                .zip(pb.iter())
                .all(|(&a, &b)| eq_ascii_path_byte(a, b))
            {
                let dst = output.get_or_insert_with(|| String::with_capacity(text.len()));
                dst.push_str(&text[last_copied..i]);
                dst.push_str(replacement);
                i += pb.len();
                last_copied = i;
            } else {
                i += 1;
            }
        }
        return match output {
            Some(mut dst) => {
                dst.push_str(&text[last_copied..]);
                Cow::Owned(dst)
            }
            None => Cow::Borrowed(text),
        };
    }

    let mut output: Option<String> = None;
    let mut last_copied = 0usize;
    let mut remaining = text.chars();
    while !remaining.as_str().is_empty() {
        let start = text.len() - remaining.as_str().len();
        let mut candidate = remaining.clone();
        let matches = path.chars().all(|expected| {
            candidate.next().is_some_and(|actual| {
                (matches!(actual, '/' | '\\') && matches!(expected, '/' | '\\'))
                    || actual.to_lowercase().eq(expected.to_lowercase())
            })
        });
        if matches {
            let dst = output.get_or_insert_with(|| String::with_capacity(text.len()));
            dst.push_str(&text[last_copied..start]);
            dst.push_str(replacement);
            remaining = candidate;
            last_copied = text.len() - remaining.as_str().len();
        } else {
            let _ = remaining.next();
        }
    }
    match output {
        Some(mut dst) => {
            dst.push_str(&text[last_copied..]);
            Cow::Owned(dst)
        }
        None => Cow::Borrowed(text),
    }
}

#[cfg(test)]
fn replace_path(text: &str, path: &str, replacement: &str) -> String {
    replace_path_cow(text, path, replacement).into_owned()
}

fn push_path_variants(
    rules: &mut Vec<(String, &'static str)>,
    path: &Path,
    replacement: &'static str,
) {
    let mut push_unique = |candidate: String| {
        if !candidate.is_empty()
            && !rules
                .iter()
                .any(|(existing, _)| existing.as_str() == candidate.as_str())
        {
            rules.push((candidate, replacement));
        }
    };
    push_unique(path.to_string_lossy().into_owned());
    let normal = crate::paths::normal_path(path)
        .to_string_lossy()
        .into_owned();
    if let Some(unc) = normal.strip_prefix(r"\\")
        && !normal.starts_with(r"\\?\")
    {
        push_unique(format!(r"\\?\UNC\{unc}"));
    } else {
        let bytes = normal.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/')
        {
            push_unique(format!(r"\\?\{normal}"));
        }
    }
    push_unique(normal);
}

fn build_redaction_rules(
    data_dir: Option<&Path>,
    home: Option<&Path>,
) -> Vec<(String, &'static str)> {
    let mut rules: Vec<(String, &'static str)> = Vec::with_capacity(6);
    if let Some(dir) = data_dir {
        push_path_variants(&mut rules, dir, "<数据目录>");
    }
    if let Some(home) = home {
        push_path_variants(&mut rules, home, "<用户>");
    }
    // Apply longest/most-specific prefixes first so an ancestor DATA_DIR never consumes part of
    // USERPROFILE and leaves the username exposed. Stable insertion sort (<= 6 items) keeps
    // DATA_DIR ahead on ties without instantiating `core::slice::sort` on `(String, &str)`.
    for i in 1..rules.len() {
        let mut j = i;
        while j > 0 && rules[j].0.chars().count() > rules[j - 1].0.chars().count() {
            rules.swap(j, j - 1);
            j -= 1;
        }
    }
    rules
}

fn apply_rules(text: &str, rules: &[(String, &'static str)]) -> String {
    let mut current = Cow::Borrowed(text);
    for (pattern, replacement) in rules {
        match replace_path_cow(current.as_ref(), pattern, replacement) {
            Cow::Borrowed(_) => {}
            Cow::Owned(updated) => current = Cow::Owned(updated),
        }
    }
    current.into_owned()
}

#[cfg(test)]
fn redact_with(text: &str, data_dir: Option<&Path>, home: Option<&Path>) -> String {
    let rules = build_redaction_rules(data_dir, home);
    apply_rules(text, &rules)
}

/// Diagnostic files are the one thing a user is asked to share, so drop the home directory and
/// the launcher's own data directory from every line before it is written or previewed.
pub fn redact(text: &str) -> String {
    let rules = if let Some(dir) = DATA_DIR.get() {
        RULES_AFTER_ATTACH.get_or_init(|| {
            let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
            build_redaction_rules(Some(dir.as_path()), home.as_deref())
        })
    } else {
        RULES_BEFORE_ATTACH.get_or_init(|| {
            let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
            build_redaction_rules(None, home.as_deref())
        })
    };
    apply_rules(text, rules)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redact_matches_unicode_case_and_mixed_separators() {
        assert_eq!(
            replace_path(
                r"at c:/USERS/Élodie/Downloads",
                r"C:\Users\élodie",
                "<home>"
            ),
            "at <home>/Downloads"
        );
    }
    #[test]
    fn error_records_land_in_the_data_directory_and_are_redacted() {
        let dir = tempfile::tempdir().unwrap();
        attach(dir.path());
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        error("test", &format!("{} 目标失败", dir.path().display()));
        let written = std::fs::read_to_string(dir.path().join("error-log.txt")).unwrap();
        assert!(written.contains("目标失败"), "{written}");
        assert!(written.contains("<数据目录>"), "{written}");
        if !home.is_empty() {
            assert!(
                !written.contains(&home),
                "home directory must not be recorded"
            );
        }
        assert!(!written.contains(&dir.path().display().to_string()));
        assert_eq!(written.lines().count(), 1);
        error("test", "第二条");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("error-log.txt"))
                .unwrap()
                .lines()
                .count(),
            2,
            "records append rather than replace"
        );
        let log = dir.path().join("protection-log.csv");
        protection("transition", "Hotkey", "Fullscreen", "geometry matched");
        assert!(!log.exists(), "nothing is recorded until the user opts in");
        set_protection_log(true);
        protection("blocked", "NativeMenu", "Strict", "menu, refused");
        set_protection_log(false);
        set_protection_log(true);
        set_protection_log(false);
        let rows = std::fs::read_to_string(&log).unwrap();
        assert!(
            rows.starts_with("elapsed,kind,source,protection,detail\n"),
            "{rows}"
        );
        assert!(
            rows.contains("blocked,NativeMenu,Strict,\"menu, refused\""),
            "{rows}"
        );
        assert_eq!(
            rows.lines().count(),
            2,
            "header must not duplicate on re-enable"
        );
        set_protection_log(true);
        for _ in 0..2 {
            let mut file = OpenOptions::new().append(true).open(&log).unwrap();
            file.write_all(&b"1,test,test,test,padding\n".repeat(LIMIT as usize / 20))
                .unwrap();
            drop(file);
            protection("transition", "test", "test", "after rotation");
            let rows = std::fs::read_to_string(&log).unwrap();
            assert!(rows.as_bytes().starts_with(CSV_HEADER));
            assert_eq!(
                rows.matches("elapsed,kind,source,protection,detail")
                    .count(),
                1
            );
            assert!(rows.ends_with("after rotation\n"));
        }
        set_protection_log(false);
    }
    #[test]
    fn redaction_shortens_the_two_leading_path_shapes() {
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        let text = format!(
            "{}\\Apps\\tool.exe 与 {} 的相对路径",
            home,
            home.to_ascii_lowercase()
        );
        let redacted = redact(&text);
        assert!(
            !redacted
                .to_ascii_lowercase()
                .contains(&home.to_ascii_lowercase()),
            "{redacted}"
        );
        assert!(redacted.contains("tool.exe"), "paths survive as names");
    }
    #[test]
    fn redact_applies_longest_prefix_first_when_data_dir_is_ancestor_of_home() {
        let home = Path::new(r"C:\Users\Alice");
        for data_dir in [
            Path::new(r"\\?\C:\"),
            Path::new(r"C:\"),
            Path::new(r"C:\Users"),
        ] {
            let plain = redact_with(
                r"failed at C:\Users\Alice\Desktop\app.exe",
                Some(data_dir),
                Some(home),
            );
            assert_eq!(plain, r"failed at <用户>\Desktop\app.exe", "{data_dir:?}");
            assert!(!plain.contains("Alice"), "{plain}");

            let verbatim = redact_with(
                r"failed at \\?\C:\Users\Alice\Desktop\app.exe",
                Some(data_dir),
                Some(home),
            );
            assert_eq!(
                verbatim, r"failed at <用户>\Desktop\app.exe",
                "{data_dir:?}"
            );
            assert!(!verbatim.contains("Alice"), "{verbatim}");
        }
        // Short username under verbatim ancestor DATA_DIR must still match USERPROFILE first.
        let short_user = redact_with(
            r"failed at \\?\C:\Users\A\Desktop\app.exe",
            Some(Path::new(r"\\?\C:\Users")),
            Some(Path::new(r"C:\Users\A")),
        );
        assert_eq!(short_user, r"failed at <用户>\Desktop\app.exe");
        // When DATA_DIR is nested under USERPROFILE, DATA_DIR is longer and matches first.
        let nested = redact_with(
            r"db C:\Users\Alice\Raptim\raptim.db and \\?\C:\Users\Alice\app.exe",
            Some(Path::new(r"\\?\C:\Users\Alice\Raptim")),
            Some(home),
        );
        assert_eq!(nested, r"db <数据目录>\raptim.db and <用户>\app.exe");
    }

    #[test]
    fn truncation_drops_oldest_half_on_line_boundary_without_stalling() {
        let mut buf = Vec::new();
        for i in 0..100 {
            buf.extend_from_slice(format!("line-{i:04}-payload\n").as_bytes());
        }
        let first_cut = truncate_log_bytes(&buf);
        assert!(!first_cut.starts_with(b"\n"));
        assert!(first_cut.len() < buf.len() * 2 / 3);
        assert!(first_cut.ends_with(b"line-0099-payload\n"));

        let second_cut = truncate_log_bytes(first_cut);
        assert!(!second_cut.starts_with(b"\n"));
        assert!(second_cut.len() < first_cut.len());
    }
}
