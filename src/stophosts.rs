//! Windows processes that may be ended, the parser of `stopHosts=`, and a 10-minute back-off. No Windows API here
//! (that is in stophosts_ui.rs). Tests are in `tests/stophosts.rs`.

/// Number of names in the whitelist (`usize`, because it is an array length).
pub const W12STOP_COUNT: usize = 10;
/// How many appearances are remembered per name (`usize`, because it is an array length).
pub const W12STOP_LIMIT: usize = 3;

pub const W12STOP_SKIP: i32 = 0;
pub const W12STOP_TERMINATE: i32 = 1;
pub const W12STOP_DISABLE: i32 = 2;

/// The back-off window: 10 minutes in milliseconds.
pub const W12STOP_WINDOW_MS: u64 = 10 * 60 * 1000;

/// The names allowed. Anything else is never ended, whatever `settings.ini` says.
pub const W12_STOP_NAME_TABLE: [&str; W12STOP_COUNT] = [
    "SearchHost.exe",
    "StartMenuExperienceHost.exe",
    "ShellHost.exe",
    "ShellExperienceHost.exe",
    // background processes that start again by themselves.
    "CrossDeviceResume.exe",
    "AppActions.exe",
    "SDXHelper.exe",
    // opt-in optional Windows components (N4; never enabled by default).
    "Copilot.exe",
    "WidgetService.exe",
    "PhoneExperienceHost.exe",
];

/// ASCII A..Z become a..z; other units stay the same.
pub fn w12_stop_lower(c: u16) -> u16 {
    if (u16::from(b'A')..=u16::from(b'Z')).contains(&c) {
        c + u16::from(b'a' - b'A')
    } else {
        c
    }
}

/// Cuts `s` at its first NUL (or the end of the slice).
fn until_nul(s: &[u16]) -> &[u16] {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    &s[..end]
}

/// Removes spaces and tabs at both ends.
fn trim_blank(s: &[u16]) -> &[u16] {
    let is_blank = |c: u16| c == u16::from(b' ') || c == u16::from(b'\t');
    let start = s.iter().position(|&c| !is_blank(c)).unwrap_or(s.len());
    let end = s.iter().rposition(|&c| !is_blank(c)).map_or(start, |i| i + 1);
    &s[start..end]
}

/// Compares `a` (UTF-16, cut at NUL) with `b`, ASCII case ignored.
pub fn w12_stop_equal_i(a: &[u16], b: &str) -> bool {
    until_nul(a)
        .iter()
        .copied()
        .map(w12_stop_lower)
        .eq(b.encode_utf16().map(w12_stop_lower))
}

/// The whitelist index of an exe name (case ignored). `-1` when it is empty or not allowed.
pub fn w12_stop_index(name: &[u16]) -> i32 {
    let name = until_nul(name);
    if name.is_empty() {
        return -1;
    }
    for (i, entry) in W12_STOP_NAME_TABLE.iter().enumerate() {
        if w12_stop_equal_i(name, *entry) {
            return i as i32;
        }
    }
    -1
}

/// Is the name in the whitelist?
pub fn w12_stop_allowed(name: &[u16]) -> bool {
    w12_stop_index(name) >= 0
}

/// The name as written in the whitelist; `None` out of range.
pub fn w12_stop_name(idx: i32) -> Option<&'static str> {
    usize::try_from(idx)
        .ok()
        .and_then(|i| W12_STOP_NAME_TABLE.get(i).copied())
}

/// Parses `stopHosts=` (separated by commas or semicolons; spaces and tabs around names are ignored). `out` gets
/// whitelist indices without duplicates, in order. Empty entries are ignored; entries not in the whitelist (or with
/// 64 units or more) are counted in `rejected`. Gives the number of accepted names.
pub fn w12_stop_parse(value: &[u16], out: &mut [i32; W12STOP_COUNT], rejected: Option<&mut i32>) -> i32 {
    let mut n = 0usize;
    let mut rej = 0i32;
    for seg in until_nul(value).split(|&c| c == u16::from(b',') || c == u16::from(b';')) {
        let tok = trim_blank(seg);
        if tok.is_empty() {
            continue;
        }
        // A name has at most 63 units. Longer ones are refused.
        let idx = if tok.len() >= 64 { -1 } else { w12_stop_index(tok) };
        if idx < 0 {
            rej += 1;
            continue;
        }
        if !out[..n].contains(&idx) {
            out[n] = idx;
            n += 1;
        }
    }
    if let Some(r) = rejected {
        *r = rej;
    }
    n as i32
}

/// The back-off per name. Every appearance within 10 minutes is remembered. The third one switches the name off
/// (`DISABLE`, not ended). It stays `SKIP` until `w12_stop_reset`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct W12StopState {
    pub at: [[u64; W12STOP_LIMIT]; W12STOP_COUNT],
    pub used: [usize; W12STOP_COUNT],
    pub off: [bool; W12STOP_COUNT],
}

/// Clears the back-off.
pub fn w12_stop_reset(s: &mut W12StopState) {
    *s = W12StopState::default();
}

/// What to do about one appearance of `idx` at `now_ms` (monotonic ms).
pub fn w12_stop_decide(s: &mut W12StopState, idx: i32, now_ms: u64) -> i32 {
    if idx < 0 || (idx as usize) >= W12STOP_COUNT {
        return W12STOP_SKIP;
    }
    let i = idx as usize;
    if s.off[i] {
        return W12STOP_SKIP;
    }
    let mut keep = [0u64; W12STOP_LIMIT];
    let mut n = 0usize;
    for k in 0..s.used[i].min(W12STOP_LIMIT) {
        let t = s.at[i][k];
        if now_ms >= t && now_ms - t < W12STOP_WINDOW_MS {
            keep[n] = t;
            n += 1;
        }
    }
    if n + 1 >= W12STOP_LIMIT {
        s.off[i] = true;
        s.used[i] = 0;
        return W12STOP_DISABLE;
    }
    s.at[i][..n].copy_from_slice(&keep[..n]);
    s.at[i][n] = now_ms;
    s.used[i] = n + 1;
    W12STOP_TERMINATE
}
