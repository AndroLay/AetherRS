//! Sumber: w12calendar.inc:1-112 (CalFirstDow, CalToday, CalStep, CalMeasure, CalDraw, CalActivate). Status: kode lengkap; cargo check lib+bins lolos 2026-11-14; belum diuji runtime.
//! Logika kisi dari crate::cal_logic (Tahap A). Pemanggil lintas owner: panel.rs (PanelMeasure, PanelContent, PanelActivate).

use std::cell::{Cell, RefCell};

use windows::core::PCWSTR;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    GetDateFormatEx, GetLocaleInfoEx, ENUM_DATE_FORMATS_FLAGS, LOCALE_IFIRSTDAYOFWEEK,
};
use windows::Win32::System::SystemInformation::GetLocalTime;

use super::core_c1::{fill_rr, glyph, s, sf, text, w12_invalidate, PALETTE};
use super::prelude::*; // bt_card, wf_text_c, shell_open
use super::panel::pan_hover;
use super::state::{
    PAN, PAN_ID_CAL_NEXT, PAN_ID_CAL_PREV, PAN_ID_CAL_TODAY, TF_B, TF_BS, TF_GLYPH, TF_S, TF_SS,
    TF_XS, TF_XSC,
};
use crate::cal_logic::{w12_month_grid, W12Day};
use crate::sync::SyncCell;
use crate::wide::{from_wide, pcw, to_wide_z};

/// Calendar flyout dimensions (includes Notifications, 6x7 calendar grid, and synced Agenda).
const FLY_CAL_W: i32 = 340;
const FLY_CAL_H: i32 = 552;

const PAN_ID_CAL_DAY: i32 = 510; // 510..551 (42 grid cells)
const PAN_ID_CAL_SYNC: i32 = 560;
const PAN_ID_CAL_FEEDS: i32 = 561;
const PAN_ID_CAL_EV: i32 = 562; // 562..564 (up to 3 agenda rows)

/// Currently displayed month and selected day.
static CAL_Y: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static CAL_M: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static CAL_SEL_Y: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static CAL_SEL_M: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static CAL_SEL_D: SyncCell<Cell<i32>> = SyncCell::new(Cell::new(0));
static CAL_GRID: SyncCell<RefCell<[W12Day; 42]>> = SyncCell::new(RefCell::new([W12Day {
    y: 0,
    m: 0,
    d: 0,
    in_month: false,
}; 42]));
static CAL_EV_URLS: SyncCell<RefCell<[String; 3]>> =
    SyncCell::new(RefCell::new([String::new(), String::new(), String::new()]));

/// LOCALE_IFIRSTDAYOFWEEK: 0 = Senin ... 6 = Minggu (sama dengan w12_month_grid).
fn cal_first_dow() -> i32 {
    let mut b = [0u16; 4];
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut b[..])) };
    if n > 0 && b[0] >= b'0' as u16 && b[0] <= b'6' as u16 {
        return (b[0] - b'0' as u16) as i32;
    }
    0
}

pub(crate) fn cal_today() {
    let lt = unsafe { GetLocalTime() };
    CAL_Y.set(lt.wYear as i32);
    CAL_M.set(lt.wMonth as i32);
    CAL_SEL_Y.set(lt.wYear as i32);
    CAL_SEL_M.set(lt.wMonth as i32);
    CAL_SEL_D.set(lt.wDay as i32);
}

fn cal_step(delta: i32) {
    let mut y = CAL_Y.get();
    let mut m = CAL_M.get() + delta;
    while m < 1 {
        m += 12;
        y -= 1;
    }
    while m > 12 {
        m -= 12;
        y += 1;
    }
    CAL_Y.set(y);
    CAL_M.set(m);
}

/// Format tanggal dengan locale pengguna (GetDateFormatEx), hasil dipotong di NUL pertama.
fn date_text(st: &SYSTEMTIME, fmt: &str, cap: usize) -> String {
    let fmt_w = to_wide_z(fmt);
    let mut out = vec![0u16; cap];
    unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            ENUM_DATE_FORMATS_FLAGS(0),
            Some(st as *const SYSTEMTIME),
            pcw(&fmt_w),
            Some(&mut out[..]),
            PCWSTR::null(),
        );
    }
    let end = out.iter().position(|&c| c == 0).unwrap_or(out.len());
    from_wide(&out[..end])
}

/// Ukuran flyout Kalender (mode shell). Dipanggil dari panel.rs (PanelMeasure, w12panel.inc:126) untuk PN_CAL.
/// CalMeasure juga menyetel bulan ke bulan ini (CalToday).
pub fn cal_measure(cw: &mut i32, ch: &mut i32) {
    *cw = s(FLY_CAL_W as f32);
    *ch = s(FLY_CAL_H as f32);
    cal_today();
}

/// Menggambar flyout Kalender dan notifikasi (PN_CAL). Dipanggil dari panel.rs (PanelContent, w12panel.inc:114).
pub fn cal_draw(w: f32, h: f32) {
    let _ = h;
    let lt = unsafe { GetLocalTime() };
    // Salin warna palet dulu agar borrow PALETTE tidak dipegang saat menggambar.
    let (c_text, c_sub, c_sub2, c_glyph, c_line, c_chip, c_accent, c_accent_ink) = {
        let p = PALETTE.borrow();
        (p.text, p.sub, p.sub2, p.glyph, p.line, p.chip, p.accent, p.accent_ink)
    };
    let lx = sf(18.0);
    let rx = w - sf(18.0);

    // Notifications header
    text("Notifications", TF_BS.borrow().as_ref(), lx, sf(14.0), rx - sf(40.0), sf(34.0), c_text, 1.0);
    bt_card(lx, sf(40.0), rx, sf(84.0), sf(12.0), &c_chip, &c_line, 1.0);
    wf_text_c(
        "No new notifications",
        TF_S.borrow().as_ref(),
        (lx + rx) * 0.5,
        sf(40.0),
        sf(84.0),
        &c_sub,
    );

    // judul: tanggal hari ini memakai format locale pengguna, mis. "Kamis, 12 November"
    let title = date_text(&lt, "dddd, d MMMM", 64);
    text(&title, TF_B.borrow().as_ref(), lx, sf(104.0), rx, sf(126.0), c_text, 1.0);

    // bulan dan tahun yang tampil, lalu tombol ‹ ›
    let ms = SYSTEMTIME {
        wYear: CAL_Y.get() as u16,
        wMonth: CAL_M.get() as u16,
        wDay: 1,
        ..Default::default()
    };
    let my = date_text(&ms, "MMMM yyyy", 48);
    text(&my, TF_BS.borrow().as_ref(), lx, sf(136.0), rx - sf(70.0), sf(164.0), c_text, 1.0);
    let nt = sf(136.0);
    let nb = sf(164.0);
    pan_hover(rx - sf(64.0), nt, rx - sf(36.0), nb, sf(14.0), PAN_ID_CAL_PREV);
    glyph(0xE76B, TF_GLYPH.borrow().as_ref(), rx - sf(50.0), (nt + nb) * 0.5, sf(10.0), c_glyph, 1.0);
    pan_hover(rx - sf(28.0), nt, rx, nb, sf(14.0), PAN_ID_CAL_NEXT);
    glyph(0xE76C, TF_GLYPH.borrow().as_ref(), rx - sf(14.0), (nt + nb) * 0.5, sf(10.0), c_glyph, 1.0);

    // header hari: urutan kolom mengikuti hari pertama minggu. 1..7 Nov 2026 = Minggu..Sabtu.
    let first_dow = cal_first_dow();
    let start_sun = (first_dow + 1) % 7; // basis Minggu = 0
    let cw7 = (rx - lx) / 7.0;
    for c in 0..7 {
        let dn = SYSTEMTIME {
            wYear: 2026,
            wMonth: 11,
            wDay: (1 + (start_sun + c) % 7) as u16,
            ..Default::default()
        };
        let dl = date_text(&dn, "ddd", 16);
        wf_text_c(
            &dl,
            TF_XSC.borrow().as_ref(),
            lx + c as f32 * cw7 + cw7 * 0.5,
            sf(170.0),
            sf(186.0),
            &c_sub,
        );
    }

    // 6x7 month grid: today = accent circle, selected = accent border, synced events = indicator dot
    let mut g = [W12Day::default(); 42];
    w12_month_grid(CAL_Y.get(), CAL_M.get(), first_dow, &mut g);
    *CAL_GRID.borrow_mut() = g;
    let (sy, sm, sd) = (CAL_SEL_Y.get(), CAL_SEL_M.get(), CAL_SEL_D.get());
    let top = sf(192.0);
    let cell = sf(30.0);
    for (i, day) in g.iter().enumerate() {
        let r = (i / 7) as f32;
        let c = (i % 7) as f32;
        let cx = lx + c * cw7 + cw7 * 0.5;
        let cy = top + r * cell + cell * 0.5;
        let today = day.in_month
            && day.y == lt.wYear as i32
            && day.m == lt.wMonth as i32
            && day.d == lt.wDay as i32;
        let selected = day.y == sy && day.m == sm && day.d == sd;
        pan_hover(cx - sf(14.0), cy - sf(14.0), cx + sf(14.0), cy + sf(14.0), sf(14.0), PAN_ID_CAL_DAY + i as i32);
        if today {
            fill_rr(cx - sf(14.0), cy - sf(14.0), cx + sf(14.0), cy + sf(14.0), sf(14.0), c_accent, 1.0);
        } else if selected {
            bt_card(cx - sf(14.0), cy - sf(14.0), cx + sf(14.0), cy + sf(14.0), sf(14.0), &c_chip, &c_accent, 1.0);
        }
        let num = format!("{}", day.d);
        let ink = if today {
            c_accent_ink
        } else if day.in_month {
            c_text
        } else {
            c_sub2
        };
        let has_ev = super::cal_sync::has_events_on(day.y, day.m as u8, day.d as u8);
        let y_off = if has_ev { -sf(1.5) } else { 0.0 };
        wf_text_c(&num, TF_S.borrow().as_ref(), cx, cy - sf(11.0) + y_off, cy + sf(11.0) + y_off, &ink);
        if has_ev {
            let dot_c = if today { c_accent_ink } else { c_accent };
            let dr = sf(1.8);
            fill_rr(cx - dr, cy + sf(8.0) - dr, cx + dr, cy + sf(8.0) + dr, dr, dot_c, 1.0);
        }
    }

    // Action chips row: Today | Sync | Feeds
    let by0 = sf(380.0);
    let by1 = sf(406.0);
    let gap = sf(8.0);
    let bw = ((rx - lx) - gap * 2.0) / 3.0;
    let btns = [("Today", PAN_ID_CAL_TODAY), ("Sync", PAN_ID_CAL_SYNC), ("Feeds", PAN_ID_CAL_FEEDS)];
    for (idx, (lbl, bid)) in btns.iter().enumerate() {
        let bl = lx + idx as f32 * (bw + gap);
        let br = bl + bw;
        bt_card(bl, by0, br, by1, sf(13.0), &c_chip, &c_line, 1.0);
        pan_hover(bl, by0, br, by1, sf(13.0), *bid);
        wf_text_c(lbl, TF_S.borrow().as_ref(), (bl + br) * 0.5, by0, by1, &c_text);
    }

    // Selected-day Agenda section (synced Google / Outlook / iCloud / local .ics feeds)
    let is_today = sy == lt.wYear as i32 && sm == lt.wMonth as i32 && sd == lt.wDay as i32;
    let ag_title = if is_today {
        "Today's agenda".to_string()
    } else {
        let sel_st = SYSTEMTIME {
            wYear: sy.max(1601) as u16,
            wMonth: sm.clamp(1, 12) as u16,
            wDay: sd.clamp(1, 31) as u16,
            ..Default::default()
        };
        date_text(&sel_st, "ddd, d MMM", 32)
    };
    let feeds = super::cal_sync::feed_count();
    let badge = if feeds == 0 {
        "Not connected".to_string()
    } else if feeds == 1 {
        "1 feed".to_string()
    } else {
        format!("{feeds} feeds")
    };
    text(&ag_title, TF_SS.borrow().as_ref(), lx, sf(416.0), rx - sf(90.0), sf(434.0), c_text, 1.0);
    text(&badge, TF_XS.borrow().as_ref(), rx - sf(90.0), sf(417.0), rx, sf(434.0), c_sub, 1.0);

    {
        let mut urls = CAL_EV_URLS.borrow_mut();
        for u in urls.iter_mut() {
            u.clear();
        }
    }
    let card_t = sf(438.0);
    let card_b = sf(536.0);
    bt_card(lx, card_t, rx, card_b, sf(12.0), &c_chip, &c_line, 1.0);

    if feeds == 0 {
        pan_hover(lx, card_t, rx, card_b, sf(12.0), PAN_ID_CAL_FEEDS);
        wf_text_c(
            "+ Connect Google, Outlook, or iCloud",
            TF_SS.borrow().as_ref(),
            (lx + rx) * 0.5,
            card_t + sf(24.0),
            card_t + sf(44.0),
            &c_accent,
        );
        wf_text_c(
            "Paste private .ics URL in calendars.txt",
            TF_XS.borrow().as_ref(),
            (lx + rx) * 0.5,
            card_t + sf(48.0),
            card_t + sf(68.0),
            &c_sub,
        );
    } else {
        let events = super::cal_sync::events_for_day(sy, sm as u8, sd as u8);
        if events.is_empty() {
            wf_text_c("No scheduled events", TF_S.borrow().as_ref(), (lx + rx) * 0.5, card_t, card_b, &c_sub);
        } else {
            let row_h = sf(30.0);
            let mut urls = CAL_EV_URLS.borrow_mut();
            for (idx, ev) in events.iter().take(3).enumerate() {
                let ry = card_t + sf(5.0) + idx as f32 * row_h;
                let has_join = ev.meeting_url.is_some();
                if let Some(u) = &ev.meeting_url {
                    urls[idx] = u.clone();
                    pan_hover(lx + sf(4.0), ry, rx - sf(4.0), ry + row_h - sf(2.0), sf(8.0), PAN_ID_CAL_EV + idx as i32);
                }
                // Accent vertical bar
                fill_rr(lx + sf(10.0), ry + sf(6.0), lx + sf(13.0), ry + row_h - sf(8.0), sf(1.5), c_accent, 1.0);
                let time_s = ev.time_label();
                let time_w = sf(46.0);
                text(&time_s, TF_XS.borrow().as_ref(), lx + sf(18.0), ry, lx + sf(18.0) + time_w, ry + row_h - sf(2.0), c_sub, 1.0);
                let title_r = if has_join { rx - sf(50.0) } else { rx - sf(10.0) };
                text(&ev.title, TF_S.borrow().as_ref(), lx + sf(66.0), ry, title_r, ry + row_h - sf(2.0), c_text, 1.0);
                if has_join {
                    fill_rr(rx - sf(46.0), ry + sf(5.0), rx - sf(8.0), ry + row_h - sf(7.0), sf(8.0), c_accent, 1.0);
                    wf_text_c("Join", TF_XS.borrow().as_ref(), rx - sf(27.0), ry + sf(5.0), ry + row_h - sf(7.0), &c_accent_ink);
                }
            }
        }
    }
}

/// Handle clicks in the Calendar flyout (navigation, day selection, sync, feeds, meeting Join).
pub fn cal_activate(id: i32) {
    if id == PAN_ID_CAL_PREV {
        cal_step(-1);
    } else if id == PAN_ID_CAL_NEXT {
        cal_step(1);
    } else if id == PAN_ID_CAL_TODAY {
        cal_today();
    } else if id == PAN_ID_CAL_SYNC {
        super::cal_sync::sync_async();
    } else if id == PAN_ID_CAL_FEEDS {
        let p = super::cal_sync::ensure_calendars_file();
        shell_open(&p.to_string_lossy());
        return;
    } else if (PAN_ID_CAL_DAY..PAN_ID_CAL_DAY + 42).contains(&id) {
        let d = CAL_GRID.borrow()[(id - PAN_ID_CAL_DAY) as usize];
        if d.y > 0 {
            CAL_SEL_Y.set(d.y);
            CAL_SEL_M.set(d.m);
            CAL_SEL_D.set(d.d);
            if !d.in_month {
                CAL_Y.set(d.y);
                CAL_M.set(d.m);
            }
        }
    } else if (PAN_ID_CAL_EV..PAN_ID_CAL_EV + 3).contains(&id) {
        let url = CAL_EV_URLS.borrow()[(id - PAN_ID_CAL_EV) as usize].clone();
        if !url.is_empty() {
            shell_open(&url);
        }
        return;
    } else {
        return;
    }
    let pan = PAN.get();
    if !pan.0.is_null() {
        w12_invalidate(pan, None, false);
    }
}
