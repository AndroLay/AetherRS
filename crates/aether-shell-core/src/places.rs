//! Places for the weather and the world clocks: about 32,000 from GeoNames in `data\cities.txt` next to the programs.
//! Searching and finding the nearest one happen on this PC; the file is read only while it is needed.
//!
//! A chosen place is one line in the settings: `@name|latitude|longitude|time zone|region`. Older settings hold one
//! of the short names in `widget_logic::CITIES`. `auto` means: where the PC is.

use aether_core::few::SortFew;
use crate::widget_logic as wl;
use std::path::PathBuf;

pub const AUTO: &str = "auto";
/// Last place found for `auto`, under HKCU\Software\AetherRS.
const LAST: &str = "LastPlace";

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    /// "North Sulawesi, Indonesia"
    pub region: String,
    /// Windows time zone key.
    pub zone: String,
    pub lat: f32,
    pub lon: f32,
}

impl Place {
    pub fn to_setting(&self) -> String {
        format!("@{}|{:.2}|{:.2}|{}|{}", self.name, self.lat, self.lon, self.zone, self.region)
    }

    /// None for nothing, `auto` and anything unreadable.
    pub fn from_setting(s: &str) -> Option<Place> {
        let s = s.trim();
        let Some(rest) = s.strip_prefix('@') else {
            return wl::city(s).map(|c| Place { name: c.name.into(), region: String::new(), zone: c.zone.into(), lat: c.lat, lon: c.lon });
        };
        let mut p = rest.splitn(5, '|');
        let (name, lat, lon, zone, region) = (p.next()?, p.next()?.parse::<f32>().ok()?, p.next()?.parse::<f32>().ok()?, p.next()?, p.next().unwrap_or(""));
        let fine = !name.is_empty() && !zone.is_empty() && (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon);
        fine.then(|| Place { name: name.into(), region: region.into(), zone: zone.into(), lat, lon })
    }
}

pub fn file() -> PathBuf {
    crate::log::exe_dir().join("data").join("cities.txt")
}

struct City {
    /// Name and region in lower case without accents, for searching: "manado\tnorth sulawesi, indonesia".
    key: String,
    name: (u32, u32),
    region: u16,
    zone: u16,
    lat: f32,
    lon: f32,
}

pub struct Places {
    text: String,
    zones: Vec<String>,
    regions: Vec<String>,
    cities: Vec<City>,
}

fn fold(s: &str) -> String {
    aether_index::fold::fold(s).into_owned()
}

/// "North Sulawesi, Indonesia" is in "Indonesia".
fn in_country(region: &str, country: &str) -> bool {
    region.strip_suffix(country).is_some_and(|r| r.is_empty() || r.ends_with(", "))
}

impl Places {
    /// The largest places of a country.
    pub fn of_country(&self, country: &str, most: usize) -> Vec<Place> {
        self.cities.iter().filter(|c| in_country(&self.regions[c.region as usize], country)).take(most).map(|c| self.place(c)).collect()
    }

    pub fn load() -> Option<Places> {
        Places::parse(std::fs::read_to_string(file()).ok()?)
    }

    pub fn parse(text: String) -> Option<Places> {
        let (mut zones, mut regions, mut cities) = (Vec::new(), Vec::new(), Vec::new());
        let mut part = 0;
        let mut at = 0usize;
        for line in text.split_inclusive('\n') {
            let start = at;
            at += line.len();
            let l = line.trim_end();
            match l {
                "#zones" => part = 1,
                "#regions" => part = 2,
                "#cities" => part = 3,
                _ if part == 1 => zones.push(l.to_string()),
                _ if part == 2 => regions.push(l.to_string()),
                _ if part == 3 => {
                    let mut f = l.split('|');
                    let (Some(n), Some(r), Some(z), Some(la), Some(lo)) = (f.next(), f.next(), f.next(), f.next(), f.next()) else { continue };
                    let (Ok(r), Ok(z), Ok(lat), Ok(lon)) = (r.parse::<u16>(), z.parse::<u16>(), la.parse(), lo.parse()) else { continue };
                    let (Some(rn), true) = (regions.get(r as usize), (z as usize) < zones.len()) else { continue };
                    cities.push(City { key: format!("{}\t{}", fold(n), fold(rn)), name: (start as u32, n.len() as u32), region: r, zone: z, lat, lon });
                }
                _ => {}
            }
        }
        (!cities.is_empty()).then_some(Places { text, zones, regions, cities })
    }

    pub fn len(&self) -> usize {
        self.cities.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cities.is_empty()
    }

    fn place(&self, c: &City) -> Place {
        let (a, n) = (c.name.0 as usize, c.name.1 as usize);
        Place {
            name: self.text[a..a + n].to_string(),
            region: self.regions[c.region as usize].clone(),
            zone: self.zones[c.zone as usize].clone(),
            lat: c.lat,
            lon: c.lon,
        }
    }

    /// Every word must be in the name or the region ("paris texas"). Names that begin with the text come first, then
    /// words that do. Among equals: places in the country `home`, then larger ones.
    pub fn search(&self, text: &str, home: &str, most: usize) -> Vec<Place> {
        let q = fold(text.trim());
        let words: Vec<&str> = q.split([' ', ',']).filter(|w| !w.is_empty()).collect();
        let Some(first) = words.first() else { return Vec::new() };
        let away = |c: &City| home.is_empty() || !in_country(&self.regions[c.region as usize], home);
        let mut hits: Vec<(u8, bool, usize)> = Vec::new();
        for (i, c) in self.cities.iter().enumerate() {
            if !words.iter().all(|w| c.key.contains(w)) {
                continue;
            }
            let name = c.key.split('\t').next().unwrap_or("");
            let rank = if name == q {
                0
            } else if name.starts_with(&q) {
                1
            } else if name.starts_with(first) {
                2
            } else if name.split([' ', '-']).any(|w| w.starts_with(first)) {
                3
            } else if name.contains(first) {
                4
            } else {
                5
            };
            hits.push((rank, away(c), i));
        }
        hits.sort_few();
        hits.into_iter().take(most).map(|(_, _, i)| self.place(&self.cities[i])).collect()
    }

    /// The closest place, at most `km` away.
    pub fn nearest(&self, lat: f32, lon: f32, km: f32) -> Option<Place> {
        let k = lat.to_radians().cos();
        let far = |c: &City| {
            let mut dx = (c.lon - lon).abs();
            if dx > 180.0 {
                dx = 360.0 - dx;
            }
            ((dx * k).powi(2) + (c.lat - lat).powi(2)).sqrt() * 111.2
        };
        let best = self.cities.iter().min_by(|a, b| far(a).total_cmp(&far(b)))?;
        (far(best) <= km).then(|| self.place(best))
    }

    /// The largest place of a country in a time zone; without a country, of the zone.
    pub fn of_zone(&self, zone: &str, country: &str) -> Option<Place> {
        let z = self.zones.iter().position(|x| x == zone)? as u16;
        let own = |c: &&City| in_country(&self.regions[c.region as usize], country);
        let mut here = self.cities.iter().filter(|c| c.zone == z);
        here.clone().find(own).or_else(|| here.next()).map(|c| self.place(c))
    }
}

// ---------------------------------------------------------------- where the PC is

/// How `auto` got its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// Windows' location service.
    Position,
    /// Time zone and region of the PC.
    TimeZone,
}

/// The place last found for `auto`. Quick; for drawing.
pub fn last() -> Option<(Place, From)> {
    let s = crate::reg::get_string(crate::reg::OUR_KEY, LAST)?;
    let (how, rest) = s.split_at_checked(1)?;
    Some((Place::from_setting(rest)?, if how == "P" { From::Position } else { From::TimeZone }))
}

/// True when Windows Location privacy consent is explicitly denied for the user or PC.
pub fn location_consent_off() -> bool {
    const PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location";
    let cu = crate::reg::get_string(PATH, "Value");
    if cu.as_deref().is_some_and(|v| v.eq_ignore_ascii_case("Deny")) {
        return true;
    }
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let sub = crate::wide::to_wide_z(r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location");
    let val = crate::wide::to_wide_z("Value");
    let mut buf = [0u16; 32];
    let mut cb = (buf.len() * 2) as u32;
    // SAFETY: stack wide buffer with matching byte length.
    let ok = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            crate::wide::pcw(&sub),
            crate::wide::pcw(&val),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut cb),
        )
    }
    .is_ok();
    if ok {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        return String::from_utf16_lossy(&buf[..n]).eq_ignore_ascii_case("Deny");
    }
    false
}

/// Extract a truthful `name` (e.g. `"Tikala, Manado"`, `"Shibuya, Tokyo"`, or `"Manado"`) and `region`
/// from an OpenStreetMap Nominatim `reverse?format=jsonv2&addressdetails=1` response.
/// Never invents a subdistrict when the response has none.
pub fn parse_nominatim_place(body: &str) -> Option<(String, String)> {
    let j = aether_json::Json::parse(body).ok()?;
    let addr = j.get("address")?;
    let pick = |keys: &[&str]| -> Option<String> {
        for &k in keys {
            if let Some(s) = addr.get_str(k).map(str::trim).filter(|s| !s.is_empty()) {
                return Some(s.to_string());
            }
        }
        None
    };
    let sub = pick(&["suburb", "city_district", "district", "quarter", "neighbourhood", "borough", "village"]);
    let city = pick(&["city", "town", "municipality", "county", "state_district"]);
    let state = pick(&["state", "region", "province"]);
    let country = pick(&["country"]);

    let name = match (sub, city) {
        (Some(s), Some(c)) if !s.eq_ignore_ascii_case(&c) => format!("{s}, {c}"),
        (Some(s), _) => s,
        (None, Some(c)) => c,
        (None, None) => return None,
    };
    let region = match (state, country) {
        (Some(st), Some(co)) if !st.eq_ignore_ascii_case(&co) => format!("{st}, {co}"),
        (Some(st), _) => st,
        (None, Some(co)) => co,
        (None, None) => String::new(),
    };
    Some((name, region))
}

/// Lightweight one-shot HTTPS reverse geocode via WinHTTP (4 s timeout, <= 32 KiB).
/// Only called after Windows Location itself returned real coordinates.
fn reverse_geocode(lat: f32, lon: f32) -> Option<(String, String)> {
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    };
    struct H(*mut std::ffi::c_void);
    impl Drop for H {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: closes the WinHTTP handle owned by this guard.
                unsafe { let _ = WinHttpCloseHandle(self.0); }
            }
        }
    }
    let agent = crate::wide::to_wide_z("AetherRS/0.7 (+https://github.com/AndroLay/AetherRS)");
    let host = crate::wide::to_wide_z("nominatim.openstreetmap.org");
    let verb = crate::wide::to_wide_z("GET");
    let path = crate::wide::to_wide_z(&format!(
        "/reverse?format=jsonv2&lat={lat:.4}&lon={lon:.4}&zoom=14&addressdetails=1&accept-language=en"
    ));
    // SAFETY: valid wide strings and owned WinHTTP handles closed via RAII.
    unsafe {
        let ses = H(WinHttpOpen(crate::wide::pcw(&agent), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if ses.0.is_null() {
            return None;
        }
        let _ = WinHttpSetTimeouts(ses.0, 2500, 2500, 4000, 4000);
        let con = H(WinHttpConnect(ses.0, crate::wide::pcw(&host), 443, 0));
        if con.0.is_null() {
            return None;
        }
        let req = H(WinHttpOpenRequest(con.0, crate::wide::pcw(&verb), crate::wide::pcw(&path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE));
        if req.0.is_null() {
            return None;
        }
        if WinHttpSendRequest(req.0, None, None, 0, 0, 0).is_err() || WinHttpReceiveResponse(req.0, std::ptr::null_mut()).is_err() {
            return None;
        }
        let (mut status, mut sz) = (0u32, 4u32);
        if WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut sz,
            std::ptr::null_mut(),
        )
        .is_err()
            || status != 200
        {
            return None;
        }
        let mut out = Vec::new();
        loop {
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(req.0, &mut avail).is_err() || avail == 0 {
                break;
            }
            let take = (avail as usize).min(32 * 1024 - out.len());
            if take == 0 {
                break;
            }
            let start = out.len();
            out.resize(start + take, 0);
            let mut got = 0u32;
            if WinHttpReadData(req.0, out[start..].as_mut_ptr().cast(), take as u32, &mut got).is_err() || got == 0 {
                out.truncate(start);
                break;
            }
            out.truncate(start + got as usize);
        }
        let text = String::from_utf8(out).ok()?;
        parse_nominatim_place(&text)
    }
}

/// Look where the PC is and remember it. Takes up to some 15 seconds: not for a window's thread.
pub fn locate() -> Option<(Place, From)> {
    let all = Places::load()?;
    let cur_zone = zone();
    let found = position()
        .and_then(|(lat, lon)| {
            let base = all.nearest(lat, lon, 150.0);
            let tz = base.as_ref().map_or_else(|| cur_zone.clone(), |b| b.zone.clone());
            let place = if let Some((name, region)) = reverse_geocode(lat, lon) {
                let reg = if region.is_empty() {
                    base.as_ref().map_or_default(|b| b.region.clone())
                } else {
                    region
                };
                Place { name, region: reg, zone: tz, lat, lon }
            } else {
                base?
            };
            Some((place, From::Position))
        })
        // Windows doesn't say where we are (location is off, or no network): a position from before is still better
        // than a guess, as long as the clock agrees.
        .or_else(|| last().filter(|(p, how)| *how == From::Position && p.zone == cur_zone))
        .or_else(|| all.of_zone(&cur_zone, &country()).map(|p| (p, From::TimeZone)))?;
    let how = if found.1 == From::Position { "P" } else { "Z" };
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, LAST, &format!("{how}{}", found.0.to_setting()));
    Some(found)
}

fn zone() -> String {
    use windows::Win32::System::Time::{GetDynamicTimeZoneInformation, DYNAMIC_TIME_ZONE_INFORMATION};
    let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: output structure owned here.
    unsafe { GetDynamicTimeZoneInformation(&mut z) };
    let n = z.TimeZoneKeyName.iter().position(|&c| c == 0).unwrap_or(z.TimeZoneKeyName.len());
    String::from_utf16_lossy(&z.TimeZoneKeyName[..n])
}

/// English name of the region set in Windows ("Indonesia").
pub fn country() -> String {
    use windows::Win32::Globalization::{GetLocaleInfoEx, GetUserDefaultGeoName, LOCALE_SENGLISHCOUNTRYNAME};
    let mut geo = [0u16; 16];
    // SAFETY: buffers with their sizes.
    unsafe {
        if GetUserDefaultGeoName(&mut geo) <= 0 {
            return String::new();
        }
        // Any language with the country will do ("en-ID").
        let tag: Vec<u16> = "en-".encode_utf16().chain(geo.iter().copied().take_while(|&c| c != 0)).chain(Some(0)).collect();
        let mut name = [0u16; 128];
        let n = GetLocaleInfoEx(windows::core::PCWSTR(tag.as_ptr()), LOCALE_SENGLISHCOUNTRYNAME, Some(&mut name));
        String::from_utf16_lossy(&name[..(n.max(1) - 1) as usize])
    }
}

/// Latitude and longitude from Windows. None when location is off or nothing answers in time.
fn position() -> Option<(f32, f32)> {
    use windows::Devices::Geolocation::{Geolocator, PositionAccuracy};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    let (tx, rx) = aether_core::line::channel();
    // Its own thread: Windows may never answer.
    std::thread::Builder::new()
        .name("locate".into())
        .spawn(move || {
            // SAFETY: COM for this thread only.
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let ask = || -> windows::core::Result<(f32, f32)> {
                let g = Geolocator::new()?;
                g.SetDesiredAccuracy(PositionAccuracy::Default)?;
                let p = g.GetGeopositionAsync()?.get()?.Coordinate()?.Point()?.Position()?;
                Ok((p.Latitude as f32, p.Longitude as f32))
            };
            let _ = tx.send(ask());
            if com {
                // SAFETY: pairs with the call above.
                unsafe { CoUninitialize() };
            }
        })
        .ok()?;
    match rx.recv_timeout(std::time::Duration::from_secs(12)) {
        Ok(Ok(p)) => Some(p),
        Ok(Err(e)) => {
            crate::log::log(&format!("location: Windows gave no position (0x{:08X}); using the time zone", e.code().0));
            None
        }
        Err(_) => {
            crate::log::log("location: Windows did not answer; using the time zone");
            None
        }
    }
}

/// The place a setting stands for. `auto` gives the last one found, None while nothing was found yet.
pub fn resolve(setting: &str) -> Option<Place> {
    if setting.trim().eq_ignore_ascii_case(AUTO) { last().map(|(p, _)| p) } else { Place::from_setting(setting) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Places {
        let f = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/cities.txt");
        Places::parse(std::fs::read_to_string(f).unwrap()).unwrap()
    }

    #[test]
    fn finds_places_while_typing() {
        let p = all();
        assert!(p.len() > 30_000);
        let first = |q: &str| p.search(q, "", 5).first().map(|x| format!("{}, {}", x.name, x.region)).unwrap_or_default();
        assert_eq!(first("manado"), "Manado, North Sulawesi, Indonesia");
        assert_eq!(first("bitu"), "Bitung, North Sulawesi, Indonesia");
        assert_eq!(first("LONDON"), "London, England, United Kingdom");
        assert_eq!(first("paris texas"), "Paris, Texas, United States");
        assert_eq!(first("sao paulo"), first("s\u{e3}o paulo"));
        assert!(first("new yo").starts_with("New York City"));
        assert!(p.search("", "", 5).is_empty() && p.search("zzqqxx", "", 5).is_empty());
        assert_eq!(p.search("a", "", 8).len(), 8);
        assert_eq!(p.search("ma", "", 1)[0].name, "Madrid");
        assert!(p.search("ma", "Indonesia", 3).iter().all(|x| x.region.ends_with("Indonesia")));
        assert_eq!(p.search("madrid", "Indonesia", 1)[0].name, "Madrid", "an exact name wins");
        assert_eq!(p.of_country("Indonesia", 1)[0].name, "Jakarta");
    }

    #[test]
    fn finds_the_nearest_place_and_a_place_for_a_zone() {
        let p = all();
        assert_eq!(p.nearest(1.47, 124.84, 150.0).unwrap().name, "Manado");
        assert_eq!(p.nearest(-40.0, -130.0, 150.0), None, "the middle of the ocean");
        let far_east = p.nearest(-16.8, -179.95, 150.0).unwrap();
        assert!(far_east.region.contains("Fiji"), "{far_east:?}: across the date line");
        assert_eq!(p.of_zone("SE Asia Standard Time", "Indonesia").unwrap().name, "Jakarta");
        assert!(p.of_zone("Singapore Standard Time", "Indonesia").unwrap().region.ends_with("Indonesia"));
        assert_eq!(p.of_zone("Singapore Standard Time", "Nowhere").unwrap().zone, "Singapore Standard Time");
        assert_eq!(p.of_zone("No Such Time", ""), None);
    }

    #[test]
    fn settings_keep_a_place() {
        let m = all().search("manado", "", 1).remove(0);
        assert_eq!(Place::from_setting(&m.to_setting()), Some(m));
        assert_eq!(Place::from_setting("jakarta").unwrap().name, "Jakarta", "settings from before");
        for bad in ["", "auto", "@", "@X|1|2", "@X|99|2|Z|", "@X|a|2|Z|", "nowhere"] {
            assert_eq!(Place::from_setting(bad), None, "{bad}");
        }
    }

    #[test]
    fn this_pc_has_a_zone_and_a_country() {
        assert!(!zone().is_empty());
        let _ = country();
    }

    #[test]
    fn parses_nominatim_subdistrict_and_never_fabricates() {
        let tikala = r#"{"address":{"suburb":"Tikala","city":"Manado","state":"North Sulawesi","country":"Indonesia"}}"#;
        assert_eq!(
            parse_nominatim_place(tikala),
            Some(("Tikala, Manado".into(), "North Sulawesi, Indonesia".into()))
        );
        let tokyo = r#"{"address":{"city_district":"Shibuya","city":"Tokyo","country":"Japan"}}"#;
        assert_eq!(parse_nominatim_place(tokyo), Some(("Shibuya, Tokyo".into(), "Japan".into())));
        let city_only = r#"{"address":{"city":"Manado","state":"North Sulawesi","country":"Indonesia"}}"#;
        assert_eq!(
            parse_nominatim_place(city_only),
            Some(("Manado".into(), "North Sulawesi, Indonesia".into()))
        );
        let same_name = r#"{"address":{"suburb":"Singapore","city":"Singapore","country":"Singapore"}}"#;
        assert_eq!(parse_nominatim_place(same_name), Some(("Singapore".into(), "Singapore".into())));
        assert_eq!(parse_nominatim_place(r#"{"address":{}}"#), None);
    }
}
