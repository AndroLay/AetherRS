//! Accessibility of the Alt+Tab panel (MSAA / IAccessible).
//!
//! Child id 0 = the panel (LIST); children 1..=n = cards (LISTITEM) in the order of `Lists::items`. Only for Alt+Tab. A
//! client (e.g. a screen reader) gets it through WM_GETOBJECT.

use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, DISPATCH_FLAGS, DISPPARAMS, EXCEPINFO, IDispatch, IDispatch_Impl,
    ITypeInfo,
};
use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4};
use windows::Win32::UI::Accessibility::{IAccessible, IAccessible_Impl, LresultFromObject, NotifyWinEvent};
use windows::core::BSTR;
use aether_shell_rt::prelude::*;
use super::alttab::{at_reset_active, sw_commit, sw_select};
use super::cards::sw_label;
use super::draw::{ov_pt_in, ov_render};
use super::input::ov_hit_item;
use super::state::{OV_SWITCH, lists, ov};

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
    if ov().mode.get() == OV_SWITCH {
        lists().items.borrow().len() as i32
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

/// The screen rectangle of child `c`: panel = Overlay::rc; card = Overlay::rc + the card's place in the window.
fn acc_rect(c: i32) -> Option<RECT> {
    if !acc_ok(c) {
        return None;
    }
    let base = ov().rc.get();
    if c == ACC_CHILDID_SELF {
        return Some(base);
    }
    let items = lists().items.borrow();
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
    let items = lists().items.borrow();
    items.get((c - 1) as usize).map(sw_label)
}

/// The selected child as VT_I4 (from 1), or VT_EMPTY when there is none.
fn acc_sel_var() -> VARIANT {
    let s = ov().sel.get();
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
        if ov().sel.get() == c - 1 {
            st |= ACC_ST_SELECTED | ACC_ST_FOCUSED;
        }
        if let Some(r) = acc_rect(c) {
            let b = ov().rc.get();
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
        if ov().shown.get() {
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
        let b = ov().rc.get();
        if ov().mode.get() != OV_SWITCH || !ov_pt_in(&b, xleft, ytop) {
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
        ov().sel.set(c - 1);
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
pub(super) fn ov_wm_getobject(wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if ov().mode.get() != OV_SWITCH || lp.0 as i32 != ACC_OBJID_CLIENT || !ov_acc_com_ready() {
        return None;
    }
    let acc: IAccessible = OvAcc.into();
    Some(unsafe { LresultFromObject(&IAccessible::IID, wp, &acc) })
}

/// Tells accessibility clients that another card is selected (EVENT_OBJECT_SELECTION). Don't call it while a RefCell
/// is borrowed mutably: a client can call back through WM_GETOBJECT.
pub(super) fn ov_acc_sel_changed() {
    let ui = ov().ui.get();
    if ov().mode.get() != OV_SWITCH || !ov().shown.get() || ui.0.is_null() {
        return;
    }
    let sel = ov().sel.get();
    if sel < 0 {
        return;
    }
    unsafe { NotifyWinEvent(ACC_EVT_SELECTION, ui, ACC_OBJID_CLIENT, sel + 1) };
}
