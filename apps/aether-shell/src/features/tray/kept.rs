//! The file `tray-icons.dat`: the icons over a restart of the shell. Windows asks every program to register its icons
//! again, but some don't answer; their icons would be gone until the program itself is started again.

use super::state::TrayIcon;

/// A picture: width, height and premultiplied pixels, 4 bytes each.
pub type Pixels = (i32, i32, Vec<u8>);

/// First bytes of the file. Another version of the shell with another layout changes the number.
const HEAD: &[u8] = b"TRAY1";
/// Pictures are 16 px, scaled; larger ones are not ours.
const MOST_PX: u32 = 256;

pub fn encode(icons: &[(TrayIcon, Pixels)]) -> Vec<u8> {
    let mut out = HEAD.to_vec();
    for (t, (w, h, px)) in icons {
        let n = t.tip.len() as u32;
        for v in [t.hwnd, t.uid, t.pid, t.callback, t.version, t.hidden as u32, *w as u32, *h as u32, n] {
            out.extend(v.to_le_bytes());
        }
        out.extend(t.guid.unwrap_or(0).to_le_bytes());
        out.extend(t.tip.as_bytes());
        out.extend(px);
    }
    out
}

/// The icons in the file, up to the first one that is damaged.
pub fn decode(file: &[u8]) -> Vec<(TrayIcon, Pixels)> {
    let mut rest = file.strip_prefix(HEAD).unwrap_or(&[]);
    std::iter::from_fn(|| one(&mut rest)).collect()
}

fn one(rest: &mut &[u8]) -> Option<(TrayIcon, Pixels)> {
    let mut long = || Some(u32::from_le_bytes(*rest.split_off(..4)?.first_chunk()?));
    let [hwnd, uid, pid, callback, version, hidden] = [long()?, long()?, long()?, long()?, long()?, long()?];
    let (w, h, n) = (long()?, long()?, long()?);
    let guid = u128::from_le_bytes(*rest.split_off(..16)?.first_chunk()?);
    let tip = String::from_utf8_lossy(rest.split_off(..n as usize)?).into_owned();
    if w > MOST_PX || h > MOST_PX {
        return None;
    }
    let px = rest.split_off(..(w * h * 4) as usize)?.to_vec();
    let icon = TrayIcon { id: 0, hwnd, uid, guid: (guid != 0).then_some(guid), pid, callback, version, hidden: hidden != 0, tip };
    Some((icon, (w as i32, h as i32, px)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_come_back_from_the_file_and_damage_does_no_harm() {
        let icon = |uid, guid, tip: &str| TrayIcon {
            id: 9, hwnd: 40, uid, guid, pid: 7, callback: 1025, version: 4, hidden: uid == 2, tip: tip.into(),
        };
        let file = encode(&[(icon(1, None, "Müsik"), (2, 1, vec![5; 8])), (icon(2, Some(3), ""), (1, 1, vec![6; 4]))]);
        let back = decode(&file);
        assert_eq!(back.len(), 2);
        let (a, b) = (&back[0], &back[1]);
        assert_eq!((a.0.hwnd, a.0.uid, a.0.pid, a.0.callback, a.0.version, a.0.hidden), (40, 1, 7, 1025, 4, false));
        assert_eq!((a.0.tip.as_str(), a.0.guid, &a.1), ("Müsik", None, &(2, 1, vec![5; 8])));
        assert_eq!((b.0.hidden, b.0.guid, &b.1), (true, Some(3), &(1, 1, vec![6; 4])));
        (0..file.len()).for_each(|n| assert!(decode(&file[..n]).len() < 2));
        assert!(decode(&[0xFF; 90]).is_empty() && decode(&[HEAD, &[0xFF; 90]].concat()).is_empty());
    }
}
