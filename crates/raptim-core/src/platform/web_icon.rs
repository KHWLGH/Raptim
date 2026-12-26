//! A web address has no file on disk to take an icon from, so the page itself is asked for one.
//! Everything here blocks, which is fine because every icon call site already runs off the event
//! loop. Any failure — offline, dead host, undecodable image — means "no icon", the same silent
//! outcome a missing executable has.

use crate::url_norm::Url;
use core::ffi::c_void;
use windows::{Win32::Networking::WinHttp::*, core::PCWSTR};

/// HTML is only read to find the icon links inside it.
const PAGE_LIMIT: usize = 256 * 1024;
/// Generous for a 180px PNG, still small enough to stop at a mis-typed image address.
const IMAGE_LIMIT: usize = 1024 * 1024;
/// `Entry::validate` caps an embedded icon at 256KB.
const STORED_LIMIT: usize = 200 * 1024;
/// A site with several declared icons still gets one chance each, not one per `<link>` tag.
const SIDE_ATTEMPTS: usize = 4;
/// Under this the icon is unreadable in the grid; over this it wastes database space.
const SHORTEST_EDGE: u32 = 16;
/// The largest edge a server is allowed to hand back before it is refused. Kept well above
/// `STORE_MAX` because the answer is downscaled, not rejected, between the two.
const MAX_EDGE: u32 = 4096;
/// The edge a touch icon carries by convention when it declares no `sizes` of its own.
const TOUCH_ICON_EDGE: u32 = 180;
/// How long one address may keep a background slot before the lookup is abandoned.
const ATTEMPT_BUDGET: std::time::Duration = std::time::Duration::from_secs(10);
/// A server that refuses unknown clients just gets the same answer as one that is not there.
const USER_AGENT: &str = concat!(
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Raptim/",
    env!("CARGO_PKG_VERSION"),
    " favicon"
);

struct Handle(*mut c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

pub fn fetch(url: &str) -> Vec<u8> {
    let Ok(page) = Url::parse(url) else {
        return Vec::new();
    };
    if !matches!(page.scheme(), "http" | "https") {
        return Vec::new();
    }
    let deadline = std::time::Instant::now() + ATTEMPT_BUDGET;
    let mut base = page.clone();
    let mut sessions = HttpSession::default();
    let mut candidates = match get(&mut sessions, &page, PAGE_LIMIT, true, deadline) {
        Some(page_response) if page_response.ok() && page_response.is_html() => {
            base = page_response.url;
            icon_links(&String::from_utf8_lossy(&page_response.body), &base)
        }
        _ => Vec::new(),
    };
    candidates.truncate(SIDE_ATTEMPTS);
    if let Ok(fallback) = base.join("/favicon.ico") {
        candidates.push(fallback);
    }
    for candidate in candidates {
        // A host that stalls costs its full timeout per request; give up on the whole entry rather
        // than holding a background slot for half a minute.
        if std::time::Instant::now() >= deadline {
            break;
        }
        if let Some(answer) = get(&mut sessions, &candidate, IMAGE_LIMIT, false, deadline)
            && answer.ok()
            && let Some(png) = to_png(&answer.body)
        {
            return png;
        }
    }
    Vec::new()
}

/// The `<link rel="…icon…">` addresses of a document, biggest expected edge first.
fn icon_links(html: &str, page: &Url) -> Vec<Url> {
    let mut found = Vec::new();
    for (names, values) in link_tags(html) {
        let rel = attribute(&names, &names, "rel").unwrap_or_default();
        if !rel.contains("icon") {
            continue;
        }
        // `href` is read out of the original casing: the name is matched case-insensitively and
        // `rel` is safe to lowercase, a resource path is not.
        let Some(href) = attribute(&names, &values, "href") else {
            continue;
        };
        if let Ok(resolved) = page.join(&href.trim().replace("&amp;", "&"))
            && matches!(resolved.scheme(), "http" | "https")
        {
            let declared = declared_edge(&names);
            let touch = rel.contains("apple-touch") && declared == 0;
            let idx = found.len();
            found.push((
                if touch { TOUCH_ICON_EDGE } else { declared },
                idx,
                resolved,
            ));
        }
    }
    found.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().map(|(_, _, url)| url).collect()
}

/// Every `<link …>` body in the document as a lowercased copy and the original. ASCII
/// lowercasing keeps byte lengths, so the two always line up.
fn link_tags(html: &str) -> Vec<(String, String)> {
    let lowered = html.to_ascii_lowercase();
    let mut tags = Vec::new();
    let mut cursor = 0usize;
    while let Some(offset) = lowered[cursor..].find("<link") {
        let start = cursor + offset + "<link".len();
        cursor = start;
        let Some(width) = lowered[start..].find('>') else {
            continue;
        };
        tags.push((
            lowered[start..start + width].to_string(),
            html[start..start + width].to_string(),
        ));
    }
    tags
}

/// Value of `name="…"`, `name='…'` or `name=…` inside one tag body. The attribute *name* is looked up
/// in the case-folded copy — HTML spells names any way it likes — while the value is cut out of the
/// original, because a resource path is case-sensitive. ASCII folding keeps byte lengths, which is
/// what lets one set of offsets address both copies; that is also why `link_tags` keeps the pair.
fn attribute<'a>(lower: &str, raw: &'a str, name: &str) -> Option<&'a str> {
    let mut cursor = 0usize;
    while let Some(offset) = lower[cursor..].find(name) {
        let start = cursor + offset;
        cursor = start + name.len();
        let boundary = start == 0
            || matches!(
                lower.as_bytes()[start - 1],
                b' ' | b'\t' | b'\n' | b'\r' | b'/'
            );
        let equals = skip_space(lower, cursor);
        if !boundary || !lower[equals..].starts_with('=') {
            continue;
        }
        let value = &raw[skip_space(lower, equals + 1)..];
        let value = if let Some(value) = value.strip_prefix('"') {
            value.split('"').next()?
        } else if let Some(value) = value.strip_prefix('\'') {
            value.split('\'').next()?
        } else {
            value.split([' ', '\t', '\n', '\r', '>']).next()?
        };
        if !value.is_empty() {
            return Some(value);
        }
    }
    None
}
/// The byte offset of the first non-whitespace character at or after `at`.
fn skip_space(text: &str, at: usize) -> usize {
    let rest = &text[at..];
    at + rest.len() - rest.trim_start_matches([' ', '\t', '\n', '\r']).len()
}

/// The longest edge a `sizes` list promises, so a 180px touch icon beats a 16px one. `any` and
/// unparsable lists promise nothing and are tried last. Fed the case-folded copy: a sizes list is
/// dimensions, not a path, so folding it is free.
fn declared_edge(lower: &str) -> u32 {
    let Some(sizes) = attribute(lower, lower, "sizes") else {
        return 0;
    };
    sizes
        .split_whitespace()
        .filter_map(|token| {
            let (width, height) = token.split_once('x')?;
            Some(width.parse::<u32>().ok()?.max(height.parse::<u32>().ok()?))
        })
        .max()
        .unwrap_or(0)
}

/// Re-encode whatever the server called an icon into the PNG format every other icon source uses.
/// The edge limits go to the decoder rather than to its output: a compressed image is a fraction of
/// its own size, so checking the dimensions after decoding means the pixels were already allocated
/// by the time the answer was "too big".
fn to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let image = crate::icons::decode_best_ico(bytes)
        .or_else(|| crate::icons::decode_source_bytes(bytes, MAX_EDGE, 64 * 1024 * 1024))?;
    let (width, height) = image.dimensions();
    if width.min(height) < SHORTEST_EDGE || width.max(height) > MAX_EDGE {
        return None;
    }
    let png = crate::icons::encode(image).ok()?;
    (png.len() <= STORED_LIMIT).then_some(png)
}

/// One answered request. The status line travels with the body because a body is not an icon just
/// because the server named an image type on it: a 404 stub, a 500 trace page and a captive portal
/// that answers 200 with HTML all pass a content-type test, and none of them is what was asked for.
struct Response {
    url: Url,
    status: u16,
    content_type: String,
    body: Vec<u8>,
}
impl Response {
    fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    fn is_html(&self) -> bool {
        self.content_type.to_ascii_lowercase().contains("html")
    }
}

#[derive(Default)]
struct HttpSession {
    proxy: Option<Handle>,
    direct: Option<Handle>,
}

impl HttpSession {
    fn get(&mut self, host: &str) -> Option<*mut c_void> {
        let loopback = is_loopback(host);
        let slot = if loopback {
            &mut self.direct
        } else {
            &mut self.proxy
        };
        if let Some(handle) = slot {
            return Some(handle.0);
        }
        let agent = super::wide(USER_AGENT);
        let session = unsafe {
            WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                if loopback {
                    WINHTTP_ACCESS_TYPE_NO_PROXY
                } else {
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
                },
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        };
        if session.is_null() {
            return None;
        }
        unsafe {
            let _ = WinHttpSetTimeouts(session, 2000, 3000, 3000, 3000);
        }
        *slot = Some(Handle(session));
        Some(session)
    }
}

/// One plain GET with hard timeouts. Loopback never goes through a proxy, which is what a browser
/// does as well and what keeps the local test server reachable.
fn get(
    sessions: &mut HttpSession,
    url: &Url,
    limit: usize,
    truncate_at_limit: bool,
    deadline: std::time::Instant,
) -> Option<Response> {
    let host = url.host_str()?;
    let secure = url.scheme() == "https";
    let port = url.port_or_known_default()?;
    let mut object = url.path().to_string();
    if let Some(query) = url.query() {
        object.push('?');
        object.push_str(query);
    }
    let session = sessions.get(host)?;
    let server = super::wide(host);
    let verb = super::wide("GET");
    let path = super::wide(&object);
    let accepts: Vec<u16> = "Accept: image/*, */*;q=0.5\r\n".encode_utf16().collect();
    unsafe {
        let connect = WinHttpConnect(session, PCWSTR(server.as_ptr()), port, 0);
        if connect.is_null() {
            return None;
        }
        let _connect = Handle(connect);
        let request = WinHttpOpenRequest(
            connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            if secure {
                WINHTTP_FLAG_SECURE
            } else {
                WINHTTP_OPEN_REQUEST_FLAGS(0)
            },
        );
        if request.is_null() {
            return None;
        }
        let _request = Handle(request);
        let _ = WinHttpAddRequestHeaders(request, &accepts, WINHTTP_ADDREQ_FLAG_ADD);
        let set_remaining = || -> Option<()> {
            let left = deadline.checked_duration_since(std::time::Instant::now())?;
            let ms = i32::try_from(left.as_millis()).ok()?.max(1);
            WinHttpSetTimeouts(
                request,
                ms.min(2000),
                ms.min(3000),
                ms.min(3000),
                ms.min(3000),
            )
            .ok()
        };
        set_remaining()?;
        WinHttpSendRequest(request, None, None, 0, 0, 0).ok()?;
        set_remaining()?;
        WinHttpReceiveResponse(request, std::ptr::null_mut()).ok()?;
        // Read as text, not `WINHTTP_FLAG_NUMBER`: `header` decodes a UTF-16 buffer, which is what
        // the string form of the status code is. An unreadable status counts as "not 2xx" (0), so a
        // response this code cannot interpret never becomes an icon.
        let status = header(request, WINHTTP_QUERY_STATUS_CODE)
            .trim()
            .parse()
            .unwrap_or(0);
        let kind = header(request, WINHTTP_QUERY_CONTENT_TYPE);
        let mut body = Vec::new();
        let mut buffer = vec![0u8; 16 * 1024];
        loop {
            let mut available = 0u32;
            set_remaining()?;
            WinHttpQueryDataAvailable(request, &mut available).ok()?;
            if available == 0 {
                break;
            }
            let chunk_limit = if truncate_at_limit {
                limit.saturating_sub(body.len()).min(buffer.len())
            } else {
                buffer.len()
            };
            if chunk_limit == 0 {
                break;
            }
            let want = (available as usize).min(chunk_limit);
            let mut read = 0u32;
            set_remaining()?;
            WinHttpReadData(
                request,
                buffer.as_mut_ptr() as *mut c_void,
                want as u32,
                &mut read,
            )
            .ok()?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buffer[..read as usize]);
            if body.len() > limit {
                if truncate_at_limit {
                    body.truncate(limit);
                    break;
                }
                return None;
            }
            if truncate_at_limit && body.len() == limit {
                break;
            }
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        let mut length = 0;
        let _ = WinHttpQueryOption(request, WINHTTP_OPTION_URL, None, &mut length);
        let mut buffer = vec![0u16; length as usize / 2 + 1];
        WinHttpQueryOption(
            request,
            WINHTTP_OPTION_URL,
            Some(buffer.as_mut_ptr().cast()),
            &mut length,
        )
        .ok()?;
        let final_url = String::from_utf16_lossy(&buffer[..length as usize / 2]);
        Some(Response {
            url: Url::parse(final_url.trim_end_matches('\0')).ok()?,
            status,
            content_type: kind,
            body,
        })
    }
}

/// Plain HTTPS GET for small JSON API responses (e.g. GitHub Releases) with hard timeouts
/// and a strict byte cap; never follows writes or modifies local state.
pub(super) fn get_json(
    url: &str,
    user_agent: &str,
    headers: &str,
    limit: usize,
) -> Result<(u16, Vec<u8>), String> {
    let parsed = Url::parse(url).map_err(|e| e.to_string())?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "missing host".to_string())?;
    let secure = parsed.scheme() == "https";
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| "missing port".to_string())?;
    let mut object = parsed.path().to_string();
    if let Some(query) = parsed.query() {
        object.push('?');
        object.push_str(query);
    }
    let agent = super::wide(user_agent);
    let server = super::wide(host);
    let verb = super::wide("GET");
    let path = super::wide(&object);
    let extra: Vec<u16> = headers.encode_utf16().collect();
    unsafe {
        let session = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            if is_loopback(host) {
                WINHTTP_ACCESS_TYPE_NO_PROXY
            } else {
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
            },
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let _session = Handle(session);
        let _ = WinHttpSetTimeouts(session, 3000, 5000, 5000, 5000);
        let connect = WinHttpConnect(session, PCWSTR(server.as_ptr()), port, 0);
        if connect.is_null() {
            return Err("WinHttpConnect failed".into());
        }
        let _connect = Handle(connect);
        let request = WinHttpOpenRequest(
            connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            if secure {
                WINHTTP_FLAG_SECURE
            } else {
                WINHTTP_OPEN_REQUEST_FLAGS(0)
            },
        );
        if request.is_null() {
            return Err("WinHttpOpenRequest failed".into());
        }
        let _request = Handle(request);
        if !extra.is_empty() {
            let _ = WinHttpAddRequestHeaders(request, &extra, WINHTTP_ADDREQ_FLAG_ADD);
        }
        WinHttpSendRequest(request, None, None, 0, 0, 0).map_err(|e| e.to_string())?;
        WinHttpReceiveResponse(request, std::ptr::null_mut()).map_err(|e| e.to_string())?;
        let status = header(request, WINHTTP_QUERY_STATUS_CODE)
            .trim()
            .parse()
            .unwrap_or(0);
        let mut body = Vec::new();
        let mut buffer = vec![0u8; 16 * 1024];
        loop {
            let mut available = 0u32;
            WinHttpQueryDataAvailable(request, &mut available).map_err(|e| e.to_string())?;
            if available == 0 {
                break;
            }
            let want = (available as usize).min(buffer.len());
            let mut read = 0u32;
            WinHttpReadData(
                request,
                buffer.as_mut_ptr() as *mut c_void,
                want as u32,
                &mut read,
            )
            .map_err(|e| e.to_string())?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buffer[..read as usize]);
            if body.len() > limit {
                return Err("response too large".into());
            }
        }
        Ok((status, body))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum DownloadError {
    Cancelled,
    Failed(String),
}

/// Restricts update redirect targets strictly to HTTPS GitHub / GitHub asset CDN hosts.
pub(super) fn is_allowed_update_final_url(url: &Url) -> bool {
    let raw = url.as_str();
    if raw.bytes().any(|b| b.is_ascii_control()) {
        return false;
    }
    if let Some((_, after_scheme)) = raw.split_once("://") {
        let authority = after_scheme
            .split(['/', '?', '#'])
            .next()
            .unwrap_or(after_scheme);
        if authority.contains('@') {
            return false;
        }
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    #[cfg(test)]
    if url.scheme() == "http" && is_loopback(host) {
        return true;
    }
    if url.scheme() != "https" || url.port().is_some() {
        return false;
    }
    let lower = host.to_ascii_lowercase();
    lower == "github.com"
        || lower == "objects.githubusercontent.com"
        || lower == "release-assets.githubusercontent.com"
        || lower.ends_with(".githubusercontent.com")
}

/// Streams an HTTPS download directly to `dest` with redirect-downgrade protection, final-URL
/// domain validation, a strict byte cap, cooperative cancellation, and throttled progress.
pub(super) fn download_to_file(
    url: &str,
    user_agent: &str,
    dest: &std::path::Path,
    max_bytes: u64,
    cancel: &std::sync::atomic::AtomicBool,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<u64, DownloadError> {
    use std::io::Write;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    if cancel.load(Ordering::SeqCst) {
        return Err(DownloadError::Cancelled);
    }
    let parsed = Url::parse(url).map_err(|e| DownloadError::Failed(e.to_string()))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| DownloadError::Failed("missing host".into()))?;
    let secure = parsed.scheme() == "https";
    #[cfg(not(test))]
    if !secure || !is_allowed_update_final_url(&parsed) {
        return Err(DownloadError::Failed("disallowed update URL".into()));
    }
    #[cfg(test)]
    if !is_allowed_update_final_url(&parsed) {
        return Err(DownloadError::Failed("disallowed update URL".into()));
    }
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| DownloadError::Failed("missing port".into()))?;
    let mut object = parsed.path().to_string();
    if let Some(query) = parsed.query() {
        object.push('?');
        object.push_str(query);
    }
    let agent = super::wide(user_agent);
    let server = super::wide(host);
    let verb = super::wide("GET");
    let path = super::wide(&object);

    let result = (|| -> Result<u64, DownloadError> {
        unsafe {
            let session = WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                if is_loopback(host) {
                    WINHTTP_ACCESS_TYPE_NO_PROXY
                } else {
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
                },
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
            if session.is_null() {
                return Err(DownloadError::Failed("WinHttpOpen failed".into()));
            }
            let _session = Handle(session);
            let _ = WinHttpSetTimeouts(session, 10_000, 15_000, 15_000, 30_000);
            let connect = WinHttpConnect(session, PCWSTR(server.as_ptr()), port, 0);
            if connect.is_null() {
                return Err(DownloadError::Failed("WinHttpConnect failed".into()));
            }
            let _connect = Handle(connect);
            let request = WinHttpOpenRequest(
                connect,
                PCWSTR(verb.as_ptr()),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                if secure {
                    WINHTTP_FLAG_SECURE
                } else {
                    WINHTTP_OPEN_REQUEST_FLAGS(0)
                },
            );
            if request.is_null() {
                return Err(DownloadError::Failed("WinHttpOpenRequest failed".into()));
            }
            let _request = Handle(request);
            let policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP.to_ne_bytes();
            let _ = WinHttpSetOption(Some(request), WINHTTP_OPTION_REDIRECT_POLICY, Some(&policy));
            WinHttpSendRequest(request, None, None, 0, 0, 0)
                .map_err(|e| DownloadError::Failed(e.to_string()))?;
            if cancel.load(Ordering::SeqCst) {
                return Err(DownloadError::Cancelled);
            }
            WinHttpReceiveResponse(request, std::ptr::null_mut())
                .map_err(|e| DownloadError::Failed(e.to_string()))?;

            // Validate final URL after redirects BEFORE reading any response body.
            let mut url_len = 0u32;
            let _ = WinHttpQueryOption(request, WINHTTP_OPTION_URL, None, &mut url_len);
            if url_len == 0 {
                return Err(DownloadError::Failed("missing final URL".into()));
            }
            let mut url_buf = vec![0u16; url_len as usize / 2 + 1];
            WinHttpQueryOption(
                request,
                WINHTTP_OPTION_URL,
                Some(url_buf.as_mut_ptr().cast()),
                &mut url_len,
            )
            .map_err(|e| DownloadError::Failed(e.to_string()))?;
            let final_raw = String::from_utf16_lossy(&url_buf[..url_len as usize / 2]);
            let final_url = Url::parse(final_raw.trim_end_matches('\0'))
                .map_err(|e| DownloadError::Failed(e.to_string()))?;
            if !is_allowed_update_final_url(&final_url) {
                return Err(DownloadError::Failed(
                    "update redirect landed on disallowed host".into(),
                ));
            }

            let status = header(request, WINHTTP_QUERY_STATUS_CODE)
                .trim()
                .parse::<u16>()
                .unwrap_or(0);
            if !(200..300).contains(&status) {
                return Err(DownloadError::Failed(format!("HTTP {status}")));
            }
            let total = header(request, WINHTTP_QUERY_CONTENT_LENGTH)
                .trim()
                .parse::<u64>()
                .ok();
            if let Some(len) = total
                && len > max_bytes
            {
                return Err(DownloadError::Failed("download exceeds size limit".into()));
            }

            let mut file =
                std::fs::File::create(dest).map_err(|e| DownloadError::Failed(e.to_string()))?;
            let mut downloaded = 0u64;
            let mut buffer = vec![0u8; 32 * 1024];
            let mut last_report = Instant::now() - Duration::from_millis(200);
            on_progress(0, total);
            loop {
                if cancel.load(Ordering::SeqCst) {
                    return Err(DownloadError::Cancelled);
                }
                let mut available = 0u32;
                WinHttpQueryDataAvailable(request, &mut available)
                    .map_err(|e| DownloadError::Failed(e.to_string()))?;
                if available == 0 {
                    break;
                }
                let want = (available as usize).min(buffer.len());
                let mut read = 0u32;
                WinHttpReadData(
                    request,
                    buffer.as_mut_ptr() as *mut c_void,
                    want as u32,
                    &mut read,
                )
                .map_err(|e| DownloadError::Failed(e.to_string()))?;
                if read == 0 {
                    break;
                }
                downloaded = downloaded
                    .checked_add(u64::from(read))
                    .ok_or_else(|| DownloadError::Failed("download size overflow".into()))?;
                if downloaded > max_bytes {
                    return Err(DownloadError::Failed("download exceeds size limit".into()));
                }
                file.write_all(&buffer[..read as usize])
                    .map_err(|e| DownloadError::Failed(e.to_string()))?;
                if last_report.elapsed() >= Duration::from_millis(80) {
                    on_progress(downloaded, total);
                    last_report = Instant::now();
                }
            }
            on_progress(downloaded, total);
            file.flush()
                .map_err(|e| DownloadError::Failed(e.to_string()))?;
            file.sync_all()
                .map_err(|e| DownloadError::Failed(e.to_string()))?;
            Ok(downloaded)
        }
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    result
}

fn is_loopback(host: &str) -> bool {
    host == "localhost"
        || host == "::1"
        || host == "[::1]"
        || host
            .strip_prefix("127.")
            .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
}

fn header(request: *mut c_void, which: u32) -> String {
    unsafe {
        let mut length = 0u32;
        let _ = WinHttpQueryHeaders(
            request,
            which,
            PCWSTR::null(),
            None,
            &mut length,
            std::ptr::null_mut(),
        );
        if length == 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; length as usize / 2 + 1];
        let mut size = (buffer.len() * 2) as u32;
        if WinHttpQueryHeaders(
            request,
            which,
            PCWSTR::null(),
            Some(buffer.as_mut_ptr() as *mut c_void),
            &mut size,
            std::ptr::null_mut(),
        )
        .is_err()
        {
            return String::new();
        }
        let units = (size as usize / 2).min(buffer.len());
        String::from_utf16_lossy(&buffer[..units])
            .trim_matches('\0')
            .trim()
            .to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(edge: u32) -> Vec<u8> {
        let image = crate::icons::RgbaBuffer::from_pixel(edge, edge, [0, 120, 212, 255]);
        crate::icons::encode(image).unwrap()
    }

    fn links(html: &str) -> Vec<String> {
        icon_links(
            html,
            &Url::parse("https://example.com/docs/index.html").unwrap(),
        )
        .into_iter()
        .map(|url| url.to_string())
        .collect()
    }

    #[test]
    fn redirected_page_resolves_its_own_relative_icon_and_query() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::time::{Duration, Instant};

        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + ATTEMPT_BUDGET;
            while Instant::now() < deadline {
                let (mut socket, _) = match listener.accept() {
                    Ok(connection) => connection,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(e) => panic!("{e}"),
                };
                // Accepted sockets can inherit the listener's nonblocking mode on Windows.
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut headers = BufReader::new(&socket).lines();
                let first = headers.next().unwrap().unwrap();
                for line in headers {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                let path = first.split_whitespace().nth(1).unwrap();
                let (status, extra, body) = match path {
                    "/start" => ("302 Found", "Location: /nested/page", Vec::new()),
                    "/nested/page" => (
                        "200 OK",
                        "Content-Type: text/html",
                        b"<link rel='icon' href='icon.png?a=1&amp;b=2'>".to_vec(),
                    ),
                    "/nested/icon.png?a=1&b=2" => ("200 OK", "Content-Type: image/png", png(32)),
                    _ => ("404 Not Found", "Content-Type: text/plain", Vec::new()),
                };
                write!(socket, "HTTP/1.1 {status}\r\n{extra}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                socket.write_all(&body).unwrap();
                if path.starts_with("/nested/icon.png") || status.starts_with("404") {
                    return;
                }
            }
        });
        let image = fetch(&format!("{origin}/start"));
        server.join().unwrap();
        assert_eq!(crate::icons::decode_rgba(&image).unwrap().width, 32);
    }

    #[test]
    fn parses_icon_links_and_normalizes_pngs() {
        assert_eq!(
            links(
                r#"<html><head>
                    <link rel="stylesheet" href="/site.css">
                    <link rel='shortcut icon' href='/small.ico' sizes="16x16">
                    <link rel=icon href=big.png sizes=180x180>
                    <LINK REL="ICON" HREF="/UPPER.PNG">
                </head></html>"#
            ),
            vec![
                "https://example.com/docs/big.png",
                "https://example.com/small.ico",
                "https://example.com/UPPER.PNG",
            ]
        );
        assert_eq!(
            crate::icons::decode_rgba(&to_png(&png(600)).unwrap())
                .unwrap()
                .width,
            128
        );
        assert!(to_png(&png(8)).is_none());
        assert!(to_png(b"not an image").is_none());
    }

    #[test]
    fn allowed_update_final_url_enforces_https_and_github_hosts() {
        assert!(is_allowed_update_final_url(
            &Url::parse("https://github.com/KHWLGH/Raptim/releases/download/v0.3.6/a.zip").unwrap()
        ));
        assert!(is_allowed_update_final_url(
            &Url::parse("https://objects.githubusercontent.com/github-production-release-asset/1")
                .unwrap()
        ));
        assert!(is_allowed_update_final_url(
            &Url::parse("https://release-assets.githubusercontent.com/a/b").unwrap()
        ));
        assert!(!is_allowed_update_final_url(
            &Url::parse("https://evil.example/a.zip").unwrap()
        ));
        assert!(!is_allowed_update_final_url(
            &Url::parse("https://github.com.evil.example/a.zip").unwrap()
        ));
        assert!(!is_allowed_update_final_url(
            &Url::parse("http://github.com/a.zip").unwrap()
        ));
        assert!(!is_allowed_update_final_url(
            &Url::parse("https://github.com:8443/a.zip").unwrap()
        ));
        assert!(!is_allowed_update_final_url(
            &Url::parse("https://evil@github.com/a.zip").unwrap()
        ));
    }

    #[test]
    fn download_to_file_streams_redirects_enforces_limit_and_cancels() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::sync::atomic::AtomicBool;

        let payload = vec![b'R'; 100 * 1024];
        let payload_server = payload.clone();
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            for _ in 0..3 {
                let (mut socket, _) = listener.accept().unwrap();
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                    .unwrap();
                let mut headers = BufReader::new(&socket).lines();
                let first = headers.next().unwrap().unwrap();
                for line in headers {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                let path = first.split_whitespace().nth(1).unwrap();
                match path {
                    "/redirect" => {
                        let _ = write!(
                            socket,
                            "HTTP/1.1 302 Found\r\nLocation: /asset\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                    }
                    "/asset" | "/too-big" => {
                        let _ = write!(
                            socket,
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            payload_server.len()
                        );
                        let _ = socket.write_all(&payload_server);
                    }
                    _ => {
                        let _ = write!(
                            socket,
                            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                    }
                }
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("pkg.zip");
        let cancel = AtomicBool::new(false);
        let mut progress_calls = Vec::new();
        let n = download_to_file(
            &format!("{origin}/redirect"),
            "Raptim-test",
            &dest,
            256 * 1024,
            &cancel,
            &mut |got, total| progress_calls.push((got, total)),
        )
        .unwrap();
        assert_eq!(n, payload.len() as u64);
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
        assert!(
            progress_calls
                .last()
                .is_some_and(|&(got, total)| got == n && total == Some(n))
        );

        let dest_big = dir.path().join("big.zip");
        let err = download_to_file(
            &format!("{origin}/too-big"),
            "Raptim-test",
            &dest_big,
            1024,
            &cancel,
            &mut |_, _| {},
        )
        .unwrap_err();
        assert!(matches!(err, DownloadError::Failed(_)));
        assert!(!dest_big.exists());

        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        let dest_cancel = dir.path().join("cancel.zip");
        let err = download_to_file(
            &format!("{origin}/asset"),
            "Raptim-test",
            &dest_cancel,
            256 * 1024,
            &cancel,
            &mut |_, _| {},
        )
        .unwrap_err();
        assert_eq!(err, DownloadError::Cancelled);
        assert!(!dest_cancel.exists());

        // Wake the 3rd accept slot if cancellation returned before connecting.
        let _ =
            std::net::TcpStream::connect(origin.strip_prefix("http://").unwrap()).map(|mut s| {
                use std::io::Write;
                let _ = write!(s, "GET /404 HTTP/1.1\r\nHost: localhost\r\n\r\n");
            });
        server.join().unwrap();
    }
}
