// ---------- Accessibility of the Alt+Tab panel (MSAA / IAccessible) ----------
// Child id 0 = the panel (LIST); children 1..=n = cards (LISTITEM) in the order of OV_ITEMS. Only in SWITCH mode. A
// client (e.g. a screen reader) gets it through WM_GETOBJECT.

const ACC_OBJID_CLIENT: i32 = -4;
const ACC_CHILDID_SELF: i32 = 0;
const ACC_ROLE_LIST: i32 = 0x21;
const ACC_ROLE_LISTITEM: i32 = 0x22;
const ACC_ST_SELECTED: i32 = 0x2;
const ACC_ST_FOCUSED: i32 = 0x4;
const ACC_ST_SELECTABLE: i32 = 0x0020_0000;
const ACC_ST_OFFSCREEN: i32 = 0x0001_0000;
const ACC_NAV_NEXT: i32 = 5;
const ACC_NAV_PREV: i32 = 6;
const ACC_NAV_FIRST: i32 = 7;
const ACC_NAV_LAST: i32 = 8;
const ACC_SELFLAG_TAKESELECTION: i32 = 2;
const ACC_EVT_SELECTION: u32 = 0x8006;

/// 0 = not tried yet, 1 = ready (STA), 2 = failed (the thread is an MTA already; accessibility is off).
static ACC_COM: SyncCell<Cell<u8>> = SyncCell::new(Cell::new(0));

/// Enters an STA once for the UI thread. No CoUninitialize: the UI thread lives as long as the process.
fn ov_acc_com_ready() -> bool {
    if ACC_COM.get() == 0 {
        let ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        ACC_COM.set(if ok { 1 } else { 2 });
    }
    ACC_COM.get() == 1
}

/// A VARIANT with VT_I4.
fn acc_var_i4(v: i32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: std::mem::ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_I4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { lVal: v },
            }),
        },
    }
}

/// The child id a client asks for. Anything but VT_I4 means the object itself (0).
fn acc_child_of(v: &VARIANT) -> i32 {
    unsafe {
        let inner = &v.Anonymous.Anonymous;
        if inner.vt == VT_I4 {
            inner.Anonymous.lVal
        } else {
            ACC_CHILDID_SELF
        }
    }
}

/// The number of children. Zero outside SWITCH mode.
fn acc_count() -> i32 {
    if OV_MODE.get() == OV_SWITCH {
        OV_ITEMS.borrow().len() as i32
    } else {
        0
    }
}

/// Does `c` mean the panel (0) or an existing card (1..=n)?
fn acc_ok(c: i32) -> bool {
    c == ACC_CHILDID_SELF || (c >= 1 && c <= acc_count())
}

fn acc_err() -> windows::core::Error {
    windows::core::Error::from(E_INVALIDARG)
}

/// The screen rectangle of child `c`: panel = OV_RC; card = OV_RC + the card's place in the window.
fn acc_rect(c: i32) -> Option<RECT> {
    if !acc_ok(c) {
        return None;
    }
    let base = OV_RC.get();
    if c == ACC_CHILDID_SELF {
        return Some(base);
    }
    let items = OV_ITEMS.borrow();
    let it = items.get((c - 1) as usize)?;
    Some(RECT {
        left: base.left + it.card.left,
        top: base.top + it.card.top,
        right: base.left + it.card.right,
        bottom: base.top + it.card.bottom,
    })
}

fn acc_name(c: i32) -> Option<String> {
    if c == ACC_CHILDID_SELF {
        return Some("App switcher".to_string());
    }
    if !acc_ok(c) {
        return None;
    }
    let items = OV_ITEMS.borrow();
    items.get((c - 1) as usize).map(sw_label)
}

/// The selected child as VT_I4 (from 1), or VT_EMPTY when there is none.
fn acc_sel_var() -> VARIANT {
    let s = OV_SEL.get();
    if s >= 0 && s < acc_count() {
        acc_var_i4(s + 1)
    } else {
        VARIANT::default()
    }
}

/// The IAccessible object of the Alt+Tab panel. It has no state: everything is read from OV_* when it is called.
#[windows::core::implement(IAccessible)]
struct OvAcc;

impl IDispatch_Impl for OvAcc_Impl {
    fn GetTypeInfoCount(&self) -> windows::core::Result<u32> {
        Ok(0)
    }
    fn GetTypeInfo(&self, _itinfo: u32, _lcid: u32) -> windows::core::Result<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }
    fn GetIDsOfNames(
        &self,
        _riid: *const GUID,
        _rgsznames: *const PCWSTR,
        _cnames: u32,
        _lcid: u32,
        _rgdispid: *mut i32,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(
        &self,
        _dispidmember: i32,
        _riid: *const GUID,
        _lcid: u32,
        _wflags: DISPATCH_FLAGS,
        _pdispparams: *const DISPPARAMS,
        _pvarresult: *mut VARIANT,
        _pexcepinfo: *mut EXCEPINFO,
        _puargerr: *mut u32,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IAccessible_Impl for OvAcc_Impl {
    fn accParent(&self) -> windows::core::Result<IDispatch> {
        Err(E_NOTIMPL.into())
    }
    fn accChildCount(&self) -> windows::core::Result<i32> {
        Ok(acc_count())
    }
    fn get_accChild(&self, _varchild: &VARIANT) -> windows::core::Result<IDispatch> {
        Err(E_NOTIMPL.into())
    }
    fn get_accName(&self, varchild: &VARIANT) -> windows::core::Result<BSTR> {
        acc_name(acc_child_of(varchild)).map(BSTR::from).ok_or_else(acc_err)
    }
    fn get_accValue(&self, _varchild: &VARIANT) -> windows::core::Result<BSTR> {
        Err(E_NOTIMPL.into())
    }
    fn get_accDescription(&self, _varchild: &VARIANT) -> windows::core::Result<BSTR> {
        Err(E_NOTIMPL.into())
    }
    fn get_accRole(&self, varchild: &VARIANT) -> windows::core::Result<VARIANT> {
        let c = acc_child_of(varchild);
        if !acc_ok(c) {
            return Err(acc_err());
        }
        Ok(acc_var_i4(if c == ACC_CHILDID_SELF { ACC_ROLE_LIST } else { ACC_ROLE_LISTITEM }))
    }
    fn get_accState(&self, varchild: &VARIANT) -> windows::core::Result<VARIANT> {
        let c = acc_child_of(varchild);
        if !acc_ok(c) {
            return Err(acc_err());
        }
        if c == ACC_CHILDID_SELF {
            return Ok(acc_var_i4(0));
        }
        let mut st = ACC_ST_SELECTABLE;
        if OV_SEL.get() == c - 1 {
            st |= ACC_ST_SELECTED | ACC_ST_FOCUSED;
        }
        if let Some(r) = acc_rect(c) {
            let b = OV_RC.get();
            if r.right <= b.left || r.left >= b.right || r.bottom <= b.top || r.top >= b.bottom {
                st |= ACC_ST_OFFSCREEN;
            }
        }
        Ok(acc_var_i4(st))
    }
    fn get_accHelp(&self, _varchild: &VARIANT) -> windows::core::Result<BSTR> {
        Err(E_NOTIMPL.into())
    }
    fn get_accHelpTopic(&self, _pszhelpfile: *mut BSTR, _varchild: &VARIANT) -> windows::core::Result<i32> {
        Err(E_NOTIMPL.into())
    }
    fn get_accKeyboardShortcut(&self, _varchild: &VARIANT) -> windows::core::Result<BSTR> {
        Err(E_NOTIMPL.into())
    }
    fn get_accDefaultAction(&self, varchild: &VARIANT) -> windows::core::Result<BSTR> {
        let c = acc_child_of(varchild);
        if !acc_ok(c) {
            return Err(acc_err());
        }
        if c == ACC_CHILDID_SELF {
            return Err(E_NOTIMPL.into());
        }
        Ok(BSTR::from("Select"))
    }
    fn accFocus(&self) -> windows::core::Result<VARIANT> {
        Ok(acc_sel_var())
    }
    fn accSelection(&self) -> windows::core::Result<VARIANT> {
        Ok(acc_sel_var())
    }
    fn accSelect(&self, flagsselect: i32, varchild: &VARIANT) -> windows::core::Result<()> {
        let c = acc_child_of(varchild);
        if (flagsselect & ACC_SELFLAG_TAKESELECTION) == 0 || c < 1 || !acc_ok(c) {
            return Err(acc_err());
        }
        sw_select(c - 1);
        if OV_SHOWN.get() {
            ov_render();
        }
        Ok(())
    }
    fn accLocation(
        &self,
        pxleft: *mut i32,
        pytop: *mut i32,
        pcxwidth: *mut i32,
        pcyheight: *mut i32,
        varchild: &VARIANT,
    ) -> windows::core::Result<()> {
        let r = acc_rect(acc_child_of(varchild)).ok_or_else(acc_err)?;
        unsafe {
            if !pxleft.is_null() {
                *pxleft = r.left;
            }
            if !pytop.is_null() {
                *pytop = r.top;
            }
            if !pcxwidth.is_null() {
                *pcxwidth = r.right - r.left;
            }
            if !pcyheight.is_null() {
                *pcyheight = r.bottom - r.top;
            }
        }
        Ok(())
    }
    fn accNavigate(&self, navdir: i32, varstart: &VARIANT) -> windows::core::Result<VARIANT> {
        let c = acc_child_of(varstart);
        if !acc_ok(c) {
            return Err(acc_err());
        }
        let n = acc_count();
        let r = match navdir {
            ACC_NAV_FIRST if c == ACC_CHILDID_SELF && n > 0 => acc_var_i4(1),
            ACC_NAV_LAST if c == ACC_CHILDID_SELF && n > 0 => acc_var_i4(n),
            ACC_NAV_NEXT if c >= 1 && c < n => acc_var_i4(c + 1),
            ACC_NAV_PREV if c > 1 => acc_var_i4(c - 1),
            _ => VARIANT::default(),
        };
        Ok(r)
    }
    fn accHitTest(&self, xleft: i32, ytop: i32) -> windows::core::Result<VARIANT> {
        let b = OV_RC.get();
        if OV_MODE.get() != OV_SWITCH || !ov_pt_in(&b, xleft, ytop) {
            return Ok(VARIANT::default());
        }
        let (hi, _) = ov_hit_item(xleft - b.left, ytop - b.top);
        Ok(if hi >= 0 { acc_var_i4(hi + 1) } else { acc_var_i4(ACC_CHILDID_SELF) })
    }
    fn accDoDefaultAction(&self, varchild: &VARIANT) -> windows::core::Result<()> {
        let c = acc_child_of(varchild);
        if !acc_ok(c) {
            return Err(acc_err());
        }
        if c == ACC_CHILDID_SELF {
            return Err(E_NOTIMPL.into());
        }
        OV_SEL.set(c - 1);
        at_reset_active();
        sw_commit(0);
        Ok(())
    }
    fn put_accName(&self, _varchild: &VARIANT, _szname: &BSTR) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn put_accValue(&self, _varchild: &VARIANT, _szvalue: &BSTR) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }
}

/// Answers WM_GETOBJECT for the panel's client object. None = not handled (passed on to DefWindowProcW).
fn ov_wm_getobject(wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if OV_MODE.get() != OV_SWITCH || lp.0 as i32 != ACC_OBJID_CLIENT || !ov_acc_com_ready() {
        return None;
    }
    let acc: IAccessible = OvAcc.into();
    Some(unsafe { LresultFromObject(&IAccessible::IID, wp, &acc) })
}

/// Tells accessibility clients that another card is selected (EVENT_OBJECT_SELECTION). Don't call it while a RefCell
/// is borrowed mutably: a client can call back through WM_GETOBJECT.
fn ov_acc_sel_changed() {
    let ui = OV_UI.get();
    if OV_MODE.get() != OV_SWITCH || !OV_SHOWN.get() || ui.0.is_null() {
        return;
    }
    let sel = OV_SEL.get();
    if sel < 0 {
        return;
    }
    unsafe { NotifyWinEvent(ACC_EVT_SELECTION, ui, ACC_OBJID_CLIENT, sel + 1) };
}

/// window procedure of the class `AetherRSTasks` (message window, overlay UI, click-through layers, HUD).
unsafe extern "system" fn tk_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == WM_GETOBJECT && h == OV_UI.get() {
        if let Some(r) = ov_wm_getobject(wp, lp) {
            return r;
        }
    }
    match m {
        WM_NCHITTEST => {
            if h == OV_TH.get() || h == OV_BG.get() || h == HUD.get() {
                return LRESULT(HTTRANSPARENT as isize); // clicks pass through to OV_UI
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let _ = unsafe { ValidateRect(Some(h), None) };
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MOUSEMOVE | WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
            if h == OV_UI.get() {
                let x = (lp.0 & 0xFFFF) as i16 as i32; // GET_X_LPARAM
                let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32; // GET_Y_LPARAM
                ov_mouse(m, x, y);
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            if h == OV_UI.get() && OV_MODE.get() == OV_TV && TV_RENAME_IDX.get() >= 0 {
                let ch = wp.0 as u16;
                let mut buf = TV_RENAME_BUF.borrow_mut();
                if crate::text_edit::typed("tv-rename", &mut buf, ch, 48) {
                    drop(buf);
                    ov_render();
                }
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            if TV_DRAG_ITEM.get() >= 0 {
                TV_DRAG_ITEM.set(-1);
                TV_DRAG_ON.set(false);
                tv_sync_thumbs();
                ov_render();
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            if h == OV_UI.get() && OV_MODE.get() == OV_SWITCH {
                let up = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 > 0;
                sw_step(if up { -1 } else { 1 }, false);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            if h == OV_UI.get() {
                OV_TRACK.set(false);
                OV_HOT.set(-1);
                OV_DK_HOT.set(-1);
                ov_render();
            }
            return LRESULT(0);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if h == OV_UI.get() {
                tv_key(wp.0 as u16);
            }
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            if h == OV_UI.get() && (wp.0 & 0xFFFF) as u32 == WA_INACTIVE && OV_MODE.get() == OV_TV {
                tk_post(TK_TASKVIEW, 2);
            }
            return LRESULT(0);
        }
        WM_W12_WALL => {
            crate::features::desktop::window::desk_wall_apply(
                wp,
                HBITMAP(lp.0 as *mut std::ffi::c_void),
                // The UWP host may drop the old desktop window now.
                crate::features::windows_compat::store_host::desk_painted,
            );
            return LRESULT(0);
        }
        WM_W12_TASK => {
            tk_task(wp.0 as i32, lp.0);
            return LRESULT(0);
        }
        WM_TIMER => {
            // The timers are always set on TK_MSG, so they are removed from there.
            let id = wp.0;
            aether_core::anim::beat_end(TK_MSG.get(), id);
            if id == TKT_SWSHOW as usize {
                sw_show();
            } else if id == TKT_SWFADE as usize {
                sw_fade_tick();
            } else if id == TKT_SWGLIDE as usize {
                sw_glide_tick();
            } else if id == TKT_SWOUT as usize {
                sw_out_tick();
            } else if id == TKT_FOCUS as usize {
                vd_focus_now();
            } else if id == TKT_HUD as usize {
                let hud = HUD.get();
                if !hud.0.is_null() {
                    let _ = unsafe { DestroyWindow(hud) };
                    HUD.set(ov_null());
                }
                if OV_MODE.get() == OV_NONE {
                    release_mem();
                    trim_soon();
                }
            } else if id == TKT_TVREBUILD as usize {
                tv_relayout();
            } else if id == TKT_TVANIM as usize {
                tv_anim_tick();
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// Registers the class and makes the hidden message window.
fn tk_create() {
    // SAFETY: WNDCLASSEXW is plain data; zero means None/null for every pointer and handle.
    let mut wc: WNDCLASSEXW = unsafe { std::mem::zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.style = CS_DBLCLKS;
    wc.lpfnWndProc = Some(tk_proc);
    wc.hInstance = HI.get();
    wc.lpszClassName = w!("AetherRSTasks");
    // SAFETY: IDC_ARROW is a system cursor.
    if let Ok(cur) = unsafe { LoadCursorW(None, IDC_ARROW) } {
        wc.hCursor = cur;
    }
    // Fails when an earlier shell mode registered the class already, which is fine.
    let _ = unsafe { RegisterClassExW(&wc) };
    let tk = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("AetherRSTasks"),
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(HI.get()),
            None,
        )
    }
    .unwrap_or_default();
    TK_MSG.set(tk);
}

/// `TasksStart`: the message window, then the virtual desktop state, wallpaper and gestures.
pub fn tasks_start() {
    if !TK_MSG.get().0.is_null() {
        return;
    }
    tk_create();
    vd_recover();
    vd_scan();
    crate::features::wallpaper::picture::desk_wall_load();
    crate::features::snap::gestures::gest_start(); // touchpad gestures: nothing happens with [gestures] enabled=0 or without a touchpad
}

/// stops gestures, closes the overlay, shows hidden windows again, then cleans up.
pub fn tasks_stop() {
    crate::features::snap::gestures::gest_stop(); // first, so that no new gesture arrives meanwhile
    ov_close();
    let n = VD_N.get().max(0) as usize;
    {
        let mut vd = VD.borrow_mut();
        for i in 0..n {
            if vd[i].hid {
                let _ = unsafe { ShowWindowAsync(vd[i].h, SW_SHOWNA) };
                vd[i].hid = false;
            }
        }
    }
    VD_N.set(0);
    VD_COUNT.set(1);
    VD_CUR.set(0);
    vd_save(); // without hidden entries the file vdesk-hidden is deleted
    WALL_GEN.fetch_add(1, Ordering::SeqCst); // a wallpaper that arrives late is ignored (`desk_wall_apply`)
    AT_STATE.set(W12AltTab::default());
    let hud = HUD.get();
    if !hud.0.is_null() {
        let _ = unsafe { DestroyWindow(hud) };
        HUD.set(ov_null());
    }
    let tk = TK_MSG.get();
    if !tk.0.is_null() {
        let _ = unsafe { DestroyWindow(tk) };
        TK_MSG.set(ov_null());
    }
}

/// called from the keyboard hook (its own thread); only reads state and posts WM_W12_TASK. Result: 0 = pass, 1 =
/// swallow, 2 = swallow + a Win combination (the caller makes sure that Start doesn't open).
pub fn tasks_key(k: &KBDLLHOOKSTRUCT, wp: usize, win_down: bool) -> i32 {
    if TK_MSG.get().0.is_null() {
        return 0;
    }
    let vk = k.vkCode;
    let down = wp == WM_KEYDOWN as usize || wp == WM_SYSKEYDOWN as usize;
    // SAFETY: GetAsyncKeyState only reads the state of a key.
    let ctrl = unsafe { GetAsyncKeyState(VK_CONTROL.0 as i32) } < 0;
    let shift = unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) } < 0;
    let alt = (k.flags.0 & LLKHF_ALTDOWN.0) != 0;
    if win_down && down {
        let a = w12_win_task_key(vk, ctrl, shift, alt);
        if a != W12WK_NONE {
            match a {
                W12WK_TASKVIEW => tk_post(TK_TASKVIEW, 0),
                W12WK_DESK_PREV => tk_post(TK_DESK_GO, -1),
                W12WK_DESK_NEXT => tk_post(TK_DESK_GO, 1),
                W12WK_DESK_NEW => tk_post(TK_DESK_NEW, 0),
                W12WK_DESK_CLOSE => tk_post(TK_DESK_CLOSE, 0),
                W12WK_MOVE_PREV => tk_post(TK_MOVE_WIN, -1),
                W12WK_MOVE_NEXT => tk_post(TK_MOVE_WIN, 1),
                _ => {}
            }
            return 2;
        }
    }
    let mut st = AT_STATE.get();
    // Correct the Alt state when its release was missed (e.g. Alt+Tab open, then the screen was locked), so that the
    // next keys aren't swallowed and the panel doesn't stay open.
    if (st.state == 1 || st.state == 2)
        && !w12_is_alt_vk(vk)
        && unsafe { GetAsyncKeyState(0x12) } >= 0
    {
        if st.state == 1 {
            tk_post(TK_SW_CANCEL, 0);
        }
        st.state = 0;
    }
    let alt_vk = st.alt_vk; // read it first: w12_alt_tab_key resets the state on COMMIT
    let a = w12_alt_tab_key(&mut st, vk, down, alt, shift, ctrl);
    AT_STATE.set(st);
    match a {
        W12AT_STEP_FWD => tk_post(TK_SW_STEP, 1),
        W12AT_STEP_BACK => tk_post(TK_SW_STEP, -1),
        W12AT_UP => tk_post(TK_SW_STEP, SW_VSTEP_UP),
        W12AT_DOWN => tk_post(TK_SW_STEP, SW_VSTEP_DOWN),
        W12AT_CANCEL => tk_post(TK_SW_CANCEL, 0),
        W12AT_COMMIT => tk_post(TK_SW_COMMIT, alt_vk as isize),
        _ => {}
    }
    if a == W12AT_PASS {
        0
    } else {
        1
    }
}

/// Offscreen pictures of the Alt+Tab styles with made-up windows (debug builds; see `widgets_preview`).
/// Live previews are drawn by Windows and stay empty here.
#[cfg(debug_assertions)]
pub fn switcher_preview(dir: &str, light: bool) {
    let sys = std::env::var("SystemRoot").unwrap_or_default();
    let bin = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned())).unwrap_or_default();
    let mut apps = Vec::new();
    for (name, exe) in [
        ("Notepad", format!("{bin}\\aethernotepad.exe")),
        ("Files", format!("{bin}\\aetherfiles.exe")),
        ("Calculator", format!("{bin}\\aethercalc.exe")),
        ("Command Prompt", format!("{sys}\\System32\\cmd.exe")),
        ("Settings", format!("{bin}\\aethersettings.exe")),
        ("Photos", format!("{bin}\\aetherphotos.exe")),
        ("Clock", format!("{bin}\\aetherclock.exe")),
    ] {
        apps.push(App { name: name.into(), exe, ..Default::default() });
    }
    *APPS.borrow_mut() = apps;
    let Ok(h) = (unsafe {
        CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, Some(HI.get()), None)
    }) else {
        return;
    };
    OV_UI.set(h);
    OV_MODE.set(OV_SWITCH);
    OV_SHOWN.set(true);
    let titles = ["Shopping list.txt", "Downloads", "Calculator", "Build output", "Widgets", "Harbour sketch.png", "Focus sessions"];
    for (style, tag) in [(1, "icons"), (2, "reel"), (3, "carousel"), (4, "list"), (0, "previews")] {
        ALT_STYLE.set(style);
        let items = titles
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let mut it = ov_item_new(ov_null());
                it.app = i as i32;
                it.asp = 1.6;
                for (d, c) in it.title.iter_mut().zip(t.encode_utf16()) {
                    *d = c;
                }
                it
            })
            .collect();
        *OV_ITEMS.borrow_mut() = items;
        OV_SEL.set(1);
        for (sub, pos) in [("", 1.0f32), ("-rolling", 1.5)] {
            if pos != 1.0 && !alt::scrolls(style) {
                continue;
            }
            SW_POS.set(pos);
            let (mw, mh) = (1920.0, 1200.0);
            let (w, hh) = sw_layout(mw, mh);
            OV_RC.set(ov_rc(0, 0, w.round() as i32, hh.round() as i32));
            sw_load_icons();
            SW_ALPHA.set(255);
            SW_ENTER.set(1.0);
            ov_render_switch();
            let name = format!("{}-alttab-{tag}{sub}.bmp", if light { "l" } else { "d" });
            super::notch::preview_save(&std::path::Path::new(dir).join(name), w.round() as i32, hh.round() as i32);
        }
    }
    OV_MODE.set(OV_NONE);
    OV_ITEMS.borrow_mut().clear();
    OV_UI.set(ov_null());
    let _ = unsafe { DestroyWindow(h) };
}

/// Opens every Alt+Tab style over three real windows and moves through them (`aetherwidgets.exe --selftest`).
#[cfg(debug_assertions)]
pub fn switcher_selftest(pump: &dyn Fn(u64)) -> bool {
    tk_create(); // only the window: the virtual desktop state belongs to the running shell
    // The switcher skips its own process, so the windows belong to another one.
    let Some(mut other) = std::env::current_exe().ok().and_then(|p| std::process::Command::new(p).arg("--selftest-windows").spawn().ok()) else {
        return false;
    };
    pump(1200);
    let mut ok = true;
    for style in 0..=alt::STYLE_LAST {
        for anim in [alt::ANIM_AUTO, alt::ANIM_SLIDE, alt::ANIM_ZOOM, alt::ANIM_NONE] {
            ALT_STYLE.set(style);
            ALT_ANIM.set(anim);
            sw_step(1, false);
            let n = OV_ITEMS.borrow().len();
            pump(60);
            for _ in 0..4 {
                sw_step(1, false);
                pump(25);
            }
            sw_step(-1, false);
            sw_vstep(true);
            sw_vstep(false);
            pump(350);
            let (sel, pos, e) = (OV_SEL.get(), SW_POS.get(), SW_ENTER.get());
            let rc = OV_RC.get();
            let mut wr = RECT::default();
            let _ = unsafe { GetWindowRect(OV_UI.get(), &mut wr) };
            let settled = SW_ROLL.get().is_none() && e >= 1.0 && SW_ALPHA.get() == 255 && wr.left == rc.left && wr.top == rc.top;
            let at = !alt::scrolls(style) || pos == sel as f32;
            let thumbs = OV_ITEMS.borrow().iter().filter(|i| i.th != 0 && i.live).count();
            let want = if matches!(style, alt::STYLE_ICONS | alt::STYLE_LIST) { 0 } else { n };
            let good = n > 0 && OV_SHOWN.get() && settled && at && thumbs == want;
            ok &= good;
            if !good || anim == alt::ANIM_AUTO {
                println!("{} alt+tab style {style} anim {anim}: {n} cards, {thumbs} previews, selected {sel}, at {pos}, settled {settled}", if good { "ok  " } else { "FAIL" });
            }
            ov_close();
            pump(20);
        }
    }
    let _ = other.kill();
    ok
}

/// The other half of `switcher_selftest`: three plain windows for half a minute.
#[cfg(debug_assertions)]
pub fn selftest_windows() {
    for i in 0..3 {
        let t = to_wide_z(&format!("Test window {i}"));
        let st = windows::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW | WS_VISIBLE;
        let _ = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), pcw(&t), st, 100 * i, 80 * i, 700, 450, None, None, None, None) };
    }
    let end = Instant::now() + std::time::Duration::from_secs(30);
    let mut m = windows::Win32::UI::WindowsAndMessaging::MSG::default();
    while Instant::now() < end {
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&m) };
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
