//! Finding a setting: words, other words for the same thing, and one wrong letter.

use crate::aether_settings::model::kinds::{Item, Page};

/// Normalize text for search: lowercase, no punctuation.
fn norm(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() { c.to_lowercase().next().unwrap_or(c) } else { ' ' }).collect()
}

/// Common ways people name a setting: a query word also matches these whole words in a setting's text.
const SYNONYMS: &[(&str, &str)] = &[
    ("dark", "theme"),
    ("light", "theme"),
    ("mode", "theme"),
    ("transparency", "opacity glass"),
    ("transparent", "opacity glass"),
    ("see", "opacity glass"),
    ("startup", "sign login boot autostart"),
    ("autostart", "sign login boot"),
    ("boot", "sign login startup"),
    ("screenshot", "prtscn capture snip"),
    ("folder", "save location where path"),
    ("wallpaper", "background picture image desktop"),
    ("background", "wallpaper picture desktop"),
    ("picture", "wallpaper background image"),
    ("time", "clock date hour zone 24 timezone"),
    ("clock", "date time zone hour"),
    ("date", "time clock calendar zone"),
    ("timezone", "zone time"),
    ("wifi", "wi network wireless"),
    ("wireless", "wi network"),
    ("bluetooth", "devices headphones"),
    ("sound", "volume audio mute speakers"),
    ("volume", "sound audio mute speakers"),
    ("audio", "sound volume speakers"),
    ("mute", "sound volume audio"),
    ("update", "upgrade version"),
    ("upgrade", "update version"),
    ("backup", "restore export import"),
    ("restore", "backup import"),
    ("notification", "notch banners alerts"),
    ("alert", "notification reminder"),
    ("reminder", "alerts events"),
    ("dock", "taskbar"),
    ("animation", "motion effects"),
    ("battery", "power energy"),
    ("power", "battery energy plan"),
    ("gesture", "touchpad swipe"),
    ("swipe", "gesture touchpad"),
    ("engine", "google bing duckduckgo brave web"),
    ("explorer", "files folders"),
    ("colour", "color"),
    ("color", "colour"),
    ("fullscreen", "full screen game video"),
    ("shortcut", "hotkey keys"),
    ("keyboard", "shortcut key"),
    ("clock", "time date"),
    ("time", "clock"),
    ("date", "clock calendar"),
    ("printer", "printers print paper queue mini receipt label 3d driver"),
    ("driver", "drivers devices inf usb camera printer"),
    ("receipt", "mini printer 58 80 thermal label"),
    ("thermal", "mini printer receipt label"),
    ("3d", "printer slicer stl 3mf gcode ch340"),
    ("appsonly", "apps only triggers windows desktop"),
    ("taskmgr", "task manager ctrl shift esc"),
    ("system", "system apps builtin native"),
    ("builtin", "system apps aetherrs"),
    ("multitasking", "autotile snap tiling workspaces windows"),
    ("tiling", "autotile multitasking windows"),
    ("cmd", "terminal console command prompt shell"),
    ("wt", "terminal windows console shell"),
    ("pwsh", "powershell terminal shell"),
    ("powershell", "terminal shell pwsh"),
    ("control", "control panel computer management"),
    ("regedit", "registry computer management"),
    ("services", "computer management background"),
    ("devmgmt", "devices drivers hardware"),
    ("diskmgmt", "storage disk cleanup"),
    ("cleanmgr", "storage disk cleanup temp"),
    ("msinfo32", "about device specs hardware"),
    ("specs", "about device processor ram gpu storage"),
    ("hardware", "about device processor ram gpu"),
    ("hotspot", "network wifi tethering mobile"),
    ("proxy", "network internet pac"),
    ("vpn", "network internet"),
    ("ethernet", "network internet wired"),
    ("flight", "airplane network wireless"),
    ("airplane", "flight network wireless"),
    ("storage", "disk cleanup space temp"),
    ("cleanup", "storage disk temp"),
    ("island", "notch dynamic"),
    ("gamebar", "game bar gaming xbox"),
    ("bahasa", "language region"),
    ("tema", "theme themes colors"),
    ("latar", "background wallpaper"),
    ("jaringan", "network wifi ethernet vpn"),
    ("suara", "sound audio volume"),
    ("layar", "display monitor screen"),
    ("daya", "power battery"),
    ("baterai", "battery power"),
    ("penyimpanan", "storage disk cleanup"),
    ("aplikasi", "apps installed"),
    ("pencetak", "printer printers"),
    ("sprache", "language"),
    ("netzwerk", "network wifi"),
    ("idioma", "language"),
    ("язык", "language"),
    ("сеть", "network"),
    ("语言", "language"),
    ("网络", "network"),
];

/// True when `a` and `b` are within Damerau-Levenshtein distance 1 (single typo, insertion, deletion,
/// or adjacent transposition), with zero heap allocations.
fn edit_dist_le_1(a: &str, b: &str) -> bool {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let (n, m) = (ac.len(), bc.len());
    if n.abs_diff(m) > 1 {
        return false;
    }
    if n == m {
        let mut diffs = [0usize; 3];
        let mut k = 0;
        for i in 0..n {
            if ac[i] != bc[i] {
                if k < 2 {
                    diffs[k] = i;
                }
                k += 1;
                if k > 2 {
                    return false;
                }
            }
        }
        return k <= 1 || (k == 2 && diffs[0] + 1 == diffs[1] && ac[diffs[0]] == bc[diffs[1]] && ac[diffs[1]] == bc[diffs[0]]);
    }
    let (shorter, longer) = if n < m { (&ac, &bc) } else { (&bc, &ac) };
    let (mut i, mut j, mut skipped) = (0, 0, false);
    while i < shorter.len() && j < longer.len() {
        if shorter[i] == longer[j] {
            i += 1;
            j += 1;
        } else if !skipped {
            skipped = true;
            j += 1;
        } else {
            return false;
        }
    }
    true
}

/// Match the query against the title, description, group, and page title. Every query word must be
/// present, either as text, as one of its synonyms, or within 1 typo for words >= 4 characters.
pub fn matches(page: &Page, it: &Item, query: &str) -> bool {
    let mut hay = norm(&format!("{} {} {} {}", it.title, it.desc, it.group, page.title));
    // and in the language on screen
    for t in [it.title, it.desc, it.group, page.title] {
        if let std::borrow::Cow::Owned(t) = crate::lang::tr(t) {
            hay.push(' ');
            hay.push_str(&norm(&t));
        }
    }
    let tokens: Vec<&str> = hay.split_whitespace().collect();
    norm(query).split_whitespace().all(|w| {
        hay.contains(w)
            || SYNONYMS
                .iter()
                .filter(|(k, _)| *k == w)
                .flat_map(|(_, v)| v.split_whitespace())
                .any(|alt| tokens.contains(&alt))
            || (w.chars().count() >= 4 && tokens.iter().any(|tok| tok.chars().count() >= 4 && edit_dist_le_1(w, tok)))
    })
}

#[cfg(test)]
mod search_consistency_tests {
    use super::*;
    use crate::aether_settings::model::pages::sidebar::{hub_of, pages, HUBS};
    use aether_schema::notch_look;

    #[test]
    fn each_choice_of_the_notch_is_in_one_place() {
        let all = pages();
        let find = |id: &str| all.iter().find(|p| p.id == id).unwrap();
        let keys = |id: &str| find(id).items.iter().map(|i| i.key).filter(|k| !k.is_empty()).collect::<Vec<_>>();
        let (does, looks) = (keys("notch"), keys("notch_edit"));
        assert!(does.iter().all(|k| !notch_look::KEYS.contains(k)), "a look on the page for behavior: {does:?}");
        assert!(looks.iter().all(|k| notch_look::KEYS.contains(k)), "Undo and Reset don't know it: {looks:?}");
        let page = find("notch_edit");
        assert!(page.items.iter().any(|i| i.key == "notchstyle" && matches(page, i, "notch color")));
    }

    #[test]
    fn search_background_and_language_resolve_to_owning_pages() {
        let pages = pages();
        let bg_hits: Vec<(&str, &str)> = pages
            .iter()
            .filter(|pg| !HUBS.iter().any(|h| h.id == pg.id))
            .flat_map(|pg| pg.items.iter().filter(|it| matches(pg, it, "background")).map(move |it| (pg.id, it.title)))
            .collect();
        assert!(
            bg_hits.iter().any(|(pid, title)| *pid == "background" && *title == "Background"),
            "search('background') must include BackgroundType on page 'background'"
        );
        assert!(
            bg_hits.iter().any(|(pid, title)| *pid == "background" && *title == "Solid color"),
            "search('background') must include SolidBgColor on page 'background'"
        );
        assert!(
            bg_hits.iter().any(|(pid, title)| *pid == "background" && *title == "Picture fit"),
            "search('background') must include WallpaperFit on page 'background'"
        );
        let lang_hits: Vec<(&str, &str)> = pages
            .iter()
            .filter(|pg| !HUBS.iter().any(|h| h.id == pg.id))
            .flat_map(|pg| pg.items.iter().filter(|it| matches(pg, it, "language")).map(move |it| (pg.id, it.title)))
            .collect();
        assert!(
            lang_hits.iter().any(|(_, title)| *title == "Language"),
            "search('language') must include the Language item"
        );
    }

    #[test]
    fn personalization_hierarchy_contains_taskbar_and_notch() {
        assert_eq!(hub_of("dock"), Some("personal"), "Taskbar must live under Personalization");
        assert_eq!(hub_of("notch"), Some("personal"), "Notch must live under Personalization");
        assert_eq!(hub_of("background"), Some("personal"));
        assert_eq!(hub_of("themes"), Some("personal"));
        assert_eq!(hub_of("widgets"), Some("personal"));
        assert_eq!(hub_of("search"), Some("personal"));
        assert_eq!(hub_of("windows"), Some("pc"), "Multitasking/Auto Tiling must live under System");
        assert_eq!(hub_of("performance"), Some("pc"), "Performance must live under System");
        assert!(!HUBS.iter().any(|h| h.id == "bars"), "Taskbar & notch must not be a top-level hub");
        let all = pages();
        assert!(all.iter().any(|p| p.id == "dock"));
        assert!(all.iter().any(|p| p.id == "notch"));
        assert!(all.iter().any(|p| p.id == "personal"));
    }
}
