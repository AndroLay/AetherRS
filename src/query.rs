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
