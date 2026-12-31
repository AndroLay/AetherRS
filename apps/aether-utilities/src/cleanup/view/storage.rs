//! What fills the drive, by kind.

use super::*;

impl AppState {
    /// One bar with all kinds, then a row for each.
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
                c.fill(Rect { left: sx, top: seg_r.top, right: (sx + w - 1.0).min(seg_r.right), bottom: seg_r.bottom }, 3.0, rgba(b.rgb.0, b.rgb.1, b.rgb.2, 1.0));
                sx += w;
            }
        }
        y += 34.0;

        for (i, b) in self.buckets.iter().enumerate() {
            let rr = Rect { left: list_r.left + 10.0, top: y, right: list_r.right - 14.0, bottom: y + 50.0 };
            if rr.bottom >= list_r.top && rr.top <= list_r.bottom {
                if self.hover == Hit::OpenBucket(i) {
                    c.fill(rr, 6.0, row_hov);
                }
                c.circle(rr.left + 16.0, rr.top + 25.0, 6.0, rgba(b.rgb.0, b.rgb.1, b.rgb.2, 1.0));
                c.text(crate::lang::keep(&b.name), f_body, Rect { left: rr.left + 32.0, top: rr.top + 7.0, right: rr.right - 180.0, bottom: rr.top + 27.0 }, text);
                let sub_s = b.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "Operating system, installed apps, and uncategorized files".into());
                c.text(&sub_s, f_sub, Rect { left: rr.left + 32.0, top: rr.top + 27.0, right: rr.right - 180.0, bottom: rr.top + 45.0 }, sub);
                let sz = scan::fmt_bytes(b.bytes);
                let sw = c.text_w(&sz, f_sec) + 4.0;
                let right_edge = if b.path.is_some() { rr.right - 78.0 } else { rr.right - 12.0 };
                c.text(&sz, f_sec, Rect { left: right_edge - sw, top: rr.top + 14.0, right: right_edge, bottom: rr.top + 36.0 }, text);
                if b.path.is_some() {
                    let ob = Rect { left: rr.right - 68.0, top: rr.top + 11.0, right: rr.right - 10.0, bottom: rr.top + 39.0 };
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
    }
}
