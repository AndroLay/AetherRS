//! Drawing formulas.

use super::{Colors, Fonts, Pen, PAD};
use crate::calc::act::BtnAct;
use crate::calc::engine::eval_graph_expr;
use crate::calc::pads::{self, BtnStyle};
use crate::calc::{rgba, AppState};
use crate::canvas::{Color, Rect};

impl AppState {
    pub(super) fn paint_graph(&mut self, p: &mut Pen) {
        let c = p.c;
        let Colors { dark, text, sub, border, num_bg, card_bg, .. } = p.colors;
        let Fonts { f_mode_l, f_sub, .. } = p.fonts;
        let calc_w = p.calc_w;

        let plot_h = ((self.h - 300.0).max(150.0)).min(self.h * 0.48);
        let plot = Rect { left: PAD, top: 46.0, right: calc_w - PAD, bottom: 46.0 + plot_h };
        self.graph_rect = plot;
        c.fill(plot, 8.0, if dark { rgba(24, 24, 30, 0.92) } else { rgba(255, 255, 255, 0.96) });
        c.stroke(plot, 8.0, border, 1.0);

        // Grid & axes
        c.set_clip(Some(plot));
        let pw = (plot.right - plot.left).max(1.0);
        let ph = (plot.bottom - plot.top).max(1.0);
        let xmin = self.eng.graph_xmin;
        let xmax = self.eng.graph_xmax;
        let ymin = self.eng.graph_ymin;
        let ymax = self.eng.graph_ymax;
        let to_sx = |x: f64| plot.left + ((x - xmin) / (xmax - xmin)) as f32 * pw;
        let to_sy = |y: f64| plot.bottom - ((y - ymin) / (ymax - ymin)) as f32 * ph;

        let grid_col = if dark { rgba(255, 255, 255, 0.06) } else { rgba(0, 0, 0, 0.07) };
        let axis_col = if dark { rgba(255, 255, 255, 0.30) } else { rgba(0, 0, 0, 0.35) };
        let x_step = nice_step((xmax - xmin) / 6.0);
        let y_step = nice_step((ymax - ymin) / 5.0);
        let mut gx = (xmin / x_step).ceil() * x_step;
        while gx <= xmax {
            let sx = to_sx(gx);
            c.line(sx, plot.top, sx, plot.bottom, grid_col, 1.0);
            gx += x_step;
        }
        let mut gy = (ymin / y_step).ceil() * y_step;
        while gy <= ymax {
            let sy = to_sy(gy);
            c.line(plot.left, sy, plot.right, sy, grid_col, 1.0);
            gy += y_step;
        }
        if xmin <= 0.0 && xmax >= 0.0 {
            let sx = to_sx(0.0);
            c.line(sx, plot.top, sx, plot.bottom, axis_col, 1.4);
        }
        if ymin <= 0.0 && ymax >= 0.0 {
            let sy = to_sy(0.0);
            c.line(plot.left, sy, plot.right, sy, axis_col, 1.4);
        }

        // Plot up to 3 curves
        let curve_colors = [
            self.accent,
            rgba(52, 211, 153, 1.0),
            rgba(251, 191, 36, 1.0),
        ];
        let samples = (pw.round() as usize).clamp(80, 600);
        for (ci, expr) in self.eng.graph_exprs.iter().enumerate() {
            if expr.trim().is_empty() {
                continue;
            }
            let col = curve_colors[ci];
            let mut prev: Option<(f32, f32)> = None;
            for i in 0..=samples {
                let t = i as f64 / samples as f64;
                let xv = xmin + t * (xmax - xmin);
                if let Some(yv) = eval_graph_expr(expr, xv) {
                    let sx = to_sx(xv);
                    let sy = to_sy(yv);
                    if sy >= plot.top - ph && sy <= plot.bottom + ph {
                        if let Some((px, py)) = prev {
                            if (sy - py).abs() < ph * 0.65 {
                                let y0 = py.min(sy) - 0.9;
                                let y1 = py.max(sy) + 0.9;
                                c.fill(Rect { left: px.min(sx) - 0.8, top: y0, right: px.max(sx) + 0.8, bottom: y1 }, 0.8, col);
                            }
                        }
                        prev = Some((sx, sy));
                    } else {
                        prev = None;
                    }
                } else {
                    prev = None;
                }
            }
        }

        // Interactive hover trace
        if let Some((mx, my)) = self.graph_hover {
            if mx >= plot.left && mx <= plot.right && my >= plot.top && my <= plot.bottom {
                let xv = xmin + ((mx - plot.left) / pw) as f64 * (xmax - xmin);
                if let Some(yv) = eval_graph_expr(&self.eng.graph_exprs[self.eng.graph_active], xv) {
                    let sy = to_sy(yv);
                    if sy >= plot.top && sy <= plot.bottom {
                        c.line(mx, plot.top, mx, plot.bottom, rgba(255, 255, 255, 0.16), 1.0);
                        c.circle(mx, sy, 4.0, curve_colors[self.eng.graph_active]);
                        let tag = format!("({:.2}, {:.2})", xv, yv);
                        let tw = c.text_w(&tag, f_sub) + 12.0;
                        let tx = (mx + 8.0).min(plot.right - tw - 4.0);
                        let ty = (sy - 24.0).max(plot.top + 4.0);
                        let tr = Rect { left: tx, top: ty, right: tx + tw, bottom: ty + 20.0 };
                        c.fill(tr, 5.0, if dark { rgba(28, 28, 34, 0.92) } else { rgba(246, 246, 252, 0.95) });
                        c.stroke(tr, 5.0, border, 1.0);
                        c.text(&tag, f_sub, Rect { left: tr.left + 6.0, top: tr.top, right: tr.right - 4.0, bottom: tr.bottom }, text);
                    }
                }
            }
        }
        c.set_clip(None);

        // Zoom controls overlaid top-right inside plot
        p.btn(Rect { left: plot.right - 92.0, top: plot.top + 6.0, right: plot.right - 66.0, bottom: plot.top + 30.0 }, "+", BtnStyle::Func, BtnAct::GraphZoomIn, true);
        p.btn(Rect { left: plot.right - 62.0, top: plot.top + 6.0, right: plot.right - 36.0, bottom: plot.top + 30.0 }, "\u{2212}", BtnStyle::Func, BtnAct::GraphZoomOut, true);
        p.btn(Rect { left: plot.right - 32.0, top: plot.top + 6.0, right: plot.right - 6.0, bottom: plot.top + 30.0 }, "\u{21BA}", BtnStyle::Func, BtnAct::GraphReset, true);

        // 3 Function expression rows
        let mut ey = plot.bottom + 8.0;
        for i in 0..3 {
            let row = Rect { left: PAD, top: ey, right: calc_w - PAD, bottom: ey + 28.0 };
            let active = self.eng.graph_active == i;
            c.fill(row, 6.0, if active { num_bg } else { card_bg });
            c.stroke(row, 6.0, if active { curve_colors[i] } else { border }, if active { 1.5 } else { 1.0 });
            c.fill(Rect { left: row.left + 6.0, top: row.top + 6.0, right: row.left + 10.0, bottom: row.bottom - 6.0 }, 2.0, curve_colors[i]);
            let lbl = format!("f{}(x) =", i + 1);
            c.text(&lbl, f_sub, Rect { left: row.left + 16.0, top: row.top, right: row.left + 64.0, bottom: row.bottom }, sub);
            let val = if self.eng.graph_exprs[i].is_empty() {
                if active { "Type expression..." } else { "" }
            } else {
                &self.eng.graph_exprs[i]
            };
            let expr = &self.eng.graph_exprs[i];
            if active {
                let (at, sel) = crate::text_edit::view("graph", expr);
                let x_of = |at: usize| (row.left + 66.0 + if at == 0 { 0.0 } else { c.text_w(&expr[..at], f_mode_l) }).min(row.right - 8.0);
                c.text_cursor(x_of(at), row.top + 4.0, row.bottom - 4.0);
                if !sel.is_empty() {
                    let r = Rect { left: x_of(sel.start), top: row.top + 4.0, right: x_of(sel.end), bottom: row.bottom - 4.0 };
                    c.fill(r, 3.0, Color { a: 0.35, ..curve_colors[i] });
                } else if !expr.is_empty() {
                    c.line(x_of(at) + 0.5, row.top + 6.0, x_of(at) + 0.5, row.bottom - 6.0, text, 1.0);
                }
            }
            c.text(val, f_mode_l, Rect { left: row.left + 66.0, top: row.top, right: row.right - 8.0, bottom: row.bottom }, if self.eng.graph_exprs[i].is_empty() { sub } else { text });
            p.hits.push((row, BtnAct::GraphSelect(i)));
            ey += 32.0;
        }

        // Compact graphing keypad
        let grid_top = ey + 2.0;
        let grid_h = (self.h - grid_top - PAD).max(110.0);
        p.keys(&pads::graph(), grid_top, grid_h);
    }
}

fn nice_step(raw: f64) -> f64 {
    let raw = raw.abs().max(1e-6);
    let pow = 10f64.powf(raw.log10().floor());
    let f = raw / pow;
    let m = if f <= 1.5 { 1.0 } else if f <= 3.5 { 2.0 } else if f <= 7.5 { 5.0 } else { 10.0 };
    m * pow
}
