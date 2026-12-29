// Create the notch window once, when the feature is on (or recover if its HWND was lost).
pub fn notch_create() {
    if !NOTCH_ON.get() {
        return;
    }
    if nt_alive() {
        return;
    }
    if !NT_WND.get().0.is_null() {
        crate::log::log("notch: window was lost, recreating");
        NT_WND.set(HWND(std::ptr::null_mut()));
        NT_SHOWN.set(false);
        NT_POLL_MS.set(0);
    }
    // SAFETY: WNDCLASSEXW is a POD struct; zero means None/null for every pointer and handle.
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(notch_proc);
    wc.hInstance = HI.get();
    wc.lpszClassName = w!("AetherRSShellNotch");
    // SAFETY: IDC_ARROW is a system cursor.
    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        wc.hCursor = cur;
    }
    // Fails when the class is already registered by an earlier call: ignored (same as C).
    let _ = unsafe { RegisterClassExW(&wc) };
    let h = match unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("AetherRSShellNotch"),
            w!(""),
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            Some(HI.get()),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };
    NT_WND.set(h);
    // our own layered window (prop "w12l"): w12_invalidate sends WM_W12_RENDER, not a raw InvalidateRect.
    // SAFETY: h is the window just created; HANDLE(1) is only a property marker.
    let _ = unsafe { SetPropW(h, w!("w12l"), Some(HANDLE(1usize as *mut std::ffi::c_void))) };
    NT_START.set(nt_tick64());
    *NT_LAST_TITLE.borrow_mut() = MEDIA.borrow().title;
    // SAFETY: MSG is the main message window; id NT_HOTKEY is only used by the notch.
    let _ = unsafe {
        RegisterHotKey(
            Some(MSG.get()),
            NT_HOTKEY,
            HOT_KEY_MODIFIERS(MOD_WIN.0 | MOD_ALT.0 | MOD_NOREPEAT.0),
            'N' as u32,
        )
    };
    // SAFETY: NT_BRI_GUID lives for the call; the main message window is the recipient.
    let reg = unsafe {
        RegisterPowerSettingNotification(HANDLE(MSG.get().0), &NT_BRI_GUID, DEVICE_NOTIFY_WINDOW_HANDLE)
    };
    NT_BRI_REG.set(reg.unwrap_or(HPOWERNOTIFY(0)));
    nt_shelf_register_drop(h);
    super::island_host::start();
    super::shell_downloads::start();
    notch_sync();
    pm_sync();
    aether_core::pe_info::wake_clock_alarms_if_any();
}

/// Register Island hooks into `super::hooks` (called by `aethershell.exe` and `aetherisland.exe`;
/// never called by `aetherwidgets.exe` so LTO strips the entire notch module from Widgets).
pub fn register_island_hooks() {
    use super::hooks;
    hooks::H_NOTCH_PAGES_LOAD.set(pages_load);
    hooks::H_NOTCH_MEDIA.set(notch_media);
    hooks::H_NOTCH_INVAL.set(notch_invalidate);
    hooks::H_NOTCH_BAT_ALERT.set(notch_battery_alert);
    hooks::H_NOTCH_PLUG.set(notch_plug);
    hooks::H_NOTCH_ENTER_EDIT.set(notch_enter_edit);
    hooks::H_NOTCH_OPEN_NOTIFS.set(notch_open_notifications);
    hooks::H_FOCUS_VIEW.set(focus_view);
    hooks::H_FOCUS_PHASE.set(focus_phase);
    hooks::H_FOCUS_TOGGLE.set(focus_toggle);
    hooks::H_FOCUS_RESET.set(focus_reset);
    hooks::H_FOCUS_END_DUE.set(focus_end_if_due);
}

// Release the notch window and its system registrations.
pub fn notch_destroy() {
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    nt_shelf_unregister_drop(h);
    // SAFETY: the hotkey id and message window are the same as at registration.
    let _ = unsafe { UnregisterHotKey(Some(MSG.get()), NT_HOTKEY) };
    let reg = NT_BRI_REG.get();
    if reg.0 != 0 {
        // SAFETY: the handle comes from RegisterPowerSettingNotification.
        let _ = unsafe { UnregisterPowerSettingNotification(reg) };
        NT_BRI_REG.set(HPOWERNOTIFY(0));
    }
    NT_SHOWN.set(false);
    NT_POLL_MS.set(0);
    // SAFETY: h is the notch window created by notch_create.
    if unsafe { IsWindow(Some(h)) }.as_bool() {
        let _ = unsafe { DestroyWindow(h) };
    }
    NT_WND.set(HWND(std::ptr::null_mut()));
    *NT_ROUND.borrow_mut() = None;
}

/// Zero-cost periodic liveness check (every 10 s): only acts if the notch window was lost or polling stopped.
pub fn notch_watchdog() {
    if QUITTING.get() || !NOTCH_ON.get() {
        return;
    }
    if !nt_alive() {
        notch_create();
        return;
    }
    if NT_SHOWN.get() && NT_FS_MODE.get() != 1 && NT_POLL_MS.get() == 0 {
        nt_poll_arm(160);
    }
}

/// Self-healing sync after settings, theme, DPI, display, or sleep changes.
/// Recreates the notch if its window was lost, re-arms edge polling, and re-asserts position & Z-order.
pub fn notch_ensure() {
    if QUITTING.get() {
        return;
    }
    if !NOTCH_ON.get() {
        if !NT_WND.get().0.is_null() {
            notch_destroy();
        }
        return;
    }
    if !nt_alive() {
        notch_create();
        return;
    }
    notch_sync();
    if NT_SHOWN.get() {
        let h = NT_WND.get();
        if NT_STATE.get() == NT_IDLE {
            let vis = unsafe { IsWindowVisible(h) }.as_bool();
            let want_vis = nt_always();
            let t = nt_target(NT_IDLE);
            let to = NT_TO.get();
            if vis != want_vis || (t.w - to.w).abs() > 0.5 || (t.h - to.h).abs() > 0.5 {
                nt_idle_apply();
            } else if want_vis {
                unsafe {
                    let _ = SetWindowPos(
                        h,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    );
                }
                notch_render();
            }
        } else {
            unsafe {
                let _ = SetWindowPos(
                    h,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
            }
            notch_invalidate();
        }
        if NT_FS_MODE.get() != 1 && NT_POLL_MS.get() == 0 {
            nt_poll_arm(160);
        }
    }
}

/// Effective notch mode: 0 = normal, 1 = full screen (notifications & status only), 2 = full screen (media too).
static NT_FS_MODE: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));

/// User setting for the kind of full screen in front (0 hide, 1 notifications, 2 notifications + media).
pub(crate) fn nt_fs_policy() -> u8 {
    match super::state::FS_KIND.get() {
        1 => super::state::NOTCH_FS_VIDEO.get(),
        _ => super::state::NOTCH_FS_GAME.get(),
    }
}

/// true = full screen in "notifications only" mode: no media peek, media island, or cursor zone.
fn nt_fs_quiet() -> bool {
    NT_FS_MODE.get() == 1
}

// Shown unless exiting or full screen with the "hide" setting.
// Called from ApplyPills when the focus/full-screen state changes.
pub fn notch_sync() {
    if NOTCH_ON.get() && !QUITTING.get() && !nt_alive() {
        notch_create();
        return;
    }
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    let fs = FULLSCREEN.get();
    let pol = if fs { nt_fs_policy() } else { 0 };
    let want = !QUITTING.get() && (!fs || pol > 0);
    let mode = if fs && want { pol } else { 0 };
    if want == NT_SHOWN.get() && mode == NT_FS_MODE.get() {
        if want {
            if mode != 1 && NT_POLL_MS.get() == 0 {
                nt_poll_arm(160);
            }
            if NT_STATE.get() == NT_IDLE && nt_always() && !unsafe { IsWindowVisible(h) }.as_bool() {
                unsafe {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                    let _ = SetWindowPos(
                        h,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    );
                }
                notch_render();
            }
        }
        return;
    }
    NT_FS_MODE.set(mode);
    if want && NT_SHOWN.get() {
        // may still show, only the mode changes (entering/leaving full screen): a HUD/notification that is
        // showing is left to finish on its own; other states return to idle.
        if NT_STATE.get() != NT_HUD {
            if NT_STATE.get() == NT_OPEN {
                nt_close(false);
            }
            nt_go(NT_IDLE);
        }
        nt_idle_apply();
        nt_poll_arm(if mode == 1 { 0 } else { 160 });
        if mode != 1 {
            nt_live_sync();
        }
        return;
    }
    if !want {
        if NT_STATE.get() == NT_OPEN {
            // SAFETY: the timers and window styles belong to this notch window.
            let _ = unsafe { KillTimer(Some(h), 3) };
            let ex = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) };
            unsafe { SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize) };
        }
        // SAFETY: removing timers and mouse capture on this notch window.
        aether_core::anim::beat_end(h, 1);
        nt_boost_set(false);
        let _ = unsafe { KillTimer(Some(h), 2) };
        let _ = unsafe { KillTimer(Some(h), 6) };
        if unsafe { GetCapture() } == h {
            let _ = unsafe { ReleaseCapture() };
        }
    }
    // "may show"; in the idle state the window stays hidden until the hot zone triggers
    NT_SHOWN.set(want);
    NT_STATE.set(NT_IDLE);
    super::media_worker::set_tl_hot(false);
    NT_PREV.set(NT_IDLE);
    NT_T.set(1.0);
    NT_HOV.set(-1);
    NT_DOWN.set(-1);
    NT_EDGE.set(EdgeHold::default());
    NT_TO.set(nt_target(NT_IDLE));
    // SAFETY: h is a valid notch window.
    if want && NOTCH_ALWAYS.get() && mode == 0 {
        // notchalways=1: the idle line stays visible at the top center edge (not over video/games)
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        notch_render();
    } else {
        let _ = unsafe { ShowWindow(h, SW_HIDE) };
    }
    // hidden or "notifications only": no cursor zone polling at all
    nt_poll_arm(if want && mode != 1 { 160 } else { 0 });
    if want {
        nt_live_sync(); // back from full screen: the compact media island shows again right away when playing
        nt_notif_next(); // notifications queued before hiding
    }
}

// Notch shortcut: open or close the island.
/// Open the notch on its notification list.
pub fn notch_open_notifications() {
    if NOTCH_ON.get() && !nt_alive() {
        notch_create();
    }
    if nt_alive() && NT_SHOWN.get() {
        nt_open(NTT_NOTIF);
    }
}

pub fn notch_hotkey() {
    if NOTCH_ON.get() && !nt_alive() {
        notch_create();
    }
    if !nt_alive() || !NT_SHOWN.get() {
        return;
    }
    if NT_STATE.get() == NT_OPEN {
        nt_close(true);
    } else {
        nt_open(nt_main_tab());
    }
}

/// Open the Notch directly in inline Edit Mode (no desktop zoom-out; triggered from Settings or shortcut).
pub fn notch_enter_edit() {
    if NOTCH_ON.get() && !nt_alive() {
        notch_create();
    }
    if !nt_alive() || !NT_SHOWN.get() {
        return;
    }
    NT_SET.set(false);
    NT_EDIT.set(true);
    nt_open(nt_main_tab());
    nt_refit();
    nt_inval();
}

// Media changed (MediaChanged): a new song that is playing triggers a 3-second peek.
pub fn notch_media() {
    if NT_WND.get().0.is_null() {
        return;
    }
    let (new_track, title, status) = {
        let m = MEDIA.borrow();
        let same = nt_title_eq(&m.title, &NT_LAST_TITLE.borrow()[..]);
        (m.title[0] != 0 && !same, m.title, m.status)
    };
    *NT_LAST_TITLE.borrow_mut() = title;
    // play/pause changes (4 <-> 5) also trigger a peek, like a new song
    if new_track && NOTCH_LYRICS.get() {
        nt_lyr_want(); // new song: search lyrics on a background thread (lyrics.rs); the result arrives via WM_W12_LYRIC
    }
    let prev = NT_PLAY_PREV.get();
    NT_PLAY_PREV.set(status);
    let toggled = (prev == 4 && status == 5) || (prev == 5 && status == 4);
    if status == 5 && prev != 5 {
        NT_PAUSE_T0.set(nt_tick64());
    }
    // only when media may show by itself (notchlive); otherwise it waits until the notch is opened
    if NOTCH_HUD.get()
        && NOTCH_LIVE.get()
        && !nt_fs_quiet()
        && ((new_track && status == 4) || toggled)
        && nt_tick64().wrapping_sub(NT_START.get()) > 8000
        && NT_STATE.get() != NT_OPEN
        && !(NT_STATE.get() == NT_PEEK && NT_HOVER_PEEK.get())
    {
        nt_show_temp(NT_PEEK, 3000);
    }
    nt_live_sync();
    notch_invalidate();
}

// Sync the persistent compact island with the media state. Playing: show compact. Stopped: back to idle,
// unless a peek, hover, or another state is running and will handle it itself.
fn nt_live_sync() {
    if NT_WND.get().0.is_null() || !NT_SHOWN.get() {
        return;
    }
    let st = NT_STATE.get();
    // notchmedtemp=1: the island is not forced to stay; only the 3-second peek (notch_media) shows it
    // full screen (mode 2): media only peeks, it does not stay over video/games
    if nt_live_on() && !NOTCH_MEDIA_TEMP.get() && NT_FS_MODE.get() == 0 {
        if st == NT_IDLE {
            nt_go(NT_PEEK);
        }
    } else if st == NT_PEEK && !NT_HOVER_PEEK.get() && !NT_FULL.get() {
        nt_go(NT_IDLE);
    }
    nt_viz_sync();
}

// Timer 6 (120 ms) is active only while media plays and the compact island shows; it animates the visualizer bars.
// Timer 7 (one-shot) closes the paused media island after NT_PAUSE_MS.
fn nt_viz_sync() {
    let h = NT_WND.get();
    if h.0.is_null() {
        return;
    }
    let playing = MEDIA.borrow().status == 4;
    // timer 6 is also used to redraw changing lyric lines (full island)
    if (nt_compact() || nt_lyric_line().is_some()) && NT_STATE.get() == NT_PEEK && playing {
        // SAFETY: h is the notch window already created; timer 6 is only used here.
        unsafe { SetTimer(Some(h), 6, 55, None) };
    } else {
        // SAFETY: KillTimer only uses the notch window handle and timer id.
        let _ = unsafe { KillTimer(Some(h), 6) };
    }
    if !playing && nt_live_on() {
        let left_ms = NT_PAUSE_MS.saturating_sub(nt_tick64().wrapping_sub(NT_PAUSE_T0.get()));
        // SAFETY: h is the notch window already created; timer 7 is only used here.
        unsafe { SetTimer(Some(h), 7, left_ms.max(1) as u32, None) };
    } else {
        // SAFETY: KillTimer only uses the notch window handle and timer id.
        let _ = unsafe { KillTimer(Some(h), 7) };
    }
}

fn nt_viz_tick() {
    let h = NT_WND.get();
    if !NT_SHOWN.get() || !nt_live_on() || NT_STATE.get() != NT_PEEK || MEDIA.borrow().status != 4 {
        // SAFETY: KillTimer only uses the notch window handle and timer id.
        let _ = unsafe { KillTimer(Some(h), 6) };
        return;
    }
    if nt_compact() || nt_lyric_line().is_some() {
        nt_inval();
    }
}

// Charger plugged/unplugged (called by battery_update, core_c1.rs): a short message in the island.
pub fn notch_plug(charging: bool, pct: i32) {
    let away = NT_WND.get().0.is_null();
    if !NOTCH_HUD.get() || !away && !NT_SHOWN.get() || pct < 0 {
        return;
    }
    let _ = nt_sound(if charging { "in" } else { "out" });
    let msg = if charging {
        format!("Charging \u{00B7} {}%", pct)
    } else {
        format!("Charger unplugged \u{00B7} {}%", pct)
    };
    if away {
        return super::popups::message(&msg, if charging { 0xE945 } else { 0xE83F }, false, 3000);
    }
    nt_set_msg(&msg);
    NT_MSG_WARN.set(false);
    NT_MSG_GLYPH.set(if charging { NT_GLYPH_CHG } else { 0 });
    NT_HUD_KIND.set(HUD_MSG);
    if NT_STATE.get() == NT_OPEN {
        nt_inval();
    } else {
        nt_show_temp(NT_HUD, 3000);
    }
}

// Volume changed (WM_VOLCHG). Not shown while Quick Settings is open.
pub fn notch_volume(prev_vol: i32, prev_mute: bool) {
    let st = NT_STATE.get();
    if NT_SHOWN.get() && (st == NT_OPEN || (st == NT_HUD && NT_HUD_KIND.get() == HUD_VOL)) {
        nt_inval();
    }
    let apart = super::popups::hud();
    if !NOTCH_HUD.get()
        || NT_WND.get().0.is_null() && !apart
        || prev_vol < 0
        || VOL.get() < 0
        || (prev_vol == VOL.get() && prev_mute == MUTE.get())
        || PANEL_OPEN.get() == PN_QS
    {
        return;
    }
    if apart {
        return super::popups::volume();
    }
    NT_HUD_KIND.set(HUD_VOL);
    nt_show_temp(NT_HUD, 1500);
}

// Brightness changed (WM_POWERBROADCAST, PBT_POWERSETTINGCHANGE). The first notification = initial value,
// not shown. lp is a POWERBROADCAST_SETTING.
pub fn notch_power(lp: LPARAM) {
    let apart = super::popups::hud();
    if NT_WND.get().0.is_null() && !apart || lp.0 == 0 {
        return;
    }
    // SAFETY: lp points to a POWERBROADCAST_SETTING that is valid during WM_POWERBROADCAST;
    // Data is read as u32 only when DataLength >= 4.
    let (guid, len, raw) = unsafe {
        let s = lp.0 as *const POWERBROADCAST_SETTING;
        let len = (*s).DataLength;
        let guid = (*s).PowerSetting;
        let raw = if len >= 4 {
            std::ptr::read_unaligned(std::ptr::addr_of!((*s).Data) as *const u32)
        } else {
            0
        };
        (guid, len, raw)
    };
    if guid != NT_BRI_GUID || len < 4 {
        return;
    }
    let v = raw as i32;
    if !NT_BRI_INIT.get() {
        NT_BRI_INIT.set(true);
        NT_BRI.set(v);
        return;
    }
    if v == NT_BRI.get() {
        return;
    }
    NT_BRI.set(v);
    // 2026-11-15: brightness HUD also in the default mode (user request: all alerts through the notch).
    if !NOTCH_HUD.get() || PANEL_OPEN.get() == PN_QS {
        return;
    }
    if apart {
        return super::popups::brightness(v);
    }
    NT_HUD_KIND.set(HUD_BRI);
    nt_show_temp(NT_HUD, 1500);
}

// Low battery warning: called by BatteryUpdate. false = cannot show yet; the caller defers the
// warning.
pub fn notch_battery_alert(pct: i32) -> bool {
    if NOTCH_HUD.get() && NT_WND.get().0.is_null() {
        let _ = nt_sound("low");
        super::popups::message(&format!("Battery {}% \u{2014} connect the charger", pct), 0xE850, pct <= 5, 6000);
        return true;
    }
    if !NOTCH_HUD.get() || NT_WND.get().0.is_null() || !NT_SHOWN.get() {
        return false;
    }
    let _ = nt_sound("low");
    nt_set_msg(&format!("Battery {}% \u{2014} connect the charger", pct));
    NT_MSG_WARN.set(pct <= 5);
    NT_MSG_GLYPH.set(0);
    NT_HUD_KIND.set(HUD_MSG);
    if NT_STATE.get() == NT_OPEN {
        nt_inval();
    } else {
        nt_show_temp(NT_HUD, 6000);
    }
    true
}

// Copy text into NT_MSG (String), cut at 95 characters (Copy(g_ntMsg, ..., 96) in C).
fn nt_set_msg(text: &str) {
    *NT_MSG.borrow_mut() = text.chars().take(95).collect();
    NT_ALERT_RED.set(false);
    *NT_MSG_APP.borrow_mut() = None;
}


