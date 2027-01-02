//! The disk map: every folder is a box as large as what it holds, rendered with a soft Obsidian categorical palette.
//! `Choose a folder` and `Open folder` live on the shared top toolbar row in `disk.rs` for maximum treemap canvas height.

use super::*;

impl AppState {
    pub(in crate::cleanup) fn paint_map(&mut self, c: &Canvas, r: Rect, text: Color, sub: Color, btn: (Color, Color)) {
        let f_body = Font::new("Segoe UI Variable Text", 12.5, 600, false, self.scale);
        let f_small = Font::new("Segoe UI Variable Text", 11.0, 400, false, self.scale);
        let f_btn = Font::new("Segoe UI Variable Text", 12.0, 600, true, self.scale);
        let Some(root) = &self.map else {
            let got = scan::fmt_bytes(map::BYTES.load(std::sync::atomic::Ordering::Relaxed));
            let line = Rect { left: r.left + 16.0, top: r.top + 14.0, right: r.right - 16.0, bottom: r.top + 40.0 };
            return c.text(&format!("Reading the disk: {got} so far"), &f_body, line, sub);
        };
        let Some(n) = map::at(root, &self.map_way) else { return };

        // Compact single-line breadcrumb + total size strip (Open folder is aligned on the top row with Choose a folder).
        let row = Rect { left: r.left + 12.0, top: r.top + 6.0, right: r.right - 12.0, bottom: r.top + 30.0 };
        let mut x = row.left;
        if !self.map_way.is_empty() {
            let b = Rect { left: x, top: row.top, right: x + 58.0, bottom: row.bottom };
            c.fill(b, 5.0, if self.hover == Hit::MapUp { btn.1 } else { btn.0 });
            c.text("\u{2190} Back", &f_btn, b, text);
            self.hits.push((b, Hit::MapUp));
            x = b.right + 10.0;
        }
        let place = map::path(root, &self.map_way).to_string_lossy().into_owned();
        let size = format!("{} ({} items)", scan::fmt_bytes(n.bytes), view::fmt_count(n.files));
        let sw = c.text_w(&size, &f_small) + 8.0;
        c.text(&size, &f_small, Rect { left: row.right - sw, top: row.top + 2.0, right: row.right, bottom: row.bottom }, sub);
        c.text(crate::lang::keep(&place), &f_body, Rect { left: x, top: row.top + 1.0, right: row.right - sw - 12.0, bottom: row.bottom }, text);

        // Bottom interaction hint / live hover readout
        let foot = Rect { left: row.left, top: r.bottom - 24.0, right: row.right, bottom: r.bottom - 5.0 };
        let hint = match self.hover {
            Hit::MapBox(i) if n.kids.get(i).is_some() => {
                let k = &n.kids[i];
                let part = k.bytes as f64 * 100.0 / n.bytes.max(1) as f64;
                format!(
                    "{}: {} ({part:.1}%) \u{b7} {} items  \u{2014}  Double-click to zoom in \u{b7} Right-click for options",
                    k.name,
                    scan::fmt_bytes(k.bytes),
                    view::fmt_count(k.files)
                )
            }
            _ => "Double-click to zoom in \u{b7} Right-click for options \u{b7} Read-only disk map".into(),
        };
        c.text(&hint, &f_small, foot, sub);

        let m = [row.left, row.bottom + 6.0, row.right, foot.top - 5.0];
        let sizes: Vec<u64> = n.kids.iter().map(|k| k.bytes).collect();
        let edge_stroke = if self.dark { rgba(255, 255, 255, 0.14) } else { rgba(0, 0, 0, 0.14) };
        for (i, (k, b)) in n.kids.iter().zip(map::boxes(&sizes, m)).enumerate() {
            let q = Rect { left: b[0] + 1.5, top: b[1] + 1.5, right: b[2] - 1.5, bottom: b[3] - 1.5 };
            let (w, h) = (q.right - q.left, q.bottom - q.top);
            if w < 2.0 || h < 2.0 {
                continue;
            }
            let (cr, cg, cb) = map::tone(k);
            let hot = self.hover == Hit::MapBox(i);
            let rad = 5.0_f32.min(w * 0.25).min(h * 0.25);
            c.fill(q, rad, rgba(cr, cg, cb, if hot { 0.96 } else { 0.78 }));
            if w > 8.0 && h > 8.0 {
                c.stroke(q, rad, if hot { rgba(255, 255, 255, 0.48) } else { edge_stroke }, 1.0);
            }
            let white = rgba(255, 255, 255, 1.0);
            if w > 60.0 && h > 24.0 {
                c.text(crate::lang::keep(&k.name), &f_body, Rect { left: q.left + 8.0, top: q.top + 5.0, right: q.right - 6.0, bottom: q.top + 23.0 }, white);
            }
            if w > 60.0 && h > 42.0 {
                c.text(&scan::fmt_bytes(k.bytes), &f_small, Rect { left: q.left + 8.0, top: q.top + 23.0, right: q.right - 6.0, bottom: q.top + 39.0 }, rgba(255, 255, 255, 0.88));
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
                        unsafe { ShellExecuteW(None, windows::core::w!("open"), pcw(&p), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
                    }
                }
            }
            _ => {}
        }
        self.hover = Hit::None;
    }
}
