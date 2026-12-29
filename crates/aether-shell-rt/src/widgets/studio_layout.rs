// ============================================================================
// 3-Panel Desktop Customization Studio rendered inside `AetherRSEditStage`:
//   - Top Studio Bar: Widgets | Taskbar mode switch, live status, Undo/Redo/Layouts/Cancel/Done
//   - Left Panel: Searchable, categorized, scrollable Widgets or Taskbar Parts (click or drag to desktop)
//   - Center-Bottom Live Desktop Stage: Real DWM preview with live selection highlight, drag & resize
//   - Right Panel: Live Properties Inspector for the selected widget or taskbar (incl. Magnification)
// All panels animate smoothly in/out via `ST_CLOCK` synchronized with the desktop zoom animation.
// ============================================================================

/// Pure geometric layout of the 3-Panel Studio (in logical DIPs relative to monitor origin).
#[derive(Clone, Copy, Debug)]
pub struct StudioLayout {
    pub top: aether_core::canvas::Rect,
    pub left: aether_core::canvas::Rect,
    pub right: aether_core::canvas::Rect,
    pub stage_box: aether_core::canvas::Rect,
    pub footer: aether_core::canvas::Rect,
}

/// Compute non-overlapping Studio layout in logical DIPs for a monitor of size `(w, h)` (full 3-panel form).
pub fn studio_compute_layout(w: f32, h: f32) -> StudioLayout {
    studio_compute_layout_ex(w, h, true, true, false, false)
}

/// Dynamic Collapsible Canvas-First layout (Studio v2): when Left Library Drawer is closed,
/// the Live Desktop Preview expands to ~72–90% of window width cleanly.
pub fn studio_compute_layout_ex(
    w: f32,
    h: f32,
    left_open: bool,
    right_open: bool,
    presets_open: bool,
    bottom_collapsed: bool,
) -> StudioLayout {
    use aether_core::canvas::Rect as CR;
    let margin = 12.0f32;
    let top_h = 48.0f32;
    let dock_h = if bottom_collapsed {
        36.0f32
    } else if presets_open {
        118.0f32
    } else {
        48.0f32
    };
    let side_w = if w >= 1440.0 {
        304.0
    } else if w >= 1200.0 {
        272.0
    } else {
        (w * 0.235).clamp(216.0, 254.0)
    };
    let panel_top = top_h + 10.0;
    let panel_bot = (h - margin).max(panel_top + 120.0);
    let left = if left_open {
        CR { left: margin, top: panel_top, right: margin + side_w, bottom: panel_bot }
    } else {
        CR { left: margin, top: panel_top, right: margin, bottom: panel_bot }
    };
    let right = if right_open {
        CR { left: w - margin - side_w, top: panel_top, right: w - margin, bottom: panel_bot }
    } else {
        CR { left: w - margin, top: panel_top, right: w - margin, bottom: panel_bot }
    };
    let stage_l = if left_open { left.right + 14.0 } else { margin + 12.0 };
    let stage_r = (if right_open { right.left - 14.0 } else { w - margin - 12.0 }).max(stage_l + 140.0);
    let footer_t = (h - dock_h - 10.0).max(panel_top + 110.0);
    let stage_box = CR { left: stage_l, top: panel_top + 4.0, right: stage_r, bottom: footer_t - 8.0 };
    let footer = CR { left: stage_l, top: footer_t, right: stage_r, bottom: h - 10.0 };
    StudioLayout {
        top: CR { left: 0.0, top: 0.0, right: w, bottom: top_h },
        left,
        right,
        stage_box,
        footer,
    }
}

fn studio_layout_now(w: f32, h: f32) -> StudioLayout {
    let st = STUDIO.borrow();
    studio_compute_layout_ex(w, h, st.left_open, st.right_open, st.presets_open, st.bottom_collapsed)
}

/// Pure computation of the top-anchored live desktop pose `(left_px, top_px, scale)` for the 3-panel layout.
pub fn studio_stage_pose(mon: &RECT, dpi_scale: f32) -> (f32, f32, f32) {
    let k_dpi = dpi_scale.max(0.5);
    let (mw, mh) = ((mon.right - mon.left) as f32, (mon.bottom - mon.top) as f32);
    let lay = studio_compute_layout(mw / k_dpi, mh / k_dpi);
    studio_pose_for_layout(mon, k_dpi, lay)
}

/// Live Collapsible Canvas-First pose used by Desktop Studio v2 (expands to 72–90% width when Left Drawer is closed).
pub fn studio_stage_pose_live(mon: &RECT, dpi_scale: f32) -> (f32, f32, f32) {
    let k_dpi = dpi_scale.max(0.5);
    let (mw, mh) = ((mon.right - mon.left) as f32, (mon.bottom - mon.top) as f32);
    let lay = studio_layout_now(mw / k_dpi, mh / k_dpi);
    studio_pose_for_layout(mon, k_dpi, lay)
}

fn studio_pose_for_layout(mon: &RECT, k_dpi: f32, lay: StudioLayout) -> (f32, f32, f32) {
    let (mw, mh) = ((mon.right - mon.left) as f32, (mon.bottom - mon.top) as f32);
    let bx = lay.stage_box.left * k_dpi;
    let by = lay.stage_box.top * k_dpi;
    let bw = (lay.stage_box.right - lay.stage_box.left).max(120.0) * k_dpi;
    let bh = (lay.stage_box.bottom - lay.stage_box.top).max(90.0) * k_dpi;
    let scale = (bw / mw.max(1.0)).min((bh - 62.0 * k_dpi).max(60.0) / mh.max(1.0)).clamp(0.24, 0.90);
    let pw = mw * scale;
    let ph = mh * scale;
    let ox = mon.left as f32 + bx + (bw - pw) * 0.5;
    // Leave clean room above (26 DIPs) for LIVE DESKTOP PREVIEW pill and below (36 DIPs) for the floating action toolbar.
    let top_pad = 26.0 * k_dpi;
    let extra = (bh - 62.0 * k_dpi - ph).max(0.0);
    let oy = mon.top as f32 + by + top_pad + extra * 0.45;
    (ox, oy, scale)
}

#[derive(Clone, Debug, PartialEq)]
enum StudioHit {
    ModeWidgets,
    ModeTaskbar,
    Undo,
    Redo,
    Layouts,
    Cancel,
    Done,
    Search,
    Cat(usize),
    LeftCard(usize),
    BarPart(usize),
    SelPrev,
    SelNext,
    PropSurface(u8),
    PropCorner(u8),
    PropCardSize(u8),
    PropScaleDelta(i32),
    PropScalePreset(u16),
    PropOpacity(u8),
    PropOpacityDelta(i32),
    PropFontDelta(i32),
    PropFlip24h,
    PropFlipSeconds,
    PropFlipDate,
    ToggleLeftDrawer,
    ToggleRightDrawer,
    TogglePresetsPopover,
    ToggleBottomDock,
    OpenWallpaper,
    PropAccent(i32), // -1 = Auto, 0..N = swatch, 99 = Custom picker
    PropBorder,
    PropShadow,
    PropAlign(u8), // 0=TL, 1=TC, 2=TR, 3=BL, 4=BC, 5=BR, 6=Auto
    PropDuplicate,
    PropReset,
    PropRemove,
    BarStep(i32),
    BarEdge(i32),
    BarMode(i32),
    BarAlign(i32),
    BarHide(i32),
    BarHideDelayVal(i32),
    BarShowDelayVal(i32),
    BarEdgeActToggle,
    BarTopHide(i32),
    BarTopHideDelayVal(i32),
    BarTopEdgeActToggle,
    BarIconSizeVal(i32),
    BarZoom(i32),
    BarZoomMaxVal(i32),
    BarZoomLiftVal(i32),
    BarZoomSpeedVal(i32),
    BarZoomLen(i32),
    BarZoomRadiusVal(i32),
    BarZoomCurve(i32),
    BarZoomNeighborVal(i32),
    BarZoomSensVal(i32),
    BarZoomReset,
    BarBatStyle(i32),
    BarSizeVal(i32),
    BarRoundVal(i32),
    BarReset,
    StageAddSpacer,
    QuickPreset(i32),
    QuickTheme(u32),
    ToggleSnapGrid,
    OpenGlobalTheme,
    OpenNotchEdit,
    OpenStore,
}

struct StudioState {
    selected: Option<String>,
    left_scroll: f32,
    left_max: f32,
    right_scroll: f32,
    right_max: f32,
    hover: Option<StudioHit>,
    down_card: Option<(usize, POINT)>,
    hits: Vec<(aether_core::canvas::Rect, StudioHit)>,
    /// Collapsible Canvas-First Studio v2 drawer flags.
    left_open: bool,
    right_open: bool,
    presets_open: bool,
    bottom_collapsed: bool,
    /// Independent smooth 0..1 animations so toggling Library/Inspector never flickers or closes Edit Desktop!
    open_anim: f32,
    left_anim: f32,
    right_anim: f32,
}

impl StudioState {
    const fn new() -> Self {
        Self {
            selected: None,
            left_scroll: 0.0,
            left_max: 0.0,
            right_scroll: 0.0,
            right_max: 0.0,
            hover: None,
            down_card: None,
            hits: Vec::new(),
            left_open: false, // Default: Expanded Canvas Mode (Live Desktop Preview 72–90% width)
            right_open: true,
            presets_open: false,
            bottom_collapsed: false,
            open_anim: 1.0,
            left_anim: 0.0,
            right_anim: 1.0,
        }
    }
}

static STUDIO: SyncCell<RefCell<StudioState>> = SyncCell::new(RefCell::new(StudioState::new()));

/// List all currently enabled desktop widget IDs in deterministic display order.
fn studio_active_widget_ids() -> Vec<String> {
    let mut out = Vec::new();
    for id in SLOT_IDS.borrow().iter().flatten() {
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    if out.is_empty() {
        let board = BOARD.borrow();
        for def in BUILTIN_WIDGETS {
            if board.get(def.id).map_or(def.default_enabled, |p| p.enabled) {
                out.push(def.id.to_string());
            }
        }
    }
    out
}

/// Ensure a valid enabled widget is selected in the Right Properties Panel so it is never blank.
fn studio_ensure_selected() -> Option<String> {
    let active = studio_active_widget_ids();
    let Ok(mut st) = STUDIO.try_borrow_mut() else {
        return active.first().cloned();
    };
    if let Some(cur) = st.selected.as_ref() {
        if active.iter().any(|a| a == cur) {
            return Some(cur.clone());
        }
    }
    st.selected = active.first().cloned();
    st.selected.clone()
}

/// Select a specific desktop widget by ID and refresh the Right Properties Panel + stage highlight.
pub fn studio_select_widget(id: &str) {
    let (changed, opened) = {
        let Ok(mut st) = STUDIO.try_borrow_mut() else {
            return;
        };
        let diff = st.selected.as_deref() != Some(id);
        let was_closed = !st.right_open;
        st.selected = Some(id.to_string());
        st.right_scroll = 0.0;
        st.right_open = true; // Auto-open Contextual Inspector when selecting a widget
        (diff, was_closed)
    };
    if opened {
        stage_make_room(0);
    }
    if changed || opened {
        super::hooks::invalidate_pills(false, true);
        studio_repaint();
    }
}

/// Select the widget belonging to pill index `pi` (when clicked or dragged on the live desktop).
pub fn studio_select_pill(pi: i32) {
    if let Some(id) = wg_id_for_pill(pi) {
        studio_select_widget(&id);
    }
}

fn studio_reset_state() {
    let anim = aether_core::anim::is_enabled();
    let mut st = STUDIO.borrow_mut();
    st.left_scroll = 0.0;
    st.right_scroll = 0.0;
    st.hover = None;
    st.down_card = None;
    st.hits.clear();
    st.left_open = false;
    st.right_open = true;
    st.presets_open = false;
    st.bottom_collapsed = false;
    st.open_anim = if anim { 0.0 } else { 1.0 };
    st.left_anim = 0.0;
    st.right_anim = 1.0;
    drop(st);
    let _ = studio_ensure_selected();
}

/// Advance independent open / left-drawer / right-inspector animations cleanly each frame.
/// Returns `true` while any drawer or studio chrome transition is still animating.
fn studio_step_anims(dt: f32, leaving: bool) -> bool {
    let anim = aether_core::anim::is_enabled();
    let mut st = STUDIO.borrow_mut();
    let step = |cur: &mut f32, target: f32, dur: f32| -> bool {
        if !anim {
            *cur = target;
            return false;
        }
        let k = aether_core::anim::part_in(dur, dt);
        let next = *cur + (target - *cur) * k;
        if (target - next).abs() < 0.004 {
            *cur = target;
            false
        } else {
            *cur = next;
            true
        }
    };
    let lo = st.left_open;
    let ro = st.right_open;
    let b1 = step(&mut st.open_anim, if leaving { 0.0 } else { 1.0 }, 0.22);
    let b2 = step(&mut st.left_anim, if lo && !leaving { 1.0 } else { 0.0 }, 0.19);
    let b3 = step(&mut st.right_anim, if ro && !leaving { 1.0 } else { 0.0 }, 0.19);
    b1 || b2 || b3
}

pub fn studio_repaint() {
    let h = stage_wnd();
    if !h.0.is_null() {
        let _ = unsafe { InvalidateRect(Some(h), None, false) };
    }
}

fn studio_title_for_id(id: &str) -> String {
    let kind = wg_kind(id);
    if let Some(def) = BUILTIN_WIDGETS.iter().find(|d| d.id == kind) {
        let base = crate::lang::tr(def.label).into_owned();
        if id != kind {
            if let Some(num) = id.strip_prefix(kind).and_then(|s| s.strip_prefix('-')) {
                return format!("{base} #{num}");
            }
        }
        return base;
    }
    if let Some(sp) = EXTERNAL_SPECS.borrow().iter().find(|s| s.id == id) {
        return sp.title.clone();
    }
    id.to_string()
}

fn studio_in_rect(r: aether_core::canvas::Rect, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn studio_offset_rect(r: aether_core::canvas::Rect, dx: f32, dy: f32) -> aether_core::canvas::Rect {
    aether_core::canvas::Rect { left: r.left + dx, top: r.top + dy, right: r.right + dx, bottom: r.bottom + dy }
}

const STUDIO_SWATCHES: [u32; 6] = [0x3B82F6, 0x8B5CF6, 0xEC4899, 0x10B981, 0xF59E0B, 0xEF4444];

const STUDIO_CATS: [(&str, usize); 8] = [
    ("All", 0),
    ("Active", 1),
    ("Clocks", 3),
    ("Calendar", 4),
    ("System", 5),
    ("Work", 6),
    ("Media", 7),
    ("World", 8),
];

