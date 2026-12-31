//! A picture of its own for a screen. All others show the picture for every screen, as Windows knows it.
//!
//! Kept in `[wallpapers] screens` as `picture for all|number=picture|...`, with the numbers of `aether_core::screens`.
//! It counts only while the picture for all is still that one: who sets a background in Windows or in another program
//! means every screen. Without a line of ours, what was chosen per screen in Windows counts in the same way.

use std::path::Path;

use aether_core::ini::IniStore;
use aether_core::screens::{self, Screen};

use super::wall_library::same;
use crate::reg;

const SECTION: &str = "wallpapers";
const KEY: &str = "screens";
const DESKTOP: &str = r"Control Panel\Desktop";
const WALLPAPERS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers";
/// More than anybody has; a broken value in the registry must not keep us busy.
const MOST: u32 = 16;

/// The number of a screen, and its picture.
#[derive(Default)]
pub struct Own(Vec<(i32, String)>);

fn for_all() -> String {
    reg::get_string(DESKTOP, "WallPaper").unwrap_or_default()
}

/// The pictures of single screens. Empty when all show the same.
pub fn load() -> Own {
    let all = for_all();
    // A plain color, a slideshow and Spotlight are for all screens.
    let picture = matches!(reg::get_dword(WALLPAPERS, "BackgroundType"), None | Some(0));
    if all.is_empty() || !picture {
        return Own::default();
    }
    let ours = IniStore::new().get(SECTION, KEY).and_then(|line| Own::parse(&line, &all));
    ours.unwrap_or_else(|| Own::of_windows(&all))
}

impl Own {
    /// `None` = the line is about another picture.
    fn parse(line: &str, all: &str) -> Option<Self> {
        let mut parts = line.split('|');
        if !same(Path::new(parts.next()?), Path::new(all)) {
            return None;
        }
        Some(Self(parts.filter_map(|p| p.split_once('=')).filter_map(|(n, p)| Some((n.parse().ok()?, p.to_string()))).collect()))
    }

    fn line(&self, all: &str) -> String {
        self.0.iter().fold(all.to_string(), |s, (n, p)| format!("{s}|{n}={p}"))
    }

    fn of_windows(all: &str) -> Self {
        let count = reg::get_dword(DESKTOP, "TranscodedImageCount").unwrap_or(0).min(MOST);
        if count < 2 {
            return Self::default();
        }
        let read = |n| reg::get_binary(DESKTOP, &format!("TranscodedImageCache_{n:03}")).and_then(|b| entry(&b));
        let found: Vec<(String, String)> = (0..count).filter_map(read).collect();
        if !found.iter().any(|(_, p)| same(Path::new(p), Path::new(all))) {
            return Self::default();
        }
        Self(found.into_iter().map(|(device, picture)| (screens::number(&device), picture)).collect())
    }

    /// The picture that only this screen of `all` shows. Not when its file is gone: then it shows the one for all.
    pub fn of(&self, all: &[Screen], screen: &Screen) -> Option<&str> {
        let own = self.0.iter().find(|(n, _)| screens::find(all, *n) == Some(*screen))?;
        Path::new(&own.1).is_file().then_some(own.1.as_str())
    }
}

/// One screen in Windows' own list: the name of the device and its picture. 800 bytes with both at fixed places.
fn entry(b: &[u8]) -> Option<(String, String)> {
    let text = |from: usize, to: usize| {
        let units: Vec<u16> = b.get(from..to)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
        String::from_utf16(&units).ok().filter(|s| !s.is_empty())
    };
    Some((text(544, 800)?, text(24, 544)?))
}

/// This screen shows `picture` from now on, whatever the others show.
pub fn set(all: &[Screen], place: usize, picture: &str) {
    let Some(screen) = all.get(place) else { return };
    let mut own = load();
    // Also the entry of the same screen at another connection.
    own.0.retain(|(n, _)| screens::find(all, *n) != Some(*screen));
    own.0.push((screens::note(all, place), picture.to_string()));
    keep(&own, &for_all());
}

/// Every screen will show `picture`. To say before it is set.
pub fn same_for_all(picture: &str) {
    // The line has to be there: without it, an old choice in Windows would count when it is about the same picture.
    if IniStore::new().get(SECTION, KEY).is_some() || reg::get_dword(DESKTOP, "TranscodedImageCount").unwrap_or(0) > 1 {
        keep(&Own::default(), picture);
    }
}

fn keep(own: &Own, all: &str) {
    aether_core::save::noted("wallpapers", IniStore::new().set(SECTION, KEY, &own.line(all)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_counts_for_its_picture_only() {
        let own = Own(vec![(70_000, r"D:\b=1.jpg".into()), (2, r"D:\c.png".into())]);
        let line = own.line(r"C:\a.jpg");
        assert_eq!(line, r"C:\a.jpg|70000=D:\b=1.jpg|2=D:\c.png");
        assert_eq!(Own::parse(&line, r"c:\A.jpg").unwrap().0, own.0);
        assert!(Own::parse(&line, r"C:\other.jpg").is_none());
        assert!(Own::parse(r"C:\a.jpg", r"C:\a.jpg").unwrap().0.is_empty());
        assert!(Own::parse(r"C:\a.jpg|x=1|=|5", r"C:\a.jpg").unwrap().0.is_empty());
    }

    #[test]
    fn the_list_of_windows_is_read_within_its_size() {
        let mut b = vec![0u8; 800];
        let mut put = |at: usize, s: &str| s.encode_utf16().enumerate().for_each(|(i, c)| b[at + i * 2..][..2].copy_from_slice(&c.to_le_bytes()));
        put(24, r"C:\a.jpg");
        put(544, r"\\?\DISPLAY#X#1");
        assert_eq!(entry(&b), Some((r"\\?\DISPLAY#X#1".into(), r"C:\a.jpg".into())));
        assert_eq!(entry(&b[..700]), None);
        assert_eq!(entry(&[]), None);
        assert_eq!(entry(&[0; 800]), None);
    }
}
