//! The keys: what is written on them, what they do, and where they stand. Nothing here draws, so it can be tested.

use super::act::BtnAct;
use super::engine::{Op, Radix};
use crate::canvas::Rect;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum BtnStyle {
    Num,
    Func,
    Accent,
    Subtle,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Key {
    pub label: &'static str,
    pub style: BtnStyle,
    pub act: BtnAct,
    pub on: bool,
}

const fn key(label: &'static str, style: BtnStyle, act: BtnAct) -> Key {
    Key { label, style, act, on: true }
}

const fn func(label: &'static str, act: BtnAct) -> Key {
    key(label, BtnStyle::Func, act)
}

const fn op(label: &'static str, op: Op) -> Key {
    func(label, BtnAct::Op(op))
}

const fn unary(label: &'static str, what: &'static str) -> Key {
    func(label, BtnAct::Unary(what))
}

/// A digit, also the letters of hexadecimal numbers.
const fn digit(d: char) -> Key {
    let label = match d {
        '0' => "0",
        '1' => "1",
        '2' => "2",
        '3' => "3",
        '4' => "4",
        '5' => "5",
        '6' => "6",
        '7' => "7",
        '8' => "8",
        '9' => "9",
        'A' => "A",
        'B' => "B",
        'C' => "C",
        'D' => "D",
        'E' => "E",
        _ => "F",
    };
    key(label, BtnStyle::Num, BtnAct::Digit(d))
}

/// Something that is typed into a formula.
const fn token(what: &'static str, style: BtnStyle) -> Key {
    key(what, style, BtnAct::GraphToken(what))
}

const DOT: Key = key(".", BtnStyle::Num, BtnAct::Dot);
const NEG: Key = key("+/\u{2212}", BtnStyle::Num, BtnAct::Neg);
const EQ: Key = key("=", BtnStyle::Accent, BtnAct::Eq);
const BACK: Key = func("\u{232B}", BtnAct::Back);
const CLEAR: Key = func("C", BtnAct::Clear);
const CE: Key = func("CE", BtnAct::ClearEntry);
const ADD: Key = op("+", Op::Add);
const SUB: Key = op("\u{2212}", Op::Sub);
const MUL: Key = op("\u{00D7}", Op::Mul);
const DIV: Key = op("\u{00F7}", Op::Div);
/// Lit while it is switched on.
const fn switch(label: &'static str, on: bool, act: BtnAct) -> Key {
    key(label, if on { BtnStyle::Accent } else { BtnStyle::Func }, act)
}

pub(super) fn converter() -> [[Key; 4]; 4] {
    [
        [digit('7'), digit('8'), digit('9'), BACK],
        [digit('4'), digit('5'), digit('6'), CE],
        [digit('1'), digit('2'), digit('3'), CLEAR],
        [NEG, digit('0'), DOT, key("Swap", BtnStyle::Accent, BtnAct::ConvSwap)],
    ]
}

pub(super) fn standard() -> [[Key; 4]; 6] {
    [
        [unary("%", "pct"), CE, CLEAR, BACK],
        [unary("1/x", "inv"), unary("x\u{00B2}", "sqr"), unary("\u{221A}x", "sqrt"), DIV],
        [digit('7'), digit('8'), digit('9'), MUL],
        [digit('4'), digit('5'), digit('6'), SUB],
        [digit('1'), digit('2'), digit('3'), ADD],
        [NEG, digit('0'), DOT, EQ],
    ]
}

/// `second` = the other function of a key ("2nd"), `fe` = numbers are shown with an exponent.
pub(super) fn scientific(deg: bool, second: bool, fe: bool) -> [[Key; 5]; 8] {
    let two = |a: Key, b: Key| if second { b } else { a };
    [
        [
            func(if deg { "DEG" } else { "RAD" }, BtnAct::DegRad),
            switch("F-E", fe, BtnAct::SciFe),
            two(unary("sin", "sin"), unary("sin\u{207B}\u{00B9}", "asin")),
            two(unary("cos", "cos"), unary("cos\u{207B}\u{00B9}", "acos")),
            two(unary("tan", "tan"), unary("tan\u{207B}\u{00B9}", "atan")),
        ],
        [switch("2nd", second, BtnAct::SciSecond), unary("\u{03C0}", "pi"), unary("e", "e"), CLEAR, BACK],
        [
            two(unary("x\u{00B2}", "sqr"), unary("x\u{00B3}", "cube")),
            unary("1/x", "inv"),
            unary("|x|", "abs"),
            unary("n!", "fact"),
            op("mod", Op::Mod),
        ],
        [two(unary("\u{221A}x", "sqrt"), unary("\u{221B}x", "cbrt")), digit('7'), digit('8'), digit('9'), DIV],
        [op("x\u{02B8}", Op::Pow), digit('4'), digit('5'), digit('6'), MUL],
        [two(unary("10\u{02E3}", "pow10"), unary("2\u{02E3}", "pow2")), digit('1'), digit('2'), digit('3'), SUB],
        [two(unary("log", "log"), unary("log\u{2082}", "log2")), two(unary("ln", "ln"), unary("e\u{02E3}", "exp")), NEG, digit('0'), ADD],
        [unary("%", "pct"), CE, DOT, EQ, EQ],
    ]
}

/// Only the digits of the number system that is used can be pressed.
pub(super) fn programmer(radix: Radix) -> [[Key; 5]; 6] {
    let d = |c: char| Key { on: c.to_digit(16).is_some_and(|v| v < radix as u32), ..digit(c) };
    [
        [d('A'), op("<<", Op::Shl), op(">>", Op::Shr), CLEAR, BACK],
        [d('B'), op("AND", Op::BitAnd), op("OR", Op::BitOr), op("XOR", Op::BitXor), DIV],
        [d('C'), d('7'), d('8'), d('9'), MUL],
        [d('D'), d('4'), d('5'), d('6'), SUB],
        [d('E'), d('1'), d('2'), d('3'), ADD],
        [d('F'), unary("NOT", "not"), d('0'), NEG, EQ],
    ]
}

pub(super) fn graph() -> [[Key; 5]; 5] {
    use BtnStyle::{Accent, Func, Num};
    let call = |label: &'static str, what: &'static str| func(label, BtnAct::GraphToken(what));
    [
        [token("x", Accent), token("(", Func), token(")", Func), token("^", Func), func("\u{232B}", BtnAct::GraphBack)],
        [call("sin", "sin("), call("cos", "cos("), call("tan", "tan("), call("sqrt", "sqrt("), func("C", BtnAct::GraphClear)],
        [token("7", Num), token("8", Num), token("9", Num), token("/", Func), token("*", Func)],
        [token("4", Num), token("5", Num), token("6", Num), token("-", Func), token("+", Func)],
        [token("1", Num), token("2", Num), token("3", Num), token("0", Num), token(".", Num)],
    ]
}

/// The room between two keys.
const GAP: f32 = 4.0;

/// Says for each key where it stands in `area`. The same key twice side by side is one wide key.
pub(super) fn place<const C: usize>(rows: &[[Key; C]], area: Rect, mut each: impl FnMut(Rect, &Key)) {
    let w = (area.right - area.left - GAP * (C - 1) as f32) / C as f32;
    let h = (area.bottom - area.top - GAP * (rows.len() - 1) as f32) / rows.len() as f32;
    for (ri, row) in rows.iter().enumerate() {
        let top = area.top + ri as f32 * (h + GAP);
        let mut ci = 0;
        while ci < C {
            let same = row[ci..].iter().take_while(|k| k.act == row[ci].act).count();
            let left = area.left + ci as f32 * (w + GAP);
            let width = w * same as f32 + GAP * (same - 1) as f32;
            each(Rect { left, top, right: left + width, bottom: top + h }, &row[ci]);
            ci += same;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { left: 10.0, top: 160.0, right: 330.0, bottom: 520.0 };

    fn placed<const C: usize>(rows: &[[Key; C]]) -> Vec<(Rect, Key)> {
        let mut out = Vec::new();
        place(rows, AREA, |r, k| out.push((r, *k)));
        out
    }

    fn fits(keys: &[(Rect, Key)]) {
        for (i, (a, k)) in keys.iter().enumerate() {
            let inside = a.left >= AREA.left - 0.01 && a.top >= AREA.top - 0.01 && a.right <= AREA.right + 0.01 && a.bottom <= AREA.bottom + 0.01;
            assert!(inside && a.right > a.left && a.bottom > a.top, "{k:?}");
            for (b, other) in &keys[i + 1..] {
                let apart = a.right < b.left || b.right < a.left || a.bottom < b.top || b.bottom < a.top;
                assert!(apart, "{k:?} covers {other:?}");
            }
        }
    }

    #[test]
    fn keys_fill_their_place_and_never_cover_each_other() {
        fits(&placed(&converter()));
        fits(&placed(&standard()));
        fits(&placed(&graph()));
        for second in [false, true] {
            fits(&placed(&scientific(true, second, false)));
        }
        fits(&placed(&programmer(Radix::Hex)));
    }

    #[test]
    fn every_digit_is_there_once() {
        let digits = |keys: Vec<(Rect, Key)>| {
            let mut d: Vec<char> = keys.iter().filter_map(|(_, k)| if let BtnAct::Digit(c) = k.act { Some(c) } else { None }).collect();
            d.sort_unstable();
            d.into_iter().collect::<String>()
        };
        assert_eq!(digits(placed(&converter())), "0123456789");
        assert_eq!(digits(placed(&standard())), "0123456789");
        assert_eq!(digits(placed(&scientific(true, false, false))), "0123456789");
        assert_eq!(digits(placed(&programmer(Radix::Dec))), "0123456789ABCDEF");
    }

    #[test]
    fn a_number_system_offers_only_its_digits() {
        for (radix, most) in [(Radix::Bin, 2), (Radix::Oct, 8), (Radix::Dec, 10), (Radix::Hex, 16)] {
            let on = placed(&programmer(radix)).iter().filter(|(_, k)| k.on && matches!(k.act, BtnAct::Digit(_))).count();
            assert_eq!(on, most, "{radix:?}");
        }
    }

    #[test]
    fn the_equals_key_of_scientific_is_wide() {
        let keys = placed(&scientific(true, false, false));
        let eq: Vec<_> = keys.iter().filter(|(_, k)| k.act == BtnAct::Eq).collect();
        assert_eq!(eq.len(), 1);
        assert!((eq[0].0.right - AREA.right).abs() < 0.01);
        assert!(eq[0].0.right - eq[0].0.left > 1.9 * (keys[0].0.right - keys[0].0.left));
    }
}
