//! Weather, news, shares and results from the internet, and reading the answers.

use std::sync::atomic::Ordering;
use aether_core::few::SortFew;
use crate::widget_logic as wl;
use super::face_clock::unix_now;
use super::feeds::{FEED_DUE, Feed, Game, Quote, Weather, extra, tick_now};

/// `[widgets] city`; None until one is chosen, so nothing is sent anywhere by default. With `auto`: the place found last.
pub(super) fn weather_city() -> Option<aether_shell_core::places::Place> {
    aether_shell_core::places::resolve(&crate::prefs::ini_string("widgets", "city", "", 200))
}

pub(super) fn weather_auto() -> bool {
    crate::prefs::ini_string("widgets", "city", "", 200).trim().eq_ignore_ascii_case(aether_shell_core::places::AUTO)
}

pub(super) fn load_weather(auto: bool, city: Option<aether_shell_core::places::Place>) -> bool {
    // The PC may have moved since the last forecast. Only the found town's position goes to the weather service.
    let city = if auto { aether_shell_core::places::locate().map(|(p, _)| p).or(city) } else { city };
    let Some(city) = city else {
        let mut e = extra();
        let had = e.weather.take().is_some();
        e.weather_failed = false;
        return had;
    };
    let path = format!(
        "/v1/forecast?latitude={:.2}&longitude={:.2}&current=temperature_2m,weather_code,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=5",
        city.lat, city.lon
    );
    let new = crate::lyrics::https_get("api.open-meteo.com", &path).and_then(|t| parse_weather(&t, &city.name));
    let mut e = extra();
    match new {
        Some(w) => {
            let changed = e.weather.as_ref() != Some(&w) || e.weather_failed;
            e.weather = Some(w);
            e.weather_failed = false;
            changed
        }
        None => {
            // Offline: keep the last forecast of the same city and try again soon.
            FEED_DUE[Feed::Weather as usize].store(tick_now() + 3 * 60_000, Ordering::Relaxed);
            if e.weather.as_ref().is_some_and(|w| w.city != city.name) {
                e.weather = None;
            }
            !std::mem::replace(&mut e.weather_failed, true)
        }
    }
}

fn parse_weather(text: &str, city: &str) -> Option<Weather> {
    let j = aether_shell_core::links::agent_json::Json::parse(text).ok()?;
    let cur = j.get("current");
    let daily = j.get("daily");
    let col = |k: &str| daily.get(k).arr().to_vec();
    let (dates, codes, hi, lo) = (col("time"), col("weather_code"), col("temperature_2m_max"), col("temperature_2m_min"));
    let mut days = Vec::new();
    for i in 0..dates.len().min(codes.len()).min(hi.len()).min(lo.len()) {
        let d = dates[i].str()?;
        let mut p = d.split('-').map(|x| x.parse::<i32>().unwrap_or(0));
        let (y, m, dd) = (p.next()?, p.next()?, p.next()?);
        let wd = (wl::days_from_civil(y, m as u32, dd as u32) + 4).rem_euclid(7) as i32; // 1970-01-01 was a Thursday
        days.push((wd, codes[i].int()?, lo[i].num()?, hi[i].num()?));
    }
    Some(Weather {
        city: city.to_string(),
        temp: cur.get("temperature_2m").num()?,
        code: cur.get("weather_code").int()?,
        day: cur.get("is_day").int().unwrap_or(1) != 0,
        days,
    })
}

/// `[widgets] news`, `stocks`, `sports`; empty until chosen, so nothing is sent anywhere by default.
pub(super) fn online_source(f: Feed) -> String {
    crate::prefs::ini_string("widgets", f.widget(), "", 120).trim().to_ascii_lowercase()
}

pub(super) fn load_news(id: &str) -> bool {
    let Some(n) = wl::NEWS.iter().find(|n| n.0 == id) else { return extra().news.put("", Some(Vec::new()), Feed::News) };
    let got = crate::lyrics::https_get(n.2, n.3).map(|t| wl::rss(&t, 8)).filter(|l| !l.is_empty());
    extra().news.put(id, got, Feed::News)
}

pub(super) fn load_stocks(set: &str) -> bool {
    let mut list = Vec::new();
    let want = wl::stock_list(set);
    for (sym, name) in &want {
        let path = format!("/v8/finance/chart/{}?range=1d&interval=15m", wl::symbol_url(sym));
        match crate::lyrics::https_get("query1.finance.yahoo.com", &path).and_then(|t| parse_quote(&t, sym, name)) {
            Some(q) => list.push(q),
            // No connection: don't wait for every symbol in turn.
            None if list.is_empty() => break,
            None => {}
        }
    }
    let got = if want.is_empty() || !list.is_empty() { Some(list) } else { None };
    extra().stocks.put(set, got, Feed::Stocks)
}

fn parse_quote(text: &str, sym: &str, name: &str) -> Option<Quote> {
    let j = aether_shell_core::links::agent_json::Json::parse(text).ok()?;
    let r = j.get("chart").get("result").arr().first()?;
    let m = r.get("meta");
    let price = m.get("regularMarketPrice").num()?;
    let last = m.get("chartPreviousClose").num().or_else(|| m.get("previousClose").num()).filter(|p| *p != 0.0);
    let pct = match last {
        Some(p) => (price - p) / p * 100.0,
        None => m.get("regularMarketChangePercent").num().unwrap_or(0.0),
    };
    let quotes = r.get("indicators").get("quote").arr();
    let line = quotes.first().map(|q| q.get("close").arr().iter().filter_map(|v| v.num().map(|v| v as f32)).collect()).unwrap_or_default();
    Some(Quote { sym: sym.into(), name: name.into(), price, pct, line })
}

pub(super) fn load_sports(id: &str) -> bool {
    let Some(l) = wl::LEAGUES.iter().find(|l| l.0 == id) else { return extra().sports.put("", Some(Vec::new()), Feed::Sports) };
    let path = format!("/apis/site/v2/sports/{}/scoreboard", l.2);
    let got = crate::lyrics::https_get("site.api.espn.com", &path).and_then(|t| parse_games(&t, unix_now()));
    if got.as_ref().is_some_and(|g| g.iter().any(|g| g.state == 1)) {
        FEED_DUE[Feed::Sports as usize].store(tick_now() + 2 * 60_000, Ordering::Relaxed);
    }
    extra().sports.put(id, got, Feed::Sports)
}

/// Games being played first, then the next ones, then results. Results older than two weeks are left out.
fn parse_games(text: &str, now: i64) -> Option<Vec<Game>> {
    let j = aether_shell_core::links::agent_json::Json::parse(text).ok()?;
    if j.get("events").is_null() {
        return None;
    }
    let mut out = Vec::new();
    for e in j.get("events").arr() {
        let Some(comp) = e.get("competitions").arr().first() else { continue };
        let side = |which: &str| {
            let t = comp.get("competitors").arr().iter().find(|t| t.get("homeAway").str() == Some(which))?;
            let name = t.get("team").get("shortDisplayName").str().or_else(|| t.get("team").get("abbreviation").str())?;
            Some((name.to_string(), t.get("score").str().unwrap_or("").to_string()))
        };
        let (Some(home), Some(away)) = (side("home"), side("away")) else { continue };
        let st = e.get("status").get("type");
        let state = match st.get("state").str() {
            Some("pre") => 0,
            Some("in") => 1,
            _ => 2,
        };
        let at = e.get("date").str().and_then(wl::iso_date).unwrap_or(0);
        if state == 2 && now - at > 14 * 86_400 {
            continue;
        }
        out.push(Game { side: [home, away], at, state, note: st.get("shortDetail").str().unwrap_or("").to_string() });
    }
    out.sort_few_by_key(|g| match g.state {
        1 => (0, g.at),
        0 => (1, g.at),
        _ => (2, -g.at),
    });
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forecast_is_read() {
        // Shortened answer of api.open-meteo.com.
        let t = r#"{"current":{"time":"2026-12-23T09:15","interval":900,"temperature_2m":27.6,"weather_code":53,"is_day":1},
            "daily":{"time":["2026-12-23","2026-12-24"],"weather_code":[95,81],"temperature_2m_max":[29.7,30.0],"temperature_2m_min":[25.1,24.3]}}"#;
        let w = parse_weather(t, "Jakarta").unwrap();
        assert_eq!((w.temp, w.code, w.day), (27.6, 53, true));
        assert_eq!(w.days, [(3, 95, 25.1, 29.7), (4, 81, 24.3, 30.0)]);
        assert!(parse_weather("{\"error\":true}", "Jakarta").is_none());
        assert!(parse_weather("not json", "Jakarta").is_none());
    }

    #[test]
    fn quotes_and_games_are_read() {
        let q = parse_quote(
            r#"{"chart":{"result":[{"meta":{"regularMarketPrice":110.0,"chartPreviousClose":100.0},"indicators":{"quote":[{"close":[100.5,null,110]}]}}],"error":null}}"#,
            "BBCA.JK",
            "Bank Central Asia",
        )
        .unwrap();
        assert_eq!((q.price, q.pct.round(), q.line.len()), (110.0, 10.0, 2));
        assert!(parse_quote(r#"{"chart":{"result":null,"error":{"code":"Not Found"}}}"#, "X", "X").is_none());
        let game = |date: &str, state: &str, a: &str| {
            format!(
                r#"{{"date":"{date}","status":{{"type":{{"state":"{state}","shortDetail":"FT"}}}},"competitions":[{{"competitors":[{{"homeAway":"home","team":{{"shortDisplayName":"{a}"}},"score":"2"}},{{"homeAway":"away","team":{{"abbreviation":"XX"}},"score":"1"}}]}}]}}"#
            )
        };
        let text = format!(
            r#"{{"events":[{},{},{},{}]}}"#,
            game("2026-12-22T12:00Z", "post", "Done"),
            game("2026-12-24T12:00Z", "pre", "Next"),
            game("2026-12-23T12:00Z", "in", "Live"),
            game("2025-12-23T12:00Z", "post", "Ancient")
        );
        let now = wl::iso_date("2026-12-23T13:00Z").unwrap();
        let g = parse_games(&text, now).unwrap();
        assert_eq!(g.iter().map(|g| g.side[0].0.as_str()).collect::<Vec<_>>(), ["Live", "Next", "Done"]);
        assert_eq!(g[0].side[1], ("XX".into(), "1".into()));
        assert!(parse_games("{}", now).is_none());
    }
}
