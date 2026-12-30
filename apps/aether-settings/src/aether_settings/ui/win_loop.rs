/// Button text of an action, or `None` for rows that simply open something.
fn action_label(a: model::Act) -> Option<&'static str> {
    use model::Act::*;
    Some(match a {
        CheckUpdates => "Check now",
        UpdWindowsCheck => {
            return crate::updates::with(|s| match &s.win_step {
                Some(_) if s.win_paused => Some("Resume"),
                Some(w) => w.can_pause.then_some("Pause"),
                None => Some("Check now"),
            })
        }
        UpdAppsCheck => {
            return crate::updates::with(|s| if !s.busy() { Some("Check now") } else { (!s.pausable().is_empty()).then_some("Pause") })
        }
        UpdWindowsInstall => "Install",
        UpdRestart => "Restart",
        UpdAppsAll => "Update all",
        UpdApp(i) => {
            use crate::updates::Step;
            return crate::updates::with(|s| {
                let id = s.app_list.get(i).map(|a| a.id.clone()).unwrap_or_default();
                match s.step(&id) {
                    Some(Step::Working(w)) => w.can_pause.then_some("Pause"),
                    Some(Step::Paused(_)) => Some("Resume"),
                    Some(Step::Done { .. }) => None,
                    Some(Step::Failed(_)) if s.can_close(&id) => Some("Close & retry"),
                    Some(Step::Failed(_)) => Some("Try again"),
                    None => Some("Update"),
                }
            });
        }
        GetApp(i) => {
            use crate::updates::{bundle, with, Step};
            if bundle::done(i) {
                return None;
            }
            let id = bundle::at(i).map(|a| a.0).unwrap_or_default();
            return with(|s| match s.step(&id) {
                Some(Step::Working(w)) => w.can_pause.then_some("Pause"),
                Some(Step::Paused(_)) => Some("Resume"),
                Some(Step::Failed(_)) => Some("Try again"),
                _ => Some("Install"),
            });
        }
        OldApps => "Open",
        SpaceGo(model::spaces::HERE_NOW) => return None,
        SpaceGo(_) => "Go there",
        SpaceReady(_) | SpaceApp | SpaceNew => "Add",
        SpaceName => "Rename",
        SpaceDelete => "Delete",
        SpaceAppRemove(_) => "Remove",
        SpaceOpens => "Change",
        ApplyTheme(_) => "Use",
        KeyApp(_) | AccentPick | NotchAccent | NotchColor => "Choose",
        RuleRemove(_) | WindowsAppRemove(_) | NeverSlowRemove(_) => "Remove",
        NeverSlowAdd => "Add",
        SwitchToWindows => "Switch",
        SaveTheme => "Save",
        OpenTheme => "Open",
        ExportBackup => "Back up",
        ImportBackup => "Restore",
        ClearRunHistory => "Clear",
        InstalledCheck => "Show",
        Uninstall(_) => "Uninstall",
        SetPowerPlan(_) | ApplyWidgetPreset(_) => "Apply",
        GovApplyNow => "Run now",
        GovRestore => "Undo",
        CalSignInGoogle | CalSignInMicrosoft => "Sign in",
        CalSignOut => "Sign out",
        OpenCalendarFeeds => "Add",
        SyncCalendars => "Sync",
        EditDesktopWidgets | ArrangeTaskbar => "Arrange",
        StartPicture | ChooseWallpaper | ChooseSlideshowFolder | ChooseLiveVideo | ChoosePhotoFolder => "Browse",
        ChooseScreenshotFolder => "Change",
        NextBackground | NextVideo => "Next",
        ResetScreenshotFolder => "Reset",
        DefaultApps(_) => "Set default",
        DefaultAppsPick(_) => "Change",
        DefaultAppsCustomExt => "Choose",
        DefaultAppsResetOverrides => "Reset",
        UpdHistoryRefresh => "Refresh",
        UpdHistoryItem(_) => "Details",
        NotchResetDefault => "Reset",
        DuplicateThemePreset => "Duplicate",
        DeleteThemePreset => "Delete",
        ConvertIconTheme => "Import",
        AddPrinterScan => "Search",
        AddPrinterIp => "Add by IP",
        WindowsAddPrinter | OpenDevicesDrivers => "Open",
        AddMiniPaper(_) => "Add size",
        TaskMgrIfeo => if crate::apps_triggers::taskmgr_ifeo_enabled() { "Restore" } else { "Enable" },
        ToggleWinWidgets => match crate::win_widgets_policy::state() {
            crate::win_widgets_policy::PolicyState::ManagedByOrg(_) => "Managed",
            crate::win_widgets_policy::PolicyState::TurnedOffByAether => "Turn on",
            crate::win_widgets_policy::PolicyState::WindowsOn => "Turn off",
        },
        PrinterServerProps => "Open",
        PrinterVendorApps => "Show",
        StoreInstallCatalog(_) => "Install",
        StoreInstallFile => "Browse",
        StoreUninstallPkg(_) | AddonRemove(_) => "Remove",
        StoreRollbackPkg(_) => "Roll back",
        StoreReportPkg(_) => "Report",
        RuleToggle(_) => "Toggle",
        AddonSafeModeToggle => if crate::addons::is_safe_mode() { "Resume" } else { "Pause all" },
        AddonSandboxProbe => "Check",
        GameBarToggle => if crate::gamebar::is_enabled() { "Disable" } else { "Enable" },
        GameBarAction => {
            if crate::gamebar::is_repairing() {
                return None;
            }
            match crate::gamebar::cached() {
                crate::gamebar::Status::Installed(_) if crate::gamebar::is_enabled() => "Open",
                crate::gamebar::Status::Installed(_) => "Enable",
                crate::gamebar::Status::NeedsRegistration(_) => "Repair",
                crate::gamebar::Status::NotInstalled => "Get from Store",
            }
        }
        _ => return None,
    })
}

/// The X beside the button of an app that downloads or is paused.
const CANCEL: usize = 90;

/// What that X does, while there is something to cancel.
fn cancel_of(a: model::Act) -> Option<model::Act> {
    crate::updates::with(|s| match a {
        model::Act::UpdApp(i) => s.app_list.get(i).is_some_and(|a| s.can_cancel(&a.id)).then_some(model::Act::UpdCancel(i)),
        model::Act::GetApp(i) => crate::updates::bundle::at(i).is_some_and(|a| s.can_cancel(&a.0)).then_some(model::Act::GetCancel(i)),
        model::Act::UpdAppsCheck => (s.busy() && !s.pausable().is_empty()).then_some(model::Act::UpdCancelAll),
        _ => None,
    })
}

/// How far the update of this row is (0..1), and whether it is paused.
fn update_part(it: &Item) -> Option<(f32, bool)> {
    use crate::updates::{with, Step};
    let Kind::Action(a) = it.kind else { return None };
    let of = |s: Option<&Step>| match s {
        Some(Step::Working(w)) => w.part.map(|p| (p as f32 / 1000.0, false)),
        Some(Step::Paused(p)) => p.map(|p| (p as f32 / 1000.0, true)),
        _ => None,
    };
    with(|s| match a {
        model::Act::UpdWindowsCheck => s.win_step.as_ref().and_then(|w| w.part).map(|p| (p as f32 / 1000.0, s.win_paused)),
        model::Act::UpdInfo => of(s.win_step_of(it.title)),
        model::Act::UpdApp(i) => of(s.app_list.get(i).and_then(|a| s.step(&a.id))),
        model::Act::GetApp(i) => of(crate::updates::bundle::at(i).and_then(|a| s.step(&a.0))),
        _ => None,
    })
}

/// The progress of all updates on the button of Settings on the taskbar, so it can be seen while the window is away.
fn show_on_taskbar(h: HWND) {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{ITaskbarList3, TaskbarList, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED};
    thread_local! {
        static BAR: RefCell<(Option<ITaskbarList3>, Option<(u64, bool)>)> = const { RefCell::new((None, None)) };
    }
    let now = crate::updates::with(|s| s.overall()).map(|(p, paused)| ((p * 100.0).round() as u64, paused));
    BAR.with(|b| {
        let mut b = b.borrow_mut();
        if b.1 == now {
            return;
        }
        b.1 = now;
        // SAFETY: COM runs on this thread; the window is ours.
        unsafe {
            if b.0.is_none() {
                b.0 = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok().filter(|t| t.HrInit().is_ok());
            }
            let Some(t) = &b.0 else { return };
            let _ = match now {
                None => t.SetProgressState(h, TBPF_NOPROGRESS),
                Some((p, paused)) => t.SetProgressState(h, if paused { TBPF_PAUSED } else { TBPF_NORMAL }).and_then(|_| t.SetProgressValue(h, p.max(1), 100)),
            };
        }
    });
}

/// Actions that remove or overwrite something ask for a second click.
fn needs_confirm(a: model::Act) -> bool {
    use model::Act::*;
    matches!(a, UpdRestart | UpdAppsAll | ImportBackup | ClearRunHistory | CalSignOut | ApplyWidgetPreset(_))
}

/// Whether a click anywhere on the row does something (not just on its control).
fn row_clickable(it: &Item) -> bool {
    if let Kind::Action(a @ (model::Act::Tell | model::Act::SpaceGo(_) | model::Act::UpdInfo | model::Act::UpdApp(_) | model::Act::GetApp(_) | model::Act::UpdWindowsCheck | model::Act::UpdAppsCheck)) = it.kind {
        return action_label(a).is_some();
    }
    matches!(it.kind, Kind::Toggle { .. } | Kind::ListMember { .. } | Kind::LiveToggle(_) | Kind::Action(_) | Kind::Keys) || nearby::in_list(&it.kind)
}

/// Box id of the place search for `text_edit`.
const PLACE_BOX: &str = "settings-place";
/// The same for a Wi-Fi password: nothing is copied out of it.
const WIFI_BOX: &str = "settings-wifi";
struct PlaceRow {
    name: String,
    sub: String,
    /// What is stored; "" = off.
    value: String,
}

struct Picker {
    q: String,
    off: bool,
    now: String,
    rows: Vec<PlaceRow>,
    all: Option<crate::places::Places>,
    /// Time zones instead of places.
    zones: bool,
}

impl Picker {
    /// Rows for the typed text. Without one: automatic, off, and the large cities of this country.
    fn fill(&mut self) {
        use crate::places::{country, last, AUTO};
        const MOST: usize = 8;
        self.rows.clear();
        if self.zones {
            let q = self.q.trim().to_lowercase();
            let all = model::clock::zones();
            let at = all.iter().position(|z| z.key == self.now).unwrap_or(0);
            // Without a word: the one in use and its neighbours.
            let from = if q.is_empty() { at.saturating_sub(3) } else { 0 };
            let hits = all.iter().skip(from).filter(|z| q.is_empty() || z.name.to_lowercase().contains(&q) || z.key.to_lowercase().contains(&q));
            self.rows = hits.take(MOST).map(|z| PlaceRow { name: z.name.clone(), sub: String::new(), value: z.key.clone() }).collect();
            return;
        }
        let q = self.q.trim().to_string();
        if q.is_empty() {
            let here = last().map_or(String::new(), |(p, _)| p.name);
            self.rows.push(PlaceRow { name: "Automatic".into(), sub: if here.is_empty() { "Where this PC is".into() } else { here }, value: AUTO.into() });
            if self.off {
                self.rows.push(PlaceRow { name: "Off".into(), sub: String::new(), value: String::new() });
            }
            if let Some(p) = crate::places::Place::from_setting(&self.now) {
                self.rows.push(PlaceRow { name: p.name, sub: p.region, value: self.now.clone() });
            }
        }
        let Some(all) = &self.all else { return };
        let home = country();
        let found = if q.is_empty() { all.of_country(&home, MOST) } else { all.search(&q, &home, MOST) };
        for p in found {
            if self.rows.len() < MOST && !self.rows.iter().any(|r| r.name == p.name && r.sub == p.region) {
                self.rows.push(PlaceRow { value: p.to_setting(), name: p.name, sub: p.region });
            }
        }
    }
}

/// What the button of a place row shows.
fn place_label(value: &str) -> String {
    use crate::places::{last, Place, AUTO};
    let v = value.trim();
    if v == AUTO {
        let word = crate::lang::tr("Automatic");
        return last().map_or(word.to_string(), |(p, _)| format!("{word} \u{B7} {}", p.name));
    }
    Place::from_setting(v).map_or_else(|| if v.is_empty() { "Off".into() } else { "Choose".into() }, |p| p.name)
}

/// Choices with many or long options use a dropdown so the row text keeps its room.
fn uses_dropdown(it: &Item) -> bool {
    match &it.kind {
        Kind::Choice { opts, .. } | Kind::LiveChoice { opts, .. } => {
            it.look == Look::Auto && (opts.len() > 3 || opts.iter().map(|(_, l)| l.len()).sum::<usize>() > 34)
        }
        _ => false,
    }
}

/// `RRGGBB` or `R G B`.
fn parse_color(v: &str) -> D2D1_COLOR_F {
    let dec: Vec<u8> = v.split(' ').filter_map(|x| x.parse().ok()).collect();
    if let [r, g, b] = dec[..] {
        return rgb(r, g, b);
    }
    let n = u32::from_str_radix(v, 16).unwrap_or(0);
    rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    // try_borrow_mut: ShellExecute can pump messages while App is borrowed; those messages are skipped.
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

/// Paint again when everything else is done; also while the state is in use.
fn redraw_soon(h: HWND) {
    // SAFETY: repainting a window that is gone does nothing.
    unsafe {
        let _ = InvalidateRect(Some(h), None, false);
    }
}

fn redraw(h: HWND) {
    // While pictures follow one another, the next one shows it anyway.
    if with_app(|a| a.wants_picture().is_some()) == Some(true) {
        return;
    }
    // SAFETY: valid window handle.
    unsafe {
        let _ = InvalidateRect(Some(h), None, false);
    }
}

fn mouse_xy(lp: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lp.0 & 0xFFFF) as i16 as f32;
    let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
    (x / scale, y / scale)
}

/// Save the window position and the last page.
fn save_window(h: HWND, page: &str) {
    let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: a local struct.
    if unsafe { GetWindowPlacement(h, &mut wp) }.is_ok() {
        let r = wp.rcNormalPosition;
        let max = (wp.showCmd == SW_SHOWMAXIMIZED.0 as u32) as i32;
        let _ = crate::reg::set_string(crate::reg::OUR_KEY, REG_RECT, &format!("{},{},{},{},{}", r.left, r.top, r.right, r.bottom, max));
    }
    let _ = crate::reg::set_string(crate::reg::OUR_KEY, REG_PAGE, page);
}

/// Restore the saved position if it is still on a monitor. Returns false when there is none.
fn restore_window(h: HWND) -> bool {
    let Some(s) = crate::reg::get_string(crate::reg::OUR_KEY, REG_RECT) else { return false };
    let v: Vec<i32> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if v.len() != 5 || v[2] - v[0] < 400 || v[3] - v[1] < 300 {
        return false;
    }
    let r = RECT { left: v[0], top: v[1], right: v[2], bottom: v[3] };
    // SAFETY: local rect; window owned by this process.
    unsafe {
        if MonitorFromRect(&r, MONITOR_DEFAULTTONULL).0.is_null() {
            return false;
        }
        let wp = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: if v[4] != 0 { SW_SHOWMAXIMIZED.0 as u32 } else { SW_SHOWNORMAL.0 as u32 },
            rcNormalPosition: r,
            ..Default::default()
        };
        crate::app_frame::show_placed(h, &wp)
    }
}

/// Test builds only, `--aside=x,y,w,h`: the window is shown there and never takes the keyboard.
fn aside(h: HWND) -> bool {
    if !cfg!(debug_assertions) {
        return false;
    }
    let Some(v) = std::env::args().find_map(|a| a.strip_prefix("--aside=").map(|v| v.split(',').filter_map(|n| n.parse::<i32>().ok()).collect::<Vec<_>>())) else {
        return false;
    };
    let [x, y, w, hi] = v[..] else { return false };
    // SAFETY: own window.
    unsafe {
        SetWindowLongPtrW(h, GWL_EXSTYLE, (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0 as isize);
        let _ = SetWindowPos(h, None, x, y, w, hi, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
    true
}

/// Width of the borders Windows keeps for resizing.
fn frame_xy(h: HWND) -> (i32, i32) {
    use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
    // SAFETY: system metrics only.
    unsafe {
        let dpi = GetDpiForWindow(h).max(96);
        let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
        (GetSystemMetricsForDpi(SM_CXFRAME, dpi) + pad, GetSystemMetricsForDpi(SM_CYFRAME, dpi) + pad)
    }
}

fn trim_self() {
    crate::log::trim_heaps();
}

unsafe extern "system" fn wnd_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        uia::WM_USE => {
            with_app(|a| a.used(wp.0 as u32 as i32, lp.0));
            redraw_soon(h);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(h, &mut ps);
            let _ = EndPaint(h, &ps);
            with_app(|a| {
                a.paint();
                a.running |= a.moving.get();
            });
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            let minimized = wp.0 as u32 == SIZE_MINIMIZED;
            with_app(|a| {
                if minimized {
                    // Minimized: release the pixel buffers; recreated when shown again.
                    a.cv = None;
                    a.back = None;
                    a.hero = None;
                    a.running = false;
                }
                a.drop = None;
                let ms = a.max_scroll();
                a.scroll = a.scroll.clamp(0.0, ms);
                a.scroll_to = a.scroll_to.clamp(0.0, ms);
            });
            if minimized {
                let _ = KillTimer(Some(h), T_LIVE);
                trim_self();
            } else {
                let _ = SetTimer(Some(h), T_LIVE, 2000, None);
                redraw(h);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let dpi = (wp.0 & 0xFFFF) as f32;
            with_app(|a| {
                a.scale = dpi / 96.0;
                a.cv = None;
                a.drop_icons();
                a.drop = None;
            });
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            redraw(h);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let changed = with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                if let Some((e, l, r)) = a.drag_slider {
                    a.preview_slider_x(e, l, r, x);
                    return true;
                }
                if a.drag_bar.is_some() {
                    a.drag_to(y);
                    return true;
                }
                let hot = a.hit(x, y);
                let mut c = hot != a.hot;
                a.hot = hot;
                if a.pages.get(a.page).is_some_and(|p| p.id == "dock") {
                    let sr = a.stage_rect.get();
                    let in_stage = x >= sr.left && x <= sr.right && y >= sr.top && y <= sr.bottom && sr.right > sr.left;
                    let next = if in_stage { Some((x, y)) } else { None };
                    if a.stage_mouse.get() != next {
                        a.stage_mouse.set(next);
                        c = true;
                    }
                } else if a.stage_mouse.get().is_some() {
                    a.stage_mouse.set(None);
                }
                c
            })
            .unwrap_or(false);
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut tme);
            if changed {
                redraw(h);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let at = with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                a.shelf_at(x, y)
            })
            .flatten();
            if let Some((of, file)) = at {
                // The menu runs its own loop; the window is not held meanwhile.
                if let Some(said) = model::gallery::menu(h, of, &file) {
                    with_app(|a| {
                        // Groups may have come or gone: the page is made again.
                        if let Some(p) = a.pages.iter().position(|p| p.id == "background") {
                            if let Some(new) = model::pages().into_iter().find(|n| n.id == "background") {
                                a.pages[p].items = new.items;
                            }
                        }
                        a.refresh_background(false);
                        a.rebuild_keep_scroll();
                        a.set_status(said, true);
                    });
                    redraw(h);
                }
                return LRESULT(0);
            }
            DefWindowProcW(h, m, wp, lp)
        }
        WM_LBUTTONUP => {
            let was = with_app(|a| {
                let s = a.drag_slider.take().is_some();
                if s {
                    a.commit_slider_drag();
                }
                s | a.drag_bar.take().is_some()
            })
            .unwrap_or(false);
            if was {
                let _ = ReleaseCapture();
                redraw(h);
                return LRESULT(0);
            }
            let hit = with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                a.hit(x, y)
            });
            match hit.flatten() {
                Some(Hit::Min) => {
                    let _ = ShowWindow(h, SW_MINIMIZE);
                }
                Some(Hit::Close) => {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                _ => {}
            }
            LRESULT(0)
        }
        // The page reaches to the top edge; borders and shadow still come from Windows.
        WM_NCCALCSIZE if wp.0 != 0 => {
            let p = lp.0 as *mut NCCALCSIZE_PARAMS;
            let (fx, fy) = frame_xy(h);
            (*p).rgrc[0].left += fx;
            (*p).rgrc[0].right -= fx;
            (*p).rgrc[0].bottom -= fy;
            if IsZoomed(h).as_bool() {
                (*p).rgrc[0].top += fy;
            }
            LRESULT(0)
        }
        WM_NCACTIVATE => DefWindowProcW(h, m, wp, LPARAM(-1)),
        WM_NCHITTEST => {
            let r = DefWindowProcW(h, m, wp, lp);
            if r.0 != HTCLIENT as isize {
                return r;
            }
            let mut pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut pt);
            if !IsZoomed(h).as_bool() && pt.y < frame_xy(h).1 {
                return LRESULT(HTTOP as isize);
            }
            let ht = with_app(|a| {
                let (x, y) = (pt.x as f32 / a.scale, pt.y as f32 / a.scale);
                if y >= TITLE_H {
                    return HTCLIENT;
                }
                match a.hit(x, y) {
                    // Windows shows its snap layouts over the maximize button.
                    Some(Hit::Max) => HTMAXBUTTON,
                    Some(_) => HTCLIENT,
                    None => HTCAPTION,
                }
            });
            LRESULT(ht.unwrap_or(HTCLIENT) as isize)
        }
        WM_NCMOUSEMOVE => {
            let want = (wp.0 as u32 == HTMAXBUTTON).then_some(Hit::Max);
            let changed = with_app(|a| std::mem::replace(&mut a.hot, want) != want).unwrap_or(false);
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut tme);
            if changed {
                redraw(h);
            }
            DefWindowProcW(h, m, wp, lp)
        }
        0x02A2 => {
            // WM_NCMOUSELEAVE
            if with_app(|a| a.hot == Some(Hit::Max) && a.hot.take().is_some()).unwrap_or(false) {
                redraw(h);
            }
            LRESULT(0)
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wp.0 as u32 == HTMAXBUTTON => LRESULT(0),
        WM_NCLBUTTONUP if wp.0 as u32 == HTMAXBUTTON => {
            let _ = ShowWindow(h, if IsZoomed(h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
            LRESULT(0)
        }
        0x02A3 => {
            // WM_MOUSELEAVE
            with_app(|a| {
                a.hot = None;
                a.stage_mouse.set(None);
            });
            redraw(h);
            LRESULT(0)
        }
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            let (hand, beam) = with_app(|a| (a.hot_clickable(), a.hot == Some(Hit::Search))).unwrap_or((false, false));
            let cur = if hand { IDC_HAND } else if beam { IDC_IBEAM } else { IDC_ARROW };
            let _ = SetCursor(LoadCursorW(None, cur).ok());
            LRESULT(1)
        }
        WM_LBUTTONDOWN => {
            with_app(|a| {
                let (x, y) = mouse_xy(lp, a.scale);
                a.click(x, y);
            });
            redraw(h);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp.0 >> 16) & 0xFFFF) as i16 as f32;
            let mut at = POINT { x: lp.0 as i16 as i32, y: (lp.0 >> 16) as i16 as i32 };
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut at);
            let dpi_s = GetDpiForWindow(h).max(96) as f32 / 96.0;
            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
            with_app(|a| {
                // Mouse wheel over ANY slider or numeric stepper adjusts its value directly!
                let (hx, hy) = (at.x as f32 / a.scale, at.y as f32 / a.scale);
                let dir = if delta > 0.0 { 1 } else { -1 };
                match a.hit(hx, hy) {
                    Some(Hit::Slider(e, ..)) | Some(Hit::NumEdit(e)) | Some(Hit::NumStep(e, _)) => {
                        if a.wheel_slider(e, dir, shift) {
                            return;
                        }
                    }
                    _ => {}
                }
                let on_nav = (at.x as f32) < a.nav_w() * dpi_s && lp.0 != 0;
                if on_nav {
                    a.nav_scroll.set((a.nav_scroll.get() - delta / 120.0 * 58.0).max(0.0)); // the end is known when drawing
                    a.kick_anim();
                } else {
                    a.scroll_by(-delta / 120.0 * 104.0);
                }
            });
            redraw(h);
            LRESULT(0)
        }
        WM_SYSKEYDOWN if with_app(|a| a.recording.is_some()).unwrap_or(false) => {
            with_app(|a| a.record_keys(wp.0 as u16));
            redraw(h);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if with_app(|a| a.record_keys(wp.0 as u16) || a.key(wp.0 as u16)).unwrap_or(false) {
                redraw(h);
                return LRESULT(0);
            }
            DefWindowProcW(h, m, wp, lp)
        }
        WM_CHAR => {
            // Type anywhere to search (control characters are handled by WM_KEYDOWN).
            let c = char::from_u32(wp.0 as u32).unwrap_or('?'); // half of an emoji counts as text
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            let space_ok = c != ' ' || with_app(|a| a.space_types()).unwrap_or(false);
            if !c.is_control() && !ctrl && space_ok {
                with_app(|a| a.type_char(wp.0 as u16));
                redraw(h);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            match wp.0 {
                T_STATUS => {
                    let _ = KillTimer(Some(h), T_STATUS);
                    with_app(|a| {
                        a.toast_on = false;
                        a.kick_anim();
                    });
                }
                T_SKY => {
                    with_app(App::sky_check);
                    return LRESULT(0);
                }
                T_CARET => {
                    // Only redraw when the text cursor is actually visible.
                    if !with_app(|a| {
                        a.caret_vis = !a.caret_vis;
                        a.caret_on
                    })
                    .unwrap_or(false)
                    {
                        return LRESULT(0);
                    }
                }
                T_ARM => {
                    let _ = KillTimer(Some(h), T_ARM);
                    with_app(|a| {
                        a.reset_armed = false;
                        a.arm = None;
                    });
                }
                T_TRIM => {
                    let _ = KillTimer(Some(h), T_TRIM);
                    with_app(|a| {
                        if let Some(cv) = &a.cv {
                            cv.rest();
                        }
                    });
                    trim_self();
                    return LRESULT(0);
                }
                nearby::T_NEAR => {
                    with_app(|a| a.near_tick());
                }
                T_LIVE => {
                    let changed = with_app(|a| {
                        let mut dirty = false;
                        if let Some((msg, ok)) = crate::gamebar::take_done() {
                            a.set_status(msg, ok);
                            dirty = true;
                        }
                        let pid = a.pages[a.page].id;
                        // Wi-Fi, Bluetooth, and sound are read in the background, which repaints when they change
                        match pid {
                            "network" => {
                                static LAST_NET_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                                let _ = model::quick_state(model::LiveSwitch::Wifi);
                                model::net_info::refresh_async(false);
                                let nv = model::net_info::version();
                                if LAST_NET_VER.swap(nv, std::sync::atomic::Ordering::Relaxed) != nv {
                                    dirty = true;
                                }
                            }
                            "display" => drop(model::quick_state(model::LiveSwitch::Sound)),
                            "background" => {
                                let now = model::gallery::live_text();
                                if now != a.live_note {
                                    a.live_note = now;
                                    a.look_for_videos();
                                    dirty = true;
                                }
                            }
                            "storage" => {
                                static LAST_STORAGE_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                                let sv = model::storage::version();
                                if LAST_STORAGE_VER.swap(sv, std::sync::atomic::Ordering::Relaxed) != sv {
                                    dirty = true;
                                }
                            }
                            "performance" => {
                                static LAST_PERF_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                                crate::gamebar::refresh_async();
                                model::perf_stats::refresh_async();
                                let pv = model::perf_stats::version();
                                if LAST_PERF_VER.swap(pv, std::sync::atomic::Ordering::Relaxed) != pv {
                                    dirty = true;
                                }
                                dirty |= crate::gamebar::is_repairing();
                            }
                            "about" => {
                                static LAST_ABOUT_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                                static LAST_ABOUT_NET_VER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                                model::about_info::refresh_async(false);
                                model::net_info::refresh_async(false);
                                let av = model::about_info::version();
                                let nv = model::net_info::version();
                                if LAST_ABOUT_VER.swap(av, std::sync::atomic::Ordering::Relaxed) != av
                                    || LAST_ABOUT_NET_VER.swap(nv, std::sync::atomic::Ordering::Relaxed) != nv
                                {
                                    dirty = true;
                                }
                            }
                            _ => {}
                        }
                        let sig = model::live_status_signature();
                        // Only Home shows it.
                        let mem = if a.at_home() { scene::own_memory() } else { a.mem };
                        let mem_new = mem != a.mem;
                        if sig != a.live_sig || mem_new || dirty {
                            a.live_sig = sig;
                            a.shell_ok = sig.0;
                            a.mem = mem;
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                    if !changed {
                        return LRESULT(0);
                    }
                }
                _ => {}
            }
            redraw(h);
            LRESULT(0)
        }
        WM_COPYDATA => {
            let cds = &*(lp.0 as *const COPYDATASTRUCT);
            if cds.dwData == COPY_PAGE && !cds.lpData.is_null() {
                let units = std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2);
                let id = String::from_utf16_lossy(units);
                with_app(|a| {
                    if let Some(i) = a.pages.iter().position(|p| p.id.eq_ignore_ascii_case(page_id(&id))) {
                        a.set_page(i);
                    }
                });
                redraw(h);
            }
            if cds.dwData == crate::updates::COPY_PROGRESS && !cds.lpData.is_null() {
                let units = std::slice::from_raw_parts(cds.lpData as *const u16, (cds.cbData as usize / 2).min(4000));
                crate::updates::on_progress(&String::from_utf16_lossy(units));
                show_on_taskbar(h);
                redraw(h);
            }
            if cds.dwData == crate::updates::COPY_APP_PROGRESS && !cds.lpData.is_null() {
                let units = std::slice::from_raw_parts(cds.lpData as *const u16, (cds.cbData as usize / 2).min(4000));
                crate::updates::on_app_progress(&String::from_utf16_lossy(units));
                show_on_taskbar(h);
                redraw(h);
            }
            LRESULT(1)
        }
        crate::wifi::WM_WIFI => {
            with_app(|a| a.wifi_changed());
            redraw(h);
            LRESULT(0)
        }
        model::winlist::WM_WINLIST => {
            with_app(|a| a.windows_list_changed());
            redraw(h);
            LRESULT(0)
        }
        crate::updates::WM_UPDATES => {
            with_app(|a| {
                a.updates_changed();
                a.installed_changed();
                if let Some((said, ok)) = crate::updates::bundle::said() {
                    a.set_status(said, ok);
                }
            });
            show_on_taskbar(h);
            redraw(h);
            LRESULT(0)
        }
        WM_SETTINGCHANGE | 0x0320 /* WM_DWMCOLORIZATIONCOLORCHANGED */ => {
            with_app(|a| {
                a.dark = want_dark(&a.store);
                a.pal = palette(a.dark);
                apply_frame(a.h, a.dark, &a.pal);
            });
            redraw(h);
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let active = (wp.0 & 0xFFFF) != 0;
            with_app(|a| {
                // Back to the window: refresh INI cache and live shell/explorer/startup/governor status.
                a.store.clear_cache();
                if active && crate::nl_json::refresh_installed() {
                    if let Some(pg) = a.pages.iter_mut().find(|p| p.id == "search") {
                        if let Some(fresh) = model::pages().into_iter().find(|p| p.id == "search") {
                            pg.items = fresh.items;
                        }
                    }
                    a.rebuild_keep_scroll();
                }
                if active && a.pages[a.page].id == "default_apps" {
                    a.pages[a.page].items = model::default_apps_items();
                    a.rebuild_keep_scroll();
                }
                let sig = model::live_status_signature();
                a.live_sig = sig;
                a.shell_ok = sig.0;
                a.mem = scene::own_memory();
                a.active = active;
                a.sky_clock();
                if !active {
                    a.drop = None;
                    a.set_caret(false);
                }
            });
            if active {
                let _ = KillTimer(Some(h), T_TRIM);
                let _ = SetTimer(Some(h), T_LIVE, 2000, None);
            } else {
                let _ = KillTimer(Some(h), T_LIVE);
                let _ = SetTimer(Some(h), T_TRIM, 3000, None);
            }
            redraw(h);
            DefWindowProcW(h, m, wp, lp)
        }
        WM_GETMINMAXINFO => {
            // Allow half-screen and compact narrow layouts on all display sizes and DPI scales.
            crate::app_frame::keep_min_size(h, lp, 460.0, 400.0);
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Some(id) = with_app(|a| {
                // Hide immediately and release D2D/WARP targets while the HWND is still valid so
                // software-rendered PCs (no GPU) exit in milliseconds instead of 4-6 s (R3).
                let id = a.pages[a.page].id;
                a.cv = None;
                a.back = None;
                a.hero = None;
                a.icons.borrow_mut().clear();
                a.thumbs = Default::default();
                id
            }) {
                save_window(h, id);
            }
            let _ = ShowWindow(h, SW_HIDE);
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        // Also sent by other AetherRS components (or themes/trials): sync language, theme, corners, and assets live.
        _ if m == crate::app_frame::settings_msg() => {
            with_app(|a| {
                a.store.clear_cache();
                if let Some(ap) = a.store.get("shell", "animpreset") {
                    aether_core::anim::set_preset_str(&ap);
                }
                let old_corners = aether_core::corners::part();
                aether_core::corners::set_str(&a.store.get("shell", "corners").unwrap_or_default());
                let corners_changed = aether_core::corners::part() != old_corners;
                let lang_changed = crate::lang::start();
                let dark = want_dark(&a.store);
                if dark != a.dark || corners_changed {
                    a.dark = dark;
                    a.pal = palette(dark);
                    apply_frame(h, dark, &a.pal);
                }
                if lang_changed {
                    crate::lang::title(h, "AetherRS");
                    a.rebuild_keep_scroll();
                }
                if a.pages[a.page].id == "background" || a.search_has_page("background") {
                    a.refresh_background(false);
                }
                if a.pages[a.page].id == "themes" || a.search_has_page("themes") {
                    a.themes_opened();
                }
                if a.pages[a.page].id == "installed" || a.search_has_page("installed") {
                    a.installed_changed();
                }
                if crate::nl_json::refresh_installed() {
                    if let Some(pg) = a.pages.iter_mut().find(|p| p.id == "search") {
                        if let Some(fresh) = model::pages().into_iter().find(|p| p.id == "search") {
                            pg.items = fresh.items;
                        }
                    }
                    a.rebuild_keep_scroll();
                }
                if a.arranged() != a.entries {
                    a.rebuild_keep_scroll();
                }
                a.shell_ok = model::shell_running();
            });
            redraw(h);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

/// Send `--page` to the already open instance, then activate its window.
/// Messages, and pictures between them while something moves. A picture waits for the screen, so there are as many as
/// it can show: 60 a second, or 120, or more.
fn run_window() {
    use std::time::{Duration, Instant};
    let mut msg = MSG::default();
    let dispatch = |msg: &MSG| {
        // SAFETY: a message of this thread.
        unsafe {
            let _ = TranslateMessage(msg);
            DispatchMessageW(msg);
        }
    };
    loop {
        let Some(fast) = with_app(|a| a.wants_picture()).flatten() else {
            // SAFETY: waits for the next message.
            if !unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                return;
            }
            dispatch(&msg);
            continue;
        };
        // SAFETY: takes what is there.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                return;
            }
            dispatch(&msg);
        }
        let begun = Instant::now();
        let hidden = with_app(|a| {
            let hidden = a.cv.as_ref().is_some_and(Canvas::hidden);
            a.picture();
            hidden
        });
        // Until the desktop has shown it: 60, 120 or more times a second.
        // SAFETY: only waits.
        let waited = hidden == Some(false) && unsafe { DwmFlush() }.is_ok();
        // The sky alone is content with 30 pictures: clouds and light move slowly. What nobody sees needs hardly any.
        let least = match (hidden, fast) {
            (Some(true), _) => Duration::from_millis(100),
            (_, true) => Duration::from_millis(if waited { 2 } else { 8 }),
            _ => Duration::from_millis(33),
        };
        let left = least.saturating_sub(begun.elapsed()).as_millis() as u32;
        if left > 0 {
            // SAFETY: wakes up early for a message.
            unsafe { MsgWaitForMultipleObjectsEx(None, left, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        }
    }
}

fn forward_to(prev: HWND, page: Option<&str>) {
    // SAFETY: COPYDATA data lives for the duration of SendMessageW.
    unsafe {
        if let Some(id) = page {
            let u: Vec<u16> = id.encode_utf16().collect();
            let cds = COPYDATASTRUCT { dwData: COPY_PAGE, cbData: (u.len() * 2) as u32, lpData: u.as_ptr() as _ };
            let _ = SendMessageW(prev, WM_COPYDATA, None, Some(LPARAM(&cds as *const _ as isize)));
        }
        if IsIconic(prev).as_bool() {
            let _ = ShowWindow(prev, SW_RESTORE);
        }
        let _ = SetForegroundWindow(prev);
    }
}

/// Page ids from older versions keep working.
fn page_id(id: &str) -> &str {
    match id.trim() {
        "input" => "search",
        "wifi" | "bluetooth" | "internet" => "network",
        "bars" | "desk" | "personalization" => "personal",
        "work" | "sys" => "pc",
        "taskbar" | "topbar" => "dock",
        "island" => "notch",
        "multitasking" => "windows",
        "cleanup" => "storage",
        "system-apps" => "apps",
        id => id,
    }
}

/// Entry point. `--page=<id>` opens a specific page; the ids are in `model::pages`.
pub fn run() -> i32 {
    #[cfg(debug_assertions)]
    if std::env::args().any(|a| a == "--demo-updates") {
        crate::updates::demo();
    }
    let _ = crate::log::cleanup_prev_binaries();
    crate::profile::settle();
    let want = std::env::args().find_map(|a| a.strip_prefix("--page=").map(str::to_string));
    let mut args = std::env::args().skip_while(|a| a != crate::updates::ARG_INSTALL);
    if args.next().is_some() {
        return crate::updates::run_install(args.next().and_then(|a| a.parse().ok()).unwrap_or(0));
    }
    let mut args = std::env::args().skip_while(|a| a != crate::updates::ARG_INSTALL_APP);
    if args.next().is_some() {
        return crate::updates::run_install_app(&args.collect::<Vec<_>>());
    }
    let mut args = std::env::args().skip_while(|a| a != model::clock::ARG_ADMIN);
    if args.next().is_some() {
        return model::clock::run_admin(&args.collect::<Vec<_>>());
    }
    let mut args = std::env::args().skip_while(|a| a != model::about_info::ARG_RENAME_PC);
    if args.next().is_some() {
        return model::about_info::run_rename_pc_cli(&args.collect::<Vec<_>>());
    }
    let isolated = std::env::args().any(|a| a == "--no-single-instance");
    // SAFETY: standard Win32 process and window initialization.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if !isolated {
            if let Ok(prev) = FindWindowW(CLASS, PCWSTR::null()) {
                if !prev.0.is_null() {
                    forward_to(prev, want.as_deref());
                    return 0;
                }
            }
        }
        let Ok(hinst) = GetModuleHandleW(None) else { return 1 };
        // AetherRS logo, each size loaded from the icon resource so the title bar and taskbar stay sharp.
        let load = |m: SYSTEM_METRICS_INDEX| {
            let s = GetSystemMetrics(m);
            LoadImageW(Some(hinst.into()), PCWSTR(1 as _), IMAGE_ICON, s, s, LR_DEFAULTCOLOR)
                .map(|h| HICON(h.0))
                .unwrap_or_default()
        };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            hIcon: load(SM_CXICON),
            hIconSm: load(SM_CXSMICON),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let Ok(h) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("AetherRS Settings"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            Some(hinst.into()),
            None,
        ) else {
            return 1;
        };
        // Without the title bar of Windows (WM_NCCALCSIZE).
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let scale = GetDpiForWindow(h).max(96) as f32 / 96.0;
        let fonts = make_fonts();
        let store = Store::new();
        if let Some(ap) = store.get("shell", "animpreset") {
            aether_core::anim::set_preset_str(&ap);
        }
        aether_core::corners::set_str(&store.get("shell", "corners").unwrap_or_default());
        let dark = want_dark(&store);
        let pages = model::pages();
        let wifi = want.as_deref() == Some("wifi");
        let wanted = want.or_else(|| crate::reg::get_string(crate::reg::OUR_KEY, REG_PAGE));
        let page = wanted.and_then(|id| pages.iter().position(|p| p.id.eq_ignore_ascii_case(page_id(&id)))).unwrap_or(0);
        apply_frame(h, dark, &palette(dark));
        APP.with(|a| {
            let mut app = App {
                h,
                store,
                pages,
                page,
                search: String::new(),
                caret_on: false,
                caret_vis: true,
                entries: Vec::new(),
                tops: Vec::new(),
                heights: Vec::new(),
                total_h: 0.0,
                scroll: 0.0,
                scroll_to: 0.0,
                nav_scroll: std::cell::Cell::new(0.0),
                nav_for: std::cell::Cell::new(0),
                nav_expanded: false,
                crumb_open: false,
                crumb_at: std::cell::Cell::new(rf(0.0, 0.0, 0.0, 0.0)),
                crumb_hidden: RefCell::new(Vec::new()),
                anim_t: None,
                page_t0: None,
                running: false,
                eased: RefCell::default(),
                moving: std::cell::Cell::new(false),
                dt: std::cell::Cell::new(0.008),
                painted: std::time::Instant::now(),
                drag_bar: None,
                bar_at: std::cell::Cell::new((0.0, 1.0)),
                focus: None,
                kb_focus: false,
                hot: None,
                drag_slider: None,
                drag_val: None,
                num_edit: None,
                hs_ssid: String::new(),
                hs_pass: String::new(),
                hs_band: 0,
                hs_show_pass: false,
                hs_field: 0,
                hs_dirty: false,
                hs_synced: (String::new(), String::new(), 0),
                guide_open: false,
                guide_step: 0,
                stage_scene: 0,
                stage_mouse: std::cell::Cell::new(None),
                stage_rect: std::cell::Cell::new(D2D_RECT_F::default()),
                status: String::new(),
                status_ok: true,
                toast_on: false,
                toast_at: std::time::Instant::now(),
                reset_armed: false,
                more: Default::default(),
                step: Step::How,
                before: None,
                terms_ok: false,
                arm: None,
                drop: None,
                picker: None,
                near: Default::default(),
                near_said: String::new(),
                drop_t: None,
                drop_at: std::cell::Cell::new(rf(0.0, 0.0, 0.0, 0.0)),
                mem: scene::own_memory(),
                back: None,
                hero: None,
                wallpaper: Wallpaper::default(),
                gallery: Vec::new(),
                videos: Vec::new(),
                videos_gone: Vec::new(),
                live_note: None,
                recording: None,
                in_use: None,
                thumbs: Default::default(),
                over: RefCell::new(None),
                shown: None,
                page_clip: std::cell::Cell::new(rf(0.0, 0.0, 0.0, 0.0)),
                stage_pic: RefCell::new(None),
                stage_accent: std::cell::Cell::new([None; 2]),
                flies: false,
                sky_moving: false,
                sky_since: None,
                active: true,
                dir: model::install_dir(),
                icons: RefCell::new(Default::default()),
                shell_ok: model::shell_running(),
                live_sig: model::live_status_signature(),
                dark,
                scale,
                pal: palette(dark),
                cv: None,
                fonts,
                hits: RefCell::new(Vec::new()),
                logo: std::cell::Cell::new((0, HICON::default())),
            };
            app.themes_opened();
            app.background_opened();
            match app.pages[app.page].id {
                "performance" => {
                    crate::gamebar::refresh_async();
                    model::perf_stats::refresh_async();
                }
                "notch_edit" => {
                    model::notch_editor::begin_edit(&app.store);
                }
                "storage" => {
                    model::storage::ensure_drives();
                    if !model::storage::snapshot().scanned {
                        model::storage::scan_async();
                    }
                }
                "network" => {
                    model::net_info::refresh_async(true);
                    crate::qs_link::hotspot_refresh();
                }
                "about" => {
                    model::about_info::refresh_async(false);
                    model::net_info::refresh_async(false);
                }
                id if id == model::setup::PAGE => {
                    app.setup_opened();
                }
                _ => {}
            }
            app.rebuild();
            app.sky_clock();
            crate::updates::set_window(h);
            app.updates_opened();
            app.near_opened();
            *a.borrow_mut() = Some(app);
        });
        // T_CARET is started on demand by App::set_caret(true) so idle CPU stays ~0%.
        let _ = SetTimer(Some(h), T_LIVE, 2000, None);
        model::quick_window(h);
        if aside(h) {
            // A test looks at it.
        } else if !restore_window(h) {
            // Initial size 1120x760 DIP centered in the work area.
            let (ww, wh) = ((1120.0 * scale) as i32, (760.0 * scale) as i32);
            let mut work = RECT::default();
            let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            let x = work.left + ((work.right - work.left) - ww).max(0) / 2;
            let y = work.top + ((work.bottom - work.top) - wh).max(0) / 2;
            let _ = SetWindowPos(h, None, x, y, ww, wh, SWP_NOZORDER);
            crate::app_frame::show_first(h);
        }
        if wifi {
            // Once the window has its size: a new size closes open lists.
            let _ = PostMessageW(Some(h), crate::wifi::WM_WIFI, WPARAM(1), LPARAM(0));
        }
        run_window();
        // Window state and settings are already persisted in WM_CLOSE / on change. When no in-process
        // download or disk cleanup is running, terminate directly so software-rendered D3D11/WARP
        // teardown on GPU-less PCs does not stall exit for 4-6 seconds (R3).
        let busy = crate::updates::with(|s| s.busy()) || model::storage::snapshot().cleaning;
        if !busy {
            let _ = windows::Win32::System::Threading::TerminateProcess(
                windows::Win32::System::Threading::GetCurrentProcess(),
                0,
            );
        }
        APP.with(|a| a.borrow_mut().take());
        0
    }
}

