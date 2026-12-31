//! Thin RAII WinHttp client (HTTPS, ETag `If-None-Match`, bounded body ceiling, zero extra crates).
//! Kept in its own crate outside Layer 0 `aether-core` so offline utilities never link `winhttp.dll`.

#![deny(clippy::undocumented_unsafe_blocks)]

use std::ffi::c_void;

use aether_core::wide::{pcw, to_wide_z};
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_ETAG, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};

struct HInternet(*mut c_void);
impl Drop for HInternet {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: handle returned by WinHttpOpen / WinHttpConnect / WinHttpOpenRequest.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// Result of an HTTPS GET request.
#[derive(Clone, Debug)]
pub enum GetResult {
    /// HTTP 200 OK with body bytes and optional `ETag` header.
    Ok { body: Vec<u8>, etag: Option<String> },
    /// HTTP 304 Not Modified (cached copy is still current).
    NotModified,
    /// Non-200/304 HTTP status code.
    HttpStatus(u32),
}

/// Split an `https://host[:port]/path` URL into `(host, port, path)`.
pub fn parse_https_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| "only https:// URLs are permitted".to_string())?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains(['@', '?', '#', '\\']) || authority.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("invalid HTTPS authority".into());
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (
            h.to_string(),
            p.parse::<u16>().map_err(|_| "invalid HTTPS port".to_string())?,
        ),
        None => (authority.to_string(), 443),
    };
    Ok((host, port, path.to_string()))
}

/// Perform an HTTPS GET with optional `If-None-Match` ETag and hard response byte ceiling.
pub fn https_get(
    user_agent: &str,
    host: &str,
    port: u16,
    path: &str,
    if_none_match: Option<&str>,
    extra_headers: &[&str],
    max_bytes: usize,
) -> Result<GetResult, String> {
    let ua_w = to_wide_z(user_agent);
    let host_w = to_wide_z(host);
    let path_w = to_wide_z(path);
    let verb_w = to_wide_z("GET");

    // SAFETY: all WinHttp handles are wrapped in RAII `HInternet` guards and closed in reverse order.
    unsafe {
        let sess = WinHttpOpen(
            pcw(&ua_w),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if sess.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let sess = HInternet(sess);
        let _ = WinHttpSetTimeouts(sess.0, 5_000, 5_000, 10_000, 15_000);

        let conn = WinHttpConnect(sess.0, pcw(&host_w), port, 0);
        if conn.is_null() {
            return Err("WinHttpConnect failed".into());
        }
        let conn = HInternet(conn);

        let req = WinHttpOpenRequest(
            conn.0,
            pcw(&verb_w),
            pcw(&path_w),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if req.is_null() {
            return Err("WinHttpOpenRequest failed".into());
        }
        let req = HInternet(req);

        if let Some(et) = if_none_match.filter(|s| !s.trim().is_empty()) {
            let hdr = to_wide_z(&format!("If-None-Match: {}\r\n", et.trim()));
            let _ = WinHttpAddRequestHeaders(req.0, &hdr[..hdr.len() - 1], WINHTTP_ADDREQ_FLAG_ADD);
        }
        for &h in extra_headers {
            if !h.is_empty() {
                let hdr = to_wide_z(&format!("{h}\r\n"));
                let _ = WinHttpAddRequestHeaders(req.0, &hdr[..hdr.len() - 1], WINHTTP_ADDREQ_FLAG_ADD);
            }
        }

        if WinHttpSendRequest(req.0, None, None, 0, 0, 0).is_err() {
            return Err("WinHttpSendRequest failed".into());
        }
        if WinHttpReceiveResponse(req.0, std::ptr::null_mut()).is_err() {
            return Err("WinHttpReceiveResponse failed".into());
        }

        let mut code = 0u32;
        let mut len = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut code as *mut u32).cast()),
            &mut len,
            std::ptr::null_mut(),
        )
        .is_err()
        {
            return Err("WinHttpQueryHeaders(status) failed".into());
        }

        if code == 304 {
            return Ok(GetResult::NotModified);
        }
        if code != 200 {
            return Ok(GetResult::HttpStatus(code));
        }

        let mut body = Vec::new();
        let mut avail = 0u32;
        loop {
            // A connection that breaks is an error: half of a file must not pass for the whole.
            if WinHttpQueryDataAvailable(req.0, &mut avail).is_err() {
                return Err("the connection was lost".into());
            }
            if avail == 0 {
                break;
            }
            let chunk = (avail as usize).min(64 * 1024);
            if body.len().saturating_add(chunk) > max_bytes {
                return Err(format!("response exceeded {max_bytes} byte limit"));
            }
            let mut buf = vec![0u8; chunk];
            let mut read = 0u32;
            if WinHttpReadData(req.0, buf.as_mut_ptr().cast(), chunk as u32, &mut read).is_err() || read == 0 {
                return Err("the connection was lost".into());
            }
            body.extend_from_slice(&buf[..read as usize]);
        }

        let mut et_buf = [0u16; 128];
        let mut et_len = (et_buf.len() * 2) as u32;
        let etag = if WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_ETAG,
            PCWSTR::null(),
            Some(et_buf.as_mut_ptr().cast()),
            &mut et_len,
            std::ptr::null_mut(),
        )
        .is_ok()
        {
            let n = (et_len as usize / 2).min(et_buf.len());
            let s = String::from_utf16_lossy(&et_buf[..n]).trim_matches('\0').trim().to_string();
            (!s.is_empty()).then_some(s)
        } else {
            None
        };

        Ok(GetResult::Ok { body, etag })
    }
}

/// Convenience helper for full `https://...` URLs.
pub fn https_get_url(
    user_agent: &str,
    url: &str,
    if_none_match: Option<&str>,
    max_bytes: usize,
) -> Result<GetResult, String> {
    let (host, port, path) = parse_https_url(url)?;
    https_get(user_agent, &host, port, &path, if_none_match, &[], max_bytes)
}

#[cfg(test)]
mod tests {
    use super::parse_https_url;

    #[test]
    fn addresses_are_taken_apart() {
        let ok = |u: &str| parse_https_url(u).unwrap();
        assert_eq!(ok("https://a.com/b/c?d=e"), ("a.com".into(), 443, "/b/c?d=e".into()));
        assert_eq!(ok("https://a.com"), ("a.com".into(), 443, "/".into()));
        assert_eq!(ok("https://a.com:8443/x"), ("a.com".into(), 8443, "/x".into()));
        // Not HTTPS, another host than it seems, broken ports, and line breaks.
        for bad in ["http://a.com/", "a.com", "https://", "https:///x", "https://a.com@b.com/", "https://a.com?x", "https://a.com#x", "https://a.com\\@b.com/", "https://a.com:/", "https://a.com:70000/", "https://a.com\r\nX: y/"] {
            assert!(parse_https_url(bad).is_err(), "{bad:?}");
        }
    }
}
