//! Lightweight WHATWG-compatible URL parser, normalizer, and relative resolver.
//!
//! Uses Windows native `Normaliz.dll` `IdnToAscii` (`Win32_Globalization`) for IDN punycode
//! conversion, eliminating the `url` / `idna` / `icu_*` dependency tree (~145 KiB saved) while
//! preserving exact v0.2.3 `Target::Url::duplicate_key()` canonical serialization.

use std::{borrow::Cow, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParseError {
    EmptyInput,
    InvalidScheme,
    EmptyHost,
    InvalidDomain,
    InvalidIpv4,
    InvalidIpv6,
    InvalidPort,
    CannotBeABase,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let msg = match self {
            Self::EmptyInput => "empty URL",
            Self::InvalidScheme => "invalid URL scheme",
            Self::EmptyHost => "empty host",
            Self::InvalidDomain => "invalid domain character",
            Self::InvalidIpv4 => "invalid IPv4 address",
            Self::InvalidIpv6 => "invalid IPv6 address",
            Self::InvalidPort => "invalid port number",
            Self::CannotBeABase => "URL cannot be a base",
        };
        f.write_str(msg)
    }
}

impl std::error::Error for ParseError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Url {
    serialization: String,
    scheme_end: usize,
    host_start: Option<usize>,
    host_end: usize,
    port: Option<u16>,
    path_start: usize,
    query_start: Option<usize>,
    fragment_start: Option<usize>,
    cannot_be_a_base: bool,
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.serialization)
    }
}

impl From<Url> for String {
    fn from(url: Url) -> Self {
        url.serialization
    }
}

impl Url {
    pub(crate) fn parse(input: &str) -> Result<Self, ParseError> {
        let cleaned = preprocess(input);
        if cleaned.is_empty() {
            return Err(ParseError::EmptyInput);
        }
        let (scheme, rest) = split_scheme(&cleaned).ok_or(ParseError::InvalidScheme)?;
        if scheme == "file" {
            return parse_file_url(rest);
        }
        if is_special_scheme(&scheme) {
            parse_special_url(&scheme, rest)
        } else {
            parse_non_special_url(&scheme, rest)
        }
    }

    pub(crate) fn join(&self, input: &str) -> Result<Self, ParseError> {
        let cleaned = preprocess(input);
        if let Some((scheme, rest)) = split_scheme(&cleaned) {
            // WHATWG special relative-or-authority: same special scheme without `//` resolves
            // relative to `self` (e.g. `http:foo` against `http://a/b`).
            if scheme == self.scheme()
                && is_special_scheme(&scheme)
                && scheme != "file"
                && !rest.starts_with("//")
                && !rest.starts_with("\\\\")
                && !rest.starts_with("/\\")
                && !rest.starts_with("\\/")
            {
                return self.join_relative(rest);
            }
            return Self::parse(&cleaned);
        }
        self.join_relative(&cleaned)
    }

    fn join_relative(&self, input: &str) -> Result<Self, ParseError> {
        if self.cannot_be_a_base {
            if let Some(frag) = input.strip_prefix('#') {
                let prefix_end = self.fragment_start.unwrap_or(self.serialization.len());
                let mut serialization = self.serialization[..prefix_end].to_string();
                let frag_start = serialization.len();
                serialization.push('#');
                percent_encode_into(frag, &mut serialization, EncodeSet::Fragment);
                return Ok(Self {
                    serialization,
                    fragment_start: Some(frag_start),
                    ..self.clone()
                });
            }
            return Err(ParseError::CannotBeABase);
        }

        if input.is_empty() {
            let end = self.fragment_start.unwrap_or(self.serialization.len());
            return Ok(Self {
                serialization: self.serialization[..end].to_string(),
                fragment_start: None,
                ..self.clone()
            });
        }

        if let Some(frag) = input.strip_prefix('#') {
            let end = self.fragment_start.unwrap_or(self.serialization.len());
            let mut serialization = self.serialization[..end].to_string();
            let fragment_start = serialization.len();
            serialization.push('#');
            percent_encode_into(frag, &mut serialization, EncodeSet::Fragment);
            return Ok(Self {
                serialization,
                fragment_start: Some(fragment_start),
                ..self.clone()
            });
        }

        if let Some(rest) = input.strip_prefix('?') {
            let end = self
                .query_start
                .or(self.fragment_start)
                .unwrap_or(self.serialization.len());
            let mut serialization = self.serialization[..end].to_string();
            let (query_start, fragment_start) = append_query_and_fragment(
                &mut serialization,
                rest,
                is_special_scheme(self.scheme()),
            );
            return Ok(Self {
                serialization,
                query_start,
                fragment_start,
                ..self.clone()
            });
        }

        let special = is_special_scheme(self.scheme());
        let starts_slash = |s: &str| s.starts_with('/') || (special && s.starts_with('\\'));

        if starts_slash(input) {
            let after_first = &input[1..];
            if starts_slash(after_first) {
                // Protocol-relative (`//host/path`).
                let mut full = String::with_capacity(self.scheme().len() + 1 + input.len());
                full.push_str(self.scheme());
                full.push(':');
                full.push_str(input);
                return Self::parse(&full);
            }
            // Root-relative (`/path`).
            return self.rebuild_with_path(input, special);
        }

        // Relative path: merge with base directory.
        let base_path = self.path();
        let base_dir = match base_path.rfind('/') {
            Some(pos) => &base_path[..=pos],
            None => "/",
        };
        let mut combined = String::with_capacity(base_dir.len() + input.len());
        combined.push_str(base_dir);
        combined.push_str(input);
        self.rebuild_with_path(&combined, special)
    }

    fn rebuild_with_path(&self, raw_path_qf: &str, special: bool) -> Result<Self, ParseError> {
        let mut serialization = self.serialization[..self.path_start].to_string();
        let (path_raw, query_frag) = split_path_query_fragment(raw_path_qf);
        let is_file = self.scheme() == "file";
        let path_start = serialization.len();
        append_normalized_path(&mut serialization, path_raw, special, is_file, false, true);
        let (query_start, fragment_start) = if let Some(qf) = query_frag {
            append_query_or_fragment(&mut serialization, qf, special)
        } else {
            (None, None)
        };
        Ok(Self {
            serialization,
            scheme_end: self.scheme_end,
            host_start: self.host_start,
            host_end: self.host_end,
            port: self.port,
            path_start,
            query_start,
            fragment_start,
            cannot_be_a_base: false,
        })
    }

    pub(crate) fn scheme(&self) -> &str {
        &self.serialization[..self.scheme_end]
    }

    pub(crate) fn host_str(&self) -> Option<&str> {
        self.host_start
            .map(|s| &self.serialization[s..self.host_end])
    }

    pub(crate) fn has_host(&self) -> bool {
        self.host_start.is_some()
    }

    pub(crate) fn port(&self) -> Option<u16> {
        self.port
    }

    pub(crate) fn port_or_known_default(&self) -> Option<u16> {
        self.port.or_else(|| default_port(self.scheme()))
    }

    pub(crate) fn path(&self) -> &str {
        let end = self
            .query_start
            .or(self.fragment_start)
            .unwrap_or(self.serialization.len());
        &self.serialization[self.path_start..end]
    }

    pub(crate) fn query(&self) -> Option<&str> {
        let q_start = self.query_start?;
        let end = self.fragment_start.unwrap_or(self.serialization.len());
        Some(&self.serialization[q_start + 1..end])
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.serialization
    }
}

fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    }
}

fn is_special_scheme(scheme: &str) -> bool {
    matches!(scheme, "http" | "https" | "ws" | "wss" | "ftp" | "file")
}

/// WHATWG URL input preprocessing: strip leading/trailing C0 controls & space, and remove all
/// ASCII tab (`\t`), LF (`\n`), and CR (`\r`) characters throughout.
fn preprocess(input: &str) -> Cow<'_, str> {
    let trimmed = input.trim_matches(|c: char| c <= '\u{0020}');
    if !trimmed.bytes().any(|b| matches!(b, b'\t' | b'\n' | b'\r')) {
        return Cow::Borrowed(trimmed);
    }
    Cow::Owned(
        trimmed
            .chars()
            .filter(|&c| !matches!(c, '\t' | '\n' | '\r'))
            .collect(),
    )
}

pub(crate) fn split_scheme(input: &str) -> Option<(Cow<'_, str>, &str)> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_alphabetic() {
        return None;
    }
    let mut has_upper = bytes[0].is_ascii_uppercase();
    for (i, &b) in bytes.iter().enumerate().skip(1) {
        if b == b':' {
            let raw = &input[..i];
            let scheme = if has_upper {
                Cow::Owned(raw.to_ascii_lowercase())
            } else {
                Cow::Borrowed(raw)
            };
            return Some((scheme, &input[i + 1..]));
        }
        if b.is_ascii_uppercase() {
            has_upper = true;
        } else if !(b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.'))
        {
            return None;
        }
    }
    None
}

pub(crate) fn is_web_url(input: &str) -> bool {
    input.split_once(':').is_some_and(|(scheme, _)| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    })
}

pub(crate) fn parse_web_url(input: &str) -> Option<Url> {
    let url = Url::parse(input).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host()).then_some(url)
}

/// The part after the colon belongs to the application. In particular, Steam's
/// double slashes, opaque IDs, percent escapes and query strings must round trip.
/// Single-letter schemes conflict with Windows drives. Without "//" accept only
/// known forms, so titles and host:port pairs don't turn into application links.
pub fn app_scheme(input: &str) -> Option<Cow<'_, str>> {
    let (scheme, rest) = split_scheme(input)?;
    if scheme.len() == 1 {
        return None;
    }
    let valid = match scheme.as_ref() {
        "http" | "https" | "file" | "shell" | "javascript" | "vbscript" | "data" | "about"
        | "blob" | "res" | "ms-msdt" | "ms-appinstaller" | "search" | "search-ms"
        | "powershell" | "cmd" => false,
        "ms-settings" | "mailto" if !rest.starts_with('/') => true,
        "tel" | "sms" | "magnet" | "spotify" | "sip" if !rest.starts_with('/') => !rest.is_empty(),
        "ftp" => rest.starts_with("//") && Url::parse(input).is_ok_and(|url| url.has_host()),
        _ => rest
            .strip_prefix("//")
            .is_some_and(|body| !body.trim_start_matches(['/', '?', '#']).is_empty()),
    };
    valid.then_some(scheme)
}

/// Validates and classifies an already-canonical ASCII `http://` or `https://` URL without any
/// heap allocation. Returns `Some(auth_end_in_raw)` if `raw` is guaranteed valid and canonical
/// (except possibly missing the `/` separator between authority and empty/`?`/`#` tail), or
/// `None` to fall back to the full `Url::parse` path.
fn check_fast_http_url(raw: &str) -> Option<(usize, bool)> {
    let bytes = raw.as_bytes();
    let (prefix_len, default_port): (usize, u16) = if raw.starts_with("https://") {
        (8, 443)
    } else if raw.starts_with("http://") {
        (7, 80)
    } else {
        return None;
    };
    if bytes.iter().any(|&b| !(0x21..=0x7E).contains(&b)) {
        return None;
    }
    let after = &raw[prefix_len..];
    let after_bytes = after.as_bytes();
    let auth_end = after_bytes
        .iter()
        .position(|&b| matches!(b, b'/' | b'?' | b'#'))
        .unwrap_or(after_bytes.len());
    if auth_end == 0 {
        return None;
    }
    let authority = &after[..auth_end];
    if authority
        .bytes()
        .any(|b| matches!(b, b'@' | b'\\' | b'[' | b']' | b'%'))
    {
        return None;
    }
    let (host, port_raw) = match authority.find(':') {
        Some(colon) => {
            let port_part = &authority[colon + 1..];
            if port_part.is_empty() || port_part.contains(':') {
                return None;
            }
            (&authority[..colon], Some(port_part))
        }
        None => (authority, None),
    };
    if host.is_empty()
        || host
            .bytes()
            .any(|b| b.is_ascii_uppercase() || is_forbidden_domain_byte(b))
        || has_xn_label(host)
        || ends_in_a_number(host)
    {
        return None;
    }
    if let Some(port_str) = port_raw {
        if !port_str.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if port_str.len() > 1 && port_str.starts_with('0') {
            return None;
        }
        let port: u16 = port_str.parse().ok()?;
        if port == default_port {
            return None;
        }
    }

    let tail = &after[auth_end..];
    let has_slash = tail.starts_with('/');
    let (path, query_frag) = split_path_query_fragment(tail);
    if has_slash {
        if path
            .bytes()
            .any(|b| b == b'\\' || should_encode(b, EncodeSet::Path))
        {
            return None;
        }
        for seg in path[1..].split('/') {
            if is_single_dot(seg) || is_double_dot(seg) {
                return None;
            }
        }
    } else if !path.is_empty() {
        return None;
    }

    if let Some(qf) = query_frag {
        if let Some(after_q) = qf.strip_prefix('?') {
            let (query, frag) = match after_q.split_once('#') {
                Some((q, f)) => (q, Some(f)),
                None => (after_q, None),
            };
            if query
                .bytes()
                .any(|b| should_encode(b, EncodeSet::SpecialQuery))
            {
                return None;
            }
            if let Some(f) = frag
                && f.bytes().any(|b| should_encode(b, EncodeSet::Fragment))
            {
                return None;
            }
        } else if let Some(frag) = qf.strip_prefix('#')
            && frag.bytes().any(|b| should_encode(b, EncodeSet::Fragment))
        {
            return None;
        }
    }

    Some((prefix_len + auth_end, has_slash))
}

/// Zero-allocation fast validator for common canonical ASCII `http(s)://` URLs.
/// Returns `true` only when `Url::parse(raw)` is guaranteed to succeed as an `http`/`https`
/// URL with a valid host.
#[inline]
pub(crate) fn is_valid_fast_http_url(raw: &str) -> bool {
    check_fast_http_url(raw).is_some()
}

/// Zero-allocation fast normalizer that appends the canonical WHATWG serialization of `raw`
/// directly into `out`. Returns `false` if `raw` needs the full `Url::parse` path.
#[inline]
pub(crate) fn write_canonical_http_url_into(raw: &str, out: &mut String) -> bool {
    let Some((split_at, has_slash)) = check_fast_http_url(raw) else {
        return false;
    };
    if has_slash {
        out.push_str(raw);
    } else {
        out.push_str(&raw[..split_at]);
        out.push('/');
        out.push_str(&raw[split_at..]);
    }
    true
}

fn parse_special_url(scheme: &str, rest: &str) -> Result<Url, ParseError> {
    // WHATWG special authority ignore slashes state skips all leading `/` and `\`.
    let after_slashes = rest.trim_start_matches(['/', '\\']);
    let auth_end = after_slashes
        .find(['/', '\\', '?', '#'])
        .unwrap_or(after_slashes.len());
    let authority = &after_slashes[..auth_end];
    let tail = &after_slashes[auth_end..];

    let (userinfo, hostport) = match authority.rfind('@') {
        Some(at) => (Some(&authority[..at]), &authority[at + 1..]),
        None => (None, authority),
    };

    let (host_raw, port_raw) = split_host_port(hostport)?;
    if host_raw.is_empty() {
        return Err(ParseError::EmptyHost);
    }
    let port = parse_port(port_raw, default_port(scheme))?;
    let host = parse_special_host(host_raw)?;

    let mut serialization =
        String::with_capacity(scheme.len() + 3 + authority.len() + tail.len() + 1);
    serialization.push_str(scheme);
    let scheme_end = serialization.len();
    serialization.push_str("://");

    if let Some(ui) = userinfo {
        append_userinfo(&mut serialization, ui);
    }

    let host_start = serialization.len();
    serialization.push_str(&host);
    let host_end = serialization.len();

    if let Some(p) = port {
        use std::fmt::Write as _;
        let _ = write!(serialization, ":{p}");
    }

    let (path_raw, query_frag) = split_path_query_fragment(tail);
    let path_start = serialization.len();
    append_normalized_path(&mut serialization, path_raw, true, false, false, true);

    let (query_start, fragment_start) = if let Some(qf) = query_frag {
        append_query_or_fragment(&mut serialization, qf, true)
    } else {
        (None, None)
    };

    Ok(Url {
        serialization,
        scheme_end,
        host_start: Some(host_start),
        host_end,
        port,
        path_start,
        query_start,
        fragment_start,
        cannot_be_a_base: false,
    })
}

fn parse_file_url(rest: &str) -> Result<Url, ParseError> {
    let mut serialization = String::with_capacity(7 + rest.len());
    serialization.push_str("file");
    let scheme_end = 4;
    serialization.push_str("://");

    let (host, tail, normalize_drive_bar) =
        if let Some(after_one) = rest.strip_prefix('/').or_else(|| rest.strip_prefix('\\')) {
            if let Some(after_two) = after_one
                .strip_prefix('/')
                .or_else(|| after_one.strip_prefix('\\'))
            {
                // `file://...`
                let host_end = after_two
                    .find(['/', '\\', '?', '#'])
                    .unwrap_or(after_two.len());
                let raw_host = &after_two[..host_end];
                let after_host = &after_two[host_end..];
                if is_windows_drive_letter(raw_host) {
                    (String::new(), after_two, true)
                } else if raw_host.is_empty() {
                    (String::new(), after_host, false)
                } else {
                    let parsed = parse_special_host(raw_host)?;
                    let host = if parsed == "localhost" {
                        String::new()
                    } else {
                        parsed
                    };
                    (host, after_host, false)
                }
            } else {
                // `file:/...`
                (String::new(), after_one, true)
            }
        } else {
            // `file:C:/...` or `file:foo`
            (String::new(), rest, true)
        };

    let (host_start, host_end) = if host.is_empty() {
        (None, serialization.len())
    } else {
        let s = serialization.len();
        serialization.push_str(&host);
        (Some(s), serialization.len())
    };

    let (path_raw, query_frag) = split_path_query_fragment(tail);
    let path_start = serialization.len();
    append_normalized_path(
        &mut serialization,
        path_raw,
        true,
        true,
        normalize_drive_bar,
        true,
    );

    let (query_start, fragment_start) = if let Some(qf) = query_frag {
        append_query_or_fragment(&mut serialization, qf, true)
    } else {
        (None, None)
    };

    Ok(Url {
        serialization,
        scheme_end,
        host_start,
        host_end,
        port: None,
        path_start,
        query_start,
        fragment_start,
        cannot_be_a_base: false,
    })
}

fn parse_non_special_url(scheme: &str, rest: &str) -> Result<Url, ParseError> {
    let mut serialization = String::with_capacity(scheme.len() + 1 + rest.len());
    serialization.push_str(scheme);
    let scheme_end = serialization.len();
    serialization.push(':');

    if let Some(after_slashes) = rest.strip_prefix("//") {
        let auth_end = after_slashes
            .find(['/', '?', '#'])
            .unwrap_or(after_slashes.len());
        let authority = &after_slashes[..auth_end];
        let tail = &after_slashes[auth_end..];

        let (userinfo, hostport) = match authority.rfind('@') {
            Some(at) => (Some(&authority[..at]), &authority[at + 1..]),
            None => (None, authority),
        };

        let (host_raw, port_raw) = split_host_port(hostport)?;
        if host_raw.is_empty() && (userinfo.is_some() || port_raw.is_some()) {
            return Err(ParseError::EmptyHost);
        }
        let port = parse_port(port_raw, None)?;
        let host = if host_raw.is_empty() {
            None
        } else {
            Some(parse_opaque_host(host_raw)?)
        };

        serialization.push_str("//");
        if let Some(ui) = userinfo {
            append_userinfo(&mut serialization, ui);
        }
        let (host_start, host_end) = match host {
            Some(h) => {
                let s = serialization.len();
                serialization.push_str(&h);
                (Some(s), serialization.len())
            }
            None => (None, serialization.len()),
        };
        if let Some(p) = port {
            use std::fmt::Write as _;
            let _ = write!(serialization, ":{p}");
        }

        let (path_raw, query_frag) = split_path_query_fragment(tail);
        let path_start = serialization.len();
        if !path_raw.is_empty() {
            append_normalized_path(&mut serialization, path_raw, false, false, false, false);
        }

        let (query_start, fragment_start) = if let Some(qf) = query_frag {
            append_query_or_fragment(&mut serialization, qf, false)
        } else {
            (None, None)
        };

        return Ok(Url {
            serialization,
            scheme_end,
            host_start,
            host_end,
            port,
            path_start,
            query_start,
            fragment_start,
            cannot_be_a_base: false,
        });
    }

    // Cannot-be-a-base URL (opaque path, e.g. `mailto:`, `ms-settings:`, `javascript:`).
    let (path_raw, query_frag) = split_path_query_fragment(rest);
    let path_start = serialization.len();
    percent_encode_into(path_raw, &mut serialization, EncodeSet::C0Control);
    let (query_start, fragment_start) = if let Some(qf) = query_frag {
        append_query_or_fragment(&mut serialization, qf, false)
    } else {
        (None, None)
    };

    Ok(Url {
        serialization,
        scheme_end,
        host_start: None,
        host_end: path_start,
        port: None,
        path_start,
        query_start,
        fragment_start,
        cannot_be_a_base: true,
    })
}

fn append_userinfo(out: &mut String, userinfo: &str) {
    let (user, pass) = match userinfo.split_once(':') {
        Some((u, p)) => (u, Some(p)),
        None => (userinfo, None),
    };
    if user.is_empty() && pass.is_none() {
        return;
    }
    percent_encode_into(user, out, EncodeSet::Userinfo);
    if let Some(p) = pass {
        if !p.is_empty() {
            out.push(':');
            percent_encode_into(p, out, EncodeSet::Userinfo);
        } else if !user.is_empty() {
            // WHATWG omits empty password `:` even when username is present!
            // (`https://user:@example.com/` -> `https://user@example.com/`)
        }
    }
    if !user.is_empty() || pass.is_some_and(|p| !p.is_empty()) {
        out.push('@');
    }
}

fn split_host_port(hostport: &str) -> Result<(&str, Option<&str>), ParseError> {
    if hostport.starts_with('[') {
        let close = hostport.find(']').ok_or(ParseError::InvalidIpv6)?;
        let host = &hostport[..=close];
        let rest = &hostport[close + 1..];
        if rest.is_empty() {
            Ok((host, None))
        } else if let Some(port) = rest.strip_prefix(':') {
            Ok((host, Some(port)))
        } else {
            Err(ParseError::InvalidIpv6)
        }
    } else if let Some(colon) = hostport.rfind(':') {
        Ok((&hostport[..colon], Some(&hostport[colon + 1..])))
    } else {
        Ok((hostport, None))
    }
}

fn parse_port(port_raw: Option<&str>, default: Option<u16>) -> Result<Option<u16>, ParseError> {
    let Some(raw) = port_raw else {
        return Ok(None);
    };
    if raw.is_empty() {
        return Ok(None);
    }
    if !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ParseError::InvalidPort);
    }
    let port: u16 = raw.parse().map_err(|_| ParseError::InvalidPort)?;
    if Some(port) == default {
        Ok(None)
    } else {
        Ok(Some(port))
    }
}

fn is_forbidden_host_byte(b: u8) -> bool {
    matches!(
        b,
        0x00 | b'\t'
            | b'\n'
            | b'\r'
            | b' '
            | b'#'
            | b'/'
            | b':'
            | b'<'
            | b'>'
            | b'?'
            | b'@'
            | b'['
            | b'\\'
            | b']'
            | b'^'
            | b'|'
    )
}

fn is_forbidden_domain_byte(b: u8) -> bool {
    b <= 0x1F || b == 0x7F || b == b'%' || is_forbidden_host_byte(b)
}

fn parse_opaque_host(raw: &str) -> Result<String, ParseError> {
    if let Some(inner) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return parse_ipv6(inner);
    }
    if raw.bytes().any(is_forbidden_host_byte) {
        return Err(ParseError::InvalidDomain);
    }
    let mut out = String::with_capacity(raw.len());
    percent_encode_into(raw, &mut out, EncodeSet::C0Control);
    Ok(out)
}

fn parse_special_host(raw: &str) -> Result<String, ParseError> {
    if let Some(inner) = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return parse_ipv6(inner);
    }
    // Percent-decode into UTF-8 first (WHATWG host parser).
    let decoded = percent_decode_utf8(raw)?;
    let ascii = domain_to_ascii(&decoded)?;
    if ascii.is_empty() {
        return Err(ParseError::EmptyHost);
    }
    if ascii.bytes().any(is_forbidden_domain_byte) {
        return Err(ParseError::InvalidDomain);
    }
    if ends_in_a_number(&ascii) {
        parse_ipv4(&ascii)
    } else {
        Ok(ascii)
    }
}

fn percent_decode_utf8(raw: &str) -> Result<Cow<'_, str>, ParseError> {
    if !raw.as_bytes().contains(&b'%') {
        return Ok(Cow::Borrowed(raw));
    }
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out)
        .map(Cow::Owned)
        .map_err(|_| ParseError::InvalidDomain)
}

#[inline]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn has_xn_label(s: &str) -> bool {
    s.split('.')
        .any(|label| label.len() >= 4 && label.as_bytes()[..4].eq_ignore_ascii_case(b"xn--"))
}

fn domain_to_ascii(domain: &str) -> Result<String, ParseError> {
    if domain.is_empty() {
        return Err(ParseError::EmptyHost);
    }
    if domain.is_ascii() && !has_xn_label(domain) {
        if domain.bytes().any(is_forbidden_domain_byte) {
            return Err(ParseError::InvalidDomain);
        }
        return Ok(domain.to_ascii_lowercase());
    }
    // Check forbidden ASCII domain characters before calling IDNA.
    if domain.bytes().any(is_forbidden_domain_byte) {
        return Err(ParseError::InvalidDomain);
    }
    #[cfg(windows)]
    {
        idn_to_ascii_windows(domain)
    }
    #[cfg(not(windows))]
    {
        if domain.is_ascii() {
            Ok(domain.to_ascii_lowercase())
        } else {
            Err(ParseError::InvalidDomain)
        }
    }
}

#[cfg(windows)]
fn idn_to_ascii_windows(domain: &str) -> Result<String, ParseError> {
    use windows::Win32::Globalization::{IdnToAscii, IdnToUnicode};

    // Normalize WHATWG IDNA label separators (`。` U+3002, `．` U+FF0E, `｡` U+FF61) and
    // process per-label so empty/trailing-dot edge cases and ASCII labels with `_` stay exact.
    let mut normalized = String::with_capacity(domain.len());
    for ch in domain.chars() {
        match ch {
            '\u{3002}' | '\u{FF0E}' | '\u{FF61}' => normalized.push('.'),
            _ => normalized.push(ch),
        }
    }
    let mut out = String::with_capacity(normalized.len() + 16);
    let mut first = true;
    for label in normalized.split('.') {
        if !first {
            out.push('.');
        }
        first = false;
        if label.is_empty() {
            continue;
        }
        let is_xn = label.len() >= 4 && label.as_bytes()[..4].eq_ignore_ascii_case(b"xn--");
        if label.is_ascii() {
            let lower = label.to_ascii_lowercase();
            if is_xn {
                // Validate punycode via IdnToUnicode (IdnToAscii passes ASCII through unchecked).
                let utf16: Vec<u16> = lower.encode_utf16().collect();
                let decoded_len = unsafe { IdnToUnicode(0, &utf16, None) };
                if decoded_len <= 0 {
                    return Err(ParseError::InvalidDomain);
                }
            }
            out.push_str(&lower);
            continue;
        }
        // IDNA2008 non-transitional: Win32 `IdnToAscii` uses transitional mapping (`ß -> ss`,
        // `ς -> σ`), so encode labels containing UTS #46 deviation characters directly via
        // RFC 3492 punycode after case-folding other characters.
        if label.contains(['ß', 'ς', '\u{200C}', '\u{200D}']) {
            let mut folded = String::with_capacity(label.len());
            for ch in label.chars() {
                if matches!(ch, 'ß' | 'ς' | '\u{200C}' | '\u{200D}') {
                    folded.push(ch);
                } else {
                    folded.extend(ch.to_lowercase());
                }
            }
            out.push_str("xn--");
            punycode_encode(&folded, &mut out)?;
            continue;
        }
        let utf16: Vec<u16> = label.encode_utf16().collect();
        let needed = unsafe { IdnToAscii(0, &utf16, None) };
        if needed <= 0 {
            return Err(ParseError::InvalidDomain);
        }
        let mut buf = vec![0u16; needed as usize];
        let written = unsafe { IdnToAscii(0, &utf16, Some(&mut buf)) };
        if written <= 0 {
            return Err(ParseError::InvalidDomain);
        }
        for &u in &buf[..written as usize] {
            if u > 0x7F {
                return Err(ParseError::InvalidDomain);
            }
            out.push((u as u8).to_ascii_lowercase() as char);
        }
    }
    if out.is_empty() {
        return Err(ParseError::EmptyHost);
    }
    Ok(out)
}

/// Minimal RFC 3492 punycode encoder for UTS #46 non-transitional deviation labels.
#[cfg(windows)]
fn punycode_encode(input: &str, out: &mut String) -> Result<(), ParseError> {
    const BASE: u32 = 36;
    const TMIN: u32 = 1;
    const TMAX: u32 = 26;
    const SKEW: u32 = 38;
    const DAMP: u32 = 700;
    const INITIAL_BIAS: u32 = 72;
    const INITIAL_N: u32 = 128;

    let chars: Vec<u32> = input.chars().map(u32::from).collect();
    let mut basic = 0u32;
    for &cp in &chars {
        if cp < 0x80 {
            out.push(cp as u8 as char);
            basic += 1;
        }
    }
    let mut h = basic;
    if basic > 0 {
        out.push('-');
    }
    let mut n = INITIAL_N;
    let mut delta = 0u32;
    let mut bias = INITIAL_BIAS;
    let len = chars.len() as u32;

    while h < len {
        let m = chars
            .iter()
            .copied()
            .filter(|&c| c >= n)
            .min()
            .ok_or(ParseError::InvalidDomain)?;
        delta = delta
            .checked_add(
                (m - n)
                    .checked_mul(h + 1)
                    .ok_or(ParseError::InvalidDomain)?,
            )
            .ok_or(ParseError::InvalidDomain)?;
        n = m;
        for &c in &chars {
            if c < n {
                delta = delta.checked_add(1).ok_or(ParseError::InvalidDomain)?;
            } else if c == n {
                let mut q = delta;
                let mut k = BASE;
                loop {
                    let t = if k <= bias {
                        TMIN
                    } else if k >= bias + TMAX {
                        TMAX
                    } else {
                        k - bias
                    };
                    if q < t {
                        break;
                    }
                    let digit = t + (q - t) % (BASE - t);
                    out.push(punycode_digit(digit));
                    q = (q - t) / (BASE - t);
                    k += BASE;
                }
                out.push(punycode_digit(q));
                // Adapt bias
                let mut d = if h == basic { delta / DAMP } else { delta >> 1 };
                d += d / (h + 1);
                let mut k_adapt = 0u32;
                while d > ((BASE - TMIN) * TMAX) / 2 {
                    d /= BASE - TMIN;
                    k_adapt += BASE;
                }
                bias = k_adapt + ((BASE - TMIN + 1) * d) / (d + SKEW);
                delta = 0;
                h += 1;
            }
        }
        delta += 1;
        n += 1;
    }
    Ok(())
}

#[cfg(windows)]
fn punycode_digit(d: u32) -> char {
    if d < 26 {
        (b'a' + d as u8) as char
    } else {
        (b'0' + (d - 26) as u8) as char
    }
}

fn ends_in_a_number(input: &str) -> bool {
    let trimmed = match input.strip_suffix('.') {
        Some("") => return false,
        Some(rest) => rest,
        None => input,
    };
    let Some(last) = trimmed.rsplit('.').next() else {
        return false;
    };
    if !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    parse_ipv4_number(last).is_some()
}

fn parse_ipv4_number(part: &str) -> Option<u64> {
    if part.is_empty() {
        return None;
    }
    if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
        if hex.is_empty() {
            return Some(0);
        }
        let mut acc = 0u64;
        for b in hex.bytes() {
            let d = hex_val(b)?;
            acc = acc.checked_mul(16)?.checked_add(u64::from(d))?;
        }
        return Some(acc);
    }
    if part.len() > 1 && part.starts_with('0') {
        let mut acc = 0u64;
        for b in part.bytes().skip(1) {
            if !(b'0'..=b'7').contains(&b) {
                return None;
            }
            acc = acc.checked_mul(8)?.checked_add(u64::from(b - b'0'))?;
        }
        return Some(acc);
    }
    let mut acc = 0u64;
    for b in part.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        acc = acc.checked_mul(10)?.checked_add(u64::from(b - b'0'))?;
    }
    Some(acc)
}

fn parse_ipv4(input: &str) -> Result<String, ParseError> {
    let mut parts: Vec<&str> = input.split('.').collect();
    if parts.last() == Some(&"") && parts.len() > 1 {
        parts.pop();
    }
    if parts.is_empty() || parts.len() > 4 {
        return Err(ParseError::InvalidIpv4);
    }
    let mut numbers = Vec::with_capacity(parts.len());
    for part in parts {
        let n = parse_ipv4_number(part).ok_or(ParseError::InvalidIpv4)?;
        numbers.push(n);
    }
    for &n in &numbers[..numbers.len() - 1] {
        if n > 255 {
            return Err(ParseError::InvalidIpv4);
        }
    }
    let last = *numbers.last().unwrap();
    let max_last = 1u64 << (8 * (5 - numbers.len()));
    if last >= max_last {
        return Err(ParseError::InvalidIpv4);
    }
    let mut ipv4 = last;
    for (idx, &n) in numbers[..numbers.len() - 1].iter().enumerate() {
        ipv4 += n << (8 * (3 - idx));
    }
    Ok(format!(
        "{}.{}.{}.{}",
        (ipv4 >> 24) & 0xFF,
        (ipv4 >> 16) & 0xFF,
        (ipv4 >> 8) & 0xFF,
        ipv4 & 0xFF
    ))
}

/// WHATWG IPv6 address parser and canonical serializer (wraps output in `[...]`).
fn parse_ipv6(input: &str) -> Result<String, ParseError> {
    let bytes = input.as_bytes();
    let mut address = [0u16; 8];
    let mut piece_index = 0usize;
    let mut compress: Option<usize> = None;
    let mut i = 0usize;

    if bytes.get(i) == Some(&b':') {
        if bytes.get(i + 1) != Some(&b':') {
            return Err(ParseError::InvalidIpv6);
        }
        i += 2;
        piece_index += 1;
        compress = Some(piece_index);
    }

    while i < bytes.len() {
        if piece_index == 8 {
            return Err(ParseError::InvalidIpv6);
        }
        if bytes[i] == b':' {
            if compress.is_some() {
                return Err(ParseError::InvalidIpv6);
            }
            i += 1;
            piece_index += 1;
            compress = Some(piece_index);
            continue;
        }
        let mut value = 0u16;
        let mut length = 0usize;
        while length < 4
            && i < bytes.len()
            && let Some(d) = hex_val(bytes[i])
        {
            value = (value << 4) | u16::from(d);
            i += 1;
            length += 1;
        }
        if bytes.get(i) == Some(&b'.') {
            if length == 0 {
                return Err(ParseError::InvalidIpv6);
            }
            i -= length;
            if piece_index > 6 {
                return Err(ParseError::InvalidIpv6);
            }
            let mut numbers_seen = 0usize;
            while i < bytes.len() {
                let mut ipv4_piece: Option<u16> = None;
                if numbers_seen > 0 {
                    if bytes[i] == b'.' && numbers_seen < 4 {
                        i += 1;
                    } else {
                        return Err(ParseError::InvalidIpv6);
                    }
                }
                if !bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    return Err(ParseError::InvalidIpv6);
                }
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    let digit = u16::from(bytes[i] - b'0');
                    match ipv4_piece {
                        None => ipv4_piece = Some(digit),
                        Some(0) => return Err(ParseError::InvalidIpv6),
                        Some(prev) => {
                            let next = prev * 10 + digit;
                            if next > 255 {
                                return Err(ParseError::InvalidIpv6);
                            }
                            ipv4_piece = Some(next);
                        }
                    }
                    i += 1;
                }
                address[piece_index] = (address[piece_index] << 8) | ipv4_piece.unwrap();
                numbers_seen += 1;
                if numbers_seen == 2 || numbers_seen == 4 {
                    piece_index += 1;
                }
            }
            if numbers_seen != 4 {
                return Err(ParseError::InvalidIpv6);
            }
            break;
        } else if bytes.get(i) == Some(&b':') {
            i += 1;
            if i == bytes.len() {
                return Err(ParseError::InvalidIpv6);
            }
        } else if i < bytes.len() {
            return Err(ParseError::InvalidIpv6);
        }
        address[piece_index] = value;
        piece_index += 1;
    }

    if let Some(compress_pos) = compress {
        let mut swaps = piece_index - compress_pos;
        piece_index = 7;
        while piece_index != 0 && swaps > 0 {
            address.swap(piece_index, compress_pos + swaps - 1);
            piece_index -= 1;
            swaps -= 1;
        }
    } else if piece_index != 8 {
        return Err(ParseError::InvalidIpv6);
    }

    Ok(format_ipv6(&address))
}

fn format_ipv6(address: &[u16; 8]) -> String {
    use std::fmt::Write as _;

    // Find longest run of >=2 consecutive zero hextets.
    let mut best_start = None;
    let mut best_len = 1usize;
    let mut cur_start = None;
    let mut cur_len = 0usize;
    for (idx, &piece) in address.iter().enumerate() {
        if piece == 0 {
            if cur_start.is_none() {
                cur_start = Some(idx);
                cur_len = 1;
            } else {
                cur_len += 1;
            }
            if cur_len > best_len {
                best_len = cur_len;
                best_start = cur_start;
            }
        } else {
            cur_start = None;
            cur_len = 0;
        }
    }

    let mut out = String::with_capacity(41);
    out.push('[');
    let mut ignore_zero = false;
    for (idx, &piece) in address.iter().enumerate() {
        if ignore_zero && piece == 0 {
            continue;
        }
        ignore_zero = false;
        if best_start == Some(idx) {
            out.push_str(if idx == 0 { "::" } else { ":" });
            ignore_zero = true;
            continue;
        }
        let _ = write!(out, "{piece:x}");
        if idx != 7 {
            out.push(':');
        }
    }
    out.push(']');
    out
}

fn split_path_query_fragment(tail: &str) -> (&str, Option<&str>) {
    match tail.find(['?', '#']) {
        Some(pos) => (&tail[..pos], Some(&tail[pos..])),
        None => (tail, None),
    }
}

fn is_windows_drive_letter(seg: &str) -> bool {
    let b = seg.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && matches!(b[1], b':' | b'|')
}

fn is_single_dot(seg: &str) -> bool {
    seg == "." || seg.eq_ignore_ascii_case("%2e")
}

fn is_double_dot(seg: &str) -> bool {
    seg == ".."
        || seg.eq_ignore_ascii_case(".%2e")
        || seg.eq_ignore_ascii_case("%2e.")
        || seg.eq_ignore_ascii_case("%2e%2e")
}

fn append_normalized_path(
    out: &mut String,
    raw_path: &str,
    special: bool,
    is_file: bool,
    normalize_drive_bar: bool,
    ensure_leading_slash: bool,
) {
    if raw_path.is_empty() {
        if ensure_leading_slash {
            out.push('/');
        }
        return;
    }

    let trimmed = if special {
        raw_path
            .strip_prefix('/')
            .or_else(|| raw_path.strip_prefix('\\'))
            .unwrap_or(raw_path)
    } else {
        raw_path.strip_prefix('/').unwrap_or(raw_path)
    };

    // Fast streaming path: no backslashes, no file-drive rewrite, and no dot-segments.
    if !is_file
        && (!special || !raw_path.as_bytes().contains(&b'\\'))
        && !trimmed
            .split('/')
            .any(|seg| is_single_dot(seg) || is_double_dot(seg))
    {
        for seg in trimmed.split('/') {
            out.push('/');
            percent_encode_into(seg, out, EncodeSet::Path);
        }
        return;
    }

    let raw_segments: Vec<&str> = if special {
        trimmed.split(['/', '\\']).collect()
    } else {
        trimmed.split('/').collect()
    };

    let mut segments: Vec<String> = Vec::with_capacity(raw_segments.len());
    let last_idx = raw_segments.len().saturating_sub(1);

    for (idx, seg) in raw_segments.into_iter().enumerate() {
        let is_last = idx == last_idx;
        if is_double_dot(seg) {
            if !(is_file && segments.len() == 1 && is_windows_drive_letter(&segments[0])) {
                segments.pop();
            }
            if is_last {
                segments.push(String::new());
            }
        } else if is_single_dot(seg) {
            if is_last {
                segments.push(String::new());
            }
        } else {
            let mut encoded = String::with_capacity(seg.len());
            if is_file && normalize_drive_bar && segments.is_empty() && is_windows_drive_letter(seg)
            {
                encoded.push(seg.as_bytes()[0] as char);
                encoded.push(':');
            } else {
                percent_encode_into(seg, &mut encoded, EncodeSet::Path);
            }
            segments.push(encoded);
        }
    }

    if segments.is_empty() {
        if ensure_leading_slash {
            out.push('/');
        }
        return;
    }

    for seg in segments {
        out.push('/');
        out.push_str(&seg);
    }
}

fn append_query_or_fragment(
    out: &mut String,
    qf: &str,
    special: bool,
) -> (Option<usize>, Option<usize>) {
    if let Some(rest) = qf.strip_prefix('?') {
        append_query_and_fragment(out, rest, special)
    } else if let Some(frag) = qf.strip_prefix('#') {
        let f_start = out.len();
        out.push('#');
        percent_encode_into(frag, out, EncodeSet::Fragment);
        (None, Some(f_start))
    } else {
        (None, None)
    }
}

fn append_query_and_fragment(
    out: &mut String,
    after_q: &str,
    special: bool,
) -> (Option<usize>, Option<usize>) {
    let q_start = out.len();
    out.push('?');
    let (query, frag) = match after_q.split_once('#') {
        Some((q, f)) => (q, Some(f)),
        None => (after_q, None),
    };
    let set = if special {
        EncodeSet::SpecialQuery
    } else {
        EncodeSet::Query
    };
    percent_encode_into(query, out, set);
    let f_start = frag.map(|f| {
        let start = out.len();
        out.push('#');
        percent_encode_into(f, out, EncodeSet::Fragment);
        start
    });
    (Some(q_start), f_start)
}

#[derive(Clone, Copy)]
enum EncodeSet {
    C0Control,
    Fragment,
    Query,
    SpecialQuery,
    Path,
    Userinfo,
}

fn should_encode(b: u8, set: EncodeSet) -> bool {
    if b <= 0x1F || b > 0x7E {
        return true;
    }
    match set {
        EncodeSet::C0Control => false,
        EncodeSet::Fragment => matches!(b, b' ' | b'"' | b'<' | b'>' | b'`'),
        EncodeSet::Query => matches!(b, b' ' | b'"' | b'#' | b'<' | b'>'),
        EncodeSet::SpecialQuery => matches!(b, b' ' | b'"' | b'#' | b'<' | b'>' | b'\''),
        EncodeSet::Path => matches!(
            b,
            b' ' | b'"' | b'#' | b'<' | b'>' | b'?' | b'`' | b'{' | b'}'
        ),
        EncodeSet::Userinfo => matches!(
            b,
            b' ' | b'"'
                | b'#'
                | b'<'
                | b'>'
                | b'?'
                | b'`'
                | b'{'
                | b'}'
                | b'/'
                | b':'
                | b';'
                | b'='
                | b'@'
                | b'['
                | b'\\'
                | b']'
                | b'^'
                | b'|'
        ),
    }
}

fn percent_encode_into(input: &str, out: &mut String, set: EncodeSet) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for b in input.bytes() {
        if should_encode(b, set) {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        } else {
            out.push(b as char);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_special_schemes_ports_paths_ips_idn_userinfo_and_nonspecial() {
        let valid_cases = [
            // Default port stripping, case normalization, bare-domain trailing slash
            ("http://example.com", "http://example.com/"),
            ("https://example.com", "https://example.com/"),
            ("HTTP://EXAMPLE.COM", "http://example.com/"),
            ("HTTPS://Example.Com:443", "https://example.com/"),
            ("http://example.com:80", "http://example.com/"),
            ("http://example.com:80/", "http://example.com/"),
            ("https://example.com:443/path", "https://example.com/path"),
            ("http://example.com:8080", "http://example.com:8080/"),
            (
                "https://example.com:8443/a/b",
                "https://example.com:8443/a/b",
            ),
            ("http://example.com:", "http://example.com/"),
            ("https://example.com:/foo", "https://example.com/foo"),
            ("http://example.com:0/foo", "http://example.com:0/foo"),
            (
                "http://example.com:65535/foo",
                "http://example.com:65535/foo",
            ),
            (
                "ftp://FTP.Example.COM:21/dir/file.txt",
                "ftp://ftp.example.com/dir/file.txt",
            ),
            (
                "ftp://ftp.example.com:2121/dir",
                "ftp://ftp.example.com:2121/dir",
            ),
            ("ws://example.com:80/socket", "ws://example.com/socket"),
            (
                "ws://example.com:8080/socket",
                "ws://example.com:8080/socket",
            ),
            ("wss://example.com:443/socket", "wss://example.com/socket"),
            (
                "wss://example.com:9443/socket",
                "wss://example.com:9443/socket",
            ),
            ("http:example.com/foo", "http://example.com/foo"),
            ("https:///example.com/foo", "https://example.com/foo"),
            ("http:///foo", "http://foo/"),
            // Case-sensitive path/query/fragment
            (
                "https://Example.COM/Raptim/Docs?Ver=0.2.3#Compat",
                "https://example.com/Raptim/Docs?Ver=0.2.3#Compat",
            ),
            // Dot-segments and backslash normalization
            (
                "https://example.com/a/b/c/./../../g",
                "https://example.com/a/g",
            ),
            ("https://example.com/a/b/..", "https://example.com/a/"),
            ("https://example.com/a/b/.", "https://example.com/a/b/"),
            ("https://example.com/a/b/../", "https://example.com/a/"),
            ("https://example.com/..", "https://example.com/"),
            ("https://example.com/.", "https://example.com/"),
            (
                "https://example.com/a/%2e/b/%2e%2e/c",
                "https://example.com/a/c",
            ),
            (
                "https://example.com/a/.%2E/b/%2E./c",
                "https://example.com/c",
            ),
            (
                "https://github.com/KHWLGH/Raptim/releases/../../other/repo",
                "https://github.com/KHWLGH/other/repo",
            ),
            (
                "https://example.com\\a\\b\\..\\c",
                "https://example.com/a/c",
            ),
            // IPv4 literals
            ("http://127.0.0.1/", "http://127.0.0.1/"),
            ("http://127.0.0.1:8080/start", "http://127.0.0.1:8080/start"),
            ("http://127.1/a", "http://127.0.0.1/a"),
            ("http://127.0.1/a", "http://127.0.0.1/a"),
            ("http://0x7f000001/a", "http://127.0.0.1/a"),
            ("http://0177.0.0.1/a", "http://127.0.0.1/a"),
            ("http://127.0.0.1./a", "http://127.0.0.1/a"),
            (
                "http://192.168.1.1:80/index.html",
                "http://192.168.1.1/index.html",
            ),
            ("https://0x7f.0.0.1/", "https://127.0.0.1/"),
            ("https://0x.0.0.1/", "https://0.0.0.1/"),
            ("https://127.0.0.010/", "https://127.0.0.8/"),
            ("https://0xffffffff/", "https://255.255.255.255/"),
            // IPv6 literals
            ("http://[::1]/", "http://[::1]/"),
            ("http://[::1]:8080/test", "http://[::1]:8080/test"),
            ("http://[0:0:0:0:0:0:0:1]/", "http://[::1]/"),
            (
                "http://[2001:0db8:0000:0000:0000:ff00:0042:8329]/path",
                "http://[2001:db8::ff00:42:8329]/path",
            ),
            ("http://[2001:db8::1:0:0:1]/", "http://[2001:db8::1:0:0:1]/"),
            ("http://[::ffff:192.0.2.128]/", "http://[::ffff:c000:280]/"),
            ("http://[0:0:1:0:0:0:1:0]/", "http://[0:0:1::1:0]/"),
            ("http://[::1]:80/", "http://[::1]/"),
            ("https://[::]/", "https://[::]/"),
            ("https://[1:0:0:2:0:0:0:3]/", "https://[1:0:0:2::3]/"),
            ("https://[1:0:2:0:3:0:4:0]/", "https://[1:0:2:0:3:0:4:0]/"),
            // IDN Unicode hosts (Chinese, Japanese, Korean, Cyrillic, German, Greek, French)
            (
                "https://中文.测试/路径?键=值#锚点",
                "https://xn--fiq228c.xn--0zwm56d/%E8%B7%AF%E5%BE%84?%E9%94%AE=%E5%80%BC#%E9%94%9A%E7%82%B9",
            ),
            (
                "https://例え.jp/テスト",
                "https://xn--r8jz45g.jp/%E3%83%86%E3%82%B9%E3%83%88",
            ),
            ("https://münchen.de/", "https://xn--mnchen-3ya.de/"),
            (
                "https://München.DE/straße",
                "https://xn--mnchen-3ya.de/stra%C3%9Fe",
            ),
            (
                "https://café.example.com/menu",
                "https://xn--caf-dma.example.com/menu",
            ),
            (
                "https://sub.中文。example.com/a",
                "https://sub.xn--fiq228c.example.com/a",
            ),
            ("https://XN--FIQ228C.COM/", "https://xn--fiq228c.com/"),
            ("https://faß.de/", "https://xn--fa-hia.de/"),
            ("https://straße.de/", "https://xn--strae-oqa.de/"),
            ("https://βόλος.com/", "https://xn--nxasmm1c.com/"),
            ("https://bücher.example/", "https://xn--bcher-kva.example/"),
            ("https://BÜCHER.example/", "https://xn--bcher-kva.example/"),
            ("https://日本語.jp/", "https://xn--wgv71a119e.jp/"),
            ("https://한국어.kr/", "https://xn--3e0bk47br7k.kr/"),
            (
                "https://пример.испытание/",
                "https://xn--e1afmkfd.xn--80akhbyknj4f/",
            ),
            (
                "https://my_host.example.com/x",
                "https://my_host.example.com/x",
            ),
            ("https://%65xample.com/", "https://example.com/"),
            ("https://example.com./a", "https://example.com./a"),
            // Userinfo
            (
                "https://user:pass@example.com/path",
                "https://user:pass@example.com/path",
            ),
            (
                "https://user@example.com/path",
                "https://user@example.com/path",
            ),
            (
                "https://user:@example.com/path",
                "https://user@example.com/path",
            ),
            (
                "https://:pass@example.com/path",
                "https://:pass@example.com/path",
            ),
            ("https://:@example.com/path", "https://example.com/path"),
            ("https://@example.com/path", "https://example.com/path"),
            (
                "https://u s:p@w@example.com/path",
                "https://u%20s:p%40w@example.com/path",
            ),
            // Non-special schemes
            ("mailto:user@example.com", "mailto:user@example.com"),
            (
                "mailto:user@example.com?subject=hello world",
                "mailto:user@example.com?subject=hello%20world",
            ),
            ("steam://rungameid/730", "steam://rungameid/730"),
            ("ms-settings:display", "ms-settings:display"),
            (
                "vscode://file/C:/Users/me/project",
                "vscode://file/C:/Users/me/project",
            ),
            ("vscode://extension", "vscode://extension"),
            ("javascript:alert(1)", "javascript:alert(1)"),
            ("about:blank", "about:blank"),
            (
                "custom+scheme-1.0://host:1234/a/../b?x='1'#f`g",
                "custom+scheme-1.0://host:1234/b?x='1'#f%60g",
            ),
            ("custom://HostName/Path", "custom://HostName/Path"),
            ("custom:///a/b", "custom:///a/b"),
            ("custom://", "custom://"),
            ("foo://host/a\\b", "foo://host/a\\b"),
            ("foo:bar/../baz", "foo:bar/../baz"),
            ("C:\\Apps\\app.exe", "c:\\Apps\\app.exe"),
            // File URLs
            (
                "file:///C:/Users/me/file.txt",
                "file:///C:/Users/me/file.txt",
            ),
            (
                "file:///C|/Users/me/file.txt",
                "file:///C|/Users/me/file.txt",
            ),
            ("file:C|/Users/me/file.txt", "file:///C:/Users/me/file.txt"),
            ("file:/C|/Users/me/file.txt", "file:///C:/Users/me/file.txt"),
            (
                "file://C|/Users/me/file.txt",
                "file:///C:/Users/me/file.txt",
            ),
            ("file:///C:/a/../..", "file:///C:/"),
            ("file:///C|/..", "file:///C|/"),
            (
                "file://localhost/C:/Users/me/file.txt",
                "file:///C:/Users/me/file.txt",
            ),
            (
                "file://server/share/file.txt",
                "file://server/share/file.txt",
            ),
            // Query & fragment percent-encoding
            (
                "https://example.com/a b\"c<d>e`f{g}h?q=a b'c\"d<e>f#h i\"j<k>l`m",
                "https://example.com/a%20b%22c%3Cd%3Ee%60f%7Bg%7Dh?q=a%20b%27c%22d%3Ce%3Ef#h%20i%22j%3Ck%3El%60m",
            ),
            ("https://example.com/?", "https://example.com/?"),
            ("https://example.com/#", "https://example.com/#"),
            ("https://example.com/?#", "https://example.com/?#"),
            ("https://example.com?a=1", "https://example.com/?a=1"),
            ("https://example.com#frag", "https://example.com/#frag"),
            // Whitespace & control stripping
            ("  https://example.com/path  ", "https://example.com/path"),
            ("https://exa\tmple.com/a\nb\rc", "https://example.com/abc"),
            ("\x01https://example.com/\x1f", "https://example.com/"),
        ];

        for (raw, expected) in valid_cases {
            let parsed = Url::parse(raw).unwrap_or_else(|e| panic!("failed on {raw:?}: {e}"));
            assert_eq!(parsed.to_string(), expected, "input={raw:?}");
            let mut fast = String::new();
            if write_canonical_http_url_into(raw, &mut fast) {
                assert!(is_valid_fast_http_url(raw));
                assert_eq!(fast, expected, "fast path mismatch on input={raw:?}");
                assert!(matches!(parsed.scheme(), "http" | "https"));
                assert!(parsed.has_host());
            }
        }
        // Common canonical HTTP(S) URLs must hit the zero-allocation fast path.
        for canonical in [
            "https://example.com",
            "https://example.com/",
            "http://example.com:8080/a/b?k=v#top",
            "https://github.com/KHWLGH/Raptim/releases?page=2#latest",
            "https://example.com?a=1",
            "https://example.com#frag",
        ] {
            assert!(
                is_valid_fast_http_url(canonical),
                "expected fast hit on {canonical}"
            );
            let mut fast = String::new();
            assert!(write_canonical_http_url_into(canonical, &mut fast));
            assert_eq!(fast, Url::parse(canonical).unwrap().as_str());
        }
    }

    #[test]
    fn rejects_malformed_urls() {
        for raw in [
            "",
            "   ",
            "notaurl",
            "http://",
            "https://",
            "http://:80/",
            "http://example.com:65536/foo",
            "http://example.com:abc/foo",
            "http://example.com:-1/foo",
            "http://256.0.0.1/a",
            "http://127.0.0.1.2/a",
            "https://127.0.0.08/",
            "https://0x100000000/",
            "http://[::1",
            "http://[::1::2]/",
            "http://[1:2:3:4:5:6:7:8:9]/",
            "https://xn--999999999999999999.com/",
            "https://xn---invalid.com/",
            "123://example.com",
            "ht tp://example.com",
            "http://exa mple.com",
            "http://ex<ample.com",
            "http://ex^ample.com",
            "://example.com",
            "example.com",
            "http://user:pass@",
            "custom://:80/a",
        ] {
            assert!(
                !is_valid_fast_http_url(raw),
                "{raw:?} must not pass fast HTTP URL check"
            );
            assert!(Url::parse(raw).is_err(), "{raw:?} should fail to parse");
        }
    }

    #[test]
    fn joins_relative_urls_accurately() {
        let base = Url::parse("https://example.com/docs/index.html").unwrap();
        assert_eq!(
            base.join("/favicon.ico").unwrap().as_str(),
            "https://example.com/favicon.ico"
        );
        assert_eq!(
            base.join("icon.png?a=1&b=2").unwrap().as_str(),
            "https://example.com/docs/icon.png?a=1&b=2"
        );
        assert_eq!(
            base.join("../img/logo.png").unwrap().as_str(),
            "https://example.com/img/logo.png"
        );
        assert_eq!(
            base.join("//cdn.example.com/icon.png").unwrap().as_str(),
            "https://cdn.example.com/icon.png"
        );
        assert_eq!(
            base.join("https://other.example.com/a.ico")
                .unwrap()
                .as_str(),
            "https://other.example.com/a.ico"
        );
        assert_eq!(
            base.join("?v=2").unwrap().as_str(),
            "https://example.com/docs/index.html?v=2"
        );
        assert_eq!(
            base.join("#top").unwrap().as_str(),
            "https://example.com/docs/index.html#top"
        );
    }
}
