//! Does the network want a sign-in on a web page first (a hotel, a train)?

use aether_shell_rt::prelude::*;
use aether_shell_rt::winhttp::{
    winhttp_close, winhttp_connect, winhttp_open, winhttp_open_request, winhttp_query_headers, winhttp_read_data,
    winhttp_receive_response, winhttp_send_request, winhttp_set_option, winhttp_set_timeouts,
};
use crate::wide::{pcw, to_wide_z};

const WH_ACCESS_DEFAULT_PROXY: u32 = 0;
const WH_OPT_REDIRECT_POLICY: u32 = 88;
const WH_REDIRECT_POLICY_NEVER: u32 = 0;
const WH_QUERY_STATUS_CODE_NUMBER: u32 = 19 | 0x2000_0000; // WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER

/// Finds `needle` in `hay`.
fn bytes_has(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

/// Checks for a captive portal with WinHTTP.
pub(super) fn needs_sign_in() -> bool {
    let agent = to_wide_z("AetherRS/0.1");
    let host = to_wide_z("www.msftconnecttest.com");
    let verb = to_wide_z("GET");
    let path = to_wide_z("/connecttest.txt");
    let mut need = false;
    unsafe {
        let session = winhttp_open(pcw(&agent), WH_ACCESS_DEFAULT_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return false;
        }
        winhttp_set_timeouts(session, 800, 800, 1000, 1000);
        let conn = winhttp_connect(session, pcw(&host), 80, 0);
        if !conn.is_null() {
            let req = winhttp_open_request(
                conn,
                pcw(&verb),
                pcw(&path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                0,
            );
            if !req.is_null() {
                let opt: u32 = WH_REDIRECT_POLICY_NEVER;
                winhttp_set_option(req, WH_OPT_REDIRECT_POLICY, (&opt as *const u32).cast(), 4);
                if winhttp_send_request(req, PCWSTR::null(), 0, std::ptr::null(), 0, 0, 0) != 0
                    && winhttp_receive_response(req, std::ptr::null_mut()) != 0
                {
                    let mut status: u32 = 0;
                    let mut sz: u32 = 4;
                    if winhttp_query_headers(
                        req,
                        WH_QUERY_STATUS_CODE_NUMBER,
                        PCWSTR::null(),
                        (&mut status as *mut u32).cast(),
                        &mut sz,
                        std::ptr::null_mut(),
                    ) != 0
                    {
                        if matches!(status, 302 | 307 | 301 | 401 | 403) {
                            need = true;
                        } else if status == 200 {
                            let mut buf = [0u8; 64];
                            let mut rd: u32 = 0;
                            if winhttp_read_data(req, buf.as_mut_ptr().cast(), 63, &mut rd) != 0 && rd > 0 {
                                let n = (rd as usize).min(63);
                                // stops at the first NUL
                                let end = buf[..n].iter().position(|&b| b == 0).unwrap_or(n);
                                if !bytes_has(&buf[..end], b"Microsoft Connect Test") {
                                    need = true;
                                }
                            }
                        }
                    }
                }
                winhttp_close(req);
            }
            winhttp_close(conn);
        }
        winhttp_close(session);
    }
    need
}
