//! The one HTTP client of AetherRS, on WinHTTP: bounded answers, `ETag`, no extra crates. It blocks: call it from a
//! worker thread. An answer that breaks off or is too long is an error, so half of a file never passes for the whole.

#![deny(clippy::undocumented_unsafe_blocks)]

pub mod raw;

use std::ffi::c_void;

use aether_core::wide::{pcw, to_wide_z};
use windows::core::PCWSTR;

const AUTOMATIC_PROXY: u32 = 4;
const SECURE: u32 = 0x0080_0000;
const STATUS_AS_NUMBER: u32 = 19 | 0x2000_0000;
const ETAG: u32 = 39;

struct HInternet(*mut c_void);
impl Drop for HInternet {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: WinHTTP gave us this handle; it is closed once.
            unsafe { raw::winhttp_close(self.0) };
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
    split(rest, 443)
}

fn split(rest: &str, usual_port: u16) -> Result<(String, u16, String), String> {
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains(['@', '?', '#', '\\']) || authority.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("invalid authority".into());
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (
            h.to_string(),
            p.parse::<u16>().map_err(|_| "invalid port".to_string())?,
        ),
        None => (authority.to_string(), usual_port),
    };
    Ok((host, port, path.to_string()))
}

/// What is asked. `..Ask::get(url)` fills in the usual values.
pub struct Ask<'a> {
    pub agent: &'a str,
    pub verb: &'a str,
    pub url: &'a str,
    /// Each line ends with `\r\n`.
    pub headers: &'a str,
    pub body: &'a [u8],
    /// Milliseconds for the name, the connection, sending, and each part of the answer.
    pub wait: [i32; 4],
    /// The most bytes an answer may have.
    pub most: usize,
    /// Also `http://`: only for addresses that the user typed.
    pub plain_too: bool,
}

impl<'a> Ask<'a> {
    pub const fn get(url: &'a str) -> Self {
        Self {
            agent: concat!("AetherRS/", env!("CARGO_PKG_VERSION")),
            verb: "GET",
            url,
            headers: "",
            body: &[],
            wait: [5_000, 5_000, 10_000, 15_000],
            most: 256 * 1024,
            plain_too: false,
        }
    }

    /// The text of a good answer.
    pub fn text(&self) -> Option<String> {
        let a = self.send().ok().filter(|a| a.status == 200 && !a.body.is_empty())?;
        String::from_utf8(a.body).ok()
    }

    pub fn send(&self) -> Result<Answer, String> {
        let (tls, (host, port, path)) = match self.url.strip_prefix("http://") {
            Some(rest) if self.plain_too => (false, split(rest, 80)?),
            _ => (true, parse_https_url(self.url)?),
        };
        let [agent, verb, host, path, headers] = [self.agent, self.verb, &host, &path, self.headers].map(to_wide_z);
        let got = |h: *mut c_void, what: &str| {
            if h.is_null() { Err(format!("no {what}")) } else { Ok(HInternet(h)) }
        };
        let null = PCWSTR::null();
        // SAFETY: texts and buffers live for each call; the handles close in the opposite order.
        unsafe {
            let session = got(raw::winhttp_open(pcw(&agent), AUTOMATIC_PROXY, null, null, 0), "session")?;
            let [name, connect, send, receive] = self.wait;
            raw::winhttp_set_timeouts(session.0, name, connect, send, receive);
            let server = got(raw::winhttp_connect(session.0, pcw(&host), port, 0), "connection")?;
            let flags = if tls { SECURE } else { 0 };
            let req = got(raw::winhttp_open_request(server.0, pcw(&verb), pcw(&path), null, null, std::ptr::null(), flags), "request")?;
            let head = if self.headers.is_empty() { null } else { pcw(&headers) };
            let body = if self.body.is_empty() { std::ptr::null() } else { self.body.as_ptr().cast() };
            let n = self.body.len() as u32;
            if raw::winhttp_send_request(req.0, head, (headers.len() - 1) as u32, body, n, n, 0) == 0
                || raw::winhttp_receive_response(req.0, std::ptr::null_mut()) == 0
            {
                return Err("no answer".into());
            }
            let (mut status, mut len) = (0u32, 4u32);
            if raw::winhttp_query_headers(req.0, STATUS_AS_NUMBER, null, (&raw mut status).cast(), &mut len, std::ptr::null_mut()) == 0 {
                return Err("an answer without a status".into());
            }
            let body = read(&req, self.most)?;
            let mut buf = [0u16; 128];
            let mut len = 256u32;
            let has_tag = raw::winhttp_query_headers(req.0, ETAG, null, buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut()) != 0;
            let tag = has_tag.then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).min(buf.len())]));
            let etag = tag.map(|t| t.trim_matches('\0').trim().to_string()).filter(|t| !t.is_empty());
            Ok(Answer { status, body, etag })
        }
    }
}

/// The whole body, at most `most` bytes.
fn read(req: &HInternet, most: usize) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let mut n = 0u32;
        // SAFETY: the buffer lives for the call and its length is given.
        if unsafe { raw::winhttp_read_data(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) } == 0 {
            return Err("the connection was lost".into());
        }
        if n == 0 {
            return Ok(body);
        }
        if body.len().saturating_add(n as usize) > most {
            return Err(format!("the answer has more than {most} bytes"));
        }
        body.extend_from_slice(&buf[..n as usize]);
    }
}

/// What the server said, whatever the status is.
pub struct Answer {
    pub status: u32,
    pub body: Vec<u8>,
    pub etag: Option<String>,
}

/// GET with a hard limit on the size. `if_none_match` = the `ETag` of the copy that is there already.
pub fn https_get_url(agent: &str, url: &str, if_none_match: Option<&str>, most: usize) -> Result<GetResult, String> {
    let headers = if_none_match
        .map(str::trim)
        .filter(|t| !t.is_empty() && !t.chars().any(|c| c == '\r' || c == '\n' || c.is_control()))
        .map(|t| format!("If-None-Match: {t}\r\n"));
    let a = Ask { agent, headers: headers.as_deref().unwrap_or(""), most, ..Ask::get(url) }.send()?;
    Ok(match a.status {
        200 => GetResult::Ok { body: a.body, etag: a.etag },
        304 => GetResult::NotModified,
        code => GetResult::HttpStatus(code),
    })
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
