//! Parser of the virtual desktop file `vdesk-hidden.txt`. Each line is `<hwnd hex> <pid decimal>`, separated by CRLF.
//! Reading past the end gives 0. `aetherboot` uses it too.

/// Byte `i`, or 0 at the end.
fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

/// Reads one line from `*cur`. Success (`true`): fills `*hwnd` and `*pid` and moves `*cur` past the CRLF. Failure
/// (`false`): `*cur` stays. It fails without a hex digit, with more than 16 of them, without a space, without a pid
/// digit, with a pid above 0xFFFFFFFF, or with anything else after the pid.
pub fn w12_vd_parse_next(cur: &mut &[u8], hwnd: &mut u64, pid: &mut u32) -> bool {
    let s: &[u8] = *cur;
    let mut p = 0usize;
    let mut h: u64 = 0;
    let mut d: u64 = 0;
    let mut nh = 0u32;
    let mut nd = 0u32;

    while matches!(at(s, p), b'\r' | b'\n') {
        p += 1;
    }
    loop {
        let c = at(s, p);
        let v = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => break,
        };
        nh += 1;
        if nh > 16 {
            return false;
        }
        h = h * 16 + u64::from(v);
        p += 1;
    }
    if nh == 0 || at(s, p) != b' ' {
        return false;
    }
    p += 1;
    while at(s, p).is_ascii_digit() {
        d = d * 10 + u64::from(at(s, p) - b'0');
        if d > 0xFFFF_FFFF {
            return false;
        }
        nd += 1;
        p += 1;
    }
    if nd == 0 {
        return false;
    }
    let c = at(s, p);
    if c != b'\r' && c != b'\n' && c != 0 {
        return false;
    }
    if at(s, p) == b'\r' {
        p += 1;
    }
    if at(s, p) == b'\n' {
        p += 1;
    }
    *hwnd = h;
    *pid = d as u32;
    *cur = &s[p..];
    true
}
