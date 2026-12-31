//! Looking after the shell (`takeover/watch.rs`, `takeover/restart.rs`): when it counts as frozen, when the programs of the
//! sign-in are started, and what happens when the shell has ended.

use aether_shell_core::takeover::restart::*;
use aether_shell_core::takeover::watch::*;

/// Looks until the shell is ended, at most `n` times; returns the time that took.
fn until_ended(w: &mut Watch, seen: Seen, n: u32, mut up: u64) -> Option<u64> {
    let from = up;
    for _ in 0..n {
        let gap = u64::from(w.wait_ms() + if seen == Seen::Silent { ASK_MS } else { 0 });
        up += gap;
        if w.look(seen, gap, 0, up) {
            return Some(up - from);
        }
    }
    None
}

#[test]
fn a_frozen_shell_is_ended_within_15_seconds() {
    let mut w = Watch::default();
    assert!(!w.look(Seen::Answers, 4_000, 0, 60_000));
    let took = until_ended(&mut w, Seen::Silent, 50, 60_000).expect("it is ended");
    assert!((10_000..=15_000).contains(&took), "{took}");
}

#[test]
fn a_pause_is_not_a_freeze() {
    let mut w = Watch::default();
    for i in 0..200u64 {
        // Every third answer is missing: slow, but alive.
        let seen = if i % 3 == 0 { Seen::Silent } else { Seen::Answers };
        assert!(!w.look(seen, 3_000, 0, i * 3_000));
    }
}

#[test]
fn nothing_is_counted_after_sleep() {
    let mut w = Watch::default();
    assert!(!w.look(Seen::Answers, 4_000, 0, 100_000));
    assert!(!w.look(Seen::Silent, 3_600_000, 3_590_000, 3_700_000));
    let took = until_ended(&mut w, Seen::Silent, 50, 3_700_000).expect("a real freeze is still found");
    assert!(took >= AFTER_SLEEP_MS, "{took}");
}

#[test]
fn a_busy_pc_is_not_a_frozen_shell() {
    let mut w = Watch::default();
    for i in 1..50u64 {
        assert!(!w.look(Seen::Silent, 20_000, 0, i * 20_000));
    }
}

#[test]
fn a_shell_that_is_closing_is_left_alone() {
    let mut w = Watch::default();
    assert!(!w.look(Seen::Answers, 4_000, 0, 5_000));
    assert_eq!(until_ended(&mut w, Seen::Missing, 100, 5_000), None);
}

#[test]
fn a_shell_that_never_gets_ready_is_ended() {
    let took = until_ended(&mut Watch::default(), Seen::Missing, 100, 0).expect("it is ended");
    assert!((START_MS..START_MS + 5_000).contains(&took), "{took}");
}

fn seen(at: &[(u32, u64)], now: u64) -> Vec<(u32, u64)> {
    at.iter().filter(|e| e.1 <= now).map(|e| (e.0, now - e.1)).collect()
}

#[test]
fn startup_programs_of_a_real_sign_in() {
    // 2026-12-24, 03:00: times in ms from the first list.
    let at = [
        (9705, 0), (9707, 0), (9708, 455), (9706, 455), (9705, 455), (9707, 456), (9708, 4_695), (9707, 4_695), (9708, 8_118),
        (9707, 8_118), (9708, 8_528), (9707, 8_528), (9708, 9_683), (OWN, 9_683), (9707, 9_685), (9708, 10_725), (9706, 10_725),
        (9705, 10_842), (9706, 10_842), (9705, 10_851), (9707, 10_855), (9708, 12_200), (9706, 12_201),
    ];
    // The last program was done at 12.2 s.
    let ready = (0..60_000).step_by(250).find(|t| startup(&seen(&at, *t), 3_000) == Startup::Done).unwrap();
    assert!((15_201..15_700).contains(&ready), "{ready}");
    assert_eq!(startup(&[], 3_000), Startup::Unclear);
}

#[test]
fn a_slow_program_is_never_lost() {
    // A slow PC: OneDrive took 19 s to start, and the rest of the list, with our own entry, came after it.
    let at = [(9705, 0), (9708, 26_000), (9708, 27_000), (9706, 27_000), (9705, 27_000), (9707, 27_000), (9708, 46_000), (9707, 46_100), (9708, 47_000), (OWN, 47_000), (9706, 47_100)];
    for t in (27_000..47_100).step_by(500) {
        // Also when the log that was read begins later.
        for cut in [0, 20_000, 26_500] {
            let l: Vec<_> = at.iter().filter(|e| e.1 >= cut).copied().collect();
            assert_eq!(startup(&seen(&l, t), 3_000), Startup::Open, "at {t}, cut at {cut}");
        }
    }
    assert_eq!(startup(&seen(&at, 51_000), 3_000), Startup::Done);
}

#[test]
fn explorers_own_step_counts_as_well() {
    // 2026-12-24 on the user's PC: the step ended at 20.4 s, one more list came right after it.
    let at = [(STEP, 0), (9705, 9_527), (9707, 9_600), (9708, 20_000), (9706, 20_252), (STEP_END, 20_369), (9705, 20_378), (9707, 20_382), (9708, 21_727), (9706, 21_728)];
    for t in (0..24_700).step_by(300) {
        assert_ne!(startup(&seen(&at, t), 3_000), Startup::Done, "at {t}");
    }
    assert_eq!(startup(&seen(&at, 24_800), 3_000), Startup::Done);
}

#[test]
fn without_our_own_entry_more_may_come() {
    assert_eq!(startup(&[(9705, 40_000), (9707, 40_000), (9708, 30_000), (9706, 30_000)], 3_000), Startup::Unclear);
}

#[test]
fn the_log_of_windows_can_be_read() {
    // Whatever it holds: reading it must work without administrator rights.
    let all = startup_log(3_000, 30 * 24 * 3_600_000).expect("the log can be read");
    assert!(all.iter().all(|e| matches!(e.0, OWN | STEP | STEP_END) || (9705..=9708).contains(&e.0)));
}

#[test]
fn a_window_that_hangs_does_not_answer() {
    use windows::core::w;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let (tell, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // SAFETY: a message-only window of a class Windows has, used by this thread alone.
        let h = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.unwrap();
        tell.send(h.0 as isize).unwrap();
        let from = std::time::Instant::now();
        let mut m = MSG::default();
        while from.elapsed().as_millis() < 1_500 {
            // SAFETY: `m` lives for the calls.
            unsafe {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        std::thread::sleep(std::time::Duration::from_secs(20)); // frozen
    });
    let h = HWND(hear.recv().unwrap() as *mut _);
    assert!(answers(h));
    std::thread::sleep(std::time::Duration::from_millis(1_700));
    let from = std::time::Instant::now();
    assert!(!answers(h));
    assert!(from.elapsed().as_millis() < u128::from(ASK_MS) + 1_000);
}

#[test]
fn a_shell_that_was_closed_makes_room_for_windows() {
    let closed = Ended { ran_ms: 60_000, ..Default::default() };
    assert_eq!(closed.next(), Next::Closed);
    assert_eq!(Ended { ran_ms: 3_000, ..closed }.next(), Next::Failed, "nobody closes it that soon");
    assert_eq!(Ended { code: 0xC000_0005, ..closed }.next(), Next::Failed);
    assert_eq!(Ended { turned_off: true, ran_ms: 1_000, ..closed }.next(), Next::TurnedOff);
    assert_eq!(Ended { for_one_app: true, ..closed }.next(), Next::ForOneApp);
}

#[test]
fn an_update_never_brings_explorer() {
    let ended = Ended { updating: true, ran_ms: 60_000, ..Default::default() };
    assert_eq!(ended.next(), Next::Again);
    assert_eq!(Ended { updating: false, another: true, ..ended }.next(), Next::Again);
    assert_eq!(Ended { new_version: true, ..ended }.next(), Next::NewVersion);
    // A new version that was asked to end but crashed is a crash.
    assert_eq!(Ended { new_version: true, code: 1, ..ended }.next(), Next::Failed);
}

#[test]
fn who_asks_for_windows_gets_it() {
    for code in [0, 1, 0xAE00_0001] {
        let all = Ended { code, go_back: true, new_version: true, turned_off: true, updating: true, another: true, for_one_app: true, ran_ms: 0 };
        assert_eq!(all.next(), Next::Again, "the loop begins with it");
    }
}

#[test]
fn explorer_comes_back_after_the_fourth_failure() {
    let mut r = Restarts::new(0);
    assert_eq!(r.failed(5_000), Try::After(50));
    assert_eq!(r.failed(10_000), Try::WithoutAddons(1_500));
    assert_eq!(r.failed(15_000), Try::After(1_500));
    assert_eq!(r.failed(20_000), Try::GiveUp);
}

#[test]
fn a_failure_now_and_then_is_forgiven() {
    let mut r = Restarts::new(0);
    for i in 1..50u64 {
        assert_eq!(r.failed(i * 130_000), Try::After(50));
    }
}

#[test]
fn the_sign_in_waits_for_open_programs_but_not_for_ever() {
    for early in [false, true] {
        let p = Patience::new(early);
        assert_eq!(p.look(Some(Startup::Done), 0), Wait::Started);
        assert_eq!(p.look(Some(Startup::Open), 100_000), Wait::On);
        assert_eq!(p.look(Some(Startup::Open), 900_000), Wait::ExplorerStays);
        assert_eq!(p.look(None, 10_000), Wait::On);
        assert_eq!(p.look(None, 240_000), Wait::Enough);
        assert_eq!(p.look(Some(Startup::Unclear), 240_000), Wait::Enough);
    }
}

#[test]
fn explorer_for_one_app_leaves_20_seconds_after_it() {
    let mut a = OneApp::default();
    assert!(!a.over(false, 2_000, 30_000), "the app may still come");
    assert!(!a.over(true, 2_000, 58_000));
    for i in 1..10u64 {
        assert!(!a.over(false, 2_000, 58_000 + i * 2_000));
    }
    assert!(a.over(false, 2_000, 78_000));
    assert!(a.seen());
    let mut never = OneApp::default();
    assert!(!never.over(false, 2_000, 58_000));
    assert!(never.over(false, 2_000, 60_000));
    assert!(!never.seen());
}
