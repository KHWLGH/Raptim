//! Manual, read-only GitHub Releases update check.
//! Never auto-updates, never downloads binaries, and strictly validates that the returned
//! download link belongs to this repository's GitHub Releases namespace.

use crate::url_norm::Url;
use serde::Deserialize;

pub const GITHUB_RELEASE_API: &str = "https://api.github.com/repos/KHWLGH/Raptim/releases/latest";
pub const GITHUB_RELEASES_FALLBACK: &str = "https://github.com/KHWLGH/Raptim/releases";
const RESPONSE_LIMIT: usize = 256 * 1024;
const USER_AGENT: &str = concat!("Raptim/", env!("CARGO_PKG_VERSION"));
const REQUEST_HEADERS: &str =
    "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub html_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    UpToDate { latest: String },
    Available(ReleaseInfo),
    NoRelease,
    RateLimited,
    Failed(String),
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Parses a stable `MAJOR.MINOR.PATCH` version string (optional single leading `v`/`V`).
/// Pre-release tags (e.g. `-alpha`, `-rc.1`) are intentionally rejected so only stable
/// releases prompt users to download.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim();
    let core = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let mut parts = core.split('.');
    let major = parse_part(parts.next()?)?;
    let minor = parse_part(parts.next()?)?;
    let patch = parse_part(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn parse_part(part: &str) -> Option<u64> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

pub fn is_newer(current: &str, candidate: &str) -> bool {
    matches!(
        (parse_semver(current), parse_semver(candidate)),
        (Some(cur), Some(cand)) if cand > cur
    )
}

/// Only allows links pointing inside `https://github.com/KHWLGH/Raptim/releases/...`;
/// anything unexpected falls back to the canonical repository Releases page.
pub fn validate_release_url(raw: &str) -> String {
    let Ok(url) = Url::parse(raw.trim()) else {
        return GITHUB_RELEASES_FALLBACK.to_string();
    };
    let host_ok = url
        .host_str()
        .is_some_and(|h| h.eq_ignore_ascii_case("github.com"));
    let path_lower = url.path().to_ascii_lowercase();
    let path_ok = path_lower == "/khwlgh/raptim/releases"
        || path_lower.starts_with("/khwlgh/raptim/releases/");
    let canonical_prefix = url
        .as_str()
        .to_ascii_lowercase()
        .starts_with("https://github.com/khwlgh/raptim/releases");
    if url.scheme() == "https" && url.port().is_none() && host_ok && path_ok && canonical_prefix {
        url.into()
    } else {
        GITHUB_RELEASES_FALLBACK.to_string()
    }
}

pub fn evaluate_release_response(current_version: &str, status: u16, body: &[u8]) -> UpdateStatus {
    match status {
        404 => return UpdateStatus::NoRelease,
        403 | 429 => return UpdateStatus::RateLimited,
        s if !(200..300).contains(&s) => return UpdateStatus::Failed(format!("HTTP {s}")),
        _ => {}
    }
    let Ok(release) = serde_json::from_slice::<GithubRelease>(body) else {
        return UpdateStatus::Failed("invalid release JSON".into());
    };
    if release.draft || release.prerelease {
        return UpdateStatus::NoRelease;
    }
    let Some((maj, min, pat)) = parse_semver(&release.tag_name) else {
        return UpdateStatus::Failed(format!("unsupported tag {}", release.tag_name));
    };
    let latest = format!("{maj}.{min}.{pat}");
    if is_newer(current_version, &latest) {
        UpdateStatus::Available(ReleaseInfo {
            version: latest,

            html_url: validate_release_url(&release.html_url),
        })
    } else {
        UpdateStatus::UpToDate { latest }
    }
}

/// Blocking HTTPS lookup against GitHub Releases; call only from a background thread on
/// explicit user action.
pub fn check_github_release(current_version: &str) -> UpdateStatus {
    match super::web_icon::get_json(
        GITHUB_RELEASE_API,
        USER_AGENT,
        REQUEST_HEADERS,
        RESPONSE_LIMIT,
    ) {
        Ok((status, body)) => evaluate_release_response(current_version, status, &body),
        Err(err) => UpdateStatus::Failed(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison_reject_prereleases_and_garbage() {
        assert_eq!(parse_semver("0.1.3"), Some((0, 1, 3)));
        assert_eq!(parse_semver("v0.1.10"), Some((0, 1, 10)));
        assert_eq!(parse_semver("V1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver("v0.2.0-beta.1"), None);
        assert_eq!(parse_semver("0.1"), None);
        assert_eq!(parse_semver("0.1.3.4"), None);
        assert_eq!(parse_semver(""), None);

        assert!(is_newer("0.1.3", "v0.1.4"));
        assert!(is_newer("0.1.3", "v0.1.10"));
        assert!(is_newer("0.1.3", "0.2.0"));
        assert!(!is_newer("0.1.3", "v0.1.3"));
        assert!(!is_newer("0.1.3", "v0.1.2"));
        assert!(!is_newer("0.1.3", "v0.2.0-rc.1"));
    }

    #[test]
    fn release_url_validation_restricts_to_repo_releases_namespace() {
        assert_eq!(
            validate_release_url("https://github.com/KHWLGH/Raptim/releases/tag/v0.1.4"),
            "https://github.com/KHWLGH/Raptim/releases/tag/v0.1.4"
        );
        assert_eq!(
            validate_release_url("https://evil.example/KHWLGH/Raptim/releases/tag/v0.1.4"),
            GITHUB_RELEASES_FALLBACK
        );
        assert_eq!(
            validate_release_url("http://github.com/KHWLGH/Raptim/releases/tag/v0.1.4"),
            GITHUB_RELEASES_FALLBACK
        );
        assert_eq!(
            validate_release_url("https://github.com/other/repo/releases/tag/v0.1.4"),
            GITHUB_RELEASES_FALLBACK
        );
        assert_eq!(
            validate_release_url("https://github.com/KHWLGH/Raptim/releases/../../other/repo"),
            GITHUB_RELEASES_FALLBACK
        );
        assert_eq!(
            validate_release_url(
                "https://evil.example@github.com/KHWLGH/Raptim/releases/tag/v1.0.0"
            ),
            GITHUB_RELEASES_FALLBACK
        );
        assert_eq!(
            validate_release_url("https://github.com:8443/KHWLGH/Raptim/releases/tag/v1.0.0"),
            GITHUB_RELEASES_FALLBACK
        );
    }

    #[test]
    fn evaluates_github_release_responses_cleanly() {
        let newer = br#"{"tag_name":"v0.1.4","html_url":"https://github.com/KHWLGH/Raptim/releases/tag/v0.1.4","draft":false,"prerelease":false}"#;
        assert_eq!(
            evaluate_release_response("0.1.3", 200, newer),
            UpdateStatus::Available(ReleaseInfo {
                version: "0.1.4".into(),

                html_url: "https://github.com/KHWLGH/Raptim/releases/tag/v0.1.4".into(),
            })
        );

        let same = br#"{"tag_name":"v0.1.3","html_url":"https://github.com/KHWLGH/Raptim/releases/tag/v0.1.3"}"#;
        assert_eq!(
            evaluate_release_response("0.1.3", 200, same),
            UpdateStatus::UpToDate {
                latest: "0.1.3".into()
            }
        );

        let draft = br#"{"tag_name":"v0.2.0","html_url":"https://github.com/KHWLGH/Raptim/releases/tag/v0.2.0","draft":true}"#;
        assert_eq!(
            evaluate_release_response("0.1.3", 200, draft),
            UpdateStatus::NoRelease
        );

        assert_eq!(
            evaluate_release_response("0.1.3", 404, b"{}"),
            UpdateStatus::NoRelease
        );
        assert_eq!(
            evaluate_release_response("0.1.3", 403, b"{}"),
            UpdateStatus::RateLimited
        );
        assert_eq!(
            evaluate_release_response("0.1.3", 429, b"{}"),
            UpdateStatus::RateLimited
        );
        assert!(matches!(
            evaluate_release_response("0.1.3", 500, b""),
            UpdateStatus::Failed(_)
        ));
    }
}
