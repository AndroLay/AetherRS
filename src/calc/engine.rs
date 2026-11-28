//! Pure calculation engine for AetherRS Calculator (Standard, Scientific, Programmer, Unit Converter).

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Standard,
    Scientific,
    Programmer,
    Converter,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Standard => "Standard",
            Mode::Scientific => "Scientific",
            Mode::Programmer => "Programmer",
            Mode::Converter => "Converter",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

impl Op {
    pub fn sym(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "\u{2212}",
            Op::Mul => "\u{00D7}",
            Op::Div => "\u{00F7}",
            Op::Pow => "^",
            Op::Mod => "mod",
            Op::BitAnd => "AND",
            Op::BitOr => "OR",
            Op::BitXor => "XOR",
            Op::Shl => "<<",
            Op::Shr => ">>",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Radix {
    Hex = 16,
    Dec = 10,
    Oct = 8,
    Bin = 2,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConvKind {
    Length,
    Mass,
    Temperature,
    Data,
}

impl ConvKind {
    pub fn label(self) -> &'static str {
        match self {
            ConvKind::Length => "Length",
            ConvKind::Mass => "Weight & Mass",
            ConvKind::Temperature => "Temperature",
            ConvKind::Data => "Data",
        }
    }

    pub fn units(self) -> &'static [(&'static str, f64)] {
        match self {
            ConvKind::Length => &[
                ("Meters (m)", 1.0),
                ("Kilometers (km)", 1000.0),
                ("Centimeters (cm)", 0.01),
                ("Millimeters (mm)", 0.001),
                ("Inches (in)", 0.0254),
                ("Feet (ft)", 0.3048),
                ("Miles (mi)", 1609.344),
            ],
            ConvKind::Mass => &[
                ("Kilograms (kg)", 1.0),
                ("Grams (g)", 0.001),
                ("Milligrams (mg)", 1e-6),
                ("Pounds (lb)", 0.45359237),
                ("Ounces (oz)", 0.028349523125),
            ],
            ConvKind::Temperature => &[
                ("Celsius (\u{00B0}C)", 0.0),
                ("Fahrenheit (\u{00B0}F)", 1.0),
                ("Kelvin (K)", 2.0),
            ],
            ConvKind::Data => &[
                ("Bytes (B)", 1.0),
                ("Kilobytes (KB)", 1024.0),
                ("Megabytes (MB)", 1048576.0),
                ("Gigabytes (GB)", 1073741824.0),
                ("Terabytes (TB)", 1099511627776.0),
            ],
        }
    }
}

pub struct CalcEngine {
    pub mode: Mode,
    pub display: String,
    pub expr: String,
    pub acc: Option<f64>,
    pub pending: Option<Op>,
    pub fresh_input: bool,
    pub error: Option<String>,
    pub memory: Option<f64>,
    pub deg_mode: bool,
    pub radix: Radix,
    pub prog_val: i64,
    pub prog_acc: Option<i64>,
    pub history: Vec<(String, String)>,
    // Converter
    pub conv_kind: ConvKind,
    pub conv_from: usize,
    pub conv_to: usize,
}

pub fn fmt_num(v: f64) -> String {
    if !v.is_finite() {
        return "Cannot divide by zero".into();
    }
    let v = if v == 0.0 { 0.0 } else { v };
    let abs = v.abs();
    if abs != 0.0 && (abs >= 1e14 || abs < 1e-9) {
        let s = format!("{v:.8e}");
        return s;
    }
    let s = format!("{v:.12}");
    if s.contains('.') {
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if trimmed == "-0" { "0".into() } else { trimmed.to_string() }
    } else {
        s
    }
}

pub fn fmt_with_commas(s: &str) -> String {
    if s.contains('e') || s.contains('E') || s.chars().any(|c| c.is_ascii_alphabetic()) {
        return s.to_string();
    }
    let (neg, rest) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let (int_p, frac_p) = match rest.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    let mut out = String::with_capacity(s.len() + 4);
    if neg {
        out.push('-');
    }
    let bytes = int_p.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    if let Some(f) = frac_p {
        out.push('.');
        out.push_str(f);
    }
    out
}

impl CalcEngine {
    pub fn new() -> Self {
        Self {
            mode: Mode::Standard,
            display: "0".into(),
            expr: String::new(),
            acc: None,
            pending: None,
            fresh_input: true,
            error: None,
            memory: None,
            deg_mode: true,
            radix: Radix::Dec,
            prog_val: 0,
            prog_acc: None,
            history: Vec::new(),
            conv_kind: ConvKind::Length,
            conv_from: 0,
            conv_to: 1,
        }
    }

    pub fn cur_val(&self) -> f64 {
        self.display.parse::<f64>().unwrap_or(0.0)
    }

    pub fn display_formatted(&self) -> String {
        if let Some(e) = &self.error {
            return e.clone();
        }
        if self.mode == Mode::Programmer {
            return self.fmt_radix(self.prog_val, self.radix);
        }
        fmt_with_commas(&self.display)
    }

    pub fn fmt_radix(&self, v: i64, r: Radix) -> String {
        match r {
            Radix::Hex => format!("{:X}", v),
            Radix::Dec => fmt_with_commas(&v.to_string()),
            Radix::Oct => format!("{:o}", v),
            Radix::Bin => format!("{:b}", v),
        }
    }

    pub fn clear_all(&mut self) {
        self.display = "0".into();
        self.expr.clear();
        self.acc = None;
        self.pending = None;
        self.fresh_input = true;
        self.error = None;
        self.prog_val = 0;
        self.prog_acc = None;
    }

    pub fn clear_entry(&mut self) {
        self.error = None;
        self.display = "0".into();
        self.prog_val = 0;
        self.fresh_input = true;
    }

    pub fn backspace(&mut self) {
        if self.error.is_some() {
            self.clear_all();
            return;
        }
        if self.mode == Mode::Programmer {
            let r = self.radix as i64;
            self.prog_val /= r;
            self.display = self.prog_val.to_string();
            return;
        }
        if self.fresh_input {
            return;
        }
        self.display.pop();
        if self.display.is_empty() || self.display == "-" {
            self.display = "0".into();
            self.fresh_input = true;
        }
    }

    pub fn input_digit(&mut self, ch: char) {
        if self.error.is_some() {
            self.clear_all();
        }
        if self.mode == Mode::Programmer {
            let Some(d) = ch.to_digit(self.radix as u32) else { return };
            if self.fresh_input {
                self.prog_val = d as i64;
                self.fresh_input = false;
            } else {
                let r = self.radix as i64;
                if let Some(next) = self.prog_val.checked_mul(r).and_then(|v| v.checked_add(d as i64)) {
                    self.prog_val = next;
                }
            }
            self.display = self.prog_val.to_string();
            return;
        }
        if !ch.is_ascii_digit() {
            return;
        }
        if self.fresh_input || self.display == "0" {
            self.display = ch.to_string();
            self.fresh_input = false;
        } else if self.display.len() < 16 {
            self.display.push(ch);
        }
    }

    pub fn input_dot(&mut self) {
        if self.mode == Mode::Programmer {
            return;
        }
        if self.error.is_some() {
            self.clear_all();
        }
        if self.fresh_input {
            self.display = "0.".into();
            self.fresh_input = false;
        } else if !self.display.contains('.') {
            self.display.push('.');
        }
    }

    pub fn negate(&mut self) {
        if self.mode == Mode::Programmer {
            self.prog_val = self.prog_val.wrapping_neg();
            self.display = self.prog_val.to_string();
            return;
        }
        if self.display == "0" {
            return;
        }
        if let Some(rest) = self.display.strip_prefix('-') {
            self.display = rest.to_string();
        } else {
            self.display.insert(0, '-');
        }
    }

    pub fn apply_op(&mut self, op: Op) {
        if self.error.is_some() {
            self.clear_all();
        }
        if self.mode == Mode::Programmer {
            if let (Some(a), Some(prev)) = (self.prog_acc, self.pending) {
                if !self.fresh_input {
                    let b = self.prog_val;
                    self.prog_val = eval_int(a, b, prev);
                    self.display = self.prog_val.to_string();
                }
            }
            self.prog_acc = Some(self.prog_val);
            self.pending = Some(op);
            self.expr = format!("{} {}", self.fmt_radix(self.prog_val, self.radix), op.sym());
            self.fresh_input = true;
            return;
        }
        let cur = self.cur_val();
        if let (Some(a), Some(prev)) = (self.acc, self.pending) {
            if !self.fresh_input {
                match eval_f64(a, cur, prev) {
                    Ok(res) => {
                        self.acc = Some(res);
                        self.display = fmt_num(res);
                    }
                    Err(e) => {
                        self.error = Some(e);
                        return;
                    }
                }
            }
        } else {
            self.acc = Some(cur);
        }
        self.pending = Some(op);
        let a_str = fmt_num(self.acc.unwrap_or(cur));
        self.expr = format!("{} {}", fmt_with_commas(&a_str), op.sym());
        self.fresh_input = true;
    }

    pub fn equals(&mut self) {
        if self.error.is_some() {
            self.clear_all();
            return;
        }
        if self.mode == Mode::Programmer {
            let (Some(a), Some(op)) = (self.prog_acc, self.pending) else { return };
            let b = self.prog_val;
            let res = eval_int(a, b, op);
            let e = format!("{} {} {} =", self.fmt_radix(a, self.radix), op.sym(), self.fmt_radix(b, self.radix));
            let r = self.fmt_radix(res, self.radix);
            self.history.insert(0, (e.clone(), r));
            self.history.truncate(30);
            self.expr = e;
            self.prog_val = res;
            self.display = res.to_string();
            self.prog_acc = None;
            self.pending = None;
            self.fresh_input = true;
            return;
        }
        let (Some(a), Some(op)) = (self.acc, self.pending) else { return };
        let b = self.cur_val();
        match eval_f64(a, b, op) {
            Ok(res) => {
                let res_s = fmt_num(res);
                let e = format!("{} {} {} =", fmt_with_commas(&fmt_num(a)), op.sym(), fmt_with_commas(&fmt_num(b)));
                self.history.insert(0, (e.clone(), fmt_with_commas(&res_s)));
                self.history.truncate(30);
                self.expr = e;
                self.display = res_s;
                self.acc = None;
                self.pending = None;
                self.fresh_input = true;
            }
            Err(e) => {
                self.error = Some(e);
            }
        }
    }

    pub fn unary(&mut self, kind: &str) {
        if self.error.is_some() {
            self.clear_all();
        }
        if self.mode == Mode::Programmer && kind == "not" {
            self.prog_val = !self.prog_val;
            self.display = self.prog_val.to_string();
            return;
        }
        let x = self.cur_val();
        let angle = if self.deg_mode { x.to_radians() } else { x };
        let res: Result<(String, f64), &'static str> = match kind {
            "pct" => {
                let base = self.acc.unwrap_or(1.0);
                Ok((format!("{x}%"), base * x / 100.0))
            }
            "inv" => if x == 0.0 { Err("Cannot divide by zero") } else { Ok((format!("1/({x})"), 1.0 / x)) },
            "sqr" => Ok((format!("sqr({x})"), x * x)),
            "sqrt" => if x < 0.0 { Err("Invalid input") } else { Ok((format!("\u{221A}({x})"), x.sqrt())) },
            "sin" => Ok((format!("sin({x})"), angle.sin())),
            "cos" => Ok((format!("cos({x})"), angle.cos())),
            "tan" => Ok((format!("tan({x})"), angle.tan())),
            "log" => if x <= 0.0 { Err("Invalid input") } else { Ok((format!("log({x})"), x.log10())) },
            "ln" => if x <= 0.0 { Err("Invalid input") } else { Ok((format!("ln({x})"), x.ln())) },
            "pow10" => Ok((format!("10^({x})"), 10f64.powf(x))),
            "abs" => Ok((format!("|{x}|"), x.abs())),
            "fact" => {
                if x < 0.0 || x > 170.0 || x.fract() != 0.0 {
                    Err("Invalid input")
                } else {
                    let mut p = 1.0f64;
                    for k in 2..=(x as u64) {
                        p *= k as f64;
                    }
                    Ok((format!("fact({x})"), p))
                }
            }
            "pi" => Ok(("\u{03C0}".into(), std::f64::consts::PI)),
            "e" => Ok(("e".into(), std::f64::consts::E)),
            _ => return,
        };
        match res {
            Ok((label, val)) => {
                if !val.is_finite() {
                    self.error = Some("Overflow".into());
                } else {
                    self.expr = label;
                    self.display = fmt_num(val);
                    self.fresh_input = true;
                }
            }
            Err(e) => self.error = Some(e.into()),
        }
    }

    pub fn mem(&mut self, act: &str) {
        let v = self.cur_val();
        match act {
            "MC" => self.memory = None,
            "MR" => {
                if let Some(m) = self.memory {
                    self.display = fmt_num(m);
                    self.fresh_input = true;
                }
            }
            "M+" => self.memory = Some(self.memory.unwrap_or(0.0) + v),
            "M-" => self.memory = Some(self.memory.unwrap_or(0.0) - v),
            "MS" => self.memory = Some(v),
            _ => {}
        }
    }

    pub fn convert_result(&self) -> f64 {
        let v = self.cur_val();
        let units = self.conv_kind.units();
        let f = self.conv_from.min(units.len() - 1);
        let t = self.conv_to.min(units.len() - 1);
        if self.conv_kind == ConvKind::Temperature {
            let c = match f {
                0 => v,
                1 => (v - 32.0) * 5.0 / 9.0,
                _ => v - 273.15,
            };
            match t {
                0 => c,
                1 => c * 9.0 / 5.0 + 32.0,
                _ => c + 273.15,
            }
        } else {
            let base = v * units[f].1;
            base / units[t].1
        }
    }
}

fn eval_f64(a: f64, b: f64, op: Op) -> Result<f64, String> {
    let r = match op {
        Op::Add => a + b,
        Op::Sub => a - b,
        Op::Mul => a * b,
        Op::Div => if b == 0.0 { return Err("Cannot divide by zero".into()); } else { a / b },
        Op::Pow => a.powf(b),
        Op::Mod => if b == 0.0 { return Err("Cannot divide by zero".into()); } else { a % b },
        _ => a,
    };
    if !r.is_finite() { Err("Overflow".into()) } else { Ok(r) }
}

fn eval_int(a: i64, b: i64, op: Op) -> i64 {
    match op {
        Op::Add => a.wrapping_add(b),
        Op::Sub => a.wrapping_sub(b),
        Op::Mul => a.wrapping_mul(b),
        Op::Div => if b == 0 { 0 } else { a.wrapping_div(b) },
        Op::Mod => if b == 0 { 0 } else { a.wrapping_rem(b) },
        Op::BitAnd => a & b,
        Op::BitOr => a | b,
        Op::BitXor => a ^ b,
        Op::Shl => a.wrapping_shl((b & 63) as u32),
        Op::Shr => a.wrapping_shr((b & 63) as u32),
        Op::Pow => a.wrapping_pow(b.clamp(0, 62) as u32),
    }
}
