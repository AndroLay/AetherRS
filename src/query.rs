//! The Start menu's query tools: the prefixes `=`, `>`, `?`, `file:` and a small calculator. Pure functions without
//! global state. `&mut [u16]` outputs hold a NUL, so their length is the capacity including it.

/// Query: a normal search.
pub const W12Q_NORMAL: i32 = 0;
/// Query: calculator (prefix `=`).
pub const W12Q_CALC: i32 = 1;
/// Query: a command (prefix `>`).
pub const W12Q_CMD: i32 = 2;
/// Query: web search (prefix `?`).
pub const W12Q_WEB: i32 = 3;
/// Query: file search (prefix `file:`).
pub const W12Q_FILES: i32 = 4;

/// Longest expression in UTF-16 units; this also limits how deep the recursion goes.
const MAX_EXPR_LEN: usize = 256;
const PI: f64 = std::f64::consts::PI;
const HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";

/// ASCII whitespace (with \v and \f).
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r')
}

/// Cuts at the first NUL.
fn c_str(s: &str) -> &str {
    match s.find('\0') {
        Some(i) => &s[..i],
        None => s,
    }
}

fn is_decimal_sep(c: char) -> bool {
    c == ',' || c == '.'
}

/// State of the recursive descent parser. Past the end it reads '\0'.
struct Parser {
    chars: Vec<char>,
    pos: usize,
    ok: bool,
}

impl Parser {
    fn new(s: &str) -> Self {
        Parser {
            chars: s.chars().collect(),
            pos: 0,
            ok: true,
        }
    }

    /// The character at `pos + off`, or '\0' at the end.
    fn at(&self, off: usize) -> char {
        self.chars.get(self.pos + off).copied().unwrap_or('\0')
    }

    fn skip_spaces(&mut self) {
        while is_space(self.at(0)) {
            self.pos += 1;
        }
    }
}

/// Number: digits, then an optional decimal separator (',' or '.') and more digits. Parsed by hand, so that it
/// doesn't depend on the locale.
fn parse_number(ps: &mut Parser) -> f64 {
    let mut v: f64 = 0.0;
    while ps.at(0).is_ascii_digit() {
        v = v * 10.0 + f64::from(ps.at(0) as u8 - b'0');
        ps.pos += 1;
    }
    if is_decimal_sep(ps.at(0)) && ps.at(1).is_ascii_digit() {
        ps.pos += 1;
        let mut scale: f64 = 1.0;
        while ps.at(0).is_ascii_digit() {
            v = v * 10.0 + f64::from(ps.at(0) as u8 - b'0');
            scale *= 10.0;
            ps.pos += 1;
        }
        v /= scale;
    }
    v
}

/// Primary: a number, '(' expression ')', sqrt(expression), or pi.
fn parse_primary(ps: &mut Parser) -> f64 {
    ps.skip_spaces();
    if ps.at(0) == '(' {
        ps.pos += 1;
        let v = parse_expr(ps);
        ps.skip_spaces();
        if !ps.ok || ps.at(0) != ')' {
            ps.ok = false;
            return 0.0;
        }
        ps.pos += 1;
        return v;
    }
    if ps.at(0).is_ascii_digit() || (is_decimal_sep(ps.at(0)) && ps.at(1).is_ascii_digit()) {
        return parse_number(ps);
    }
    if ps.at(0).is_ascii_alphabetic() {
        // A name has at most 7 ASCII letters, read in lower case.
        let mut name = String::new();
        while ps.at(0).is_ascii_alphabetic() && name.len() < 7 {
            name.push(ps.at(0).to_ascii_lowercase());
            ps.pos += 1;
        }
        if name == "pi" {
            return PI;
        }
        if name != "sqrt" {
            ps.ok = false;
            return 0.0;
        }
        ps.skip_spaces();
        if ps.at(0) != '(' {
            ps.ok = false;
            return 0.0;
        }
        ps.pos += 1;
        let v = parse_expr(ps);
        ps.skip_spaces();
        if !ps.ok || ps.at(0) != ')' || v < 0.0 {
            ps.ok = false;
            return 0.0;
        }
        ps.pos += 1;
        return v.sqrt();
    }
    ps.ok = false;
    0.0
}

/// Power: '^' is right-associative and the exponent may have a minus sign. It binds tighter than a leading minus:
/// -2^2 = -4.
fn parse_power(ps: &mut Parser) -> f64 {
    let base = parse_primary(ps);
    ps.skip_spaces();
    if !ps.ok || ps.at(0) != '^' {
        return base;
    }
    ps.pos += 1;
    let e = parse_unary(ps);
    if !ps.ok {
        return 0.0;
    }
    base.powf(e)
}

/// Unary '-' and '+'. A term's operand may have a sign, so 2*-3 = -6.
fn parse_unary(ps: &mut Parser) -> f64 {
    ps.skip_spaces();
    if ps.at(0) == '-' {
        ps.pos += 1;
        return -parse_unary(ps);
    }
    if ps.at(0) == '+' {
        ps.pos += 1;
        return parse_unary(ps);
    }
    parse_power(ps)
}

/// Term: times (* x X ×) and divide (/ : ÷). Dividing by zero makes the expression fail.
fn parse_term(ps: &mut Parser) -> f64 {
    let mut v = parse_unary(ps);
    loop {
        ps.skip_spaces();
        if !ps.ok {
            return 0.0;
        }
        match ps.at(0) {
            '*' | 'x' | 'X' | '\u{00D7}' => {
                ps.pos += 1;
                v *= parse_unary(ps);
            }
            '/' | ':' | '\u{00F7}' => {
                ps.pos += 1;
                let d = parse_unary(ps);
                if !ps.ok || d == 0.0 {
                    ps.ok = false;
                    return 0.0;
                }
                v /= d;
            }
            _ => break,
        }
    }
    if ps.ok {
        v
    } else {
        0.0
    }
}

/// Sum and difference: '+' and '-'.
fn parse_expr(ps: &mut Parser) -> f64 {
    let mut v = parse_term(ps);
    loop {
        ps.skip_spaces();
        if !ps.ok {
            return 0.0;
        }
        match ps.at(0) {
            '+' => {
                ps.pos += 1;
                v += parse_term(ps);
            }
            '-' => {
                ps.pos += 1;
                v -= parse_term(ps);
            }
            _ => break,
        }
    }
    if ps.ok {
        v
    } else {
        0.0
    }
}

/// Drops zeros after the decimal point (and the point itself when nothing follows), like `%g` without `#`.
fn trim_frac_zeros(s: &str) -> &str {
    if !s.contains('.') {
        return s;
    }
    s.trim_end_matches('0').trim_end_matches('.')
}

/// Formats `v` like `printf("%.12g")`. The decimal point is not replaced yet.
fn format_g12(v: f64) -> String {
    const P: i32 = 12;
    if v == 0.0 {
        return "0".to_string();
    }
    // The exponent X comes from rounding to P significant digits, as the C standard says.
    let sci = format!("{:.*e}", (P - 1) as usize, v);
    let (mant, exp) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let x: i32 = exp.parse().unwrap_or(0);
    if x < -4 || x >= P {
        let sign = if x < 0 { '-' } else { '+' };
        format!("{}e{}{:02}", trim_frac_zeros(mant), sign, x.unsigned_abs())
    } else {
        let prec = (P - 1 - x) as usize;
        trim_frac_zeros(&format!("{:.*}", prec, v)).to_string()
    }
}

/// Copies `text` to `out` when it fits, keeping one byte for the NUL.
fn put_bytes(out: &mut [u8], n: &mut usize, text: &[u8]) -> bool {
    if *n + text.len() + 1 > out.len() {
        return false;
    }
    out[*n..*n + text.len()].copy_from_slice(text);
    *n += text.len();
    true
}

/// Characters that need no percent-encoding in a URL: letters, digits, and `-_.~`.
fn is_unreserved(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~')
}

/// The kind of query, from the start of the text (leading spaces ignored). `rest` gets the remaining text without
/// leading spaces; for `W12Q_NORMAL` that is all of it. `rest` may be `None`.
pub fn w12_query_classify<'a>(q: &'a str, rest: Option<&mut &'a str>) -> i32 {
    let q = q.trim_start_matches(is_space);
    let (kind, r) = if let Some(t) = q.strip_prefix('=') {
        (W12Q_CALC, t)
    } else if let Some(t) = q.strip_prefix('>') {
        (W12Q_CMD, t)
    } else if let Some(t) = q.strip_prefix('?') {
        (W12Q_WEB, t)
    } else if q.len() >= 5 && q.as_bytes()[..5].eq_ignore_ascii_case(b"file:") {
        (W12Q_FILES, &q[5..])
    } else {
        (W12Q_NORMAL, q)
    };
    if let Some(slot) = rest {
        *slot = r.trim_start_matches(is_space);
    }
    kind
}

/// Smart unit conversion for Start Search (`71-20` / `Desktop.md §5`):
/// handles mass, length, temperature, data size, speed, and time (e.g. `150 kg to lb`, `25 C to F`),
/// and detects dimensional mismatches honestly (e.g. `150 kg to cm` -> clear error message).
pub fn w12_unit_convert(q: &str) -> Option<String> {
    let raw = c_str(q).trim();
    let lower = raw.to_ascii_lowercase();
    let sep = if lower.contains(" to ") {
        " to "
    } else if lower.contains(" in ") {
        " in "
    } else if lower.contains(" -> ") {
        " -> "
    } else {
        return None;
    };
    let (lhs, rhs) = lower.split_once(sep)?;
    let lhs = lhs.trim();
    let dst_u = rhs.trim();
    if lhs.is_empty() || dst_u.is_empty() {
        return None;
    }
    // Split leading numeric value from source unit (supports both "150 kg" and "150kg" and "-40 C").
    let mut split_at = 0usize;
    for (i, ch) in lhs.char_indices() {
        if ch.is_ascii_digit() || matches!(ch, '.' | ',' | '+' | '-') && (i == 0 || split_at > 0) {
            split_at = i + ch.len_utf8();
        } else {
            break;
        }
    }
    if split_at == 0 {
        return None;
    }
    let val: f64 = lhs[..split_at].replace(',', ".").parse().ok()?;
    if !val.is_finite() {
        return None;
    }
    let src_u = lhs[split_at..].trim();
    if src_u.is_empty() {
        return None;
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Dim { Mass, Length, Temp, Data, Speed, Time }
    fn parse_unit(u: &str) -> Option<(Dim, f64, &'static str)> {
        Some(match u {
            // Mass (base: kg)
            "kg" | "kilogram" | "kilograms" => (Dim::Mass, 1.0, "kg"),
            "g" | "gram" | "grams" => (Dim::Mass, 0.001, "g"),
            "mg" | "milligram" | "milligrams" => (Dim::Mass, 1e-6, "mg"),
            "lb" | "lbs" | "pound" | "pounds" => (Dim::Mass, 0.453_592_37, "lb"),
            "oz" | "ounce" | "ounces" => (Dim::Mass, 0.028_349_523_125, "oz"),
            "t" | "ton" | "tonne" | "tonnes" => (Dim::Mass, 1000.0, "t"),
            // Length (base: m)
            "km" | "kilometer" | "kilometers" | "kilometre" => (Dim::Length, 1000.0, "km"),
            "m" | "meter" | "meters" | "metre" => (Dim::Length, 1.0, "m"),
            "cm" | "centimeter" | "centimeters" => (Dim::Length, 0.01, "cm"),
            "mm" | "millimeter" | "millimeters" => (Dim::Length, 0.001, "mm"),
            "mi" | "mile" | "miles" => (Dim::Length, 1609.344, "mi"),
            "yd" | "yard" | "yards" => (Dim::Length, 0.9144, "yd"),
            "ft" | "foot" | "feet" => (Dim::Length, 0.3048, "ft"),
            "in" | "inch" | "inches" => (Dim::Length, 0.0254, "in"),
            // Temperature (special)
            "c" | "°c" | "celsius" => (Dim::Temp, 0.0, "°C"),
            "f" | "°f" | "fahrenheit" => (Dim::Temp, 1.0, "°F"),
            "k" | "kelvin" => (Dim::Temp, 2.0, "K"),
            // Data size (base: bytes, binary 1024)
            "b" | "byte" | "bytes" => (Dim::Data, 1.0, "B"),
            "kb" | "kib" => (Dim::Data, 1024.0, "KB"),
            "mb" | "mib" => (Dim::Data, 1024.0 * 1024.0, "MB"),
            "gb" | "gib" => (Dim::Data, 1024.0 * 1024.0 * 1024.0, "GB"),
            "tb" | "tib" => (Dim::Data, 1024.0 * 1024.0 * 1024.0 * 1024.0, "TB"),
            // Speed (base: m/s)
            "m/s" | "mps" => (Dim::Speed, 1.0, "m/s"),
            "km/h" | "kph" | "kmh" => (Dim::Speed, 1.0 / 3.6, "km/h"),
            "mph" => (Dim::Speed, 0.447_04, "mph"),
            "kt" | "knot" | "knots" => (Dim::Speed, 0.514_444, "kt"),
            // Time (base: seconds)
            "ms" | "millisecond" | "milliseconds" => (Dim::Time, 0.001, "ms"),
            "s" | "sec" | "second" | "seconds" => (Dim::Time, 1.0, "s"),
            "min" | "mins" | "minute" | "minutes" => (Dim::Time, 60.0, "min"),
            "h" | "hr" | "hrs" | "hour" | "hours" => (Dim::Time, 3600.0, "h"),
            "d" | "day" | "days" => (Dim::Time, 86400.0, "d"),
            _ => return None,
        })
    }
    fn dim_name(d: Dim) -> &'static str {
        match d {
            Dim::Mass => "mass",
            Dim::Length => "length",
            Dim::Temp => "temperature",
            Dim::Data => "data size",
            Dim::Speed => "speed",
            Dim::Time => "time",
        }
    }
    let (sd, sf, sl) = parse_unit(src_u)?;
    let (dd, df, dl) = parse_unit(dst_u)?;
    if sd != dd {
        return Some(format!("Incompatible units: {} ({sl}) vs {} ({dl})", dim_name(sd), dim_name(dd)));
    }
    let out = if sd == Dim::Temp {
        let c = match sf as i32 {
            0 => val,
            1 => (val - 32.0) * 5.0 / 9.0,
            _ => val - 273.15,
        };
        match df as i32 {
            0 => c,
            1 => c * 9.0 / 5.0 + 32.0,
            _ => c + 273.15,
        }
    } else {
        (val * sf) / df
    };
    let mut buf = [0u16; 64];
    w12_calc_format(out, &mut buf);
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let num = String::from_utf16_lossy(&buf[..len]);
    Some(format!("= {num} {dl}"))
}

// ---------------------------------------------------------------------------
// Spotlight-Grade Instant Converter (`0.8.0`):
// Base (hex/bin/dec), Percentage, Timezone, Currency (cached 1x/day WinHttp +
// offline baseline), and physical Units — 0 ms on the UI thread.
// ---------------------------------------------------------------------------

/// Built-in offline USD-base currency fallback rates (overridden automatically
/// whenever `%LOCALAPPDATA%\AetherRS\fx_cache.json` has fresher rates).
const FX_FALLBACK: &[(&str, f64)] = &[
    ("usd", 1.0),
    ("idr", 16200.0),
    ("eur", 0.92),
    ("gbp", 0.79),
    ("jpy", 155.0),
    ("sgd", 1.34),
    ("myr", 4.45),
    ("aud", 1.54),
    ("cad", 1.40),
    ("chf", 0.88),
    ("cny", 7.25),
    ("hkd", 7.78),
    ("krw", 1420.0),
    ("twd", 32.5),
    ("thb", 34.5),
    ("php", 58.5),
    ("vnd", 25400.0),
    ("inr", 84.5),
    ("sar", 3.75),
    ("aed", 3.67),
    ("brl", 5.80),
    ("mxn", 20.1),
    ("try", 34.5),
    ("nzd", 1.69),
];

fn fx_cache_path() -> std::path::PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("AetherRS")
        .join("fx_cache.json")
}

/// Extract numeric rates from a lightweight JSON object (`"IDR": 16250.5` etc.) without external crates.
fn parse_fx_rates_json(text: &str) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end] != b'"' {
                end += 1;
            }
            if end - start == 3 && bytes[start..end].iter().all(|b| b.is_ascii_alphabetic()) {
                let code = text[start..end].to_ascii_lowercase();
                let mut j = end + 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b':' {
                    j += 1;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    let ns = j;
                    while j < bytes.len()
                        && (bytes[j].is_ascii_digit() || matches!(bytes[j], b'.' | b'-' | b'+' | b'e' | b'E'))
                    {
                        j += 1;
                    }
                    if j > ns {
                        if let Ok(v) = text[ns..j].parse::<f64>() {
                            if v.is_finite() && v > 0.0 && FX_FALLBACK.iter().any(|(k, _)| *k == code) {
                                out.push((code, v));
                            }
                        }
                    }
                    i = j;
                    continue;
                }
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    out
}

fn fx_winhttp_get(host: &str, path: &str) -> Option<String> {
    use windows::core::{PCWSTR, HSTRING};
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
        WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_FLAG_SECURE,
    };
    unsafe {
        let ua = HSTRING::from("AetherRS-FX/0.8");
        let h_sess = WinHttpOpen(&ua, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if h_sess.is_null() {
            return None;
        }
        let h_host = HSTRING::from(host);
        let h_conn = WinHttpConnect(h_sess, &h_host, 443, 0);
        if h_conn.is_null() {
            let _ = WinHttpCloseHandle(h_sess);
            return None;
        }
        let verb = HSTRING::from("GET");
        let h_path = HSTRING::from(path);
        let h_req = WinHttpOpenRequest(h_conn, &verb, &h_path, PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE);
        if h_req.is_null() {
            let _ = WinHttpCloseHandle(h_conn);
            let _ = WinHttpCloseHandle(h_sess);
            return None;
        }
        let ok = WinHttpSendRequest(h_req, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(h_req, std::ptr::null_mut()).is_ok();
        let mut buf = Vec::new();
        if ok {
            let mut chunk = [0u8; 4096];
            loop {
                let mut avail = 0u32;
                if WinHttpQueryDataAvailable(h_req, &mut avail).is_err() || avail == 0 || buf.len() > 256 * 1024 {
                    break;
                }
                let want = (avail as usize).min(chunk.len()) as u32;
                let mut read = 0u32;
                if WinHttpReadData(h_req, chunk.as_mut_ptr() as *mut _, want, &mut read).is_err() || read == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..read as usize]);
            }
        }
        let _ = WinHttpCloseHandle(h_req);
        let _ = WinHttpCloseHandle(h_conn);
        let _ = WinHttpCloseHandle(h_sess);
        ok.then(|| String::from_utf8_lossy(&buf).into_owned())
    }
}

fn fx_load_rates() -> &'static Vec<(String, f64)> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;
    static RATES: OnceLock<Vec<(String, f64)>> = OnceLock::new();
    static FETCHED: AtomicBool = AtomicBool::new(false);

    let rates = RATES.get_or_init(|| {
        let p = fx_cache_path();
        if let Ok(raw) = std::fs::read_to_string(&p) {
            let parsed = parse_fx_rates_json(&raw);
            if parsed.len() >= 8 {
                return parsed;
            }
        }
        FX_FALLBACK.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
    });

    // Trigger at most 1 non-blocking background refresh per day if cache is missing or >24h old.
    if !FETCHED.swap(true, Ordering::Relaxed) {
        let p = fx_cache_path();
        let stale = std::fs::metadata(&p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .map_or(true, |age| age.as_secs() >= 86_400);
        if stale {
            let _ = std::thread::Builder::new()
                .name("aether-fx-sync".into())
                .spawn(move || {
                    if let Some(body) = fx_winhttp_get("open.er-api.com", "/v6/latest/USD") {
                        if parse_fx_rates_json(&body).len() >= 8 {
                            if let Some(par) = p.parent() {
                                let _ = std::fs::create_dir_all(par);
                            }
                            let _ = std::fs::write(&p, body);
                        }
                    }
                });
        }
    }
    rates
}

fn fx_rate_for(code: &str) -> Option<f64> {
    let low = code.to_ascii_lowercase();
    let alias = match low.as_str() {
        "$" | "us$" | "dollar" | "dollars" => "usd",
        "rp" | "rupiah" => "idr",
        "€" | "euro" | "euros" => "eur",
        "£" | "pound" | "pounds" => "gbp",
        "¥" | "yen" => "jpy",
        "rm" | "ringgit" => "myr",
        "s$" => "sgd",
        other => other,
    };
    if let Some((_, v)) = fx_load_rates().iter().find(|(k, _)| k == alias) {
        return Some(*v);
    }
    FX_FALLBACK.iter().find(|(k, _)| *k == alias).map(|(_, v)| *v)
}

fn fx_code_label(code: &str) -> &'static str {
    match code.to_ascii_lowercase().as_str() {
        "usd" | "$" | "us$" | "dollar" | "dollars" => "USD",
        "idr" | "rp" | "rupiah" => "IDR",
        "eur" | "€" | "euro" | "euros" => "EUR",
        "gbp" | "£" | "pound" | "pounds" => "GBP",
        "jpy" | "¥" | "yen" => "JPY",
        "sgd" | "s$" => "SGD",
        "myr" | "rm" | "ringgit" => "MYR",
        "aud" => "AUD",
        "cad" => "CAD",
        "chf" => "CHF",
        "cny" => "CNY",
        "hkd" => "HKD",
        "krw" => "KRW",
        "twd" => "TWD",
        "thb" => "THB",
        "php" => "PHP",
        "vnd" => "VND",
        "inr" => "INR",
        "sar" => "SAR",
        "aed" => "AED",
        "brl" => "BRL",
        "mxn" => "MXN",
        "try" => "TRY",
        "nzd" => "NZD",
        _ => "",
    }
}

fn format_currency_amount(val: f64, code: &str) -> String {
    let whole_only = matches!(code, "IDR" | "JPY" | "KRW" | "VND");
    let abs = val.abs();
    let sign = if val < 0.0 { "-" } else { "" };
    if whole_only {
        let int_s = format!("{}", abs.round() as u64);
        format!("{sign}{}", group_thousands(&int_s))
    } else {
        let s = format!("{abs:.2}");
        let (int_p, frac_p) = s.split_once('.').unwrap_or((&s, "00"));
        format!("{sign}{}.{frac_p}", group_thousands(int_p))
    }
}

fn group_thousands(digits: &str) -> String {
    let n = digits.len();
    if n <= 3 {
        return digits.to_string();
    }
    let mut out = String::with_capacity(n + n / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn spotlight_base_convert(lower: &str) -> Option<String> {
    let (lhs, rhs) = lower
        .split_once(" to ")
        .or_else(|| lower.split_once(" in "))
        .or_else(|| lower.split_once(" -> "))?;
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    let val: u64 = if let Some(h) = lhs.strip_prefix("0x") {
        u64::from_str_radix(h.replace('_', "").as_str(), 16).ok()?
    } else if let Some(b) = lhs.strip_prefix("0b") {
        u64::from_str_radix(b.replace('_', "").as_str(), 2).ok()?
    } else if let Some(o) = lhs.strip_prefix("0o") {
        u64::from_str_radix(o.replace('_', "").as_str(), 8).ok()?
    } else {
        lhs.replace('_', "").parse::<u64>().ok()?
    };
    match rhs {
        "hex" | "hexadecimal" | "base16" => Some(format!("= 0x{val:X}")),
        "bin" | "binary" | "base2" => Some(format!("= 0b{val:b}")),
        "oct" | "octal" | "base8" => Some(format!("= 0o{val:o}")),
        "dec" | "decimal" | "base10" => Some(format!("= {val}")),
        _ => None,
    }
}

fn spotlight_percent(lower: &str) -> Option<String> {
    if let Some((pct_s, rest)) = lower.split_once("% of ") {
        let p: f64 = pct_s.trim().replace(',', ".").parse().ok()?;
        let base: f64 = rest.trim().replace(',', ".").parse().ok()?;
        return Some(format!("= {}", format_g12(base * p / 100.0)));
    }
    if let Some((pct_s, rest)) = lower.split_once("% off ") {
        let p: f64 = pct_s.trim().replace(',', ".").parse().ok()?;
        let base: f64 = rest.trim().replace(',', ".").parse().ok()?;
        return Some(format!("= {}", format_g12(base * (1.0 - p / 100.0))));
    }
    if let Some(body) = lower.strip_suffix('%') {
        let body = body.trim();
        if let Some((a, b)) = body.rsplit_once('+') {
            let base: f64 = a.trim().replace(',', ".").parse().ok()?;
            let pct: f64 = b.trim().replace(',', ".").parse().ok()?;
            return Some(format!("= {}", format_g12(base * (1.0 + pct / 100.0))));
        }
        if let Some((a, b)) = body.rsplit_once('-') {
            if !a.trim().is_empty() {
                let base: f64 = a.trim().replace(',', ".").parse().ok()?;
                let pct: f64 = b.trim().replace(',', ".").parse().ok()?;
                return Some(format!("= {}", format_g12(base * (1.0 - pct / 100.0))));
            }
        }
    }
    None
}

fn tz_offset_minutes(zone: &str) -> Option<(i32, &'static str)> {
    Some(match zone.trim() {
        "utc" | "gmt" | "z" => (0, "UTC"),
        "wib" | "jakarta" | "bangkok" => (420, "WIB"),
        "wita" | "makassar" | "bali" | "sg" | "sgt" | "singapore" | "kl" | "myt" | "hkt" | "cst+8" => (480, "WITA/SGT"),
        "wit" | "jayapura" | "jst" | "tokyo" | "kst" | "seoul" => (540, "JST/WIT"),
        "ist" | "india" | "mumbai" | "delhi" => (330, "IST"),
        "cet" | "berlin" | "paris" | "amsterdam" => (60, "CET"),
        "cest" => (120, "CEST"),
        "bst" | "london" => (60, "BST"),
        "est" | "ny" | "nyc" | "new york" => (-300, "EST"),
        "edt" => (-240, "EDT"),
        "cst" | "chicago" => (-360, "CST"),
        "mst" | "denver" => (-420, "MST"),
        "pst" | "la" | "sf" | "seattle" => (-480, "PST"),
        "pdt" => (-420, "PDT"),
        "aest" | "sydney" | "melbourne" => (600, "AEST"),
        _ => return None,
    })
}

fn spotlight_timezone(lower: &str) -> Option<String> {
    let (lhs, rhs) = lower
        .split_once(" to ")
        .or_else(|| lower.split_once(" in "))
        .or_else(|| lower.split_once(" -> "))?;
    let (time_tok, src_z) = lhs.trim().split_once(' ')?;
    let (hh_s, mm_s) = time_tok.split_once(':')?;
    let hh: i32 = hh_s.parse().ok()?;
    let mm: i32 = mm_s.parse().ok()?;
    if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) {
        return None;
    }
    let (src_off, _) = tz_offset_minutes(src_z)?;
    let (dst_off, dst_lbl) = tz_offset_minutes(rhs)?;
    let total = hh * 60 + mm - src_off + dst_off;
    let day_delta = total.div_euclid(1440);
    let mod_min = total.rem_euclid(1440);
    let out_h = mod_min / 60;
    let out_m = mod_min % 60;
    let suffix = match day_delta {
        0 => "",
        1 => " (+1d)",
        -1 => " (-1d)",
        _ => "",
    };
    Some(format!("= {out_h:02}:{out_m:02} {dst_lbl}{suffix}"))
}

fn spotlight_currency(lower: &str) -> Option<String> {
    let (lhs, rhs) = lower
        .split_once(" to ")
        .or_else(|| lower.split_once(" in "))
        .or_else(|| lower.split_once(" -> "))?;
    let lhs = lhs.trim();
    let dst_u = rhs.trim();
    let mut split_at = 0usize;
    for (i, ch) in lhs.char_indices() {
        if ch.is_ascii_digit() || matches!(ch, '.' | ',' | '+' | '-') && (i == 0 || split_at > 0) {
            split_at = i + ch.len_utf8();
        } else {
            break;
        }
    }
    if split_at == 0 {
        return None;
    }
    let val: f64 = lhs[..split_at].replace(',', "").parse().ok()?;
    if !val.is_finite() {
        return None;
    }
    let src_u = lhs[split_at..].trim();
    let src_r = fx_rate_for(src_u)?;
    let dst_r = fx_rate_for(dst_u)?;
    let dst_lbl = fx_code_label(dst_u);
    if dst_lbl.is_empty() {
        return None;
    }
    let converted = (val / src_r) * dst_r;
    Some(format!("= {} {dst_lbl}", format_currency_amount(converted, dst_lbl)))
}

/// Unified 0 ms Spotlight answer engine for Start Search:
/// handles Base (`255 to hex`), Percent (`15% of 2400`), Timezone (`14:00 utc to wib`),
/// Currency (`100 usd to idr`, 1x/day background FX cache + offline fallback), and Units.
pub fn w12_spotlight_answer(q: &str) -> Option<String> {
    let raw = c_str(q).trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    spotlight_base_convert(&lower)
        .or_else(|| spotlight_percent(&lower))
        .or_else(|| spotlight_timezone(&lower))
        .or_else(|| spotlight_currency(&lower))
        .or_else(|| w12_unit_convert(raw))
}

/// True when the text has digits and operators and nothing but calculator characters; 'x' only between two numbers.
pub fn w12_calc_looks_like(q: &str) -> bool {
    let q: Vec<char> = c_str(q).chars().collect();
    let n = q.len();
    let mut digit = false;
    let mut op = false;
    for (i, &c) in q.iter().enumerate() {
        if c.is_ascii_digit() {
            digit = true;
        } else if matches!(c, '+' | '-' | '*' | '/' | '^' | ':' | '\u{00D7}' | '\u{00F7}') {
            op = true;
        } else if matches!(c, '(' | ')') || is_decimal_sep(c) || is_space(c) {
            // Parentheses, decimal separators and spaces are skipped.
        } else if c == 'x' || c == 'X' {
            // 'x' is only valid between numbers; spaces around it are fine.
            let mut a = i;
            while a > 0 && is_space(q[a - 1]) {
                a -= 1;
            }
            let mut b = i + 1;
            while b < n && is_space(q[b]) {
                b += 1;
            }
            if a == 0 || b >= n || !q[a - 1].is_ascii_digit() || !q[b].is_ascii_digit() {
                return false;
            }
            op = true;
        } else {
            return false;
        }
    }
    digit && op
}

/// Works out an expression. Fails (`false`, `out` not written) on a syntax error, division by zero, the root of a
/// negative number, a result that isn't finite, or more than 256 UTF-16 units.
pub fn w12_calc_eval(expr: &str, out: &mut f64) -> bool {
    let expr = c_str(expr);
    if expr.encode_utf16().count() > MAX_EXPR_LEN {
        return false;
    }
    let mut ps = Parser::new(expr);
    let v = parse_expr(&mut ps);
    ps.skip_spaces();
    if !ps.ok || ps.at(0) != '\0' || !v.is_finite() {
        return false;
    }
    *out = v;
    true
}

/// Writes `v` with `%.12g` and a comma as decimal separator to `out` (length = capacity with NUL). A value that isn't
/// finite gives an empty string. The output is cut when it doesn't fit.
pub fn w12_calc_format(v: f64, out: &mut [u16]) {
    if out.is_empty() {
        return;
    }
    if !v.is_finite() {
        out[0] = 0;
        return;
    }
    let text = format_g12(v).replace('.', ",");
    let mut n = 0usize;
    for b in text.bytes().take(out.len() - 1) {
        out[n] = u16::from(b);
        n += 1;
    }
    out[n] = 0;
}

/// Encodes `s` as UTF-8 and percent-encodes it for a URL (space becomes '+'). `out` ends with a NUL. Gives the
/// length, or -1 when it doesn't fit.
pub fn w12_url_encode(s: &str, out: &mut [u8]) -> i32 {
    if out.is_empty() {
        return -1;
    }
    let mut n = 0usize;
    for ch in c_str(s).chars() {
        if ch == ' ' {
            if !put_bytes(out, &mut n, b"+") {
                return -1;
            }
            continue;
        }
        let mut utf8 = [0u8; 4];
        for &b in ch.encode_utf8(&mut utf8).as_bytes() {
            let ok = if is_unreserved(b) {
                put_bytes(out, &mut n, &[b])
            } else {
                let esc = [
                    b'%',
                    HEX_DIGITS[usize::from(b >> 4)],
                    HEX_DIGITS[usize::from(b & 0x0F)],
                ];
                put_bytes(out, &mut n, &esc)
            };
            if !ok {
                return -1;
            }
        }
    }
    out[n] = 0;
    n as i32
}
