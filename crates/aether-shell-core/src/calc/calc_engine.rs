//! Pure calculation engine for AetherRS Calculator
//! (Standard, Scientific, Graphing, Programmer, Date Calculation, and all 13 Windows Converters).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Standard,
    Scientific,
    Graphing,
    Programmer,
    DateCalc,
    Converter,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Standard => "Standard",
            Mode::Scientific => "Scientific",
            Mode::Graphing => "Graphing",
            Mode::Programmer => "Programmer",
            Mode::DateCalc => "Date calculation",
            Mode::Converter => "Converter",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Mode::Standard => "\u{E8EF}",
            Mode::Scientific => "\u{F196}",
            Mode::Graphing => "\u{E9D2}",
            Mode::Programmer => "\u{E943}",
            Mode::DateCalc => "\u{E787}",
            Mode::Converter => "\u{ECC6}",
        }
    }

    pub fn all_calc() -> &'static [Mode] {
        &[
            Mode::Standard,
            Mode::Scientific,
            Mode::Graphing,
            Mode::Programmer,
            Mode::DateCalc,
        ]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
    BitNand,
    BitNor,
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
            Op::BitNand => "NAND",
            Op::BitNor => "NOR",
            Op::Shl => "<<",
            Op::Shr => ">>",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Radix {
    Hex = 16,
    Dec = 10,
    Oct = 8,
    Bin = 2,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WordSize {
    Qword = 64,
    Dword = 32,
    Word = 16,
    Byte = 8,
}

impl WordSize {
    pub fn label(self) -> &'static str {
        match self {
            WordSize::Qword => "QWORD",
            WordSize::Dword => "DWORD",
            WordSize::Word => "WORD",
            WordSize::Byte => "BYTE",
        }
    }

    pub fn next(self) -> Self {
        match self {
            WordSize::Qword => WordSize::Dword,
            WordSize::Dword => WordSize::Word,
            WordSize::Word => WordSize::Byte,
            WordSize::Byte => WordSize::Qword,
        }
    }

    pub fn mask_signed(self, v: i64) -> i64 {
        match self {
            WordSize::Qword => v,
            WordSize::Dword => (v as i32) as i64,
            WordSize::Word => (v as i16) as i64,
            WordSize::Byte => (v as i8) as i64,
        }
    }

    pub fn mask_unsigned(self, v: i64) -> u64 {
        match self {
            WordSize::Qword => v as u64,
            WordSize::Dword => (v as u32) as u64,
            WordSize::Word => (v as u16) as u64,
            WordSize::Byte => (v as u8) as u64,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConvKind {
    Currency,
    Volume,
    Length,
    Mass,
    Temperature,
    Energy,
    Area,
    Speed,
    Time,
    Power,
    Data,
    Pressure,
    Angle,
}

impl ConvKind {
    pub fn all() -> &'static [ConvKind] {
        &[
            ConvKind::Currency,
            ConvKind::Volume,
            ConvKind::Length,
            ConvKind::Mass,
            ConvKind::Temperature,
            ConvKind::Energy,
            ConvKind::Area,
            ConvKind::Speed,
            ConvKind::Time,
            ConvKind::Power,
            ConvKind::Data,
            ConvKind::Pressure,
            ConvKind::Angle,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            ConvKind::Currency => "Currency",
            ConvKind::Volume => "Volume and capacity",
            ConvKind::Length => "Length",
            ConvKind::Mass => "Weight and mass",
            ConvKind::Temperature => "Temperature",
            ConvKind::Energy => "Energy",
            ConvKind::Area => "Area",
            ConvKind::Speed => "Speed",
            ConvKind::Time => "Time",
            ConvKind::Power => "Power",
            ConvKind::Data => "Data",
            ConvKind::Pressure => "Pressure",
            ConvKind::Angle => "Angle",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            ConvKind::Currency => "\u{EB0F}",
            ConvKind::Volume => "\u{F158}",
            ConvKind::Length => "\u{ECC6}",
            ConvKind::Mass => "\u{E7B8}",
            ConvKind::Temperature => "\u{E9CA}",
            ConvKind::Energy => "\u{ECAD}",
            ConvKind::Area => "\u{E809}",
            ConvKind::Speed => "\u{EC4A}",
            ConvKind::Time => "\u{E917}",
            ConvKind::Power => "\u{E945}",
            ConvKind::Data => "\u{EDA2}",
            ConvKind::Pressure => "\u{EC4A}",
            ConvKind::Angle => "\u{E890}",
        }
    }

    /// `(display_name, factor_to_base_unit)`. For Temperature, factor is an index (0=C, 1=F, 2=K).
    pub fn units(self) -> &'static [(&'static str, f64)] {
        match self {
            // Reference FX rates expressed in USD per 1 unit of currency.
            ConvKind::Currency => &[
                ("US Dollar (USD)", 1.0),
                ("Indonesian Rupiah (IDR)", 1.0 / 16200.0),
                ("Euro (EUR)", 1.08),
                ("British Pound (GBP)", 1.27),
                ("Japanese Yen (JPY)", 1.0 / 154.0),
                ("Chinese Yuan (CNY)", 1.0 / 7.25),
                ("Singapore Dollar (SGD)", 0.745),
                ("Australian Dollar (AUD)", 0.655),
                ("South Korean Won (KRW)", 1.0 / 1380.0),
                ("Malaysian Ringgit (MYR)", 1.0 / 4.45),
                ("Indian Rupee (INR)", 1.0 / 84.0),
                ("Canadian Dollar (CAD)", 0.72),
            ],
            // Base: liters
            ConvKind::Volume => &[
                ("Milliliters (mL)", 0.001),
                ("Liters (L)", 1.0),
                ("Cubic centimeters (cm\u{00B3})", 0.001),
                ("Cubic meters (m\u{00B3})", 1000.0),
                ("Teaspoons (US)", 0.00492892159375),
                ("Tablespoons (US)", 0.01478676478125),
                ("Fluid ounces (US)", 0.0295735295625),
                ("Cups (US)", 0.2365882365),
                ("Pints (US)", 0.473176473),
                ("Quarts (US)", 0.946352946),
                ("Gallons (US)", 3.785411784),
            ],
            // Base: meters
            ConvKind::Length => &[
                ("Nanometers (nm)", 1e-9),
                ("Microns (\u{00B5}m)", 1e-6),
                ("Millimeters (mm)", 0.001),
                ("Centimeters (cm)", 0.01),
                ("Meters (m)", 1.0),
                ("Kilometers (km)", 1000.0),
                ("Inches (in)", 0.0254),
                ("Feet (ft)", 0.3048),
                ("Yards (yd)", 0.9144),
                ("Miles (mi)", 1609.344),
                ("Nautical miles (nmi)", 1852.0),
            ],
            // Base: kilograms
            ConvKind::Mass => &[
                ("Carats (ct)", 0.0002),
                ("Milligrams (mg)", 1e-6),
                ("Centigrams (cg)", 1e-5),
                ("Decigrams (dg)", 1e-4),
                ("Grams (g)", 0.001),
                ("Kilograms (kg)", 1.0),
                ("Metric tonnes (t)", 1000.0),
                ("Ounces (oz)", 0.028349523125),
                ("Pounds (lb)", 0.45359237),
                ("Stone (st)", 6.35029318),
                ("Short tons (US)", 907.18474),
            ],
            ConvKind::Temperature => &[
                ("Celsius (\u{00B0}C)", 0.0),
                ("Fahrenheit (\u{00B0}F)", 1.0),
                ("Kelvin (K)", 2.0),
            ],
            // Base: joules
            ConvKind::Energy => &[
                ("Electron volts (eV)", 1.602176634e-19),
                ("Joules (J)", 1.0),
                ("Kilojoules (kJ)", 1000.0),
                ("Thermal calories (cal)", 4.184),
                ("Food calories (kcal)", 4184.0),
                ("Foot-pounds (ft\u{00B7}lb)", 1.3558179483314),
                ("British thermal units (BTU)", 1055.05585262),
                ("Kilowatt-hours (kWh)", 3_600_000.0),
            ],
            // Base: square meters
            ConvKind::Area => &[
                ("Square millimeters (mm\u{00B2})", 1e-6),
                ("Square centimeters (cm\u{00B2})", 1e-4),
                ("Square meters (m\u{00B2})", 1.0),
                ("Hectares (ha)", 10_000.0),
                ("Square kilometers (km\u{00B2})", 1_000_000.0),
                ("Square inches (in\u{00B2})", 0.00064516),
                ("Square feet (ft\u{00B2})", 0.09290304),
                ("Square yards (yd\u{00B2})", 0.83612736),
                ("Acres (ac)", 4046.8564224),
                ("Square miles (mi\u{00B2})", 2_589_988.110336),
            ],
            // Base: meters per second
            ConvKind::Speed => &[
                ("Centimeters per second (cm/s)", 0.01),
                ("Meters per second (m/s)", 1.0),
                ("Kilometers per hour (km/h)", 1.0 / 3.6),
                ("Feet per second (ft/s)", 0.3048),
                ("Miles per hour (mph)", 0.44704),
                ("Knots (kn)", 1852.0 / 3600.0),
                ("Mach (sea level)", 340.29),
            ],
            // Base: seconds
            ConvKind::Time => &[
                ("Microseconds (\u{00B5}s)", 1e-6),
                ("Milliseconds (ms)", 0.001),
                ("Seconds (s)", 1.0),
                ("Minutes (min)", 60.0),
                ("Hours (h)", 3600.0),
                ("Days (d)", 86400.0),
                ("Weeks (wk)", 604800.0),
                ("Years (yr)", 31_557_600.0),
            ],
            // Base: watts
            ConvKind::Power => &[
                ("Watts (W)", 1.0),
                ("Kilowatts (kW)", 1000.0),
                ("Megawatts (MW)", 1_000_000.0),
                ("Horsepower (US)", 745.69987158227),
                ("Foot-pounds/minute", 0.0225969658055),
                ("BTUs/minute", 17.5842642103),
            ],
            // Base: bytes
            ConvKind::Data => &[
                ("Bits (b)", 0.125),
                ("Bytes (B)", 1.0),
                ("Kilobytes (KB)", 1_000.0),
                ("Kibibytes (KiB)", 1024.0),
                ("Megabytes (MB)", 1_000_000.0),
                ("Mebibytes (MiB)", 1_048_576.0),
                ("Gigabytes (GB)", 1_000_000_000.0),
                ("Gibibytes (GiB)", 1_073_741_824.0),
                ("Terabytes (TB)", 1_000_000_000_000.0),
                ("Tebibytes (TiB)", 1_099_511_627_776.0),
                ("Petabytes (PB)", 1_000_000_000_000_000.0),
            ],
            // Base: pascals
            ConvKind::Pressure => &[
                ("Atmospheres (atm)", 101_325.0),
                ("Bars (bar)", 100_000.0),
                ("Kilopascals (kPa)", 1000.0),
                ("Millimeters of mercury (mmHg)", 133.322387415),
                ("Pascals (Pa)", 1.0),
                ("Pounds per sq. inch (PSI)", 6894.757293168),
            ],
            // Base: degrees
            ConvKind::Angle => &[
                ("Degrees (\u{00B0})", 1.0),
                ("Radians (rad)", 180.0 / std::f64::consts::PI),
                ("Gradians (grad)", 0.9),
            ],
        }
    }
}

/// Simple Gregorian civil date `(year, month 1..=12, day 1..=31)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SimpleDate {
    pub y: i32,
    pub m: u32,
    pub d: u32,
}

impl SimpleDate {
    pub fn is_leap(y: i32) -> bool {
        (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
    }

    pub fn days_in_month(y: i32, m: u32) -> u32 {
        match m {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => if Self::is_leap(y) { 29 } else { 28 },
            _ => 30,
        }
    }

    pub fn clamp(y: i32, m: u32, d: u32) -> Self {
        let y = y.clamp(1, 9999);
        let m = m.clamp(1, 12);
        let max_d = Self::days_in_month(y, m);
        Self { y, m, d: d.clamp(1, max_d) }
    }

    /// Howard Hinnant's exact civil-to-days algorithm (days since 1970-01-01).
    pub fn to_days(self) -> i64 {
        let y = self.y as i64 - if self.m <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = (y - era * 400) as u64;
        let m = self.m as u64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + self.d as u64 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146097 + doe as i64 - 719468
    }

    /// Inverse of `to_days`.
    pub fn from_days(z: i64) -> Self {
        let z = z + 719468;
        let era = if z >= 0 { z } else { z - 146096 } / 146097;
        let doe = (z - era * 146097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = y + if m <= 2 { 1 } else { 0 };
        Self::clamp(y as i32, m as u32, d as u32)
    }

    pub fn weekday_name(self) -> &'static str {
        // 1970-01-01 was Thursday (4)
        let idx = (self.to_days() + 4).rem_euclid(7);
        match idx {
            0 => "Sunday",
            1 => "Monday",
            2 => "Tuesday",
            3 => "Wednesday",
            4 => "Thursday",
            5 => "Friday",
            _ => "Saturday",
        }
    }

    pub fn month_name(m: u32) -> &'static str {
        match m {
            1 => "January",
            2 => "February",
            3 => "March",
            4 => "April",
            5 => "May",
            6 => "June",
            7 => "July",
            8 => "August",
            9 => "September",
            10 => "October",
            11 => "November",
            _ => "December",
        }
    }

    pub fn fmt_long(self) -> String {
        format!("{}, {} {}, {}", self.weekday_name(), Self::month_name(self.m), self.d, self.y)
    }

    pub fn fmt_short(self) -> String {
        format!("{} {}, {}", Self::month_name(self.m), self.d, self.y)
    }

    pub fn add_ymd(self, dy: i32, dm: i32, dd: i32) -> Self {
        let total_months = (self.y - 1) * 12 + (self.m as i32 - 1) + dy * 12 + dm;
        let ny = (total_months.div_euclid(12) + 1).clamp(1, 9999);
        let nm = (total_months.rem_euclid(12) + 1) as u32;
        let base = Self::clamp(ny, nm, self.d);
        Self::from_days(base.to_days() + dd as i64)
    }

    pub fn diff_summary(a: Self, b: Self) -> (String, i64) {
        let total_days = (b.to_days() - a.to_days()).abs();
        if total_days == 0 {
            return ("Same dates".into(), 0);
        }
        let (start, end) = if a.to_days() <= b.to_days() { (a, b) } else { (b, a) };
        let mut y = end.y - start.y;
        let mut m = end.m as i32 - start.m as i32;
        let mut d = end.d as i32 - start.d as i32;
        if d < 0 {
            m -= 1;
            let prev_m = if end.m == 1 { 12 } else { end.m - 1 };
            let prev_y = if end.m == 1 { end.y - 1 } else { end.y };
            d += Self::days_in_month(prev_y, prev_m) as i32;
        }
        if m < 0 {
            y -= 1;
            m += 12;
        }
        let w = d / 7;
        let rem_d = d % 7;
        let mut parts: Vec<String> = Vec::new();
        if y > 0 { parts.push(format!("{y} {}", if y == 1 { "year" } else { "years" })); }
        if m > 0 { parts.push(format!("{m} {}", if m == 1 { "month" } else { "months" })); }
        if w > 0 { parts.push(format!("{w} {}", if w == 1 { "week" } else { "weeks" })); }
        if rem_d > 0 { parts.push(format!("{rem_d} {}", if rem_d == 1 { "day" } else { "days" })); }
        (parts.join(", "), total_days)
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
    pub sci_second: bool,
    pub sci_fe: bool,
    pub radix: Radix,
    pub word_size: WordSize,
    pub prog_val: i64,
    pub prog_acc: Option<i64>,
    pub history: Vec<(String, String)>,
    /// Last operator and operand, reused when `=` is pressed again.
    pub repeat: Option<(Op, f64)>,
    pub prog_repeat: Option<(Op, i64)>,
    // Converter
    pub conv_kind: ConvKind,
    pub conv_from: usize,
    pub conv_to: usize,
    /// USD per 1 unit of each currency in `ConvKind::Currency.units()` (updated from live/cached FX rates).
    pub fx_rates: [f64; 12],
    // Date calculation
    pub date_add_mode: bool,
    pub date_from: SimpleDate,
    pub date_to: SimpleDate,
    pub date_add_op: bool, // true = Add, false = Subtract
    pub date_delta_y: u32,
    pub date_delta_m: u32,
    pub date_delta_d: u32,
    // Graphing
    pub graph_exprs: [String; 3],
    pub graph_active: usize,
    pub graph_xmin: f64,
    pub graph_xmax: f64,
    pub graph_ymin: f64,
    pub graph_ymax: f64,
}

pub fn fmt_num(v: f64) -> String {
    if v.is_nan() {
        return "Result is undefined".into();
    }
    if v.is_infinite() {
        return "Overflow".into();
    }
    let v = if v == 0.0 { 0.0 } else { v };
    let abs = v.abs();
    if abs != 0.0 && (abs >= 1e14 || abs < 1e-9) {
        return format!("{v:.8e}");
    }
    // Snap to 12 significant digits so binary floating-point artifacts (e.g. 0.30000000000000004 or 999.9999999999999)
    // round cleanly without truncating small unit conversions.
    let exp = if abs == 0.0 { 0 } else { abs.log10().floor() as i32 };
    let dec = (11 - exp).clamp(0, 12) as usize;
    let s = format!("{v:.dec$}");
    if s.contains('.') {
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if trimmed == "-0" { "0".into() } else { trimmed.to_string() }
    } else if s == "-0" {
        "0".into()
    } else {
        s
    }
}

/// Extract the compact unit symbol from labels like `"Millimeters (mm)"` -> `"mm"`.
pub fn unit_symbol(label: &str) -> &str {
    label
        .rsplit_once('(')
        .and_then(|(_, s)| s.strip_suffix(')'))
        .unwrap_or(label)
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
        let today = SimpleDate { y: 2026, m: 12, d: 7 };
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
            sci_second: false,
            sci_fe: false,
            radix: Radix::Dec,
            word_size: WordSize::Qword,
            prog_val: 0,
            prog_acc: None,
            history: Vec::new(),
            repeat: None,
            prog_repeat: None,
            conv_kind: ConvKind::Length,
            conv_from: 4, // Meters
            conv_to: 5,   // Kilometers
            fx_rates: crate::calc::calc_fx::REFERENCE_USD_PER_UNIT,
            date_add_mode: false,
            date_from: today,
            date_to: today,
            date_add_op: true,
            date_delta_y: 0,
            date_delta_m: 0,
            date_delta_d: 0,
            graph_exprs: ["sin(x)".into(), "x^2/4 - 1".into(), String::new()],
            graph_active: 0,
            graph_xmin: -10.0,
            graph_xmax: 10.0,
            graph_ymin: -6.0,
            graph_ymax: 6.0,
        }
    }

    pub fn set_today(&mut self, y: i32, m: u32, d: u32) {
        let dt = SimpleDate::clamp(y, m, d);
        self.date_from = dt;
        self.date_to = dt;
    }

    pub fn title(&self) -> &'static str {
        if self.mode == Mode::Converter {
            self.conv_kind.label()
        } else {
            self.mode.label()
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
        if self.mode == Mode::Scientific && self.sci_fe {
            let v = self.cur_val();
            return format!("{v:.6e}");
        }
        fmt_with_commas(&self.display)
    }

    pub fn copy_value(&self) -> String {
        match self.mode {
            Mode::Graphing => self.graph_exprs[self.graph_active].clone(),
            Mode::DateCalc => {
                if self.date_add_mode {
                    self.date_add_result().fmt_long()
                } else {
                    let (summary, days) = SimpleDate::diff_summary(self.date_from, self.date_to);
                    if days == 0 { summary } else { format!("{summary} ({days} days)") }
                }
            }
            Mode::Converter => fmt_with_commas(&fmt_num(self.convert_result())),
            Mode::Programmer => self.fmt_radix(self.prog_val, self.radix),
            Mode::Standard | Mode::Scientific => {
                if self.error.is_some() {
                    String::new()
                } else {
                    self.display.clone()
                }
            }
        }
    }

    pub fn date_add_result(&self) -> SimpleDate {
        let sign = if self.date_add_op { 1 } else { -1 };
        self.date_from.add_ymd(
            sign * self.date_delta_y as i32,
            sign * self.date_delta_m as i32,
            sign * self.date_delta_d as i32,
        )
    }

    pub fn fmt_radix(&self, v: i64, r: Radix) -> String {
        let signed = self.word_size.mask_signed(v);
        let unsigned = self.word_size.mask_unsigned(v);
        match r {
            Radix::Hex => format!("{unsigned:X}"),
            Radix::Dec => fmt_with_commas(&signed.to_string()),
            Radix::Oct => format!("{unsigned:o}"),
            Radix::Bin => format!("{unsigned:b}"),
        }
    }

    pub fn paste_str(&mut self, raw: &str) -> bool {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return false;
        }
        if self.mode == Mode::Graphing {
            let clean: String = trimmed
                .chars()
                .map(|c| if c == '\u{2212}' { '-' } else { c })
                .filter(|c| c.is_ascii_alphanumeric() || "+-*/^(). ".contains(*c))
                .take(64)
                .collect();
            if clean.is_empty() {
                return false;
            }
            self.graph_exprs[self.graph_active] = clean;
            return true;
        }
        if self.mode == Mode::Programmer {
            let s = trimmed
                .replace([',', ' ', '_'], "")
                .replace('\u{2212}', "-");
            let parsed = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                u64::from_str_radix(h, 16).map(|u| u as i64).ok()
            } else if let Some(b) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
                u64::from_str_radix(b, 2).map(|u| u as i64).ok()
            } else if let Some(o) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
                u64::from_str_radix(o, 8).map(|u| u as i64).ok()
            } else {
                match self.radix {
                    Radix::Dec => s.parse::<i64>().ok(),
                    _ => u64::from_str_radix(&s, self.radix as u32).map(|u| u as i64).ok(),
                }
            };
            if let Some(v) = parsed {
                self.error = None;
                self.prog_val = self.word_size.mask_signed(v);
                self.display = self.prog_val.to_string();
                self.fresh_input = false;
                return true;
            }
            return false;
        }
        // Standard / Scientific / Converter (accepts both US `1,234.56` and European/ID `1.234,56` / `1,5`)
        let raw: String = trimmed
            .replace('\u{2212}', "-")
            .chars()
            .filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+' | 'e' | 'E'))
            .collect();
        let cleaned = normalize_decimal_paste(&raw);
        if let Ok(v) = cleaned.parse::<f64>() {
            if v.is_finite() {
                self.error = None;
                self.display = fmt_num(v);
                self.fresh_input = false;
                return true;
            }
        }
        false
    }

    pub fn set_display_raw(&mut self, s: String) {
        self.error = None;
        if s.is_empty() || s == "-" {
            self.display = "0".into();
            self.fresh_input = true;
        } else {
            self.display = s;
            self.fresh_input = false;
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
        self.repeat = None;
        self.prog_repeat = None;
    }

    pub fn clear_entry(&mut self) {
        self.error = None;
        self.display = "0".into();
        self.prog_val = 0;
        self.fresh_input = true;
    }

    pub fn backspace(&mut self) {
        if self.mode == Mode::Graphing {
            self.graph_exprs[self.graph_active].pop();
            return;
        }
        if self.error.is_some() {
            self.clear_all();
            return;
        }
        if self.mode == Mode::Programmer {
            let r = self.radix as u64;
            let u = self.word_size.mask_unsigned(self.prog_val) / r;
            self.prog_val = self.word_size.mask_signed(u as i64);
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
            let r = self.radix as u64;
            let next_u = if self.fresh_input {
                self.fresh_input = false;
                d as u64
            } else {
                let cur_u = self.word_size.mask_unsigned(self.prog_val);
                let Some(n) = cur_u.checked_mul(r).and_then(|v| v.checked_add(d as u64)) else { return };
                let max_u = match self.word_size {
                    WordSize::Qword => u64::MAX,
                    WordSize::Dword => u32::MAX as u64,
                    WordSize::Word => u16::MAX as u64,
                    WordSize::Byte => u8::MAX as u64,
                };
                if n > max_u {
                    return;
                }
                n
            };
            self.prog_val = self.word_size.mask_signed(next_u as i64);
            self.display = self.prog_val.to_string();
            return;
        }
        if !ch.is_ascii_digit() {
            return;
        }
        if self.fresh_input || self.display == "0" {
            self.display = ch.to_string();
            self.fresh_input = false;
        } else if self.display.bytes().filter(u8::is_ascii_digit).count() < 16 {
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
            self.prog_val = self.word_size.mask_signed(self.prog_val.wrapping_neg());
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
        self.repeat = None;
        self.prog_repeat = None;
        if self.mode == Mode::Programmer {
            if let (Some(a), Some(prev)) = (self.prog_acc, self.pending) {
                if !self.fresh_input {
                    let b = self.prog_val;
                    self.prog_val = self.word_size.mask_signed(eval_int(a, b, prev));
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
            let (a, op, b) = match (self.prog_acc, self.pending) {
                (Some(a), Some(op)) => (a, op, self.prog_val),
                _ => match self.prog_repeat {
                    Some((op, b)) => (self.prog_val, op, b),
                    None => return,
                },
            };
            if matches!(op, Op::Div | Op::Mod) && b == 0 {
                self.error = Some("Cannot divide by zero".into());
                return;
            }
            self.prog_repeat = Some((op, b));
            let res = self.word_size.mask_signed(eval_int(a, b, op));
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
        // Pressing = again repeats the last operation on the current value.
        let (a, op, b) = match (self.acc, self.pending) {
            (Some(a), Some(op)) => (a, op, self.cur_val()),
            _ => match self.repeat {
                Some((op, b)) => (self.cur_val(), op, b),
                None => return,
            },
        };
        match eval_f64(a, b, op) {
            Ok(res) => {
                self.repeat = Some((op, b));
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
            self.prog_val = self.word_size.mask_signed(!self.prog_val);
            self.display = self.prog_val.to_string();
            return;
        }
        let x = self.cur_val();
        let angle = if self.deg_mode { x.to_radians() } else { x };
        let from_rad = |r: f64| if self.deg_mode { r.to_degrees() } else { r };
        let res: Result<(String, f64), &'static str> = match kind {
            "pct" => {
                // Like Windows: only + and - take a share of the left operand; * / % use x/100.
                let base = match self.pending {
                    Some(Op::Add) | Some(Op::Sub) => self.acc.unwrap_or(1.0),
                    _ => 1.0,
                };
                Ok((format!("{x}%"), base * x / 100.0))
            }
            "inv" => if x == 0.0 { Err("Cannot divide by zero") } else { Ok((format!("1/({x})"), 1.0 / x)) },
            "sqr" => Ok((format!("sqr({x})"), x * x)),
            "cube" => Ok((format!("cube({x})"), x * x * x)),
            "sqrt" => if x < 0.0 { Err("Invalid input") } else { Ok((format!("\u{221A}({x})"), x.sqrt())) },
            "cbrt" => Ok((format!("\u{221B}({x})"), x.cbrt())),
            "sin" => Ok((format!("sin({x})"), angle.sin())),
            "cos" => Ok((format!("cos({x})"), angle.cos())),
            "tan" => Ok((format!("tan({x})"), angle.tan())),
            "asin" => if !(-1.0..=1.0).contains(&x) { Err("Invalid input") } else { Ok((format!("sin\u{207B}\u{00B9}({x})"), from_rad(x.asin()))) },
            "acos" => if !(-1.0..=1.0).contains(&x) { Err("Invalid input") } else { Ok((format!("cos\u{207B}\u{00B9}({x})"), from_rad(x.acos()))) },
            "atan" => Ok((format!("tan\u{207B}\u{00B9}({x})"), from_rad(x.atan()))),
            "log" => if x <= 0.0 { Err("Invalid input") } else { Ok((format!("log({x})"), x.log10())) },
            "log2" => if x <= 0.0 { Err("Invalid input") } else { Ok((format!("log\u{2082}({x})"), x.log2())) },
            "ln" => if x <= 0.0 { Err("Invalid input") } else { Ok((format!("ln({x})"), x.ln())) },
            "pow10" => Ok((format!("10^({x})"), 10f64.powf(x))),
            "pow2" => Ok((format!("2^({x})"), 2f64.powf(x))),
            "exp" => Ok((format!("e^({x})"), x.exp())),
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

    pub fn set_fx_rates(&mut self, rates: [f64; 12]) {
        self.fx_rates = rates;
    }

    pub fn convert_value(&self, v: f64, from: usize, to: usize) -> f64 {
        let units = self.conv_kind.units();
        let f = from.min(units.len() - 1);
        let t = to.min(units.len() - 1);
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
        } else if self.conv_kind == ConvKind::Currency {
            let rf = self.fx_rates.get(f).copied().unwrap_or(units[f].1);
            let rt = self.fx_rates.get(t).copied().unwrap_or(units[t].1);
            (v * rf) / rt
        } else {
            let base = v * units[f].1;
            base / units[t].1
        }
    }

    pub fn convert_result(&self) -> f64 {
        self.convert_value(self.cur_val(), self.conv_from, self.conv_to)
    }

    pub fn graph_zoom(&mut self, factor: f64) {
        let cx = (self.graph_xmin + self.graph_xmax) * 0.5;
        let cy = (self.graph_ymin + self.graph_ymax) * 0.5;
        let hx = ((self.graph_xmax - self.graph_xmin) * 0.5 * factor).clamp(0.25, 5000.0);
        let hy = ((self.graph_ymax - self.graph_ymin) * 0.5 * factor).clamp(0.25, 5000.0);
        self.graph_xmin = cx - hx;
        self.graph_xmax = cx + hx;
        self.graph_ymin = cy - hy;
        self.graph_ymax = cy + hy;
    }

    pub fn graph_reset(&mut self) {
        self.graph_xmin = -10.0;
        self.graph_xmax = 10.0;
        self.graph_ymin = -6.0;
        self.graph_ymax = 6.0;
    }
}

fn eval_f64(a: f64, b: f64, op: Op) -> Result<f64, String> {
    let r = match op {
        Op::Add => a + b,
        Op::Sub => a - b,
        Op::Mul => a * b,
        Op::Div => if b == 0.0 {
            return Err(if a == 0.0 { "Result is undefined" } else { "Cannot divide by zero" }.into());
        } else { a / b },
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
        Op::BitNand => !(a & b),
        Op::BitNor => !(a | b),
        Op::Shl => a.wrapping_shl((b & 63) as u32),
        Op::Shr => a.wrapping_shr((b & 63) as u32),
        Op::Pow => a.wrapping_pow(b.clamp(0, 62) as u32),
    }
}

/// Safe recursive-descent math evaluator for Graphing mode (`f(x)`).
/// Supports `+ - * / ^ ( )`, implicit multiplication (`2x`, `3(x+1)`, `2sin(x)`),
/// constants (`x`, `pi`, `e`), and functions (`sin`, `cos`, `tan`, `asin`, `acos`, `atan`,
/// `sqrt`, `abs`, `ln`, `log`, `exp`, `floor`, `ceil`).
pub fn eval_graph_expr(expr: &str, x: f64) -> Option<f64> {
    let bytes = expr.as_bytes();
    let mut p = ExprParser { bytes, pos: 0, x };
    p.skip_ws();
    if p.pos >= p.bytes.len() {
        return None;
    }
    let v = p.parse_add()?;
    p.skip_ws();
    if p.pos != p.bytes.len() || !v.is_finite() {
        return None;
    }
    Some(v)
}

struct ExprParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    x: f64,
}

impl<'a> ExprParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn parse_add(&mut self) -> Option<f64> {
        let mut lhs = self.parse_mul()?;
        while let Some(b) = self.peek() {
            match b {
                b'+' => {
                    self.pos += 1;
                    lhs += self.parse_mul()?;
                }
                b'-' => {
                    self.pos += 1;
                    lhs -= self.parse_mul()?;
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_mul(&mut self) -> Option<f64> {
        let mut lhs = self.parse_unary()?;
        loop {
            match self.peek() {
                Some(b'*') => {
                    self.pos += 1;
                    lhs *= self.parse_unary()?;
                }
                Some(b'/') => {
                    self.pos += 1;
                    let rhs = self.parse_unary()?;
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs /= rhs;
                }
                // Implicit multiplication: `2x`, `2(x+1)`, `(x+1)(x-1)`, `2sin(x)`
                Some(b'(') | Some(b'a'..=b'z') | Some(b'A'..=b'Z') => {
                    lhs *= self.parse_unary()?;
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<f64> {
        match self.peek() {
            Some(b'+') => {
                self.pos += 1;
                self.parse_unary()
            }
            Some(b'-') => {
                self.pos += 1;
                Some(-self.parse_unary()?)
            }
            _ => self.parse_pow(),
        }
    }

    fn parse_pow(&mut self) -> Option<f64> {
        let base = self.parse_primary()?;
        if self.peek() == Some(b'^') {
            self.pos += 1;
            let exp = self.parse_unary()?;
            let r = base.powf(exp);
            if r.is_finite() { Some(r) } else { None }
        } else {
            Some(base)
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        let b = self.peek()?;
        if b == b'(' {
            self.pos += 1;
            let v = self.parse_add()?;
            if self.peek() != Some(b')') {
                return None;
            }
            self.pos += 1;
            return Some(v);
        }
        if b.is_ascii_digit() || b == b'.' {
            let start = self.pos;
            let mut dot = false;
            while self.pos < self.bytes.len() {
                let c = self.bytes[self.pos];
                if c.is_ascii_digit() {
                    self.pos += 1;
                } else if c == b'.' && !dot {
                    dot = true;
                    self.pos += 1;
                } else {
                    break;
                }
            }
            let s = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
            return s.parse::<f64>().ok();
        }
        if b.is_ascii_alphabetic() {
            let start = self.pos;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_alphabetic() {
                self.pos += 1;
            }
            let ident = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?.to_ascii_lowercase();
            match ident.as_str() {
                "x" => return Some(self.x),
                "pi" => return Some(std::f64::consts::PI),
                "e" => return Some(std::f64::consts::E),
                _ => {}
            }
            let arg = if self.peek() == Some(b'(') {
                self.pos += 1;
                let v = self.parse_add()?;
                if self.peek() != Some(b')') {
                    return None;
                }
                self.pos += 1;
                v
            } else {
                self.parse_unary()?
            };
            let v = match ident.as_str() {
                "sin" => arg.sin(),
                "cos" => arg.cos(),
                "tan" => arg.tan(),
                "asin" => arg.asin(),
                "acos" => arg.acos(),
                "atan" => arg.atan(),
                "sqrt" => arg.sqrt(),
                "abs" => arg.abs(),
                "ln" => arg.ln(),
                "log" => arg.log10(),
                "exp" => arg.exp(),
                "floor" => arg.floor(),
                "ceil" => arg.ceil(),
                _ => return None,
            };
            return if v.is_finite() { Some(v) } else { None };
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_standard_and_paste() {
        let mut e = CalcEngine::new();
        assert!(e.paste_str("1,234.5"));
        assert_eq!(e.display, "1234.5");
        e.apply_op(Op::Add);
        assert!(e.paste_str("65.5"));
        e.equals();
        assert_eq!(e.display, "1300");
    }

    #[test]
    fn test_programmer_word_sizes() {
        let mut e = CalcEngine::new();
        e.mode = Mode::Programmer;
        e.word_size = WordSize::Byte;
        e.radix = Radix::Hex;
        assert!(e.paste_str("FF"));
        assert_eq!(e.prog_val, -1);
        assert_eq!(e.fmt_radix(e.prog_val, Radix::Hex), "FF");
        assert_eq!(e.fmt_radix(e.prog_val, Radix::Dec), "-1");
    }

    #[test]
    fn test_date_calc_exact() {
        let a = SimpleDate::clamp(2024, 1, 1);
        let b = SimpleDate::clamp(2025, 1, 1);
        let (summary, days) = SimpleDate::diff_summary(a, b);
        assert_eq!(days, 366); // 2024 is leap year
        assert_eq!(summary, "1 year");
        let c = a.add_ymd(0, 1, 28);
        assert_eq!(c, SimpleDate::clamp(2024, 2, 29));
    }

    #[test]
    fn test_graph_parser() {
        let v = eval_graph_expr("2x^2 + 3(x - 1)", 2.0).unwrap();
        assert!((v - 11.0).abs() < 1e-9);
        let s = eval_graph_expr("sin(pi/2)", 0.0).unwrap();
        assert!((s - 1.0).abs() < 1e-9);
    }

    #[test]
    fn test_all_13_converters_valid() {
        let mut e = CalcEngine::new();
        e.mode = Mode::Converter;
        e.display = "100".into();
        assert_eq!(ConvKind::all().len(), 13);
        for &k in ConvKind::all() {
            e.conv_kind = k;
            e.conv_from = 0;
            e.conv_to = 1;
            let r = e.convert_result();
            assert!(r.is_finite(), "converter {:?} produced non-finite", k);
        }
    }
}

/// Convert `v` between two units of one kind, found by symbol ("km") or name ("kilometers").
pub fn convert_units(v: f64, from: &str, to: &str) -> Result<(f64, String), String> {
    let find = |kind: ConvKind, q: &str| {
        let q = &q.replace('\u{B0}', "");
        let low = q.trim().to_lowercase();
        let units = kind.units();
        let symbol = |n: &str| n.rsplit_once('(').map(|(_, s)| s.trim_end_matches(')').replace('\u{B0}', ""));
        units
            .iter()
            .position(|(n, _)| symbol(n).is_some_and(|s| s == q.trim()))
            .or_else(|| units.iter().position(|(n, _)| symbol(n).is_some_and(|s| s.to_lowercase() == low)))
            .or_else(|| {
                units.iter().position(|(n, _)| {
                    let name = n.split(" (").next().unwrap_or(n).to_lowercase();
                    name == low || name.trim_end_matches('s') == low.trim_end_matches('s')
                })
            })
    };
    for &kind in ConvKind::all() {
        let (Some(f), Some(t)) = (find(kind, from), find(kind, to)) else { continue };
        let units = kind.units();
        let r = if kind == ConvKind::Temperature {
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
            v * units[f].1 / units[t].1
        };
        return Ok((r, units[t].0.to_string()));
    }
    let known: Vec<&str> = ConvKind::all().iter().filter(|&&k| find(k, from).is_some()).flat_map(|k| k.units().iter().map(|u| u.0)).collect();
    Err(if known.is_empty() { format!("Unknown unit '{from}'") } else { format!("Cannot convert '{from}' to '{to}'. Possible: {}", known.join(", ")) })
}

/// Normalize a pasted numeric string supporting both US (`1,234.56`) and European/Indonesian (`1.234,56`, `1,5`, `0,125`) formats.
fn normalize_decimal_paste(raw: &str) -> String {
    let (sign, body) = if let Some(rest) = raw.strip_prefix(['-', '+']) {
        (&raw[..1], rest)
    } else {
        ("", raw)
    };
    // Keep exponent part untouched if present.
    let (mantissa, exp) = match body.find(['e', 'E']) {
        Some(i) => (&body[..i], &body[i..]),
        None => (body, ""),
    };
    let dots = mantissa.bytes().filter(|&b| b == b'.').count();
    let commas = mantissa.bytes().filter(|&b| b == b',').count();
    let norm = if dots > 0 && commas > 0 {
        let last_dot = mantissa.rfind('.').unwrap_or(0);
        let last_comma = mantissa.rfind(',').unwrap_or(0);
        if last_comma > last_dot {
            mantissa.replace('.', "").replace(',', ".")
        } else {
            mantissa.replace(',', "")
        }
    } else if commas == 1 && dots == 0 {
        let (head, tail) = mantissa.split_once(',').unwrap_or((mantissa, ""));
        // Single comma: thousands separator only for classic `1,000` (1..=3 non-zero digits + "000").
        if !head.is_empty() && head.len() <= 3 && !head.starts_with('0') && tail == "000" {
            format!("{head}{tail}")
        } else {
            mantissa.replace(',', ".")
        }
    } else if commas > 1 && dots == 0 {
        mantissa.replace(',', "")
    } else if dots > 1 && commas == 0 {
        mantissa.replace('.', "")
    } else {
        mantissa.to_string()
    };
    format!("{sign}{norm}{exp}")
}
