//! Widgets and the calendar.

use crate::aether_settings::model::kinds::{act, Act, Item, item, Kind, Page, t};

/// News, markets and sports stay off until something is chosen.
const NEWS_OPTS: [(&str, &str); crate::widget_logic::NEWS.len() + 1] = {
    let mut out = [("", "Off"); crate::widget_logic::NEWS.len() + 1];
    let mut i = 0;
    while i < crate::widget_logic::NEWS.len() {
        out[i + 1] = (crate::widget_logic::NEWS[i].0, crate::widget_logic::NEWS[i].1);
        i += 1;
    }
    out
};

const MARKET_OPTS: [(&str, &str); crate::widget_logic::MARKETS.len() + 1] = {
    let mut out = [("", "Off"); crate::widget_logic::MARKETS.len() + 1];
    let mut i = 0;
    while i < crate::widget_logic::MARKETS.len() {
        out[i + 1] = (crate::widget_logic::MARKETS[i].0, crate::widget_logic::MARKETS[i].1);
        i += 1;
    }
    out
};

const LEAGUE_OPTS: [(&str, &str); crate::widget_logic::LEAGUES.len() + 1] = {
    let mut out = [("", "Off"); crate::widget_logic::LEAGUES.len() + 1];
    let mut i = 0;
    while i < crate::widget_logic::LEAGUES.len() {
        out[i + 1] = (crate::widget_logic::LEAGUES[i].0, crate::widget_logic::LEAGUES[i].1);
        i += 1;
    }
    out
};

const WG_GRID_OPTS: &[(&str, &str)] = &[("8", "Fine (8 px)"), ("16", "Normal (16 px)"), ("24", "Wide (24 px)"), ("32", "Extra wide (32 px)")];

/// Counts only while widgets are on.
pub(crate) fn widget(i: Item) -> Item {
    i.req("shell", "widgets", "1", "1")
}

pub(crate) fn page_widgets() -> Page {
    Page {
        id: "widgets",
        icon: '\u{E80A}',
        tint: (245, 158, 11),
        section: 1,
        title: "Widgets",
        subtitle: "Clock, calendar, system monitor, and more on the desktop",
        items: vec![
            t("shell", "widgets", "Desktop widgets", "Right-click the desktop to add more", true).i('\u{E80A}').g("General"),
            act(Act::ToggleWinWidgets, "Windows built-in widgets", "Turn Windows' own Widgets panel off or back on for all accounts on this PC").i('\u{E713}').g("General"),
            widget(act(Act::EditDesktopWidgets, "Add and arrange widgets", "Choose from 42 widgets, move and resize them on the desktop")).i('\u{E70F}').g("General"),
            widget(t("shell", "desklayer", "Keep behind windows", "Widgets never cover your apps", true)).i('\u{E81E}').g("General"),
            widget(t("widgets", "snap", "Snap to grid", "Line widgets up while you move them", true)).i('\u{E80A}').g("General"),
            item("widgets", "grid", "Grid size", "Space between snap points", Kind::Choice { def: "16", opts: WG_GRID_OPTS })
                .i('\u{E744}')
                .g("General")
                .req("widgets", "snap", "1", "1"),
            widget(item("widgets", "city", "Weather city", "The city's position is sent to Open-Meteo to get the forecast", Kind::Place { def: "", off: true }))
                .i('\u{E753}')
                .g("Weather & clocks"),
            widget(item("widgets", "clock1", "World clock 1", "First clock in the World Clocks widget", Kind::Place { def: "jakarta", off: false })).i('\u{E909}').g("Weather & clocks"),
            widget(item("widgets", "clock2", "World clock 2", "Second clock", Kind::Place { def: "london", off: false })).i('\u{E909}').g("Weather & clocks"),
            widget(item("widgets", "clock3", "World clock 3", "Third clock", Kind::Place { def: "newyork", off: false })).i('\u{E909}').g("Weather & clocks"),
            widget(item("widgets", "clock4", "World clock 4", "Fourth clock", Kind::Place { def: "tokyo", off: false })).i('\u{E909}').g("Weather & clocks"),
            widget(item("widgets", "news", "News source", "Headlines are fetched from this website", Kind::Choice { def: "", opts: &NEWS_OPTS })).i('\u{E900}').g("News, markets & sports"),
            widget(item("widgets", "stocks", "Markets", "Prices come from Yahoo Finance and can be delayed", Kind::Choice { def: "", opts: &MARKET_OPTS })).i('\u{E9D2}').g("News, markets & sports"),
            widget(item("widgets", "sports", "Sports", "Scores come from ESPN", Kind::Choice { def: "", opts: &LEAGUE_OPTS })).i('\u{E805}').g("News, markets & sports"),
            widget(act(Act::ChoosePhotoFolder, "Photo folder", "Pictures shown by the Photos widget")).i('\u{E8B9}').g("Photos"),
            widget(act(Act::ApplyWidgetPreset("productivity"), "Productivity", "Clock, calendar, upcoming events, and notes")).i('\u{E787}').g("Ready-made layouts"),
            widget(act(Act::ApplyWidgetPreset("power"), "Power user", "System monitor, clock, events, quick launch, and battery"))
                .i('\u{E9D9}')
                .g("Ready-made layouts"),
            widget(act(Act::ApplyWidgetPreset("reset"), "Default", "Go back to the original layout and style")).i('\u{E72C}').g("Ready-made layouts"),
            widget(act(Act::OpenWidgetsIni, "Edit the widgets file", "Exact positions, corners, and colors in widgets.ini")).i('\u{E943}').g("Advanced"),
        ],
    }
}

pub(crate) fn page_calendar() -> Page {
    Page {
        id: "calendar",
        icon: '\u{E787}',
        tint: (239, 85, 82),
        section: 1,
        title: "Calendar",
        subtitle: "Show your events on the taskbar calendar and in the notch",
        items: vec![
            act(Act::LaunchTarget("aethercalendar.exe"), "Aether Calendar", "Events, tasks, and reminders on this PC").i('\u{E787}').g("Events"),
            // Deferred to a future release (Google/Microsoft OAuth verification):
            // act(Act::CalSignInGoogle, "Google Calendar", "Sign in with your browser").i('\u{E77B}').g("Accounts"),
            // act(Act::CalSignInMicrosoft, "Outlook and Microsoft 365", "Sign in with your browser").i('\u{E715}').g("Accounts"),
            act(Act::OpenCalendarFeeds, "Other calendars", "Add iCloud, Nextcloud, or any .ics link").i('\u{E71B}').g("Accounts"),
            // act(Act::CalSignOut, "Sign out", "Remove saved Google and Microsoft sign-ins from this PC").i('\u{F3B1}').g("Accounts"),
            t("calendar", "notchalerts", "Meeting reminders", "A card 10 minutes before an event and when it begins, with Snooze and Done", true).i('\u{EA8F}').g("Events"),
            act(Act::SyncCalendars, "Sync now", "Get the latest events from all calendars").i('\u{E895}').g("Events"),
            // act(Act::OpenCalendarOAuth, "Sign-in app IDs", "Use your own Google or Microsoft client ID").i('\u{E8D7}').g("Advanced"),
        ],
    }
}
