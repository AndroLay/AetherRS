//! What is known about the battery: the last 24 hours, and how Windows saves energy.

/// The last 24 hours, one place per UTC hour (hours since 1601 modulo 24). In the file: 144 bytes, little-endian.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct History {
    pub key: [u32; 24],
    pub pct: [u8; 24],
    pub chg: [u8; 24],
}

impl History {
    pub const EMPTY: Self = Self { key: [0; 24], pct: [0; 24], chg: [0; 24] };

    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() != 144 {
            return None;
        }
        let mut h = Self::EMPTY;
        for (i, k) in h.key.iter_mut().enumerate() {
            *k = u32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
        }
        h.pct.copy_from_slice(&b[96..120]);
        h.chg.copy_from_slice(&b[120..144]);
        Some(h)
    }

    pub fn encode(&self) -> [u8; 144] {
        let mut out = [0u8; 144];
        for (i, k) in self.key.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&k.to_le_bytes());
        }
        out[96..120].copy_from_slice(&self.pct);
        out[120..144].copy_from_slice(&self.chg);
        out
    }

    /// Adds the charge in this hour. `true`: a new hour began, so that the file has to be written.
    pub fn note(&mut self, hour: u32, pct: i32, charging: bool) -> bool {
        let s = (hour % 24) as usize;
        let fresh = self.key[s] != hour;
        if fresh {
            self.key[s] = hour;
            self.chg[s] = 0;
        }
        self.pct[s] = pct.min(100) as u8;
        if charging {
            self.chg[s] = 1;
        }
        fresh
    }
}

#[derive(Clone, Copy)]
pub struct Modes {
    /// The active power mode: 0 Efficiency, 1 Balanced, 2 Performance, -1 unknown.
    pub mode: i32,
    /// The power plan isn't the built-in Balanced one: the mode buttons only show the state.
    pub custom: bool,
    /// When battery saver turns on (percent), -1 unknown.
    pub saver_from: i32,
}

pub struct State {
    /// `None`: the file was not read yet.
    pub history: Option<History>,
    pub modes: Modes,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_hour_is_written_once() {
        let mut h = History::EMPTY;
        assert!(h.note(500_000, 80, true));
        assert!(!h.note(500_000, 79, false));
        let s = 500_000 % 24;
        // It was charging at some time in this hour.
        assert_eq!((h.pct[s], h.chg[s]), (79, 1));
        assert!(h.note(500_001, 78, false));
        assert_eq!(h.chg[(500_001 % 24) as usize], 0);
    }

    #[test]
    fn midnight_and_a_long_sleep_leave_gaps() {
        let mut h = History::EMPTY;
        // 23:00 and 00:00 are neighbours at the end and the start of the list.
        h.note(24 * 1000 + 23, 60, false);
        h.note(24 * 1001, 59, false);
        assert_eq!((h.pct[23], h.pct[0]), (60, 59));
        // Three days later the same place holds the new hour; the hours between are not from today.
        assert!(h.note(24 * 1004, 20, false));
        assert_eq!((h.key[0], h.pct[0]), (24 * 1004, 20));
        assert_ne!(h.key[23], 24 * 1003 + 23);
    }

    #[test]
    fn the_file_keeps_its_form() {
        let mut h = History::EMPTY;
        h.note(0x0102_0304, 55, true);
        let b = h.encode();
        let s = 0x0102_0304 % 24;
        assert_eq!(&b[s * 4..s * 4 + 4], &[4, 3, 2, 1]);
        assert_eq!((b[96 + s], b[120 + s]), (55, 1));
        assert_eq!(History::decode(&b), Some(h));
        assert_eq!(History::decode(&b[..100]), None);
    }
}
