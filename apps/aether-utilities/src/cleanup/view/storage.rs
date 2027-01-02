//! What fills the drive, by kind.

use super::*;
use super::view::paint_scrollbar;

/// Distinct harmonious color per storage bucket: differentiates `AppData` (soft indigo/violet)
/// from `System, Apps & Other` (cool slate) in both the stacked bar and row legend dots.
fn bucket_color(b: &StorageBucket) -> Color {
    let low = b.name.to_ascii_lowercase();
    if low.contains("appdata") {
        rgba(136, 118, 246, 1.0) // Soft Indigo/Violet
    } else if low.contains("system") || low.contains("other") {
        rgba(110, 122, 142, 1.0) // Cool Slate
    } else {
        rgba(b.rgb.0, b.rgb.1, b.rgb.2, 1.0)
    }
}

impl AppState {
    /// One stacked color bar with all kinds, then aligned rows with uniform `Open` spacer and thin scrollbar.
    pub(super) fn paint_storage(&mut self, c: &Canvas, list_r: Rect, look: &Style) {
        let Style { dark, text, sub, row_hov, border, btn_bg, btn_hov, ref f_sec, ref f_body, ref f_sub, ref f_btn, .. } = *look;
        let mut y = list_r.top + 14.0 - c.glide(1, self.scroll);
        // Segmented color bar for storage categories
        let seg_r = Rect { left: list_r.left + 16.0, top: y, right: list_r.right - 16.0, bottom: y + 18.0 };
        c.fill(seg_r, 6.0, if dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.08) });
        let total_used: u64 = self.buckets.iter().map(|b| b.bytes).sum::<u64>().max(1);
        let mut sx = seg_r.left;
        let seg_w = seg_r.right - seg_r.left;
        for b in &self.buckets {
            let w = seg_w * (b.bytes as f64 / total_used as f64) as f32;
            if w >= 2.0 {
                c.fill(
                    Rect { left: sx, top: seg_r.top, right: (sx + w - 1.5).max(sx + 1.0).min(seg_r.right), bottom: seg_r.bottom },
                    3.0,
                    bucket_color(b),
                );
                sx += w;
            }
        }
        y += 34.0;

        // P0 #6: Always reserve the same right-hand `Open` button slot so every Size aligns vertically!
        let open_w = look.wide(c, "Open", 58.0);
        for (i, b) in self.buckets.iter().enumerate() {
            let rr = Rect { left: list_r.left + 10.0, top: y, right: list_r.right - 14.0, bottom: y + 50.0 };
            if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                if self.hover == Hit::OpenBucket(i) {
                    c.fill(rr, 6.0, row_hov);
                }
                let col = bucket_color(b);
                c.circle(rr.left + 16.0, rr.top + 25.0, 6.0, col);
                let ob = Rect { left: rr.right - 10.0 - open_w, top: rr.top + 11.0, right: rr.right - 10.0, bottom: rr.top + 39.0 };
                let right_edge = ob.left - 14.0;
                let sz = scan::fmt_bytes(b.bytes);
                let sw = c.text_w(&sz, f_sec) + 4.0;
                c.text(
                    crate::lang::keep(&b.name),
                    f_body,
                    Rect { left: rr.left + 32.0, top: rr.top + 7.0, right: (right_edge - sw - 16.0).max(rr.left + 140.0), bottom: rr.top + 27.0 },
                    text,
                );
                let sub_s = b.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "Operating system, installed apps, and uncategorized files".into());
                c.text(
                    &sub_s,
                    f_sub,
                    Rect { left: rr.left + 32.0, top: rr.top + 27.0, right: (right_edge - sw - 16.0).max(rr.left + 140.0), bottom: rr.top + 45.0 },
                    sub,
                );
                c.text(&sz, f_sec, Rect { left: right_edge - sw, top: rr.top + 14.0, right: right_edge, bottom: rr.top + 36.0 }, text);
                if b.path.is_some() {
                    c.fill(ob, 5.0, if self.hover == Hit::OpenBucket(i) { btn_hov } else { btn_bg });
                    c.stroke(ob, 5.0, border, 1.0);
                    c.text("Open", f_btn, ob, text);
                    if !self.confirm_open {
                        self.hits.push((ob, Hit::OpenBucket(i)));
                    }
                }
            }
            y += 56.0;
        }
        paint_scrollbar(c, list_r, self.scroll, self.max_scroll(), dark);
    }
}
