//! The disk map: every folder is a box as large as what it holds.

use super::*;

impl AppState {
    pub(in crate::cleanup) fn paint_map(&mut self, c: &Canvas, r: Rect, text: Color, sub: Color, btn: (Color, Color)) {
        let f_body = Font::new("Segoe UI Variable Text", 13.0, 600, false, self.scale);
        let f_small = Font::new("Segoe UI Variable Text", 11.5, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.5, 600, true, self.scale);
        let Some(root) = &self.map else {
            let got = scan::fmt_bytes(map::BYTES.load(std::sync::atomic::Ordering::Relaxed));
            let line = Rect { left: r.left + 16.0, top: r.top + 14.0, right: r.right - 16.0, bottom: r.top + 40.0 };
            return c.text(&format!("Reading the disk: {got} so far"), &f_body, line, sub);
        };
        let Some(n) = map::at(root, &self.map_way) else { return };
        // Where we are, and the ways out.
        let row = Rect { left: r.left + 12.0, top: r.top + 10.0, right: r.right - 12.0, bottom: r.top + 38.0 };
        let mut x = row.left;
        if !self.map_way.is_empty() {
            let b = Rect { left: x, top: row.top, right: x + 64.0, bottom: row.bottom };
            c.fill(b, 6.0, if self.hover == Hit::MapUp { btn.1 } else { btn.0 });
            c.text("Back", &f_btn, b, text);
            self.hits.push((b, Hit::MapUp));
            x = b.right + 12.0;
        }
        let show = Rect { left: row.right - 132.0, top: row.top, right: row.right, bottom: row.bottom };
        c.fill(show, 6.0, if self.hover == Hit::MapShow { btn.1 } else { btn.0 });
        c.text("Open folder", &f_btn, show, text);
        self.hits.push((show, Hit::MapShow));
        let place = map::path(root, &self.map_way).to_string_lossy().into_owned();
        let size = scan::fmt_bytes(n.bytes);
        let sw = c.text_w(&size, &f_body) + 6.0;
        c.text(&size, &f_body, Rect { left: show.left - 14.0 - sw, top: row.top + 4.0, right: show.left - 10.0, bottom: row.bottom }, text);
        c.text(crate::lang::keep(&place), &f_body, Rect { left: x, top: row.top + 4.0, right: show.left - 24.0 - sw, bottom: row.bottom }, text);
        // The box under the mouse is named below the map: small boxes have no room for a name.
        let foot = Rect { left: row.left, top: r.bottom - 26.0, right: row.right, bottom: r.bottom - 6.0 };
        let hint = match self.hover {
            Hit::MapBox(i) if n.kids.get(i).is_some() => {
                let k = &n.kids[i];
                let part = k.bytes as f64 * 100.0 / n.bytes.max(1) as f64;
                format!("{}: {} ({part:.0}%)", k.name, scan::fmt_bytes(k.bytes))
            }
            _ => "Click a folder to look inside. Nothing can be deleted here.".into(),
        };
        c.text(&hint, &f_small, foot, sub);
        let m = [row.left, row.bottom + 10.0, row.right, foot.top - 6.0];
        let sizes: Vec<u64> = n.kids.iter().map(|k| k.bytes).collect();
        for (i, (k, b)) in n.kids.iter().zip(map::boxes(&sizes, m)).enumerate() {
            let q = Rect { left: b[0] + 1.0, top: b[1] + 1.0, right: b[2] - 1.0, bottom: b[3] - 1.0 };
            let (w, h) = (q.right - q.left, q.bottom - q.top);
            if w < 2.0 || h < 2.0 {
                continue;
            }
            let (cr, cg, cb) = map::tone(k);
            c.fill(q, 5.0_f32.min(w * 0.25).min(h * 0.25), rgba(cr, cg, cb, if self.hover == Hit::MapBox(i) { 1.0 } else { 0.82 }));
            let white = rgba(255, 255, 255, 1.0);
            if w > 62.0 && h > 24.0 {
                c.text(crate::lang::keep(&k.name), &f_body, Rect { left: q.left + 8.0, top: q.top + 5.0, right: q.right - 6.0, bottom: q.top + 24.0 }, white);
            }
            if w > 62.0 && h > 44.0 {
                c.text(&scan::fmt_bytes(k.bytes), &f_small, Rect { left: q.left + 8.0, top: q.top + 23.0, right: q.right - 6.0, bottom: q.top + 40.0 }, rgba(255, 255, 255, 0.86));
            }
            self.hits.push((q, Hit::MapBox(i)));
        }
    }

    pub(in crate::cleanup) fn map_click(&mut self, h: Hit) {
        match h {
            Hit::MapUp => {
                self.map_way.pop();
            }
            Hit::MapBox(i) => {
                let inside = self.map.as_ref().and_then(|r| map::at(r, &self.map_way)).and_then(|n| n.kids.get(i)).is_some_and(|k| k.folder && !k.kids.is_empty());
                if inside {
                    self.map_way.push(i);
                }
            }
            Hit::MapShow => {
                if let Some(r) = &self.map {
                    let target = map::path(r, &self.map_way);
                    if target.is_file() && aether_shell_core::files::file_ops::activate_file_smart(HWND::default(), &target) {
                        // Opened via universal activator.
                    } else {
                        let p = to_wide_z(&target.to_string_lossy());
                        // SAFETY: the text lives for the call.
                        unsafe { ShellExecuteW(None, windows::core::w!("open"), pcw(&p), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
                    }
                }
            }
            _ => {}
        }
        self.hover = Hit::None;
    }
}
