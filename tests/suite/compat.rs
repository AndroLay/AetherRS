//! What other programs expect from the Windows taskbar and desktop (features/windows_compat) and the
//! texts and rules of Settings > Updates (src/updates). The `live_` tests use real Windows components.

use aether_rs::features::windows_compat::taskbar_api::*;
use aether_rs::features::windows_compat::store_watch::needs_explorer;
use aether_rs::updates;
use aether_rs::updates::apps;
use aether_rs::updates::kinds::{Phase, Step, Work};
use aether_rs::updates::state::State;

#[test]
fn progress_values_and_states() {
    assert_eq!(progress_fraction(0), 0.0);
    assert_eq!(progress_fraction(0xFFFF), 1.0);
    assert_eq!(progress_fraction(-5), 0.0);
    // Recorded from Windows for SetProgressValue(37, 100).
    assert!((progress_fraction(0x5EB7) - 0.37).abs() < 0.001);
    // A value without a state counts as normal progress; error and pause stay.
    assert_eq!(progress_after_value(TBPF_NONE), TBPF_NORMAL);
    assert_eq!(progress_after_value(TBPF_INDETERMINATE), TBPF_NORMAL);
    assert_eq!(progress_after_value(TBPF_ERROR), TBPF_ERROR);
    assert_eq!(progress_after_value(TBPF_PAUSED), TBPF_PAUSED);
}

#[test]
fn several_windows_of_one_app_share_a_bar() {
    assert_eq!(combine_progress([].into_iter()), None);
    assert_eq!(combine_progress([(TBPF_NONE, 0.4)].into_iter()), None);
    let all = [(TBPF_NORMAL, 0.9), (TBPF_ERROR, 0.2), (TBPF_PAUSED, 0.5)];
    assert_eq!(combine_progress(all.into_iter()), Some((TBPF_ERROR, 0.2)));
}

#[test]
fn balloon_ids_round_trip() {
    let b = BalloonFrom { hwnd: 0x37070C, pid: 4711, uid: 9, msg: 0x8001, version: 4 };
    assert_eq!(balloon_parse(&balloon_id(&b)), Some(b));
    for bad in ["", "Microsoft.WindowsStore_8wekyb3d8bbwe!App", "tray-balloon:1:2:3:4", "tray-balloon:1:2:3:4:5:6", "tray-balloon:a:2:3:4:5"] {
        assert_eq!(balloon_parse(bad), None, "{bad}");
    }
}

#[test]
fn balloon_callback_layout_depends_on_the_version() {
    let mut b = BalloonFrom { hwnd: 1, pid: 1, uid: 9, msg: 0x8001, version: 0 };
    assert_eq!(balloon_params(&b, 0x405), (9, 0x405));
    b.version = 4;
    let (_, l) = balloon_params(&b, 0x405);
    assert_eq!((l as u32 & 0xFFFF, l as u32 >> 16), (0x405, 9));
}

#[test]
fn only_real_apps_wake_explorer() {
    let settings = "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
    assert!(needs_explorer("SystemSettings.exe", settings, true));
    assert!(needs_explorer("WinStore.App.exe", "Microsoft.WindowsStore_8wekyb3d8bbwe!App", true));
    // Desktop programs in a package (Spotify, WhatsApp) open without Explorer.
    assert!(!needs_explorer("SpotifyLauncher.exe", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!SpotifyLauncher", false));
    assert!(!needs_explorer("RuntimeBroker.exe", "X!runtimebroker07f4358a809ac99a64a67c1", true));
    assert!(!needs_explorer("backgroundTaskHost.exe", settings, true));
    assert!(!needs_explorer("CastSrv.exe", "", true));
    assert!(!needs_explorer("SHELLHOST.EXE", settings, true));
}

#[test]
fn new_processes_are_looked_at_until_they_settle() {
    use aether_rs::features::windows_compat::store_watch::{asked_for, give_up, Young};
    use std::time::{Duration, Instant};
    let (t0, ms) = (Instant::now(), Duration::from_millis);
    let mut y = Young::settled(&[1, 2]);
    assert!(y.update(&[1, 2], t0).is_empty());
    // Windows may mark the process as an app only after the first look: it is looked at again.
    assert_eq!(y.update(&[1, 2, 7], t0), [7]);
    assert_eq!(y.update(&[1, 2, 7], t0 + ms(450)), [7]);
    assert_eq!(y.update(&[1, 2, 7, 8], t0 + ms(2_000)), [7, 8]);
    assert_eq!(y.update(&[1, 2, 7, 8], t0 + ms(2_600)), [8]);
    y.done(8);
    assert!(y.update(&[1, 2, 7, 8], t0 + ms(2_700)).is_empty());
    // A number that ended and is used again is a new process.
    assert!(y.update(&[1, 2], t0 + ms(3_000)).is_empty());
    assert_eq!(y.update(&[1, 2, 7], t0 + ms(3_400)), [7]);
    assert!(!give_up(0, false) && !give_up(1, false) && give_up(2, false) && !give_up(9, true));
    // Windows starts Settings by itself every 75 minutes: without a click nobody waits for it.
    let ms = |n| Some(std::time::Duration::from_millis(n));
    assert!(asked_for(ms(300), 0, false) && asked_for(ms(6_000), 0, false) && !asked_for(ms(20_000), 0, false) && !asked_for(None, 0, false));
    assert!(asked_for(ms(300), 3, false) && !asked_for(ms(6_000), 3, false), "one that came to nothing before has to be quicker");
    assert!(!asked_for(ms(300), 0, true), "not over a game");
}

fn app(id: &str, name: &str) -> updates::kinds::AppUpdate {
    updates::kinds::AppUpdate { id: id.into(), name: name.into(), from: "1.0".into(), to: "2.0".into(), store: false, scope: String::new() }
}

#[test]
fn store_ids() {
    assert!(apps::is_store_id("9NBLGGH4NNS1"));
    assert!(apps::is_store_id("XP89DCGQ3K6VLD"));
    assert!(!apps::is_store_id("Mozilla.Firefox"));
    assert!(!apps::is_store_id("VLC"));
}

#[test]
fn app_rows_follow_the_work() {
    let mut s = State { apps: Phase::Known, app_list: vec![app("A.A", "Alpha"), app("B.B", "Beta")], ..Default::default() };
    assert_eq!(updates::texts::apps_text(&s), "2 apps can be updated");
    assert_eq!(updates::texts::app_text(&s, &s.app_list[0]), "1.0 \u{2192} 2.0");
    s.set_step("A.A", Step::Working("Downloading, 40%".into()));
    assert!(s.busy());
    assert_eq!(s.open_ids(), ["B.B"]);
    assert_eq!(updates::texts::app_text(&s, &s.app_list[0]), "Downloading, 40%");
    s.set_step("A.A", Step::Done { restart: false });
    s.set_step("B.B", Step::Failed("The download failed.".into()));
    assert!(!s.busy());
    // A failed update can be tried again, a finished one is not offered again.
    assert_eq!(s.open_ids(), ["B.B"]);
    s.set_step("B.B", Step::Done { restart: true });
    assert_eq!(updates::texts::apps_text(&s), "Your apps are up to date");
}

#[test]
fn progress_lines() {
    let line = |state, download, size, install| apps::progress(state, download, size, install).text;
    assert_eq!(line(1, 0.426, 0, 0.0), "Downloading, 43%");
    assert_eq!(line(1, 0.426, 280 << 20, 0.0), "Downloading, 43% of 280 MB");
    assert_eq!(line(1, 0.5, 3 << 30, 0.0), "Downloading, 50% of 3.0 GB");
    assert_eq!(line(1, 7.0, 0, 0.0), "Downloading, 100%");
    assert_eq!(line(2, 1.0, 0, 0.0), "Installing…");
    // A download can wait, an installer cannot.
    assert!(apps::progress(1, 0.5, 0, 0.0).can_pause && !apps::progress(2, 1.0, 0, 0.5).can_pause);
}

fn loading(part: u16) -> Work {
    Work { text: updates::texts::download_text(part, 0), part: Some(part), can_pause: true }
}

#[test]
fn an_app_update_pauses_and_goes_on() {
    use updates::kinds::End;
    use updates::fetch::Stop;
    let wait = || Step::Working(Work { can_pause: true, ..Work::from("Waiting…") });
    let mut s = State { apps: Phase::Known, app_list: vec![app("A", "Alpha"), app("B", "Beta")], ..Default::default() };
    s.set_step("A", wait());
    s.set_step("B", wait());
    assert!(s.begin("A") && s.progress("A", loading(430)));
    // One that waits stops at once, the one in work when its download has stopped.
    s.stop("B", Stop::Pause);
    assert_eq!(s.step("B"), Some(&Step::Paused(None)));
    s.stop("A", Stop::Pause);
    assert!(s.wish("A") == Some(Stop::Pause) && s.busy() && !s.can_pause("A"));
    assert!(!s.progress("A", loading(440)), "a late report changes nothing");
    s.finish("A", &Ok(End::Stopped(Stop::Pause)));
    assert_eq!(updates::texts::app_text(&s, &s.app_list[0]), "Paused at 43%");
    // Its turn is over, and both can go on.
    assert!(!s.begin("B") && !s.busy() && s.overall().is_none());
    assert_eq!(s.open_ids(), ["A", "B"]);
    s.set_step("A", wait());
    assert!(s.begin("A") && s.wish("A").is_none());
    s.finish("A", &Ok(End::Done { restart: false }));
    assert!(!s.begin("A"), "a second request finds it done");
}

#[test]
fn an_app_update_is_cancelled() {
    use updates::kinds::End;
    use updates::fetch::Stop;
    let mut s = State { apps: Phase::Known, app_list: vec![app("A", "Alpha"), app("B", "Beta"), app("C", "Gamma")], ..Default::default() };
    for id in ["A", "B"] {
        s.set_step(id, Step::Working(Work { can_pause: true, ..Work::from("Waiting…") }));
    }
    assert!(s.begin("A") && s.progress("A", loading(430)) && s.can_cancel("A") && !s.can_cancel("C"));
    s.stop("B", Stop::Cancel);
    assert!(s.step("B").is_none(), "one that waits is gone at once");
    s.stop("A", Stop::Cancel);
    assert!(s.wish("A") == Some(Stop::Cancel) && s.busy() && !s.can_cancel("A"));
    s.finish("A", &Ok(End::Stopped(Stop::Cancel)));
    assert!(s.step("A").is_none() && s.wish("A").is_none() && s.active.is_empty() && !s.busy());
    assert_eq!(s.open_ids(), ["A", "B", "C"], "all can be updated another time");
    // A paused one can be given up, too.
    s.set_step("C", Step::Paused(Some(300)));
    assert!(s.can_cancel("C"));
    s.stop("C", Stop::Cancel);
    assert!(s.step("C").is_none());
}

#[test]
fn one_app_downloads_while_another_is_installed() {
    use updates::fetch::Stop;
    let mut s = State::default();
    for id in ["A", "B"] {
        s.set_step(id, Step::Working(Work { can_pause: true, ..Work::from("Waiting…") }));
    }
    assert!(s.begin("A") && s.progress("A", loading(999)) && s.waits("A"));
    assert!(s.begin("A") && s.progress("A", apps::progress(2, 1.0, 0, 0.3)));
    assert!(s.begin("B") && s.progress("B", loading(200)));
    s.stop("A", Stop::Cancel);
    s.stop("B", Stop::Pause);
    assert_eq!((s.wish("A"), s.wish("B")), (None, Some(Stop::Pause)), "each for itself, and an installer is not stopped");
    // Pause in the very moment the download was done.
    assert!(!s.waits("B"));
    assert!(matches!(s.step("B"), Some(Step::Paused(_))) && !s.begin("B"));
}

#[test]
fn a_download_shows_its_speed() {
    assert_eq!(updates::texts::speed_text(430, 187 << 20, 8.5 * 1_048_576.0), "Downloading, 43% of 187 MB at 8.5 MB/s");
    assert_eq!(updates::texts::speed_text(10, 3 << 30, 300.0 * 1024.0), "Downloading, 1% of 3.0 GB at 300 KB/s");
    assert_eq!(updates::texts::speed_text(430, 187 << 20, 0.0), "Downloading, 43% of 187 MB");
}

#[test]
fn a_pause_that_comes_too_late_does_no_harm() {
    use updates::fetch::Stop;
    let mut s = State::default();
    s.set_step("A", Step::Working(loading(990)));
    assert!(s.begin("A"));
    s.stop("A", Stop::Pause);
    let installing = apps::progress(2, 1.0, 0, 0.3);
    assert!(s.progress("A", installing.clone()) && s.wish("A").is_none());
    assert_eq!(s.step("A"), Some(&Step::Working(installing)));
    s.stop("A", Stop::Pause);
    assert!(s.wish("A").is_none(), "an installer is not stopped");
}

#[test]
fn reports_of_the_installing_copy_arrive_whole() {
    use updates::windows_update::{overall, Report};
    let all = Work { text: "Downloading (2 of 3)".into(), part: Some(433), can_pause: true };
    let plain = |w: Work| Step::Working(Work { can_pause: false, ..w });
    for step in [plain(loading(600)), Step::Paused(Some(600)), Step::Done { restart: true }, Step::Failed("No".into())] {
        let r = Report { all: all.clone(), one: Some(("2026-12 Update | KB5 (x64)".into(), step)) };
        assert_eq!(Report::read(&r.write()), r);
    }
    let r = Report { all: "Looking for updates…".into(), one: None };
    assert_eq!(Report::read(&r.write()), r);
    assert_eq!((overall(0, 2, false, 0), overall(0, 2, true, 0), overall(1, 2, false, 0), overall(1, 2, true, 1000)), (0, 250, 500, 1000));
}

#[test]
fn windows_update_lines() {
    let mut s = State::default();
    s.win = Phase::Known;
    assert_eq!(updates::texts::win_text(&s, false), "Windows is up to date");
    assert_eq!(updates::texts::win_text(&s, true), "Restart the PC to finish an update");
    s.win_step = Some("Downloading (1 of 2): KB1".into());
    assert_eq!(updates::texts::win_text(&s, true), "Downloading (1 of 2): KB1");
    let done = |done, failed, restart| updates::texts::installed_text(&Ok(updates::kinds::Installed { done, failed, restart, stopped: false }));
    assert_eq!(done(0, 0, false), "There was nothing to install");
    assert_eq!(done(2, 1, true), "2 updates installed. 1 update failed. Restart the PC to finish.");
    assert_eq!(done(0, 1, false), "1 update failed.");
}

#[test]
fn reminder_once_a_day() {
    let day = 24 * 3600;
    assert!(updates::reminder::reminder_due(10 * day, 0));
    assert!(!updates::reminder::reminder_due(10 * day, 10 * day - 60));
    assert!(updates::reminder::reminder_due(10 * day, 11 * day)); // the clock was set back
    assert!(updates::reminder::reminder_text(&[]).is_none());
    let list = [app("A", "Alpha"), app("B", "Beta"), app("C", "Gamma")];
    assert_eq!(updates::reminder::reminder_text(&list).unwrap().1, "Alpha, Beta and 1 more");
}

#[test]
fn power_menu_offers_updates_only_when_ready() {
    let texts = |u| aether_rs::features::start::power_entries(u).into_iter().map(|e| e.2).collect::<Vec<_>>();
    assert_eq!(texts(false), ["Sleep", "Restart", "Shut down"]);
    assert_eq!(texts(true), ["Sleep", "Update and restart", "Update and shut down", "Restart", "Shut down"]);
}

/// Windows' own `ITaskbarList3` against our taskbar window, on a desktop of its own: nothing shows on the screen.
#[test]
fn live_taskbar_list_reaches_us() {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::StationsAndDesktops::{CreateDesktopW, SetThreadDesktop, DESKTOP_CONTROL_FLAGS};
    use windows::Win32::UI::Shell::{ITaskbarList3, SHQueryUserNotificationState, TaskbarList, QUNS_ACCEPTS_NOTIFICATIONS, TBPF_ERROR as E, TBPF_NOPROGRESS};
    use windows::Win32::UI::WindowsAndMessaging::*;

    unsafe extern "system" fn tray(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == MSG_NOTIFY_STATE {
            return LRESULT(notify_state());
        }
        DefWindowProcW(h, m, w, l)
    }
    // SAFETY: windows, desktop and COM objects of this test's own thread.
    std::thread::spawn(|| unsafe {
        let desk = CreateDesktopW(w!("AetherRSCompatTest"), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), 0x1000_0000, None).unwrap();
        SetThreadDesktop(desk).unwrap();
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let wc = WNDCLASSW { lpfnWndProc: Some(tray), lpszClassName: w!("Shell_TrayWnd"), ..Default::default() };
        RegisterClassW(&wc);
        let t = CreateWindowExW(WINDOW_EX_STYLE(0), w!("Shell_TrayWnd"), w!(""), WS_POPUP, 0, 0, 9, 9, None, None, None, None).unwrap();
        band_create(t);
        let win = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("program"), WS_POPUP, 0, 0, 9, 9, None, None, None, None).unwrap();
        let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).unwrap();
        list.HrInit().unwrap();
        let pump = || {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        };
        list.SetProgressValue(win, 1, 2).unwrap();
        pump();
        let (state, value, badge) = button_state(win).expect("progress arrived");
        assert_eq!(state, TBPF_NORMAL);
        assert!((value - 0.5).abs() < 0.01, "{value}");
        assert!(!badge);
        list.SetProgressState(win, E).unwrap();
        pump();
        assert_eq!(button_state(win).unwrap().0, TBPF_ERROR);
        list.SetProgressState(win, TBPF_NOPROGRESS).unwrap();
        pump();
        assert_eq!(button_state(win).unwrap().0, TBPF_NONE);
        assert_eq!(SHQueryUserNotificationState().unwrap(), QUNS_ACCEPTS_NOTIFICATIONS);
    })
    .join()
    .unwrap();
}

/// The chain installers use to start a program as the normal user, through Windows' own list of shell windows.
/// Needs a desktop without Explorer and without a running AetherRS that already provides it.
#[test]
#[ignore = "registers a desktop object in the signed-in session"]
fn live_desktop_starts_programs() {
    use aether_rs::features::windows_compat::desktop;
    use windows::core::{Interface, BSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IServiceProvider, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::GetShellWindow;
    let out = std::env::temp_dir().join(format!("aetherrs-desktop-test-{}.txt", std::process::id()));
    // SAFETY: COM calls; the object registered here is taken back below.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        desktop::publish(GetShellWindow());
        let list: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER).unwrap();
        let mut hwnd = 0i32;
        let empty = VARIANT::default();
        let mut found = None;
        for _ in 0..50 {
            found = list.FindWindowSW(&empty, &empty, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH).ok();
            if found.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let sp: IServiceProvider = found.expect("desktop in the list").cast().unwrap();
        assert_eq!(hwnd as isize, GetShellWindow().0 as isize);
        let browser: IShellBrowser = sp.QueryService(&SID_STopLevelBrowser).unwrap();
        let back: IShellFolderViewDual = browser.QueryActiveShellView().unwrap().GetItemObject(SVGIO_BACKGROUND).unwrap();
        let app: IShellDispatch2 = back.Application().unwrap().cast().unwrap();
        let args = VARIANT::from(BSTR::from(format!("/c echo ok> \"{}\"", out.display())));
        app.ShellExecute(&BSTR::from("cmd.exe"), &args, &empty, &empty, &VARIANT::from(0i32)).unwrap();
    }
    let mut text = String::new();
    for _ in 0..50 {
        text = std::fs::read_to_string(&out).unwrap_or_default();
        if !text.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    desktop::withdraw();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let _ = std::fs::remove_file(&out);
    assert_eq!(text.trim(), "ok");
}

/// A Windows app opened by another program is recognized while it still waits for Explorer.
#[test]
#[ignore = "opens Windows Settings; only without Explorer"]
fn live_waiting_app_is_noticed() {
    use aether_rs::features::windows_compat::store_watch::app_of;
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    let all = || {
        let mut v = vec![0u32; 4096];
        let mut n = 0u32;
        // SAFETY: v has the stated size.
        unsafe { EnumProcesses(v.as_mut_ptr(), 4096 * 4, &mut n) }.unwrap();
        v.truncate(n as usize / 4);
        v
    };
    let before = all();
    let mut open = std::process::Command::new("cmd.exe").args(["/c", "start", "ms-settings:about"]).spawn().unwrap();
    let t = std::time::Instant::now();
    let mut found = None;
    while found.is_none() && t.elapsed().as_secs() < 8 {
        std::thread::sleep(std::time::Duration::from_millis(200));
        found = all().into_iter().filter(|p| !before.contains(p)).find_map(app_of);
    }
    println!("{found:?} after {:?}", t.elapsed());
    let _ = open.kill();
    let _ = open.wait();
    assert!(found.is_some_and(|(exe, _)| exe.eq_ignore_ascii_case("SystemSettings.exe")));
}

#[test]
#[ignore = "asks the package manager and Windows Update online"]
fn live_update_checks() {
    // Independent of each other: at the same time.
    let win = std::thread::spawn(|| (std::time::Instant::now(), updates::windows_update::check()));
    let t = std::time::Instant::now();
    let list = apps::check().expect("winget");
    println!("apps: {} in {:?}", list.len(), t.elapsed());
    for a in &list {
        println!("  {} | {} | {} -> {} | store={}", a.name, a.id, a.from, a.to, a.store);
    }
    let (t, win) = win.join().unwrap();
    println!("windows: {win:?} in {:?}", t.elapsed());
    win.expect("Windows Update");
}

#[test]
fn only_dialogs_start_explorer() {
    use aether_rs::features::windows_compat::{immersive::*, store_host::is_dialog_class};
    assert!(starts_explorer(&SID_DIALOGS));
    // The question for virtual desktops comes from many programs, all day long.
    assert!(!starts_explorer(&windows::core::GUID::from_u128(0xc5e048d6_d6d8_4b2c_9ff3_8b5a4c5c5a6a)));
    assert!(is_dialog_class("Windows.UI.Core.CoreWindow"));
    assert!(!is_dialog_class("Shell_TrayWnd"));
    assert!(!is_dialog_class("CabinetWClass"));
}

/// Answers for Explorer, and stops answering at once when it is taken back.
#[test]
#[ignore = "registers the immersive shell in the signed-in session; only without Explorer"]
fn live_immersive_shell_answers() {
    use aether_rs::features::windows_compat::{immersive as im, store_host::CLSID_IMMERSIVE_SHELL};
    use windows::core::{Interface, GUID};
    use windows::Win32::System::Com::*;
    // SAFETY: plain COM calls on this thread; every pointer lives for its call.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let ask = || CoCreateInstance::<_, IServiceProvider>(&CLSID_IMMERSIVE_SHELL, None, CLSCTX_LOCAL_SERVER);
        if ask().is_ok() {
            eprintln!("Explorer or AetherRS already answers; nothing to test");
            return;
        }
        im::publish();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let p = ask().expect("the class answers");
        let mut out = std::ptr::null_mut();
        let other = GUID::from_u128(0xc5e048d6_d6d8_4b2c_9ff3_8b5a4c5c5a6a);
        assert!((Interface::vtable(&p).QueryService)(p.as_raw(), &other, &other, &mut out).is_err());
        assert!(out.is_null());
        im::withdraw();
        assert!(ask().is_err(), "gone before Explorer starts");
    }
}
