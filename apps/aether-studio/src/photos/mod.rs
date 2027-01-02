//! AetherRS Photos: the picture viewer that replaces the Windows Photos viewer.
//! `aetherphotos.exe [file]` opens a picture and browses the other pictures in its folder.
//!
//! - `img`: WIC decoding on a worker thread and the folder list;
//! - `gfx`: Direct2D target and the painter;
//! - `actions`: file actions (delete, copy, background, open with, info);
//! - `win`: window procedure, commands, keyboard and mouse.

pub(crate) mod actions;
pub mod batch;
mod commands;
pub mod edit;
pub mod formats;
pub mod geom;
mod gfx;
pub mod img;
mod keys;
mod menus;
mod mouse;
pub(crate) mod save;
mod win;

use std::rc::Rc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::Graphics::DirectWrite::IDWriteFactory;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, KillTimer, SetTimer, SetWindowTextW};

use aether_core::uia::{Item, Role, id_of};
use gfx::{inside, rect, BAR, INFO_W};
use img::Decoded;

pub use actions::{crop_bgra, transform_bgra};
pub use img::month_from_unix;
pub use win::run;

pub(crate) const T_SLIDE: usize = 1;
pub(crate) const T_FADE: usize = 2;
pub(crate) const T_BAR: usize = 3;
pub(crate) const T_TOAST: usize = 4;
pub(crate) const T_TIP: usize = 5;
pub(crate) const T_LOAD: usize = 6;
pub(crate) const T_ANIM: usize = 7;
const SLIDE_MS: u32 = 4000;
const MAX_ZOOM: f32 = 32.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GalleryTab {
    All,
    Favorites,
    Screenshots,
    CameraRoll,
    Folder(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    ZoomOut,
    ZoomPct,
    ZoomIn,
    Fit,
    EditBtn,
    Rotate,
    Crop,
    Delete,
    Info,
    More,
    Slideshow,
    Full,
    Prev,
    Next,
    InfoClose,
    Open,
    Film(usize),
    BackToGallery,
    GalTab(GalleryTab),
    GalItem(usize),
    GalFav(usize),
    GalDel(usize),
    GalSort,
    GalFit,
    GalTileSize,
    GalRefresh,
    GalAddFolder,
    GalCompare,
    GalScrollbar,
    CompareClose,
    QuickLookClose,
    UndoDelete,
    EditCancel,
    EditReset,
    EditSaveCopy,
    EditSave,
    EditTab(edit::EditTab),
    EditRotate,
    EditFlipH,
    EditFlipV,
    EditStripExif,
    EditCropPreset(usize),
    EditCropShape(edit::CropShape),
    EditAutoLevels,
    EditRemoveBg,
    EditInstantAlpha,
    EditClearCutout,
    EditExportFmt(save::ExportFormat),
    EditExportUnit(save::SizeUnit),
    EditExportDpi(u32),
    EditExportScale(u32),
    EditExportRun,
    EditMarkupTool(edit::MarkupTool),
    EditMarkupUndo,
    EditSlider(edit::AdjustKey),
    EditSliderReset(edit::AdjustKey),
    EditFilter(usize),
    AnimToggle,
    AnimPrev,
    AnimNext,
    ExportFrame,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CropHandle {
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Move,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortMode {
    Name,
    DateDesc,
    SizeDesc,
}

fn fav_file_path() -> std::path::PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("AetherRS")
        .join("photos-favorites.txt")
}

/// Load persisted favorite photo paths (`71-22`).
pub fn load_favorites() -> std::collections::HashSet<String> {
    std::fs::read_to_string(fav_file_path())
        .unwrap_or_default()
        .lines()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Toggle favorite state for a photo path and persist cleanly (`71-22`).
pub fn toggle_favorite_path(path: &str) -> bool {
    let key = path.trim().to_ascii_lowercase();
    if key.is_empty() {
        return false;
    }
    let mut set = load_favorites();
    let added = if set.contains(&key) {
        set.remove(&key);
        false
    } else {
        set.insert(key);
        true
    };
    let p = fav_file_path();
    let mut lines: Vec<String> = set.into_iter().collect();
    lines.sort();
    aether_core::save::keep(&p, lines.join("\n"));
    added
}

/// Sort a photo list by Name, Date Modified (newest first), or Size (largest first) (`71-22`).
pub fn sort_photo_list(list: &mut [String], mode: SortMode) {
    match mode {
        SortMode::Name => list.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase())),
        SortMode::DateDesc => list.sort_by(|a, b| {
            let ta = std::fs::metadata(a).and_then(|m| m.modified()).ok();
            let tb = std::fs::metadata(b).and_then(|m| m.modified()).ok();
            tb.cmp(&ta).then_with(|| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()))
        }),
        SortMode::SizeDesc => list.sort_by(|a, b| {
            let sa = std::fs::metadata(a).map(|m| m.len()).unwrap_or(0);
            let sb = std::fs::metadata(b).map(|m| m.len()).unwrap_or(0);
            sb.cmp(&sa).then_with(|| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()))
        }),
    }
}

pub struct View {
    pub h: HWND,
    pub scale: f32,
    pub dark: bool,
    pub gfx: gfx::Gfx,
    pub list: Vec<String>,
    pub all_list: Vec<String>,
    pub fav_only: bool,
    pub sort_mode: SortMode,
    pub idx: usize,
    pub cache: Vec<Rc<Decoded>>,
    pub cur: Option<Rc<Decoded>>,
    pub bmp: Option<ID2D1Bitmap>,
    pub anim_idx: usize,
    pub anim_paused: bool,
    pub layer_idx: usize,
    pub filmstrip: bool,
    pub thumb_bmps: std::collections::HashMap<String, ID2D1Bitmap>,
    /// Screen pixels per source pixel.
    pub zoom: f32,
    pub fit: bool,
    /// Offset of the picture center from the viewport center, in pixels.
    pub pan: (f32, f32),
    /// Extra clockwise quarter turns chosen by the user (view only).
    pub rot: u32,
    pub crop_mode: bool,
    pub crop_drag: Option<((f32, f32), (f32, f32))>,
    pub crop_rect: Option<D2D_RECT_F>,
    pub info: bool,
    pub info_rows: Vec<(String, String)>,
    pub info_palette: Vec<u32>,
    pub info_gps: Option<(f64, f64)>,
    pub full: bool,
    pub slideshow: bool,
    /// Window minimized: the GIF and slideshow timers are stopped until it is restored.
    pub hidden_timers: bool,
    /// Full screen was entered by the slideshow (left again when it stops).
    pub full_by_show: bool,
    pub hot: Option<Hit>,
    pub pressed: Option<Hit>,
    /// Mouse start (x, y) and pan at the start of a drag.
    pub drag: Option<(i32, i32, f32, f32)>,
    pub mouse: (i32, i32),
    pub bar_until: Option<Instant>,
    pub fade: f32,
    toast: Option<(String, Instant)>,
    pub tip: Option<(Hit, Instant)>,
    pub hits: Vec<(D2D_RECT_F, Hit)>,
    opened_at: Instant,
    /// Full Windows 11 + mobile-inspired Gallery View state.
    pub gallery_mode: bool,
    pub gallery_loading: bool,
    pub gallery_tab: GalleryTab,
    pub gallery_items: Vec<img::GalleryItem>,
    pub gallery_folders: Vec<(String, String, usize)>,
    pub gallery_extra_folders: Vec<String>,
    pub gallery_scroll: f32,
    pub gallery_max_scroll: f32,
    pub gallery_side_scroll: f32,
    pub gallery_side_max_scroll: f32,
    pub gallery_fit: bool,
    /// 0 = Crop (square), 1 = Fit (aspect letterbox), 2 = Justified (adaptive masonry rows).
    pub gallery_view: u8,
    /// Multi-select indices in Gallery (`Ctrl+Click`); when 2 items are selected, Compare Side-by-Side activates.
    pub gallery_selected: Vec<usize>,
    /// Side-by-side comparison mode for 2 selected Gallery photos.
    pub compare_mode: bool,
    pub compare_paths: Vec<String>,
    /// Quick Look (`Space`) lightbox preview index in Gallery.
    pub quick_look_idx: Option<usize>,
    /// Gallery scrollbar track rect, active drag state, and topmost visible section month label (`Dec 2026`).
    pub gal_scroll_track: D2D_RECT_F,
    pub gal_scroll_drag: bool,
    pub gal_scrubber_label: String,
    /// Most recently deleted photo path + timestamp for interactive Undo Delete toast (`Ctrl+Z`).
    pub last_deleted: Option<(String, Instant)>,
    pub gallery_tile_sz: u8, // 0=Small (128), 1=Medium (172), 2=Large (236)
    pub gallery_thumbs_requested: std::collections::HashSet<String>,
    pub gallery_thumbs_failed: std::collections::HashSet<String>,
    pub thumb_lru: std::collections::VecDeque<String>,
    pub favorites: std::collections::HashSet<String>,
    /// Built-in Windows 11 Photos-style Image Editor state.
    pub edit_mode: bool,
    pub edit_tab: edit::EditTab,
    pub edit_params: edit::EditParams,
    pub edit_bmp: Option<ID2D1Bitmap>,
    pub edit_filter_bmps: Vec<Option<ID2D1Bitmap>>,
    pub edit_compare_orig: bool,
    pub edit_dirty_bmp: bool,
    pub edit_drag_slider: Option<(edit::AdjustKey, D2D_RECT_F, i32, i32)>,
    pub edit_panel_scroll: f32,
    pub edit_panel_max_scroll: f32,
    pub edit_crop_drag: Option<(CropHandle, (f32, f32), [f32; 4])>,
    pub edit_hist: ([u32; 64], [u32; 64], [u32; 64], [u32; 64]),
    pub edit_instant_alpha_pick: bool,
    pub edit_markup_tool: edit::MarkupTool,
    pub edit_markup_drag: Option<((f32, f32), (f32, f32))>,
    pub export_fmt: save::ExportFormat,
    pub export_unit: save::SizeUnit,
    pub export_dpi: u32,
    pub export_scale_pct: u32,
}

impl View {
    pub fn new(h: HWND, scale: f32, dark: bool, gfx: gfx::Gfx) -> View {
        View {
            h,
            scale,
            dark,
            gfx,
            list: Vec::new(),
            all_list: Vec::new(),
            fav_only: false,
            sort_mode: SortMode::DateDesc,
            idx: 0,
            cache: Vec::new(),
            cur: None,
            bmp: None,
            anim_idx: 0,
            anim_paused: false,
            layer_idx: 0,
            filmstrip: crate::reg::get_dword(crate::reg::OUR_KEY, "PhotosFilmstrip").unwrap_or(1) != 0,
            thumb_bmps: std::collections::HashMap::new(),
            zoom: 1.0,
            fit: true,
            pan: (0.0, 0.0),
            rot: 0,
            crop_mode: false,
            crop_drag: None,
            crop_rect: None,
            info: crate::reg::our_dword("PhotosInfo") != 0,
            info_rows: Vec::new(),
            info_palette: Vec::new(),
            info_gps: None,
            full: false,
            slideshow: false,
            hidden_timers: false,
            full_by_show: false,
            hot: None,
            pressed: None,
            drag: None,
            mouse: (-1, -1),
            bar_until: None,
            fade: 1.0,
            toast: None,
            tip: None,
            hits: Vec::new(),
            opened_at: Instant::now(),
            gallery_mode: false,
            gallery_loading: false,
            gallery_tab: GalleryTab::All,
            gallery_items: Vec::new(),
            gallery_folders: Vec::new(),
            gallery_extra_folders: Vec::new(),
            gallery_scroll: 0.0,
            gallery_max_scroll: 0.0,
            gallery_side_scroll: 0.0,
            gallery_side_max_scroll: 0.0,
            gallery_fit: false,
            gallery_view: 0,
            gallery_selected: Vec::new(),
            compare_mode: false,
            compare_paths: Vec::new(),
            quick_look_idx: None,
            gal_scroll_track: D2D_RECT_F::default(),
            gal_scroll_drag: false,
            gal_scrubber_label: String::new(),
            last_deleted: None,
            gallery_tile_sz: 1,
            gallery_thumbs_requested: std::collections::HashSet::new(),
            gallery_thumbs_failed: std::collections::HashSet::new(),
            thumb_lru: std::collections::VecDeque::new(),
            favorites: load_favorites(),
            edit_mode: false,
            edit_tab: edit::EditTab::Adjust,
            edit_params: edit::EditParams::default(),
            edit_bmp: None,
            edit_filter_bmps: Vec::new(),
            edit_compare_orig: false,
            edit_dirty_bmp: false,
            edit_drag_slider: None,
            edit_panel_scroll: 0.0,
            edit_panel_max_scroll: 0.0,
            edit_crop_drag: None,
            edit_hist: ([0; 64], [0; 64], [0; 64], [0; 64]),
            edit_instant_alpha_pick: false,
            edit_markup_tool: edit::MarkupTool::None,
            edit_markup_drag: None,
            export_fmt: save::ExportFormat::Png,
            export_unit: save::SizeUnit::Px,
            export_dpi: 300,
            export_scale_pct: 100,
        }
    }

    /// Ensure full CPU pixel buffer (`d.px`) is loaded in `self.cur` (lazy reload when entering Edit or recreating a lost D2D target).
    pub fn ensure_cur_pixels(&mut self) -> Option<Rc<Decoded>> {
        let cur = self.cur.clone()?;
        if !cur.px.is_empty() || cur.anim.len() > 1 || cur.layers.len() > 1 {
            return Some(cur);
        }
        if cur.err.is_some() {
            return None;
        }
        let fresh = Rc::new(img::decode_sync(&cur.path)?);
        self.cur = Some(fresh.clone());
        Some(fresh)
    }

    /// Release the duplicate CPU pixel buffer (`d.px`) after uploading to Direct2D (`self.bmp`) so
    /// viewer mode holds zero redundant uncompressed pixels in RAM until the user enters Edit mode.
    pub fn release_cur_pixels(&mut self) {
        if self.edit_mode || self.bmp.is_none() {
            return;
        }
        let Some(cur) = self.cur.clone() else { return };
        if cur.px.is_empty() || cur.anim.len() > 1 || cur.layers.len() > 1 {
            return;
        }
        let lean = Rc::new(Decoded {
            path: cur.path.clone(),
            w: cur.w,
            h: cur.h,
            src_w: cur.src_w,
            src_h: cur.src_h,
            orient: cur.orient,
            frames: cur.frames,
            px: Vec::new(),
            anim: Vec::new(),
            layers: Vec::new(),
            thumb: cur.thumb.clone(),
            tw: cur.tw,
            th: cur.th,
            err: cur.err.clone(),
        });
        self.cur = Some(lean);
        // Replace any cached full-res entry with thumbnail-only (`w: 0`) so the old `Rc` drops immediately
        // and navigating back later triggers a clean async worker decode.
        self.cache.retain(|c| c.path != cur.path);
        if !cur.thumb.is_empty() && cur.tw > 0 && cur.th > 0 {
            self.cache.push(Rc::new(Decoded {
                path: cur.path.clone(),
                w: 0,
                h: 0,
                src_w: cur.src_w,
                src_h: cur.src_h,
                orient: cur.orient,
                frames: cur.frames,
                px: Vec::new(),
                anim: Vec::new(),
                layers: Vec::new(),
                thumb: cur.thumb.clone(),
                tw: cur.tw,
                th: cur.th,
                err: None,
            }));
        }
    }

    pub fn enter_edit(&mut self) {
        if self.shown().is_none() {
            return;
        }
        let _ = self.ensure_cur_pixels();
        self.gallery_mode = false;
        self.crop_mode = false;
        self.crop_drag = None;
        self.crop_rect = None;
        self.edit_mode = true;
        self.edit_tab = edit::EditTab::Adjust;
        self.edit_params = edit::EditParams::default();
        self.edit_params.rot = self.rot % 4;
        self.edit_bmp = None;
        self.edit_dirty_bmp = true;
        self.edit_drag_slider = None;
        self.edit_crop_drag = None;
        self.edit_markup_tool = edit::MarkupTool::None;
        self.edit_markup_drag = None;
        self.edit_panel_scroll = 0.0;
        self.fit = true;
        self.layout_zoom();
        self.title();
        self.redraw();
    }

    pub fn exit_edit(&mut self) {
        self.edit_mode = false;
        self.edit_bmp = None;
        self.edit_filter_bmps.clear();
        self.edit_filter_bmps.shrink_to_fit();
        self.edit_compare_orig = false;
        self.edit_dirty_bmp = false;
        self.edit_drag_slider = None;
        self.edit_crop_drag = None;
        self.edit_instant_alpha_pick = false;
        self.edit_markup_tool = edit::MarkupTool::None;
        self.edit_markup_drag = None;
        self.edit_params = edit::EditParams::default();
        self.release_cur_pixels();
        crate::log::trim_heaps();
        self.fit = true;
        self.layout_zoom();
        self.title();
        self.redraw();
    }

    pub fn rebuild_edit_bmp(&mut self) {
        if self.edit_filter_bmps.is_empty() {
            if let Some(d) = self.cur.clone() {
                if !d.px.is_empty() && d.w > 0 && d.h > 0 {
                    let thumbs = edit::generate_filter_previews(&d.px, d.w, d.h);
                    self.edit_filter_bmps = thumbs
                        .into_iter()
                        .map(|(px, tw, th)| self.gfx.bitmap(&px, tw, th))
                        .collect();
                }
            }
        }
        if !self.edit_mode || (!self.edit_dirty_bmp && self.edit_bmp.is_some()) {
            return;
        }
        self.edit_dirty_bmp = false;
        if let Some(d) = self.cur.clone() {
            let src_px = if d.anim.len() > 1 {
                &d.anim[self.anim_idx % d.anim.len()].0
            } else {
                &d.px
            };
            if !src_px.is_empty() && d.w > 0 && d.h > 0 {
                if self.edit_params.has_pixel_edits() {
                    let px = edit::apply_edits_pbgra(src_px, d.w, d.h, &self.edit_params);
                    self.edit_hist = edit::compute_histogram(&px);
                    self.edit_bmp = self.gfx.bitmap(&px, d.w, d.h);
                } else {
                    self.edit_hist = edit::compute_histogram(src_px);
                    self.edit_bmp = self.gfx.bitmap(src_px, d.w, d.h);
                }
            }
        }
    }

    pub fn gallery_tile_dip(&self) -> f32 {
        match self.gallery_tile_sz {
            0 => 128.0,
            2 => 236.0,
            _ => 172.0,
        }
    }

    pub fn sync_thumb_side(&mut self, clear_if_larger: bool) {
        let want = (self.gallery_tile_dip() * self.scale * 1.25).round().clamp(220.0, 480.0) as u32;
        let prev = img::THUMB_SIDE.swap(want, std::sync::atomic::Ordering::Relaxed);
        if clear_if_larger && want > prev + 32 {
            self.thumb_bmps.clear();
            self.thumb_lru.clear();
            self.gallery_thumbs_requested.clear();
            self.gallery_thumbs_failed.clear();
        }
    }

    pub fn set_gallery_tile_size(&mut self, sz: u8) {
        let next = sz.min(2);
        if self.gallery_tile_sz != next {
            self.gallery_tile_sz = next;
            self.sync_thumb_side(true);
            self.redraw();
        }
    }

    pub fn enter_gallery(&mut self) {
        self.edit_mode = false;
        self.edit_bmp = None;
        self.edit_filter_bmps.clear();
        self.edit_filter_bmps.shrink_to_fit();
        self.edit_drag_slider = None;
        self.release_cur_pixels();
        self.gallery_mode = true;
        self.favorites = load_favorites();
        self.crop_mode = false;
        self.crop_drag = None;
        self.crop_rect = None;
        if self.gallery_items.is_empty() && !self.gallery_loading {
            self.start_gallery_scan();
        }
        self.title();
        self.redraw();
    }

    pub fn start_gallery_scan(&mut self) {
        self.gallery_loading = true;
        self.gallery_thumbs_requested.clear();
        self.gallery_thumbs_failed.clear();
        img::scan_gallery_async(self.h, self.gallery_extra_folders.clone());
        self.redraw();
    }

    pub fn set_gallery_items(&mut self, items: Vec<img::GalleryItem>) {
        self.gallery_loading = false;
        self.favorites = load_favorites();
        let mut counts: std::collections::BTreeMap<String, (String, String, usize)> = std::collections::BTreeMap::new();
        for it in &items {
            let k = it.folder_path.to_ascii_lowercase();
            let entry = counts.entry(k).or_insert_with(|| (it.folder_name.clone(), it.folder_path.clone(), 0));
            entry.2 += 1;
        }
        let mut folders: Vec<(String, String, usize)> = counts.into_values().collect();
        // Disambiguate duplicate folder leaf names in sidebar by prepending immediate parent folder (Part G2).
        let mut leaf_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (name, _, _) in &folders {
            *leaf_counts.entry(name.to_ascii_lowercase()).or_insert(0) += 1;
        }
        for (name, fp, _) in &mut folders {
            if leaf_counts.get(&name.to_ascii_lowercase()).copied().unwrap_or(0) > 1 {
                if let Some(par) = std::path::Path::new(fp.as_str())
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|s| s.to_string_lossy().into_owned())
                {
                    if !par.is_empty() {
                        *name = format!("{par}\\{name}");
                    }
                }
            }
        }
        folders.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase())));
        self.gallery_folders = folders;
        self.gallery_items = items;
        self.sync_thumb_side(false);
        self.gallery_scroll = self.gallery_scroll.clamp(0.0, self.gallery_max_scroll.max(0.0));
        self.title();
        self.redraw();
    }

    pub fn filtered_gallery_indices(&self) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .gallery_items
            .iter()
            .enumerate()
            .filter(|(_, it)| match self.gallery_tab {
                GalleryTab::All => true,
                GalleryTab::Favorites => self.favorites.contains(&it.path.trim().to_ascii_lowercase()),
                GalleryTab::Screenshots => it.is_screenshot,
                GalleryTab::CameraRoll => it.is_camera,
                GalleryTab::Folder(fi) => self
                    .gallery_folders
                    .get(fi)
                    .is_some_and(|(_, fp, _)| it.folder_path.eq_ignore_ascii_case(fp)),
            })
            .map(|(i, _)| i)
            .collect();
        match self.sort_mode {
            SortMode::DateDesc => out.sort_by(|&a, &b| {
                self.gallery_items[b]
                    .modified_secs
                    .cmp(&self.gallery_items[a].modified_secs)
                    .then_with(|| img::logical_cmp(img::name_of(&self.gallery_items[a].path), img::name_of(&self.gallery_items[b].path)))
            }),
            SortMode::Name => out.sort_by(|&a, &b| {
                img::logical_cmp(img::name_of(&self.gallery_items[a].path), img::name_of(&self.gallery_items[b].path))
            }),
            SortMode::SizeDesc => out.sort_by(|&a, &b| {
                self.gallery_items[b]
                    .size_bytes
                    .cmp(&self.gallery_items[a].size_bytes)
            }),
        }
        out
    }

    pub fn open_from_gallery(&mut self, item_idx: usize) {
        let indices = self.filtered_gallery_indices();
        let list: Vec<String> = indices.iter().filter_map(|&i| self.gallery_items.get(i).map(|x| x.path.clone())).collect();
        let pos = indices.iter().position(|&i| i == item_idx).unwrap_or(0);
        if list.is_empty() {
            return;
        }
        self.list = list;
        self.all_list.clear();
        self.fav_only = false;
        self.gallery_mode = false;
        self.cache.clear();
        self.go(pos);
    }

    pub fn toggle_gallery_fav(&mut self, item_idx: usize) {
        let Some(path) = self.gallery_items.get(item_idx).map(|x| x.path.clone()) else { return };
        let added = toggle_favorite_path(&path);
        self.favorites = load_favorites();
        self.say(if added { "Added to Favorites" } else { "Removed from Favorites" });
    }

    pub fn cycle_gallery_sort(&mut self) {
        self.sort_mode = match self.sort_mode {
            SortMode::DateDesc => SortMode::Name,
            SortMode::Name => SortMode::SizeDesc,
            SortMode::SizeDesc => SortMode::DateDesc,
        };
        self.gallery_scroll = 0.0;
        self.redraw();
    }

    pub fn add_gallery_folder(&mut self, folder: String) {
        if !self.gallery_extra_folders.iter().any(|f| f.eq_ignore_ascii_case(&folder)) {
            self.gallery_extra_folders.push(folder);
        }
        self.start_gallery_scan();
    }

    pub fn redraw(&self) {
        // SAFETY: window owned by this thread.
        unsafe {
            let _ = InvalidateRect(Some(self.h), None, false);
        }
    }

    fn timer(&self, id: usize, ms: u32) {
        // SAFETY: timer on a window owned by this thread.
        unsafe {
            let _ = SetTimer(Some(self.h), id, ms, None);
        }
    }

    pub fn kill(&self, id: usize) {
        // SAFETY: timer on a window owned by this thread.
        unsafe {
            let _ = KillTimer(Some(self.h), id);
        }
    }

    pub fn client(&self) -> (f32, f32) {
        let mut r = RECT::default();
        // SAFETY: window owned by this thread.
        unsafe {
            let _ = GetClientRect(self.h, &mut r);
        }
        (r.right as f32, r.bottom as f32)
    }

    pub fn filmstrip_shown(&self) -> bool {
        !self.edit_mode && self.filmstrip && self.list.len() > 1 && !self.slideshow && !self.full
    }

    pub fn status_shown(&self) -> bool {
        !self.gallery_mode && !self.edit_mode && !self.slideshow && !self.full && !self.list.is_empty()
    }

    /// Where the picture is shown (the toolbar floats over it in full screen).
    pub fn area(&self) -> D2D_RECT_F {
        let (w, h) = self.client();
        let top = if self.full && !self.edit_mode { 0.0 } else { BAR * self.scale };
        let mut bot = h;
        if self.status_shown() {
            bot -= gfx::STATUS_H * self.scale;
        }
        if self.filmstrip_shown() {
            bot -= gfx::FILM_H * self.scale;
        }
        let right = if self.edit_mode {
            w - gfx::EDIT_PANEL_W * self.scale
        } else if self.info && !self.slideshow {
            w - INFO_W * self.scale
        } else {
            w
        };
        rect(0.0, top, right.max(1.0), bot.max(top + 1.0))
    }

    pub fn gfx_dw(&self) -> IDWriteFactory {
        self.gfx.dw().clone()
    }

    pub fn path(&self) -> Option<&str> {
        self.list.get(self.idx).map(|s| s.as_str())
    }

    /// The decoded current picture, when it decoded without error.
    pub fn shown(&self) -> Option<&Rc<Decoded>> {
        self.cur.as_ref().filter(|d| d.err.is_none() && d.w > 0)
    }

    /// Total (quarter turns clockwise, mirrored) from the EXIF orientation plus the user's rotation.
    /// The mirror is applied first, then the rotation.
    pub fn turns(&self) -> (u32, bool) {
        let o = self.cur.as_ref().map_or(1, |d| d.orient);
        let extra = if self.edit_mode { self.edit_params.rot } else { self.rot };
        geom::orient_turns(o, extra)
    }

    /// Displayed size of the picture in source pixels (after rotation).
    pub fn disp(&self) -> Option<(f32, f32)> {
        let d = self.shown()?;
        let (w, h) = (d.src_w as f32, d.src_h as f32);
        Some(if self.turns().0 % 2 == 1 { (h, w) } else { (w, h) })
    }

    pub fn fit_zoom(&self) -> f32 {
        let Some((dw, dh)) = self.disp() else { return 1.0 };
        let a = self.area();
        geom::fit_zoom(dw, dh, a.right - a.left, a.bottom - a.top)
    }

    fn min_zoom(&self) -> f32 {
        self.fit_zoom().min(1.0) / 4.0
    }

    /// Apply "fit to window" and keep the picture inside the viewport.
    pub fn layout_zoom(&mut self) {
        if self.fit {
            self.zoom = self.fit_zoom();
            self.pan = (0.0, 0.0);
            return;
        }
        let Some((dw, dh)) = self.disp() else { return };
        let a = self.area();
        self.pan.0 = geom::clamp_pan(dw * self.zoom, a.right - a.left, self.pan.0);
        self.pan.1 = geom::clamp_pan(dh * self.zoom, a.bottom - a.top, self.pan.1);
    }

    /// The picture is larger than the viewport (it can be dragged).
    pub fn pannable(&self) -> bool {
        let Some((dw, dh)) = self.disp() else { return false };
        let a = self.area();
        dw * self.zoom > a.right - a.left + 0.5 || dh * self.zoom > a.bottom - a.top + 0.5
    }

    /// Zoom to `z`, keeping the picture point under (x, y) in place.
    pub fn zoom_at(&mut self, z: f32, x: f32, y: f32) {
        if self.shown().is_none() {
            return;
        }
        let fit = self.fit_zoom();
        let z = z.clamp(self.min_zoom(), MAX_ZOOM);
        let a = self.area();
        let mid = ((a.left + a.right) / 2.0, (a.top + a.bottom) / 2.0);
        self.pan = geom::zoom_about(self.zoom, z, self.pan, mid, (x, y));
        self.zoom = z;
        self.fit = (z - fit).abs() < 0.0005;
        self.layout_zoom();
        self.redraw();
    }

    pub fn zoom_step(&mut self, factor: f32, at: Option<(f32, f32)>) {
        let a = self.area();
        let (x, y) = at.unwrap_or(((a.left + a.right) / 2.0, (a.top + a.bottom) / 2.0));
        let z = self.zoom * factor;
        // Snap to "fit" and 100% when stepping across them.
        let fit = self.fit_zoom();
        let snap = |from: f32, to: f32, mark: f32| (from < mark && to > mark) || (from > mark && to < mark);
        let z = if snap(self.zoom, z, fit) { fit } else if snap(self.zoom, z, 1.0) { 1.0 } else { z };
        self.zoom_at(z, x, y);
    }

    pub fn set_fit(&mut self) {
        self.fit = true;
        self.layout_zoom();
        self.redraw();
    }

    pub fn enabled(&self, hit: Hit) -> bool {
        match hit {
            Hit::ZoomOut | Hit::ZoomIn | Hit::ZoomPct | Hit::Fit | Hit::EditBtn | Hit::Rotate | Hit::Crop => self.shown().is_some(),
            Hit::Delete | Hit::Info | Hit::More | Hit::Slideshow => !self.list.is_empty(),
            _ => true,
        }
    }

    /// Bounding rectangle of the displayed image in client pixels.
    pub fn img_screen_rect(&self) -> Option<D2D_RECT_F> {
        let (dw, dh) = self.disp()?;
        let a = self.area();
        let cx = (a.left + a.right) / 2.0 + self.pan.0;
        let cy = (a.top + a.bottom) / 2.0 + self.pan.1;
        let hw = (dw * self.zoom) * 0.5;
        let hh = (dh * self.zoom) * 0.5;
        Some(rect(cx - hw, cy - hh, cx + hw, cy + hh))
    }

    /// Screen rectangle of the active white crop frame in Editor Crop tab.
    pub fn edit_crop_screen_rect(&self) -> Option<D2D_RECT_F> {
        let ir = self.img_screen_rect()?;
        let iw = (ir.right - ir.left).max(1.0);
        let ih = (ir.bottom - ir.top).max(1.0);
        let c = self.edit_params.crop_norm;
        Some(rect(ir.left + c[0] * iw, ir.top + c[1] * ih, ir.left + c[2] * iw, ir.top + c[3] * ih))
    }

    /// Hit-test the 4 corners, 4 edges, or interior of the white crop box for Windows 11-style direct dragging.
    pub fn crop_handle_at(&self, x: f32, y: f32) -> Option<CropHandle> {
        if !self.edit_mode || self.edit_tab != edit::EditTab::Crop {
            return None;
        }
        let cr = self.edit_crop_screen_rect()?;
        let corner_r = 16.0 * self.scale;
        let edge_r = 12.0 * self.scale;
        let near = |a: f32, b: f32, tol: f32| (a - b).abs() <= tol;

        // 1. Corners (diagonal resize)
        if near(x, cr.left, corner_r) && near(y, cr.top, corner_r) {
            return Some(CropHandle::TopLeft);
        }
        if near(x, cr.right, corner_r) && near(y, cr.top, corner_r) {
            return Some(CropHandle::TopRight);
        }
        if near(x, cr.left, corner_r) && near(y, cr.bottom, corner_r) {
            return Some(CropHandle::BottomLeft);
        }
        if near(x, cr.right, corner_r) && near(y, cr.bottom, corner_r) {
            return Some(CropHandle::BottomRight);
        }
        // 2. Edges (horizontal / vertical resize)
        if y >= cr.top - edge_r && y <= cr.bottom + edge_r {
            if near(x, cr.left, edge_r) {
                return Some(CropHandle::Left);
            }
            if near(x, cr.right, edge_r) {
                return Some(CropHandle::Right);
            }
        }
        if x >= cr.left - edge_r && x <= cr.right + edge_r {
            if near(y, cr.top, edge_r) {
                return Some(CropHandle::Top);
            }
            if near(y, cr.bottom, edge_r) {
                return Some(CropHandle::Bottom);
            }
        }
        // 3. Inside crop frame (pan/move crop box)
        if x > cr.left && x < cr.right && y > cr.top && y < cr.bottom {
            return Some(CropHandle::Move);
        }
        None
    }

    pub fn cancel_crop(&mut self) {
        self.crop_mode = false;
        self.crop_drag = None;
        self.crop_rect = None;
    }

    pub fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| inside(r, x, y)).map(|(_, h)| *h)
    }

    pub fn bar_visible(&self) -> bool {
        !self.full || self.bar_until.is_some_and(|t| Instant::now() < t)
    }

    /// Show the floating toolbar for a moment (full screen).
    pub fn poke_bar(&mut self) {
        if self.full {
            let was = self.bar_visible();
            self.bar_until = Some(Instant::now() + Duration::from_millis(2500));
            self.timer(T_BAR, 500);
            if !was {
                self.redraw();
            }
        }
    }

    pub fn say(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now() + Duration::from_millis(2200)));
        self.timer(T_TOAST, 2300);
        self.redraw();
    }

    pub fn toast_text(&self) -> Option<String> {
        self.toast.as_ref().filter(|t| Instant::now() < t.1).map(|t| t.0.clone())
    }

    pub fn loading_shown(&self) -> bool {
        self.cur.is_none() && !self.list.is_empty() && self.opened_at.elapsed() >= Duration::from_millis(150)
    }

    /// Hovered button and its rectangle, once the pointer rested on it for half a second.
    pub fn tip_target(&self) -> Option<(Hit, D2D_RECT_F)> {
        let (hit, at) = self.tip?;
        if self.hot != Some(hit) || self.pressed.is_some() || at.elapsed() < Duration::from_millis(500) {
            return None;
        }
        self.hits.iter().find(|(_, x)| *x == hit).map(|(r, _)| (hit, *r))
    }

    /// What can be used now, for screen readers and the Tab key.
    pub fn places(&self) -> Vec<Item> {
        let file = |g: usize| self.gallery_items.get(g).map_or("", |i| img::name_of(&i.path));
        let one = |&(r, hit): &(D2D_RECT_F, Hit)| {
            let mut at = [r.left, r.top, r.right, r.bottom];
            let role = match hit {
                // The mouse wheel and the arrow keys do that better.
                Hit::GalScrollbar => return None,
                Hit::GalTab(t) => Role::Tab(self.gallery_tab == t),
                Hit::EditTab(t) => Role::Tab(self.edit_tab == t),
                Hit::EditSlider(key) => {
                    let (_, least, most) = edit::slider_of(key);
                    at = [r.left + 4.0 * self.scale, r.top, r.right - 4.0 * self.scale, r.bottom];
                    Role::Slider(f64::from(self.edit_params.get(key)), f64::from(least), f64::from(most))
                }
                _ => Role::Button,
            };
            let item = Item::new(id_of(&hit), role, at);
            Some(match hit {
                Hit::GalItem(g) => Item { name: file(g).to_string(), fixed: true, ..item },
                Hit::EditSlider(key) => item.called(edit::slider_of(key).0),
                Hit::EditSliderReset(_) => item.called("Back to default"),
                Hit::QuickLookClose => item.called("Close"),
                _ => match self.tip_label(hit) {
                    tip if tip.is_empty() => item,
                    tip => item.called(&tip),
                },
            })
        };
        self.hits.iter().filter_map(one).collect()
    }

    pub fn tip_label(&self, hit: Hit) -> String {
        match hit {
            Hit::ZoomOut => "Zoom out (Ctrl+minus)",
            Hit::ZoomIn => "Zoom in (Ctrl+plus)",
            Hit::ZoomPct => "Fit to window (Ctrl+0)",
            Hit::Fit => {
                if self.fit {
                    "View actual size (Ctrl+1)"
                } else {
                    "Fit to window (Ctrl+0)"
                }
            }
            Hit::EditBtn => "Edit image (Ctrl+E)",
            Hit::Rotate => "Rotate (Ctrl+R)",
            Hit::Crop => "Crop (Ctrl+K)",
            Hit::Delete => "Delete (Delete)",
            Hit::Info => "File information (Alt+Enter)",
            Hit::More => "See more",
            Hit::Slideshow => {
                if self.slideshow {
                    "Stop slideshow (F5)"
                } else {
                    "Start slideshow (F5)"
                }
            }
            Hit::Full => {
                if self.full {
                    "Exit full screen (F11)"
                } else {
                    "Full screen (F11)"
                }
            }
            Hit::Prev => "Previous (Left arrow)",
            Hit::Next => "Next (Right arrow)",
            Hit::InfoClose => "Close",
            Hit::Open => "Open picture",
            Hit::BackToGallery => "Back to Gallery (Esc)",
            Hit::GalSort => "Change sort order",
            Hit::GalFit => if self.gallery_fit { "Switch to square crop grid" } else { "Show uncropped aspect fit" },
            Hit::GalTileSize => "Cycle thumbnail size (Ctrl+Wheel)",
            Hit::GalRefresh => "Refresh gallery",
            Hit::GalAddFolder => "Add folder to gallery",
            Hit::GalFav(_) => "Toggle favorite",
            Hit::GalDel(_) => "Move to Recycle Bin",
            Hit::GalCompare => "Compare 2 selected photos side-by-side",
            Hit::UndoDelete => "Restore deleted photo from Recycle Bin (Ctrl+Z)",
            Hit::EditStripExif => "Remove EXIF camera & GPS location metadata on save",
            Hit::AnimToggle => "Play or pause animation",
            Hit::AnimPrev => "Previous frame / layer",
            Hit::AnimNext => "Next frame / layer",
            Hit::ExportFrame => "Export current frame / layer as PNG",
            Hit::EditAutoLevels => "Auto-balance exposure and contrast from histogram",
            Hit::EditRemoveBg => "1-click background removal to transparent PNG",
            Hit::EditInstantAlpha => "Click any background color on the image to erase it",
            Hit::EditClearCutout => "Restore original alpha channel",
            Hit::EditExportRun => "Resize and export image in chosen format",
            Hit::EditMarkupTool(t) => match t {
                edit::MarkupTool::Arrow => "Draw red callout arrow on photo",
                edit::MarkupTool::Box => "Draw highlight rectangle on photo",
                edit::MarkupTool::Text => "Click on photo to place a text label",
                edit::MarkupTool::None => "",
            },
            Hit::EditMarkupUndo => "Undo last markup annotation",
            Hit::GalTab(_)
            | Hit::GalItem(_)
            | Hit::GalScrollbar
            | Hit::CompareClose
            | Hit::QuickLookClose
            | Hit::EditCancel
            | Hit::EditReset
            | Hit::EditSaveCopy
            | Hit::EditSave
            | Hit::EditTab(_)
            | Hit::EditRotate
            | Hit::EditFlipH
            | Hit::EditFlipV
            | Hit::EditCropPreset(_)
            | Hit::EditCropShape(_)
            | Hit::EditExportFmt(_)
            | Hit::EditExportUnit(_)
            | Hit::EditExportDpi(_)
            | Hit::EditExportScale(_)
            | Hit::EditSlider(_)
            | Hit::EditSliderReset(_)
            | Hit::EditFilter(_) => "",
            Hit::Film(i) => {
                return self.list.get(i).map(|p| img::name_of(p).to_string()).unwrap_or_default();
            }
        }
        .to_string()
    }

    /// Open `path` (a picture or a folder) and list its folder.
    pub fn open(&mut self, path: &str) {
        let p = std::path::absolute(path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| path.to_string());
        let file = if std::path::Path::new(&p).is_dir() {
            let probe = format!("{}\\*", p.trim_end_matches('\\'));
            let (list, _) = img::folder_images(&probe);
            match list.into_iter().find(|s| !s.ends_with('*')) {
                Some(f) => f,
                None => {
                    self.say("There are no pictures in this folder");
                    return;
                }
            }
        } else {
            p
        };
        let (list, idx) = img::folder_images(&file);
        self.list = list;
        self.gallery_mode = false;
        self.cache.clear();
        self.go(idx);
    }

    /// Show picture `i` of the folder list.
    pub fn go(&mut self, i: usize) {
        if self.list.is_empty() {
            self.cur = None;
            self.bmp = None;
            self.title();
            self.redraw();
            return;
        }
        let i = i.min(self.list.len() - 1);
        let same = self.cur.as_ref().is_some_and(|c| Some(c.path.as_str()) == self.list.get(i).map(|s| s.as_str()));
        self.idx = i;
        if !same {
            let path = self.list[i].clone();
            // A cached 96x68 filmstrip thumbnail is not the picture: keep `cur` empty until the full decode
            // arrives, otherwise `decoded` never replaces it and the window stays blank.
            self.cur = self.cache.iter().find(|c| c.path == path && (c.w > 0 || c.err.is_some())).cloned();
            self.bmp = None;
            self.anim_idx = 0;
            self.anim_paused = false;
            self.layer_idx = 0;
            self.kill(T_ANIM);
            self.fit = true;
            self.pan = (0.0, 0.0);
            self.rot = 0;
            self.cancel_crop();
            self.opened_at = Instant::now();
            if self.slideshow {
                self.start_fade();
            }
            self.start_anim();
        }
        self.trim_cache();
        let mut want: Vec<(String, bool)> = Vec::new();
        if let Some(p) = self.list.get(i) {
            if !self.cache.iter().any(|c| c.path == *p && c.w > 0) {
                want.push((p.clone(), false));
            }
        }
        // Only decode lightweight 96x68 thumbnails (~26 KB) for neighboring filmstrip items.
        if self.filmstrip {
            for d in 1..=3usize {
                for j in [i.checked_add(d), i.checked_sub(d)].into_iter().flatten() {
                    if let Some(p) = self.list.get(j) {
                        if !self.thumb_bmps.contains_key(p) && !self.cache.iter().any(|c| c.path == *p && !c.thumb.is_empty()) {
                            want.push((p.clone(), true));
                        }
                    }
                }
            }
        }
        img::request(self.h, want);
        if self.cur.is_none() {
            self.timer(T_LOAD, 160);
        }
        self.title();
        self.refresh_info();
        self.layout_zoom();
        self.redraw();
    }

    fn trim_cache(&mut self) {
        // Keep only the active full-res image in memory; neighbors keep thumbnails only.
        let active_path = self.path().map(str::to_string);
        self.cache.retain(|c| {
            let is_cur = active_path.as_deref() == Some(c.path.as_str());
            is_cur || (c.px.is_empty() && !c.thumb.is_empty())
        });
        if self.cache.len() > 8 {
            let keep_from = self.cache.len().saturating_sub(8);
            self.cache.drain(..keep_from);
        }
        self.cache.shrink_to_fit();
        if !self.gallery_mode {
            self.thumb_bmps.retain(|p, _| self.list.iter().any(|x| x == p));
            self.thumb_lru.retain(|p| self.thumb_bmps.contains_key(p));
        } else {
            // Bounded LRU eviction (Part G2): keep newest 280 thumbnails without flashing visible viewport.
            while self.thumb_bmps.len() > 280 {
                if let Some(old) = self.thumb_lru.pop_front() {
                    self.thumb_bmps.remove(&old);
                    self.gallery_thumbs_requested.remove(&old);
                } else {
                    break;
                }
            }
        }
    }

    pub fn start_anim(&mut self) {
        self.kill(T_ANIM);
        self.anim_idx = 0;
        self.anim_paused = false;
        // While minimized the timer waits for show_timers.
        if self.hidden_timers {
            return;
        }
        if let Some(d) = self.shown() {
            if d.anim.len() > 1 {
                let ms = d.anim[0].1.max(20);
                self.timer(T_ANIM, ms);
            }
        }
    }

    pub fn anim_tick(&mut self) {
        if self.anim_paused {
            self.kill(T_ANIM);
            return;
        }
        let next = self.shown().and_then(|d| {
            if d.anim.len() <= 1 {
                return None;
            }
            let next_idx = (self.anim_idx + 1) % d.anim.len();
            Some((next_idx, d.anim[next_idx].1.max(20)))
        });
        if let Some((next_idx, ms)) = next {
            self.anim_idx = next_idx;
            self.bmp = None;
            self.timer(T_ANIM, ms);
            self.redraw();
        } else {
            self.kill(T_ANIM);
        }
    }

    pub fn toggle_anim_pause(&mut self) {
        self.anim_paused = !self.anim_paused;
        if self.anim_paused {
            self.kill(T_ANIM);
        } else if let Some(d) = self.shown() {
            if d.anim.len() > 1 {
                let ms = d.anim[self.anim_idx % d.anim.len()].1.max(20);
                self.timer(T_ANIM, ms);
            }
        }
        self.redraw();
    }

    pub fn step_frame_or_layer(&mut self, dir: i32) {
        let Some(d) = self.shown().cloned() else { return };
        if d.anim.len() > 1 {
            self.anim_paused = true;
            self.kill(T_ANIM);
            let len = d.anim.len() as i32;
            self.anim_idx = (self.anim_idx as i32 + dir).rem_euclid(len) as usize;
            self.bmp = None;
            self.redraw();
        } else if d.layers.len() > 1 {
            let len = d.layers.len() as i32;
            self.layer_idx = (self.layer_idx as i32 + dir).rem_euclid(len) as usize;
            self.bmp = None;
            self.redraw();
        }
    }

    pub fn toggle_filmstrip(&mut self) {
        self.filmstrip = !self.filmstrip;
        let _ = crate::reg::set_our_dword("PhotosFilmstrip", self.filmstrip as u32);
        self.layout_zoom();
        self.redraw();
    }

    pub fn decoded(&mut self, d: Decoded) {
        if self.gallery_mode {
            if !d.thumb.is_empty() && d.tw > 0 && d.th > 0 {
                self.gallery_thumbs_failed.remove(&d.path);
                if let Some(b) = self.gfx.bitmap(&d.thumb, d.tw, d.th) {
                    self.thumb_bmps.insert(d.path.clone(), b);
                    self.thumb_lru.push_back(d.path.clone());
                    while self.thumb_bmps.len() > 280 {
                        if let Some(old) = self.thumb_lru.pop_front() {
                            self.thumb_bmps.remove(&old);
                            self.gallery_thumbs_requested.remove(&old);
                        } else {
                            break;
                        }
                    }
                    self.redraw();
                }
            } else {
                // Decode failed or empty thumbnail: mark failed so it never stalls the queue.
                self.gallery_thumbs_failed.insert(d.path);
            }
            return;
        }
        if !self.list.contains(&d.path) {
            return;
        }
        let d = Rc::new(d);
        let has_full = d.w > 0 || d.err.is_some();
        if has_full {
            self.cache.retain(|c| c.path != d.path);
            self.cache.push(d.clone());
        } else if !self.cache.iter().any(|c| c.path == d.path) {
            self.cache.push(d.clone());
        }
        if has_full && self.path() == Some(d.path.as_str()) && self.cur.is_none() {
            self.cur = Some(d);
            self.bmp = None;
            self.kill(T_LOAD);
            if self.slideshow {
                self.start_fade();
            }
            self.start_anim();
            self.fit = true;
            self.layout_zoom();
            self.title();
            self.refresh_info();
            self.redraw();
        } else if self.filmstrip_shown() {
            self.redraw();
        }
        self.trim_cache();
    }

    fn title(&self) {
        let t = if self.gallery_mode {
            let n = self.filtered_gallery_indices().len();
            if n > 0 {
                format!("Photos \u{2014} Gallery ({n})")
            } else {
                "Photos \u{2014} Gallery".to_string()
            }
        } else {
            match self.path() {
                Some(p) => {
                    let name = img::name_of(p);
                    let pos = if self.list.len() > 1 {
                        format!(" ({}/{})", self.idx + 1, self.list.len())
                    } else {
                        String::new()
                    };
                    let dims = self
                        .shown()
                        .map(|d| format!(" · {}×{}", d.src_w, d.src_h))
                        .unwrap_or_default();
                    format!("{name}{pos}{dims} - Photos")
                }
                None => "Photos".to_string(),
            }
        };
        let wz = windows::core::HSTRING::from(t);
        // SAFETY: window owned by this thread; the string lives for the call.
        unsafe {
            let _ = SetWindowTextW(self.h, &wz);
        }
    }

    pub fn refresh_info(&mut self) {
        if !self.info {
            return;
        }
        let dims = self.disp().map(|(w, h)| (w as u32, h as u32));
        let (frames, layers) = self.shown().map_or((1, 0), |d| (d.frames, d.layers.len()));
        if let Some(p) = self.path() {
            let meta = actions::file_info_full(p, dims, frames, layers);
            self.info_rows = meta.rows;
            self.info_gps = meta.gps;
        } else {
            self.info_rows.clear();
            self.info_gps = None;
        }
        self.info_palette = self
            .shown()
            .and_then(|d| {
                let src = if !d.px.is_empty() { &d.px } else { &d.thumb };
                (!src.is_empty()).then(|| {
                    edit::extract_dominant_palette(src, 8)
                        .into_iter()
                        .map(|(r, g, b)| ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
                        .collect()
                })
            })
            .unwrap_or_default();
    }

    pub fn toggle_info(&mut self) {
        self.info = !self.info;
        let _ = crate::reg::set_our_dword("PhotosInfo", self.info as u32);
        self.refresh_info();
        self.layout_zoom();
        self.redraw();
    }

    pub fn rotate(&mut self) {
        if self.shown().is_some() {
            self.rot = (self.rot + 1) % 4;
            self.fit = true;
            self.layout_zoom();
            self.refresh_info();
            self.redraw();
        }
    }

    pub fn step(&mut self, forward: bool) {
        if self.list.is_empty() {
            return;
        }
        let n = self.list.len();
        let i = if forward {
            if self.idx + 1 < n { self.idx + 1 } else if self.slideshow { 0 } else { return }
        } else if self.idx > 0 {
            self.idx - 1
        } else {
            return;
        };
        self.go(i);
    }

    /// The file was deleted: drop it from the list (and Gallery) and show its neighbor.
    pub fn removed(&mut self, path: &str) {
        self.gallery_items.retain(|g| !g.path.eq_ignore_ascii_case(path));
        self.thumb_bmps.remove(path);
        let Some(i) = self.list.iter().position(|p| p.eq_ignore_ascii_case(path)) else {
            self.redraw();
            return;
        };
        self.list.remove(i);
        self.cache.retain(|c| c.path != path);
        if self.cur.as_ref().is_some_and(|c| c.path == path) {
            self.cur = None;
            self.bmp = None;
        }
        if self.gallery_mode {
            self.title();
            self.redraw();
        } else if self.list.is_empty() {
            self.idx = 0;
            self.enter_gallery();
        } else {
            self.go(i.min(self.list.len() - 1));
        }
    }

    pub fn start_fade(&mut self) {
        self.fade = 0.0;
        self.timer(T_FADE, 16);
    }

    pub fn fade_tick(&mut self) {
        self.fade = (self.fade + 0.08).min(1.0);
        if self.fade >= 1.0 {
            self.kill(T_FADE);
        }
        self.redraw();
    }

    /// Minimized: stop the GIF and slideshow timers, they would decode pictures nobody sees.
    pub fn hide_timers(&mut self) {
        if !self.hidden_timers {
            self.hidden_timers = true;
            self.kill(T_ANIM);
            self.kill(T_SLIDE);
        }
    }

    /// Restored: run the timers again from where they stopped.
    pub fn show_timers(&mut self) {
        if !std::mem::take(&mut self.hidden_timers) {
            return;
        }
        self.slide_timer(self.slideshow);
        if let Some(d) = self.shown() {
            if let Some((_, ms)) = d.anim.get(self.anim_idx).filter(|_| d.anim.len() > 1) {
                self.timer(T_ANIM, (*ms).max(20));
            }
        }
    }

    pub fn slide_timer(&self, on: bool) {
        if on && !self.hidden_timers {
            self.timer(T_SLIDE, SLIDE_MS);
        } else {
            self.kill(T_SLIDE);
        }
    }
}
