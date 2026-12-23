// ============================================================================
// Widgets on the taskbar: processor and memory use, and the weather. They use the same data as the widgets on the
// desktop, so both together cost no more than one.
// ============================================================================

/// Repaint the part of the taskbar that holds this item.
fn bar_widget_repaint(ty: i32) {
    let pill = ITEMS.borrow().iter().take(NITEMS.get().max(0) as usize).find(|i| i.ty == ty).map(|i| i.pill);
    let h = pill.and_then(|p| PILLS.borrow().get(usize::try_from(p).ok()?).map(|p| p.h));
    if let Some(h) = h.filter(|h| !h.0.is_null()) {
        w12_invalidate(h, None, false);
    }
}

fn bar_weather() -> Option<Weather> {
    let city = weather_city()?;
    extra().weather.clone().filter(|w| w.city == city.name)
}

pub fn bar_widget_draw(ty: i32, x: f32, w: f32, h: f32) {
    let pal = *PALETTE.borrow();
    let _own = crate::lang::raw(); // numbers and short names
    if ty == IT_STAT {
        let (l, r, c) = (x + sf(8.0), x + w - sf(8.0), (h / 2.0).round());
        for (name, v, top) in [("CPU", CPU.get(), c - sf(14.0)), ("RAM", RAM.get(), c)] {
            let hot = v >= 90.0;
            text(name, TF_XS.borrow().as_ref(), l, top, r, top + sf(14.0), pal.sub, 1.0);
            let t = if v < 0.0 { "\u{2013}".to_string() } else { format!("{v:.0}%") };
            let tw = measure_text(&t, TF_XS.borrow().as_ref());
            text(&t, TF_XS.borrow().as_ref(), r - tw - 1.0, top, r + sf(2.0), top + sf(14.0), if hot { col(ORANGE) } else { pal.text }, 1.0);
        }
        return;
    }
    let ic = tray_w();
    match bar_weather() {
        Some(d) => {
            sky_icon(x + ic / 2.0 + sf(2.0), h / 2.0, sf(9.0), wl::sky(d.code), d.day);
            text(&format!("{:.0}\u{B0}", d.temp), TF_TRAY.borrow().as_ref(), x + ic + sf(4.0), 0.0, x + w, h, pal.text, 1.0);
        }
        None => {
            feed_want(Feed::Weather);
            sky_icon(x + ic / 2.0 + sf(2.0), h / 2.0, sf(9.0), wl::Sky::PartlyCloudy, true);
        }
    }
}

pub fn bar_widget_tip(ty: i32) -> String {
    if ty == IT_STAT {
        return format!("Processor {:.0}%, memory {:.0}%. Click for Task Manager", CPU.get().max(0.0), RAM.get().max(0.0));
    }
    match bar_weather() {
        Some(w) => format!("{}: {:.0}\u{B0}, {}", w.city, w.temp, crate::lang::tr(wl::sky_text(w.code))),
        None if weather_city().is_none() && !weather_auto() => "Choose your city".into(),
        None => "Getting the forecast\u{2026}".into(),
    }
}

pub fn bar_weather_click() {
    if weather_city().is_none() && !weather_auto() {
        open_aether_settings(Some("--page=widgets"));
    } else {
        feed_refresh(Feed::Weather);
    }
}
