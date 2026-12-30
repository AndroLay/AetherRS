//! What the widgets ask the taskbar for. It is in the shell; `aetherwidgets.exe` has none, and every call does nothing there.

#[inline] pub(super) fn bar_on(p: crate::bar_plan::Part) -> bool { (crate::hooks::tb().bar_on)(p) }
#[inline] pub(super) fn tray_w() -> f32 { (crate::hooks::tb().tray_w)() }
#[inline] pub(super) fn along(pi: i32, x: i32, y: i32) -> i32 { (crate::hooks::tb().along)(pi, x, y) }
#[inline] pub(super) fn side_of(pi: i32) -> i32 { (crate::hooks::tb().side_of)(pi) }
#[inline] pub(super) fn bar_side() -> i32 { (crate::hooks::tb().bar_side)() }
#[inline] pub(super) fn second_edge() -> Option<i32> { (crate::hooks::tb().second_edge)() }
#[inline] pub(super) fn bar_part(p: crate::bar_plan::Part, ed: bool) -> Option<(i32, f32)> { (crate::hooks::tb().bar_part)(p, ed) }
#[inline] pub(super) fn hit_item(pi: i32, x: i32) -> i32 { (crate::hooks::tb().hit_item)(pi, x) }
#[inline] pub(super) fn app_bar_set_pos() { (crate::hooks::tb().app_bar_set_pos)(); }
#[inline] pub(super) fn set_mode(m: i32) { (crate::hooks::tb().set_mode)(m); }
#[inline] pub(super) fn start_anim() { (crate::hooks::tb().start_anim)(); }
#[inline] pub(super) fn tip_hide() { (crate::hooks::tb().tip_hide)(); }
#[inline] pub(super) fn draw_net(cx: f32, cy: f32) { (crate::hooks::tb().draw_net)(cx, cy); }
#[inline] pub(super) fn draw_task_view(cx: f32, cy: f32, sz: f32) { (crate::hooks::tb().draw_task_view)(cx, cy, sz); }
#[inline] pub(super) fn invalidate_pills(b: bool, t: bool) { crate::hooks::invalidate_pills(b, t); }
#[inline] pub(super) fn relayout() { crate::hooks::relayout(); }
