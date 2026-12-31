//! What a screen reader is told about a window that draws itself. AetherRS draws its buttons and texts; Windows sees
//! one empty picture. Here the picture gets its meaning back: the window says where things are that can be used, and
//! their names are the texts that were drawn there anyway.
//!
//! It costs nothing until a screen reader (or another helper) asks for the first time.

use crate::few::SortFew;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use windows::core::{implement, IUnknown, Interface, Result, BOOL, BSTR};
use windows::Win32::Foundation::{E_INVALIDARG, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, InvalidateRect};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayDestroy, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowTextW, KillTimer, PostMessageW, SetTimer, WM_APP, WM_CHAR, WM_GETOBJECT, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_NCDESTROY, WM_TIMER,
};

/// Sent to the window when a screen reader uses something: WPARAM = its id, LPARAM = 0 use it, 1 only go there,
/// 2 and more: set the slider to (LPARAM - 2) thousandths.
pub const WM_USE: u32 = WM_APP + 0x3A7;

/// Our timer in a window of somebody else's making.
const LATER: usize = 0xA7A7;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    Text,
    Button,
    /// On or off.
    Switch(bool),
    /// One of several; `true` = this one is chosen.
    Choice(bool),
    /// A page in a list of pages.
    Tab(bool),
    Edit,
    /// Value, smallest, largest.
    Slider(f64, f64, f64),
}

/// Left, top, right, bottom in the units the window draws with.
pub type Area = [f32; 4];

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Not 0, and the same as long as it is the same thing.
    pub id: i32,
    pub role: Role,
    pub at: Area,
    /// Said when nothing is written on it (a picture as a button).
    pub name: String,
    /// The name stays, whatever is written on it.
    pub fixed: bool,
    pub focused: bool,
    pub enabled: bool,
}

impl Item {
    pub fn new(id: i32, role: Role, at: Area) -> Self {
        Self { id, role, at, name: String::new(), fixed: false, focused: false, enabled: true }
    }
    pub fn named(mut self, name: &str) -> Self {
        self.name = crate::lang::tr(name).into_owned();
        self
    }
    /// The same, for something whose writing says little ("+", "\u{00D7}").
    pub fn called(self, name: &str) -> Self {
        Self { fixed: true, ..self.named(name) }
    }
}

/// A stable number for anything that can be printed.
pub fn id_of(what: &impl std::fmt::Debug) -> i32 {
    let mut h = 0x811C_9DC5u32;
    for b in format!("{what:?}").bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    // 0 is the window, and texts have the numbers below 0.
    ((h & 0x3FFF_FFFF) | 0x4000_0000) as i32
}

static ASKED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static WRITTEN: std::cell::RefCell<Vec<(String, Area)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether anybody listens. Windows skip all work here while nobody does.
pub fn asked() -> bool {
    ASKED.load(Ordering::Relaxed)
}

static REDRAW: std::sync::OnceLock<fn(HWND)> = std::sync::OnceLock::new();

/// How a window of this program is drawn again. Layered windows need this: WM_PAINT means nothing to them.
pub fn redraws(how: fn(HWND)) {
    let _ = REDRAW.set(how);
}

pub(crate) fn redraw(h: HWND) {
    match REDRAW.get() {
        Some(how) => how(h),
        // SAFETY: our own window; one that is gone gives an error.
        None => _ = unsafe { InvalidateRect(Some(h), None, false) },
    }
}

/// A new picture begins.
pub fn begin() {
    if asked() {
        WRITTEN.with(|w| w.borrow_mut().clear());
    }
}

/// A text was drawn. Signs of an icon font are no text.
pub fn wrote(text: &str, at: Area) {
    if !asked() || text.trim().is_empty() || text.chars().all(|c| ('\u{E000}'..='\u{F8FF}').contains(&c) || c.is_whitespace()) {
        return;
    }
    WRITTEN.with(|w| {
        let mut w = w.borrow_mut();
        // The same once more, a little lower, is only its shadow.
        let shadow = w.last().is_some_and(|(t, a)| t == text.trim() && (a[0] - at[0]).abs() < 4.0 && (a[1] - at[1]).abs() < 4.0);
        // Something draws without ever beginning a new picture: keep it small.
        if !shadow && w.len() < 4000 {
            w.push((text.trim().to_string(), at));
        }
    });
}

fn holds(outer: &Area, inner: &Area) -> bool {
    let (x, y) = ((inner[0] + inner[2].min(inner[0] + 40.0)) / 2.0, (inner[1] + inner[3]) / 2.0);
    x >= outer[0] && x <= outer[2] && y >= outer[1] && y <= outer[3]
}

/// Names for the things that can be used, from what is written on them, and the other texts between them.
/// `split`: what ends left of it (a list of pages) is read first.
pub fn read(mut items: Vec<Item>, written: &[(String, Area)], split: f32) -> Vec<Item> {
    for i in &mut items {
        let mut parts: Vec<&str> = Vec::new();
        for (t, a) in written {
            if holds(&i.at, a) && !parts.contains(&t.as_str()) {
                parts.push(t);
            }
        }
        if !parts.is_empty() && !i.fixed {
            i.name = parts.join(", ");
        }
    }
    for (n, (t, a)) in written.iter().enumerate() {
        if !items.iter().any(|i| i.role != Role::Text && holds(&i.at, a)) {
            items.push(Item { name: t.clone(), ..Item::new(-(n as i32) - 1, Role::Text, *a) });
        }
    }
    let place = |i: &Item| (i.at[2] > split, (i.at[1] / 6.0) as i32, i.at[0] as i32);
    items.sort_few_by_key(place);
    items.dedup_by_key(|i| i.id);
    items
}

struct Shared {
    window: isize,
    title: String,
    state: Mutex<State>,
}

struct State {
    items: Vec<Item>,
    scale: f32,
}

/// Gives things with the same number different ones. A screen reader asks for "the next after this number", so two with
/// one number would send it round in a circle for ever.
fn apart(items: &mut [Item]) {
    for n in 1..items.len() {
        let (before, rest) = items.split_at_mut(n);
        while before.iter().any(|i| i.id == rest[0].id) {
            rest[0].id = rest[0].id.wrapping_add(1);
        }
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn hwnd(&self) -> HWND {
        HWND(self.window as *mut _)
    }
    fn send(&self, id: i32, what: isize) -> Result<()> {
        // SAFETY: a message with two numbers to our own window; a window that is gone gives an error.
        unsafe { PostMessageW(Some(self.hwnd()), WM_USE, WPARAM(id as u32 as usize), LPARAM(what)) }
    }
}

/// The voice of one window.
pub struct Voice {
    shared: Arc<Shared>,
    /// It was drawn once more because somebody asked and nothing was known yet.
    drawn: std::cell::Cell<bool>,
}

impl Voice {
    pub fn new(window: HWND, title: &str) -> Self {
        let state = Mutex::new(State { items: Vec::new(), scale: 1.0 });
        Self { shared: Arc::new(Shared { window: window.0 as isize, title: title.to_string(), state }), drawn: Default::default() }
    }

    /// The answer to WM_GETOBJECT, when it is the question of a screen reader.
    pub fn answer(&self, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if lp.0 as i32 != UiaRootObjectId {
            return None;
        }
        let first = !ASKED.swap(true, Ordering::Relaxed);
        if first || self.shared.state().items.is_empty() && !self.drawn.replace(true) {
            // What is on the picture was not kept so far.
            redraw(self.shared.hwnd());
        }
        let root: IRawElementProviderSimple = Node { id: 0, of: self.shared.clone() }.into();
        // SAFETY: the numbers Windows sent, and our own provider.
        Some(unsafe { UiaReturnRawElementProvider(self.shared.hwnd(), wp, lp, &root) })
    }

    /// Everything that can be used, what is large first, and how many pixels a unit has.
    fn places(&self) -> (Vec<crate::walk::Place>, f32) {
        let s = self.shared.state();
        let used = s.items.iter().filter(|i| i.role != Role::Text);
        let mut all: Vec<_> = used.map(|i| crate::walk::Place { id: i.id, role: i.enabled.then_some(i.role), at: i.at }).collect();
        let size = |p: &crate::walk::Place| ((p.at[2] - p.at[0]) * (p.at[3] - p.at[1])) as i64;
        all.sort_few_by_key(|p| std::cmp::Reverse(size(p)));
        (all, s.scale)
    }

    /// After a picture: what can be used on it. The texts were noted while it was drawn.
    pub fn tell(&self, items: Vec<Item>, split: f32, scale: f32) {
        if !asked() {
            return;
        }
        // Throttle UIA tree/event broadcasts to <= 4 Hz so Windows Narrator never triggers a
        // 60fps COM/WM_GETOBJECT storm or desktop lag during animations and live counters.
        static LAST_UIA_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        // SAFETY: only a question to Windows.
        let now_ms = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        let prev_ms = LAST_UIA_MS.load(Ordering::Relaxed);
        // Where the keyboard is cannot wait: nobody draws again for it.
        let focus = |v: &[Item]| v.iter().find(|i| i.focused).map(|i| i.id);
        let moved = focus(&items) != focus(&self.shared.state().items);
        // Nor can the first picture of a window: nothing may ever change on it.
        let first = self.shared.state().items.is_empty();
        if !moved && !first && now_ms.saturating_sub(prev_ms) < 250 {
            // Perhaps this was the last picture for a long time (the end of an animation): look once more.
            // SAFETY: a timer of our own window; `voice_proc` answers and ends it.
            unsafe { SetTimer(Some(self.shared.hwnd()), LATER, 260, None) };
            return;
        }
        LAST_UIA_MS.store(now_ms, Ordering::Relaxed);
        let mut new = WRITTEN.with(|w| read(items, &w.borrow(), split));
        apart(&mut new);
        let old = {
            let mut s = self.shared.state();
            s.scale = scale;
            if s.items == new {
                return;
            }
            std::mem::replace(&mut s.items, new.clone())
        };
        // SAFETY: a plain question.
        if !unsafe { UiaClientsAreListening() }.as_bool() {
            return;
        }
        let node = |id| -> IRawElementProviderSimple { Node { id, of: self.shared.clone() }.into() };
        // SAFETY: events about our own window; a failed one is only not heard.
        unsafe {
            if !old.iter().map(|i| i.id).eq(new.iter().map(|i| i.id)) {
                let mut none = 0;
                let _ = UiaRaiseStructureChangedEvent(&node(0), StructureChangeType_ChildrenInvalidated, &mut none, 0);
            }
            for i in &new {
                let Some(was) = old.iter().find(|o| o.id == i.id) else { continue };
                if let (Role::Switch(a), Role::Switch(b)) = (was.role, i.role) {
                    if a != b {
                        let v = |on: bool| VARIANT::from(i32::from(on));
                        let _ = UiaRaiseAutomationPropertyChangedEvent(&node(i.id), UIA_ToggleToggleStatePropertyId, &v(a), &v(b));
                    }
                }
                if was.name != i.name && i.role != Role::Text {
                    let v = |s: &str| VARIANT::from(BSTR::from(s));
                    let _ = UiaRaiseAutomationPropertyChangedEvent(&node(i.id), UIA_NamePropertyId, &v(&was.name), &v(&i.name));
                }
            }
            if let Some(f) = focus(&new).filter(|f| Some(*f) != focus(&old)) {
                let _ = UiaRaiseAutomationEvent(&node(f), UIA_AutomationFocusChangedEventId);
            }
        }
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        if asked() {
            // SAFETY: tells Windows that nothing of this window may be asked any more.
            unsafe {
                let _ = UiaReturnRawElementProvider(self.shared.hwnd(), WPARAM(0), LPARAM(0), None);
            }
        }
    }
}

thread_local! {
    static VOICES: std::cell::RefCell<std::collections::HashMap<isize, Voice>> = std::cell::RefCell::default();
}

/// Gives one of Windows' own edit boxes a name, when no words stand beside it that Windows could find.
pub fn name_box(h: HWND, name: &str) {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    let name = crate::wide::to_wide_z(name);
    // SAFETY: a service of Windows on a thread with COM; the name ends with a zero.
    unsafe {
        let Ok(all) = CoCreateInstance::<_, IAccPropServices>(&CAccPropServices, None, CLSCTX_INPROC_SERVER) else { return };
        let _ = all.SetHwndPropStr(h, windows::Win32::UI::WindowsAndMessaging::OBJID_CLIENT.0 as u32, 0, Name_Property_GUID, crate::wide::pcw(&name));
    }
}

/// What is on the picture of a window now. The first call lets the window answer screen readers from then on.
/// `own`: the window acts on `WM_USE` itself. Otherwise using something is a click in its middle.
pub fn present(h: HWND, own: bool, split: f32, scale: f32, items: impl FnOnce() -> Vec<Item>) {
    let key = h.0 as isize;
    let known = VOICES.with(|v| v.borrow().contains_key(&key));
    if !known {
        if h.0.is_null() {
            return;
        }
        let mut b = [0u16; 128];
        // SAFETY: our own window; `b` lives for the call, and `voice_proc` is taken off with the window.
        let n = unsafe {
            if !SetWindowSubclass(h, Some(voice_proc), 0xA7, usize::from(own)).as_bool() {
                return;
            }
            GetWindowTextW(h, &mut b)
        };
        let title = String::from_utf16_lossy(&b[..n.max(0) as usize]);
        VOICES.with(|v| v.borrow_mut().insert(key, Voice::new(h, &title)));
    }
    if asked() {
        VOICES.with(|v| {
            if let Some(v) = v.borrow().get(&key) {
                v.tell(items(), split, scale);
            }
        });
    }
}

/// `present` for a window that is also used with the Tab key (see `walk`). The answer is where the frame belongs now.
/// Costs next to nothing until somebody asks or walks. What comes later in the list lies above.
pub fn offer(h: HWND, split: f32, scale: f32, items: impl Fn() -> Vec<Item>) -> Option<Area> {
    let here = crate::walk::shown(h, scale, || {
        items().into_iter().map(|i| crate::walk::Place { id: i.id, role: i.enabled.then_some(i.role), at: i.at }).collect()
    });
    present(h, false, split, scale, || {
        let mut all = items();
        if here.is_some() {
            all.iter_mut().for_each(|i| i.focused = here == Some((i.id, i.at)));
        }
        all
    });
    here.map(|h| h.1)
}

/// "ToggleHist(3)" is said as "Toggle Hist". Only for pictures without a word on them.
pub(crate) fn plain(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().take_while(|c| c.is_alphanumeric()) {
        if c.is_uppercase() && !out.is_empty() {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

unsafe extern "system" fn voice_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM, _: usize, own: usize) -> LRESULT {
    let key = h.0 as isize;
    match m {
        WM_GETOBJECT => {
            // Not while it is being changed; the question comes again.
            let a = VOICES.with(|v| v.try_borrow().ok().and_then(|v| v.get(&key).and_then(|v| v.answer(wp, lp))));
            if let Some(a) = a {
                return a;
            }
        }
        WM_TIMER if wp.0 == LATER => {
            // SAFETY: the timer that `tell` started.
            let _ = unsafe { KillTimer(Some(h), LATER) };
            redraw(h);
            return LRESULT(0);
        }
        WM_USE if own == 0 => {
            let all = VOICES.with(|v| v.borrow().get(&key).map(Voice::places));
            if let (Some((all, scale)), true) = (all, lp.0 != 1) {
                crate::walk::press(h, &all, wp.0 as u32 as i32, scale, (lp.0 >= 2).then(|| (lp.0 - 2) as f32 / 1000.0));
            }
            return LRESULT(0);
        }
        WM_KEYDOWN | WM_CHAR if own == 0 && crate::walk::offered(h) => {
            if m == WM_KEYDOWN && wp.0 == usize::from(VK_TAB.0) {
                // SAFETY: the message as Windows gave it.
                let (answer, took) = crate::walk::asked(h, || unsafe { DefSubclassProc(h, m, wp, lp) });
                return if !took && crate::walk::key(h, m, wp, lp) { LRESULT(0) } else { answer };
            }
            if crate::walk::key(h, m, wp, lp) {
                return LRESULT(0);
            }
        }
        WM_LBUTTONDOWN if own == 0 => crate::walk::mouse(h, lp),
        WM_NCDESTROY => {
            // SAFETY: put there by `present`.
            let _ = unsafe { RemoveWindowSubclass(h, Some(voice_proc), 0xA7) };
            drop(VOICES.with(|v| v.borrow_mut().remove(&key)));
            crate::walk::gone(h);
        }
        _ => {}
    }
    // SAFETY: the message as Windows gave it.
    unsafe { DefSubclassProc(h, m, wp, lp) }
}

/// The window (0) or one thing in it.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IInvokeProvider,
    IToggleProvider,
    ISelectionItemProvider,
    IRangeValueProvider
)]
struct Node {
    id: i32,
    of: Arc<Shared>,
}

/// "There is none": no error, and nothing in the answer.
fn none<T>() -> Result<T> {
    Err(windows::core::Error::empty())
}

/// The thing is no longer on the screen.
fn gone() -> windows::core::Error {
    windows::core::Error::from_hresult(windows::core::HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

impl Node {
    fn item(&self) -> Result<Item> {
        self.of.state().items.iter().find(|i| i.id == self.id).cloned().ok_or_else(gone)
    }
    fn at<T: Interface + From<Node>>(&self, id: i32) -> T {
        Node { id, of: self.of.clone() }.into()
    }
    fn origin(&self) -> (f64, f64) {
        let mut p = POINT::default();
        // SAFETY: `p` lives for the call.
        let _ = unsafe { ClientToScreen(self.of.hwnd(), &mut p) };
        (f64::from(p.x), f64::from(p.y))
    }
}

impl IRawElementProviderSimple_Impl for Node_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        if self.id == 0 {
            return none();
        }
        let i = self.item()?;
        #[allow(non_upper_case_globals)]
        match (pattern, i.role) {
            (UIA_InvokePatternId, Role::Button | Role::Edit) => self.at::<IInvokeProvider>(self.id).cast(),
            (UIA_TogglePatternId, Role::Switch(_)) => self.at::<IToggleProvider>(self.id).cast(),
            (UIA_SelectionItemPatternId, Role::Choice(_) | Role::Tab(_)) => self.at::<ISelectionItemProvider>(self.id).cast(),
            (UIA_RangeValuePatternId, Role::Slider(..)) => self.at::<IRangeValueProvider>(self.id).cast(),
            _ => none(),
        }
    }

    fn GetPropertyValue(&self, what: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let text = |s: &str| Ok(VARIANT::from(BSTR::from(s)));
        if self.id == 0 {
            #[allow(non_upper_case_globals)]
            return match what {
                UIA_NamePropertyId => text(&self.of.title),
                UIA_ControlTypePropertyId => Ok(VARIANT::from(UIA_WindowControlTypeId.0)),
                UIA_IsKeyboardFocusablePropertyId => Ok(VARIANT::from(true)),
                _ => Ok(VARIANT::default()),
            };
        }
        let i = self.item()?;
        #[allow(non_upper_case_globals)]
        match what {
            UIA_NamePropertyId => text(&i.name),
            UIA_AutomationIdPropertyId => text(&format!("{:x}", i.id)),
            UIA_ControlTypePropertyId => Ok(VARIANT::from(
                match i.role {
                    Role::Text => UIA_TextControlTypeId,
                    Role::Button => UIA_ButtonControlTypeId,
                    Role::Switch(_) => UIA_CheckBoxControlTypeId,
                    Role::Choice(_) => UIA_RadioButtonControlTypeId,
                    Role::Tab(_) => UIA_TabItemControlTypeId,
                    Role::Edit => UIA_EditControlTypeId,
                    Role::Slider(..) => UIA_SliderControlTypeId,
                }
                .0,
            )),
            UIA_IsEnabledPropertyId => Ok(VARIANT::from(i.enabled)),
            UIA_HasKeyboardFocusPropertyId => Ok(VARIANT::from(i.focused)),
            UIA_IsKeyboardFocusablePropertyId => Ok(VARIANT::from(i.role != Role::Text)),
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => Ok(VARIANT::from(true)),
            _ => Ok(VARIANT::default()),
        }
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        if self.id != 0 {
            return none();
        }
        // SAFETY: our own window.
        unsafe { UiaHostProviderFromHwnd(self.of.hwnd()) }
    }
}

impl IRawElementProviderFragment_Impl for Node_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let next = {
            let s = self.of.state();
            let here = s.items.iter().position(|i| i.id == self.id);
            #[allow(non_upper_case_globals)]
            match (to, self.id) {
                (NavigateDirection_FirstChild, 0) => s.items.first().map(|i| i.id),
                (NavigateDirection_LastChild, 0) => s.items.last().map(|i| i.id),
                (_, 0) => None,
                (NavigateDirection_Parent, _) => Some(0),
                (NavigateDirection_NextSibling, _) => here.and_then(|h| s.items.get(h + 1)).map(|i| i.id),
                (NavigateDirection_PreviousSibling, _) => here.and_then(|h| h.checked_sub(1)).and_then(|h| s.items.get(h)).map(|i| i.id),
                _ => None,
            }
        };
        next.map_or_else(none, |id| Ok(self.at(id)))
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        if self.id == 0 {
            return none(); // Windows makes it from the window
        }
        // SAFETY: two whole numbers in an array made for two; the caller gets it and destroys it.
        unsafe {
            let a = SafeArrayCreateVector(VT_I4, 0, 2);
            if a.is_null() {
                return Err(windows::Win32::Foundation::E_OUTOFMEMORY.into());
            }
            for (n, v) in [UiaAppendRuntimeId as i32, self.id].iter().enumerate() {
                if let Err(e) = SafeArrayPutElement(a, &(n as i32), std::ptr::from_ref(v).cast()) {
                    let _ = SafeArrayDestroy(a);
                    return Err(e);
                }
            }
            Ok(a)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let (x, y) = self.origin();
        if self.id == 0 {
            let mut r = Default::default();
            // SAFETY: `r` lives for the call.
            unsafe { GetClientRect(self.of.hwnd(), &mut r)? };
            return Ok(UiaRect { left: x, top: y, width: f64::from(r.right), height: f64::from(r.bottom) });
        }
        let i = self.item()?;
        let k = f64::from(self.of.state().scale);
        let [l, t, r, b] = i.at.map(|v| f64::from(v) * k);
        Ok(UiaRect { left: x + l, top: y + t, width: (r - l).max(0.0), height: (b - t).max(0.0) })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        none()
    }

    fn SetFocus(&self) -> Result<()> {
        if self.id == 0 { Ok(()) } else { self.of.send(self.id, 1) }
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.at(0))
    }
}

impl IRawElementProviderFragmentRoot_Impl for Node_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let (ox, oy) = self.origin();
        let hit = {
            let s = self.of.state();
            let k = f64::from(s.scale).max(0.1);
            let (x, y) = (((x - ox) / k) as f32, ((y - oy) / k) as f32);
            let on = |i: &&Item| x >= i.at[0] && x < i.at[2] && y >= i.at[1] && y < i.at[3];
            // The smallest one: a button on a card, not the card.
            let size = |i: &&Item| ((i.at[2] - i.at[0]) * (i.at[3] - i.at[1])) as i64;
            s.items.iter().filter(on).min_by_key(size).map_or(0, |i| i.id)
        };
        Ok(self.at(hit))
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let f = self.of.state().items.iter().find(|i| i.focused).map(|i| i.id);
        f.map_or_else(none, |id| Ok(self.at(id)))
    }
}

impl IInvokeProvider_Impl for Node_Impl {
    fn Invoke(&self) -> Result<()> {
        self.item()?;
        self.of.send(self.id, 0)
    }
}

impl IToggleProvider_Impl for Node_Impl {
    fn Toggle(&self) -> Result<()> {
        self.item()?;
        self.of.send(self.id, 0)
    }
    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(if self.item()?.role == Role::Switch(true) { ToggleState_On } else { ToggleState_Off })
    }
}

impl ISelectionItemProvider_Impl for Node_Impl {
    fn Select(&self) -> Result<()> {
        self.item()?;
        self.of.send(self.id, 0)
    }
    fn AddToSelection(&self) -> Result<()> {
        self.Select()
    }
    fn RemoveFromSelection(&self) -> Result<()> {
        Err(E_INVALIDARG.into()) // one is always chosen
    }
    fn IsSelected(&self) -> Result<BOOL> {
        Ok(matches!(self.item()?.role, Role::Choice(true) | Role::Tab(true)).into())
    }
    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        Ok(self.at(0))
    }
}

impl Node {
    fn slider(&self) -> Result<(f64, f64, f64)> {
        match self.item()?.role {
            Role::Slider(v, lo, hi) => Ok((v, lo, hi)),
            _ => Err(gone()),
        }
    }
}

impl IRangeValueProvider_Impl for Node_Impl {
    fn SetValue(&self, v: f64) -> Result<()> {
        let (_, lo, hi) = self.slider()?;
        if !(lo..=hi).contains(&v) {
            return Err(E_INVALIDARG.into());
        }
        self.of.send(self.id, 2 + ((v - lo) / (hi - lo).max(1e-9) * 1000.0).round() as isize)
    }
    fn Value(&self) -> Result<f64> {
        Ok(self.slider()?.0)
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok((!self.item()?.enabled).into())
    }
    fn Maximum(&self) -> Result<f64> {
        Ok(self.slider()?.2)
    }
    fn Minimum(&self) -> Result<f64> {
        Ok(self.slider()?.1)
    }
    fn LargeChange(&self) -> Result<f64> {
        let (_, lo, hi) = self.slider()?;
        Ok((hi - lo) / 10.0)
    }
    fn SmallChange(&self) -> Result<f64> {
        let (_, lo, hi) = self.slider()?;
        Ok(((hi - lo) / 100.0).max(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_are_named_by_what_is_written_on_them() {
        let w = [("Theme".to_string(), [20.0, 10.0, 200.0, 30.0]), ("Dark".to_string(), [300.0, 10.0, 360.0, 30.0]), ("Appearance".to_string(), [20.0, 0.0, 90.0, 8.0])];
        let row = Item::new(id_of(&"row"), Role::Button, [10.0, 9.0, 400.0, 40.0]);
        let close = Item::new(id_of(&"close"), Role::Button, [500.0, 0.0, 520.0, 20.0]).named("Close");
        let v = read(vec![row, close], &w, 0.0);
        let names: Vec<_> = v.iter().map(|i| (i.name.as_str(), i.role)).collect();
        assert_eq!(names, [("Appearance", Role::Text), ("Close", Role::Button), ("Theme, Dark", Role::Button)]);
    }

    #[test]
    fn a_plus_sign_does_not_take_the_name() {
        let w = [("+".to_string(), [0.0, 0.0, 20.0, 20.0])];
        let more = Item::new(1, Role::Button, [0.0, 0.0, 20.0, 20.0]).called("An hour later");
        assert_eq!(read(vec![more], &w, 0.0)[0].name, "An hour later");
    }

    #[test]
    fn numbers_of_things_are_stable_and_never_the_window() {
        assert_eq!(id_of(&("Row", 3)), id_of(&("Row", 3)));
        assert_ne!(id_of(&("Row", 3)), id_of(&("Row", 4)));
        assert!(id_of(&"x") > 0);
    }

    #[test]
    fn no_two_things_share_a_number() {
        let same = |n| Item::new(n, Role::Button, [0.0; 4]);
        let mut v = vec![same(7), same(7), same(8), same(7)];
        apart(&mut v);
        assert_eq!(v.iter().map(|i| i.id).collect::<Vec<_>>(), [7, 8, 9, 10]);
    }
}
