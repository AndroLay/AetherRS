//! Made-up updates in every state, to look at the page.

use crate::updates::kinds::{AppUpdate, Phase, Step, WinUpdate, Work};

use crate::updates::windows_update;
use crate::updates::state::with;
use crate::updates::texts::speed_text;

/// Made-up updates in every state, to look at the page (debug builds: `aethersettings.exe --page=updates --demo-updates`).
pub fn demo() {
    let w = |part: u16, size: u64| Step::Working(Work { text: speed_text(part, size, 8.5e6), part: Some(part), can_pause: true });
    let app = |id: &str, from: &str, to: &str| AppUpdate { id: id.into(), name: id.into(), from: from.into(), to: to.into(), store: false, scope: String::new() };
    let win = |t: &str| WinUpdate { title: t.into(), ..Default::default() };
    with(|s| {
        (s.apps, s.win) = (Phase::Known, Phase::Known);
        s.win_list = vec![win("Security Intelligence Update (KB2267602)"), win("2026-12 Cumulative Update for Windows 11 (KB5079999)"), win("2026-12 .NET Framework Update (KB5078888)")];
        s.win_step = Some(Work { text: "Downloading (2 of 3)".into(), part: Some(windows_update::overall(1, 3, false, 430)), can_pause: true });
        s.win_steps = vec![(s.win_list[0].title.clone(), Step::Done { restart: false }), (s.win_list[1].title.clone(), w(430, 612 << 20))];
        s.app_list = vec![app("Example Browser", "131.0", "132.0"), app("Example Editor", "1.95", "1.96"), app("Example Player", "3.0.20", "3.0.21"), app("Example Tool", "7.4", "7.5")];
        s.steps = vec![
            ("Example Browser".into(), Step::Done { restart: false }),
            ("Example Editor".into(), w(640, 98 << 20)),
            ("Example Player".into(), Step::Paused(Some(250))),
        ];
    });
}
