//! Calculator engine: key sequences checked against the results Windows Calculator shows.
//! Pure logic only; no window, clipboard or input is touched.

use aether_rs::calc::engine::{eval_graph_expr, fmt_num, fmt_with_commas, CalcEngine, ConvKind, Mode, Op, Radix, SimpleDate, WordSize};

/// Presses keys: digits and '.', '+ - * / ^' operators, '%' percent, '=' equals,
/// 'n' negate, 'X' clear all, '<' backspace, 'A'-'F' hex digits.
fn press(e: &mut CalcEngine, keys: &str) {
    for ch in keys.chars() {
        match ch {
            '0'..='9' | 'A'..='F' => e.input_digit(ch),
            '.' => e.input_dot(),
            '+' => e.apply_op(Op::Add),
            '-' => e.apply_op(Op::Sub),
            '*' => e.apply_op(Op::Mul),
            '/' => e.apply_op(Op::Div),
            '^' => e.apply_op(Op::Pow),
            '%' => e.unary("pct"),
            '=' => e.equals(),
            'n' => e.negate(),
            'X' => e.clear_all(),
            '<' => e.backspace(),
            _ => panic!("unknown key {ch}"),
        }
    }
}

fn std_calc(keys: &str) -> String {
    let mut e = CalcEngine::new();
    press(&mut e, keys);
    e.display_formatted()
}

fn prog(word: WordSize, radix: Radix) -> CalcEngine {
    let mut e = CalcEngine::new();
    e.mode = Mode::Programmer;
    e.word_size = word;
    e.radix = radix;
    e
}

fn conv(kind: ConvKind, from: usize, to: usize, value: &str) -> f64 {
    let mut e = CalcEngine::new();
    e.mode = Mode::Converter;
    e.conv_kind = kind;
    e.conv_from = from;
    e.conv_to = to;
    e.display = value.to_string();
    e.convert_result()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

// ---- Standard: arithmetic and display ----

#[test]
fn basic_arithmetic() {
    assert_eq!(std_calc("2+3="), "5");
    assert_eq!(std_calc("9*9="), "81");
    assert_eq!(std_calc("5-8="), "-3");
    assert_eq!(std_calc("7/2="), "3.5");
    assert_eq!(std_calc("1+2*3="), "9");
}

#[test]
fn decimal_noise_is_hidden() {
    assert_eq!(std_calc("0.1+0.2="), "0.3");
    assert_eq!(std_calc("1-0.9="), "0.1");
}

#[test]
fn repeated_equals_repeats_last_operation() {
    assert_eq!(std_calc("2+3=="), "8");
    assert_eq!(std_calc("2+3==="), "11");
    assert_eq!(std_calc("10*2=="), "40");
    assert_eq!(std_calc("100-1=="), "98");
}

#[test]
fn repeated_equals_after_clear_does_nothing() {
    assert_eq!(std_calc("2+3=X="), "0");
}

#[test]
fn percent_like_windows() {
    assert_eq!(std_calc("100+10%="), "110");
    assert_eq!(std_calc("100-10%="), "90");
    assert_eq!(std_calc("200*10%="), "20");
    assert_eq!(std_calc("200/10%="), "2,000");
    assert_eq!(std_calc("50%"), "0.5");
}

#[test]
fn divide_by_zero_and_undefined() {
    assert_eq!(std_calc("1/0="), "Cannot divide by zero");
    assert_eq!(std_calc("0/0="), "Result is undefined");
}

#[test]
fn overflow_is_reported() {
    assert_eq!(std_calc("10^400="), "Overflow");
}

#[test]
fn huge_results_use_exponent_form() {
    let s = std_calc("9999999999999999*9999999999999999=");
    assert!(s.contains('e'), "got {s}");
}

#[test]
fn input_stops_at_sixteen_digits() {
    assert_eq!(std_calc("12345678901234567890"), "1,234,567,890,123,456");
}

#[test]
fn backspace_and_negate() {
    assert_eq!(std_calc("123<"), "12");
    assert_eq!(std_calc("5n"), "-5");
    assert_eq!(std_calc("5nn"), "5");
    assert_eq!(std_calc("12<"), "1");
    assert_eq!(std_calc("1<"), "0");
}

#[test]
fn errors_clear_on_next_digit() {
    assert_eq!(std_calc("1/0=7"), "7");
}

#[test]
fn scientific_functions_in_degrees() {
    let mut e = CalcEngine::new();
    e.input_digit('3');
    e.input_digit('0');
    e.unary("sin");
    assert_eq!(e.display_formatted(), "0.5");

    // cos(90) is about 6.1e-17, which is shown in exponent form like Windows.
    let mut e = CalcEngine::new();
    e.input_digit('9');
    e.input_digit('0');
    e.unary("cos");
    assert!(e.display_formatted().contains('e'));
}

#[test]
fn sqrt_of_negative_is_invalid() {
    let mut e = CalcEngine::new();
    e.input_digit('4');
    e.negate();
    e.unary("sqrt");
    assert_eq!(e.display_formatted(), "Invalid input");
}

#[test]
fn logs_and_factorial() {
    let mut e = CalcEngine::new();
    e.input_digit('1');
    e.input_digit('0');
    e.input_digit('0');
    e.unary("log");
    assert_eq!(e.display_formatted(), "2");
    let mut e = CalcEngine::new();
    e.input_digit('5');
    e.unary("fact");
    assert_eq!(e.display_formatted(), "120");
    let mut e = CalcEngine::new();
    e.input_digit('0');
    e.unary("log");
    assert_eq!(e.display_formatted(), "Invalid input");
}

#[test]
fn inverse_of_zero_is_divide_by_zero() {
    let mut e = CalcEngine::new();
    e.unary("inv");
    assert_eq!(e.display_formatted(), "Cannot divide by zero");
}

// ---- Memory and copy/paste ----

#[test]
fn memory_keys() {
    let mut e = CalcEngine::new();
    press(&mut e, "5");
    e.mem("MS");
    press(&mut e, "X");
    e.mem("MR");
    assert_eq!(e.display_formatted(), "5");
    press(&mut e, "X2");
    e.mem("M+");
    assert_eq!(e.memory, Some(7.0));
    press(&mut e, "X1");
    e.mem("M-");
    assert_eq!(e.memory, Some(6.0));
    e.mem("MC");
    assert_eq!(e.memory, None);
}

#[test]
fn memory_recall_without_value_keeps_display() {
    let mut e = CalcEngine::new();
    press(&mut e, "42");
    e.mem("MR");
    assert_eq!(e.display_formatted(), "42");
}

#[test]
fn copy_value_is_plain_number() {
    let mut e = CalcEngine::new();
    press(&mut e, "1234.5");
    assert_eq!(e.copy_value(), "1234.5");
}

#[test]
fn paste_standard_numbers() {
    let mut e = CalcEngine::new();
    assert!(e.paste_str("1,234.5"));
    assert_eq!(e.display_formatted(), "1,234.5");
    assert!(e.paste_str("-1e3"));
    assert_eq!(e.display_formatted(), "-1,000");
    assert!(!e.paste_str("abc"));
    assert!(!e.paste_str("   "));
}

#[test]
fn paste_programmer_prefixes() {
    let mut e = prog(WordSize::Qword, Radix::Dec);
    assert!(e.paste_str("0x1F"));
    assert_eq!(e.prog_val, 31);
    assert!(e.paste_str("0b101"));
    assert_eq!(e.prog_val, 5);
    assert!(e.paste_str("0o17"));
    assert_eq!(e.prog_val, 15);
}

// ---- Programmer ----

#[test]
fn signed_decimal_wraps_at_byte() {
    let mut e = prog(WordSize::Byte, Radix::Dec);
    press(&mut e, "127+1=");
    assert_eq!(e.display_formatted(), "-128");
    let mut e = prog(WordSize::Byte, Radix::Dec);
    press(&mut e, "200+100=");
    assert_eq!(e.display_formatted(), "44");
}

#[test]
fn hex_is_unsigned_inside_word_size() {
    let mut e = prog(WordSize::Byte, Radix::Hex);
    press(&mut e, "FF");
    assert_eq!(e.display_formatted(), "FF");
    assert_eq!(e.prog_val, -1);

    let mut e = prog(WordSize::Qword, Radix::Hex);
    press(&mut e, "1n");
    assert_eq!(e.display_formatted(), "FFFFFFFFFFFFFFFF");

    let mut e = prog(WordSize::Word, Radix::Hex);
    press(&mut e, "FFFF");
    assert_eq!(e.display_formatted(), "FFFF");
}

#[test]
fn radix_switch_keeps_value() {
    let mut e = prog(WordSize::Dword, Radix::Dec);
    press(&mut e, "255");
    assert_eq!(e.fmt_radix(e.prog_val, Radix::Hex), "FF");
    assert_eq!(e.fmt_radix(e.prog_val, Radix::Oct), "377");
    assert_eq!(e.fmt_radix(e.prog_val, Radix::Bin), "11111111");
}

#[test]
fn binary_entry_limits_digits_to_word() {
    let mut e = prog(WordSize::Byte, Radix::Bin);
    press(&mut e, "11111111");
    assert_eq!(e.prog_val, -1);
    press(&mut e, "1");
    assert_eq!(e.fmt_radix(e.prog_val, Radix::Bin), "11111111");
}

#[test]
fn bitwise_and_shifts() {
    let mut e = prog(WordSize::Qword, Radix::Dec);
    press(&mut e, "240");
    e.apply_op(Op::BitAnd);
    press(&mut e, "60=");
    assert_eq!(e.prog_val, 48);

    let mut e = prog(WordSize::Qword, Radix::Dec);
    press(&mut e, "1");
    e.apply_op(Op::Shl);
    press(&mut e, "4=");
    assert_eq!(e.prog_val, 16);

    let mut e = prog(WordSize::Qword, Radix::Dec);
    press(&mut e, "5");
    e.apply_op(Op::BitXor);
    press(&mut e, "3=");
    assert_eq!(e.prog_val, 6);
}

#[test]
fn not_respects_word_size() {
    let mut e = prog(WordSize::Byte, Radix::Dec);
    e.unary("not");
    assert_eq!(e.prog_val, -1);
    let mut e = prog(WordSize::Word, Radix::Hex);
    e.unary("not");
    assert_eq!(e.fmt_radix(e.prog_val, Radix::Hex), "FFFF");
}

#[test]
fn integer_division_and_modulo() {
    let mut e = prog(WordSize::Qword, Radix::Dec);
    press(&mut e, "7/2=");
    assert_eq!(e.prog_val, 3);
    let mut e = prog(WordSize::Qword, Radix::Dec);
    press(&mut e, "7n/2=");
    assert_eq!(e.prog_val, -3);
}

#[test]
fn programmer_divide_by_zero_is_error() {
    let mut e = prog(WordSize::Qword, Radix::Dec);
    press(&mut e, "5/0=");
    assert_eq!(e.display_formatted(), "Cannot divide by zero");
}

#[test]
fn programmer_repeated_equals() {
    let mut e = prog(WordSize::Qword, Radix::Dec);
    press(&mut e, "2+3==");
    assert_eq!(e.prog_val, 8);
}

// ---- Converters ----

#[test]
fn temperature_conversions() {
    assert!(close(conv(ConvKind::Temperature, 0, 1, "-40"), -40.0));
    assert!(close(conv(ConvKind::Temperature, 0, 1, "100"), 212.0));
    assert!(close(conv(ConvKind::Temperature, 1, 0, "32"), 0.0));
    assert!(close(conv(ConvKind::Temperature, 0, 2, "0"), 273.15));
    assert!(close(conv(ConvKind::Temperature, 2, 0, "0"), -273.15));
}

#[test]
fn length_and_volume_conversions() {
    assert!(close(conv(ConvKind::Length, 9, 5, "1"), 1.609344));
    assert!(close(conv(ConvKind::Length, 6, 2, "1"), 25.4));
    assert!(close(conv(ConvKind::Volume, 10, 1, "1"), 3.785411784));
    assert!(close(conv(ConvKind::Volume, 4, 0, "1"), 4.92892159375));
}

#[test]
fn weight_conversions() {
    let idx = |name: &str| ConvKind::Mass.units().iter().position(|u| u.0.starts_with(name)).unwrap();
    assert!(close(conv(ConvKind::Mass, idx("Metric tonnes"), idx("Kilograms"), "1"), 1000.0));
    assert!(close(conv(ConvKind::Mass, idx("Pounds"), idx("Ounces"), "1"), 16.0));
    assert!(close(conv(ConvKind::Mass, idx("Carats"), idx("Milligrams"), "1"), 200.0));
}

#[test]
fn converter_units_have_positive_factors() {
    for kind in ConvKind::all() {
        if *kind == ConvKind::Temperature || *kind == ConvKind::Currency {
            continue;
        }
        for (name, factor) in kind.units() {
            assert!(!name.is_empty());
            assert!(*factor > 0.0 && factor.is_finite(), "{name} in {}", kind.label());
        }
    }
}

// ---- Date calculation ----

#[test]
fn month_end_clamps() {
    let jan31 = SimpleDate { y: 2026, m: 1, d: 31 };
    let r = jan31.add_ymd(0, 1, 0);
    assert_eq!((r.y, r.m, r.d), (2026, 2, 28));
    let leap = SimpleDate { y: 2024, m: 2, d: 29 };
    let r = leap.add_ymd(1, 0, 0);
    assert_eq!((r.y, r.m, r.d), (2025, 2, 28));
    let mar31 = SimpleDate { y: 2026, m: 3, d: 31 };
    let r = mar31.add_ymd(0, -1, 0);
    assert_eq!((r.y, r.m, r.d), (2026, 2, 28));
}

#[test]
fn day_and_year_rollover() {
    let d = SimpleDate { y: 2026, m: 12, d: 31 }.add_ymd(0, 0, 1);
    assert_eq!((d.y, d.m, d.d), (2027, 1, 1));
    let d = SimpleDate { y: 2026, m: 1, d: 1 }.add_ymd(0, 0, -1);
    assert_eq!((d.y, d.m, d.d), (2025, 12, 31));
}

#[test]
fn leap_years() {
    assert!(!SimpleDate::is_leap(1900));
    assert!(SimpleDate::is_leap(2000));
    assert!(SimpleDate::is_leap(2024));
    assert!(!SimpleDate::is_leap(2026));
    assert_eq!(SimpleDate::days_in_month(2026, 2), 28);
    assert_eq!(SimpleDate::days_in_month(2028, 2), 29);
}

#[test]
fn day_count_round_trip() {
    for d in [
        SimpleDate { y: 1, m: 1, d: 1 },
        SimpleDate { y: 2000, m: 2, d: 29 },
        SimpleDate { y: 2026, m: 12, d: 22 },
    ] {
        let back = SimpleDate::from_days(d.to_days());
        assert_eq!((back.y, back.m, back.d), (d.y, d.m, d.d));
    }
}

#[test]
fn difference_between_dates() {
    let a = SimpleDate { y: 2026, m: 1, d: 1 };
    let b = SimpleDate { y: 2026, m: 3, d: 1 };
    let (_, days) = SimpleDate::diff_summary(a, b);
    assert_eq!(days, 59);
    let (_, days) = SimpleDate::diff_summary(b, a);
    assert_eq!(days, 59);
    let (text, days) = SimpleDate::diff_summary(a, a);
    assert_eq!(days, 0);
    assert_eq!(text, "Same dates");
}

#[test]
fn weekday_of_known_date() {
    // 22 Dec 2026 is a Tuesday.
    assert_eq!(SimpleDate { y: 2026, m: 12, d: 22 }.weekday_name(), "Tuesday");
}

// ---- Formatting and graphing helpers ----

#[test]
fn number_formatting() {
    assert_eq!(fmt_num(0.1 + 0.2), "0.3");
    assert_eq!(fmt_num(-0.0), "0");
    assert_eq!(fmt_num(2.5), "2.5");
    assert_eq!(fmt_num(1e-10), "1.00000000e-10");
    assert_eq!(fmt_with_commas("-1234567.5"), "-1,234,567.5");
    assert_eq!(fmt_with_commas("999"), "999");
    assert_eq!(fmt_with_commas("1e5"), "1e5");
}

#[test]
fn graph_expression_eval() {
    assert_eq!(eval_graph_expr("2x+1", 3.0), Some(7.0));
    assert_eq!(eval_graph_expr("x^2", -2.0), Some(4.0));
    assert_eq!(eval_graph_expr("-x", 2.0), Some(-2.0));
    assert_eq!(eval_graph_expr("3(x+1)", 1.0), Some(6.0));
    assert!(eval_graph_expr("1/0", 1.0).is_none() || eval_graph_expr("1/0", 1.0).unwrap().is_infinite());
    assert_eq!(eval_graph_expr("(x", 1.0), None);
}

#[test]
fn non_finite_results_have_their_own_messages() {
    assert_eq!(fmt_num(f64::INFINITY), "Overflow");
    assert_eq!(fmt_num(f64::NEG_INFINITY), "Overflow");
    assert_eq!(fmt_num(f64::NAN), "Result is undefined");
}

// Shortcut mapping: virtual-key codes as the window procedure receives them.
mod shortcuts {
    use aether_rs::calc::engine::{Mode, Op, Radix};
    use aether_rs::calc::keys::{char_action, key_action, KeyAction};

    const F5: u16 = 0x74;
    const F9: u16 = 0x78;
    const ESC: u16 = 0x1B;
    const DEL: u16 = 0x2E;
    const BACK: u16 = 0x08;
    const KEY_Q: u16 = 0x51;
    const KEY_R: u16 = 0x52;
    const KEY_H: u16 = 0x48;
    const KEY_L: u16 = 0x4C;
    const KEY_M: u16 = 0x4D;
    const KEY_P: u16 = 0x50;
    const DIGIT_1: u16 = 0x31;
    const F4: u16 = 0x73;

    #[test]
    fn f9_negates_and_r_q_are_reciprocal_and_square() {
        assert!(matches!(key_action(F9, false, false, Mode::Standard), Some(KeyAction::Negate)));
        assert!(matches!(key_action(KEY_R, false, false, Mode::Standard), Some(KeyAction::Unary("inv"))));
        assert!(matches!(key_action(KEY_Q, false, false, Mode::Scientific), Some(KeyAction::Unary("sqr"))));
    }

    #[test]
    fn at_sign_is_square_root_in_every_mode() {
        for m in [Mode::Standard, Mode::Scientific, Mode::Programmer, Mode::DateCalc] {
            assert!(matches!(char_action('@', m), Some(KeyAction::Unary("sqrt"))));
        }
    }

    #[test]
    fn alt_digits_switch_modes_in_windows_order() {
        assert!(matches!(key_action(DIGIT_1, false, true, Mode::Standard), Some(KeyAction::Mode(Mode::Standard))));
        assert!(matches!(key_action(DIGIT_1 + 1, false, true, Mode::Standard), Some(KeyAction::Mode(Mode::Scientific))));
        assert!(matches!(key_action(DIGIT_1 + 2, false, true, Mode::Standard), Some(KeyAction::Mode(Mode::Graphing))));
        assert!(matches!(key_action(DIGIT_1 + 3, false, true, Mode::Standard), Some(KeyAction::Mode(Mode::Programmer))));
        assert!(matches!(key_action(DIGIT_1 + 4, false, true, Mode::Standard), Some(KeyAction::Mode(Mode::DateCalc))));
        // Alt+F4 must not be swallowed.
        assert!(key_action(F4, false, true, Mode::Standard).is_none());
    }

    #[test]
    fn ctrl_letters_toggle_history_and_drive_memory() {
        assert!(matches!(key_action(KEY_H, true, false, Mode::Standard), Some(KeyAction::ToggleHistory)));
        assert!(matches!(key_action(KEY_M, true, false, Mode::Standard), Some(KeyAction::Mem("MS"))));
        assert!(matches!(key_action(KEY_P, true, false, Mode::Standard), Some(KeyAction::Mem("M+"))));
        assert!(matches!(key_action(KEY_Q, true, false, Mode::Standard), Some(KeyAction::Mem("M-"))));
        assert!(matches!(key_action(KEY_R, true, false, Mode::Standard), Some(KeyAction::Mem("MR"))));
        assert!(matches!(key_action(KEY_L, true, false, Mode::Standard), Some(KeyAction::Mem("MC"))));
        // Ctrl+R must not also act as reciprocal.
        assert!(!matches!(key_action(KEY_R, true, false, Mode::Standard), Some(KeyAction::Unary(_))));
    }

    #[test]
    fn escape_and_delete_clear() {
        assert!(matches!(key_action(ESC, false, false, Mode::Standard), Some(KeyAction::ClearAll)));
        assert!(matches!(key_action(DEL, false, false, Mode::Standard), Some(KeyAction::ClearEntry)));
        assert!(matches!(key_action(BACK, true, false, Mode::Standard), Some(KeyAction::Backspace)));
    }

    #[test]
    fn f5_to_f8_set_base_only_in_programmer() {
        assert!(matches!(key_action(F5, false, false, Mode::Programmer), Some(KeyAction::Radix(Radix::Hex))));
        assert!(matches!(key_action(F5 + 1, false, false, Mode::Programmer), Some(KeyAction::Radix(Radix::Dec))));
        assert!(matches!(key_action(F5 + 2, false, false, Mode::Programmer), Some(KeyAction::Radix(Radix::Oct))));
        assert!(matches!(key_action(F5 + 3, false, false, Mode::Programmer), Some(KeyAction::Radix(Radix::Bin))));
        assert!(key_action(F5, false, false, Mode::Standard).is_none());
    }

    #[test]
    fn programmer_symbols_are_bitwise_operators() {
        assert!(matches!(char_action('&', Mode::Programmer), Some(KeyAction::Op(Op::BitAnd))));
        assert!(matches!(char_action('|', Mode::Programmer), Some(KeyAction::Op(Op::BitOr))));
        assert!(matches!(char_action('^', Mode::Programmer), Some(KeyAction::Op(Op::BitXor))));
        assert!(matches!(char_action('%', Mode::Programmer), Some(KeyAction::Op(Op::Mod))));
        assert!(matches!(char_action('<', Mode::Programmer), Some(KeyAction::Op(Op::Shl))));
        assert!(matches!(char_action('>', Mode::Programmer), Some(KeyAction::Op(Op::Shr))));
        assert!(matches!(char_action('~', Mode::Programmer), Some(KeyAction::Unary("not"))));
    }

    #[test]
    fn programmer_symbols_do_nothing_in_other_modes() {
        for ch in ['&', '|', '^', '%', '<', '>', '~'] {
            assert!(char_action(ch, Mode::Standard).is_none(), "{ch} in Standard");
        }
    }
}
