//! Keyboard shortcuts of the calculator, as pure functions so they can be tested.

use super::engine::{Mode, Op, Radix};

/// What a key press asks the calculator to do.
#[derive(Debug, Clone, Copy)]
pub enum KeyAction {
    Op(Op),
    Unary(&'static str),
    Mem(&'static str),
    Mode(Mode),
    Radix(Radix),
    Negate,
    Equals,
    Backspace,
    ClearAll,
    ClearEntry,
    ToggleHistory,
}

// Virtual-key codes, spelled out so the mapping stays free of Win32 types.
const VK_BACK: u16 = 0x08;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_DELETE: u16 = 0x2E;
const VK_F5: u16 = 0x74;
const VK_F9: u16 = 0x78;
const VK_KEY_H: u16 = 0x48;
const VK_KEY_L: u16 = 0x4C;
const VK_KEY_M: u16 = 0x4D;
const VK_KEY_P: u16 = 0x50;
const VK_KEY_Q: u16 = 0x51;
const VK_KEY_R: u16 = 0x52;
const VK_DIGIT_1: u16 = 0x31;

/// Maps a key press (virtual key, Ctrl and Alt state, current mode) to an action.
/// Plain keys such as Enter and Backspace work with Ctrl held too, like before.
pub fn key_action(vk: u16, ctrl: bool, alt: bool, mode: Mode) -> Option<KeyAction> {
    if alt && !ctrl {
        return match vk {
            x if (VK_DIGIT_1..VK_DIGIT_1 + 5).contains(&x) => Some(KeyAction::Mode(match x - VK_DIGIT_1 {
                0 => Mode::Standard,
                1 => Mode::Scientific,
                2 => Mode::Graphing,
                3 => Mode::Programmer,
                _ => Mode::DateCalc,
            })),
            _ => None,
        };
    }
    if ctrl && !alt {
        match vk {
            VK_KEY_H => return Some(KeyAction::ToggleHistory),
            VK_KEY_L => return Some(KeyAction::Mem("MC")),
            VK_KEY_M => return Some(KeyAction::Mem("MS")),
            VK_KEY_P => return Some(KeyAction::Mem("M+")),
            VK_KEY_Q => return Some(KeyAction::Mem("M-")),
            VK_KEY_R => return Some(KeyAction::Mem("MR")),
            _ => {}
        }
    }
    if alt {
        return None;
    }
    match vk {
        VK_RETURN => Some(KeyAction::Equals),
        VK_BACK => Some(KeyAction::Backspace),
        VK_ESCAPE => Some(KeyAction::ClearAll),
        VK_DELETE => Some(KeyAction::ClearEntry),
        VK_F9 => Some(KeyAction::Negate),
        VK_KEY_R if !ctrl => Some(KeyAction::Unary("inv")),
        VK_KEY_Q if !ctrl => Some(KeyAction::Unary("sqr")),
        x if mode == Mode::Programmer && (VK_F5..VK_F5 + 4).contains(&x) => {
            Some(KeyAction::Radix(match x - VK_F5 {
                0 => Radix::Hex,
                1 => Radix::Dec,
                2 => Radix::Oct,
                _ => Radix::Bin,
            }))
        }
        _ => None,
    }
}

/// Maps a typed character to an action; `None` leaves it to the digit and operator keys.
pub fn char_action(ch: char, mode: Mode) -> Option<KeyAction> {
    match ch {
        '@' => Some(KeyAction::Unary("sqrt")),
        '&' if mode == Mode::Programmer => Some(KeyAction::Op(Op::BitAnd)),
        '|' if mode == Mode::Programmer => Some(KeyAction::Op(Op::BitOr)),
        '^' if mode == Mode::Programmer => Some(KeyAction::Op(Op::BitXor)),
        '%' if mode == Mode::Programmer => Some(KeyAction::Op(Op::Mod)),
        '<' if mode == Mode::Programmer => Some(KeyAction::Op(Op::Shl)),
        '>' if mode == Mode::Programmer => Some(KeyAction::Op(Op::Shr)),
        '~' if mode == Mode::Programmer => Some(KeyAction::Unary("not")),
        _ => None,
    }
}
