//! Simple, zero-bloat DIP layout primitives (`Rect`, `VStack`, `HStack`, `GridLayout`, `Justified`).

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

impl Size {
    pub const fn new(w: f32, h: f32) -> Self {
        Self { w, h }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Insets {
    pub const fn all(v: f32) -> Self {
        Self { left: v, top: v, right: v, bottom: v }
    }

    pub const fn xy(x: f32, y: f32) -> Self {
        Self { left: x, top: y, right: x, bottom: y }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn center_x(self) -> f32 {
        self.x + self.w * 0.5
    }

    pub fn center_y(self) -> f32 {
        self.y + self.h * 0.5
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    pub fn inset(self, ins: Insets) -> Self {
        Self {
            x: self.x + ins.left,
            y: self.y + ins.top,
            w: (self.w - ins.left - ins.right).max(0.0),
            h: (self.h - ins.top - ins.bottom).max(0.0),
        }
    }

    pub fn translate(self, dx: f32, dy: f32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, w: self.w, h: self.h }
    }

    pub fn to_d2d(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}

/// Top-to-bottom linear cursor inside a bounding rectangle.
#[derive(Clone, Copy, Debug)]
pub struct VStack {
    bounds: Rect,
    cursor_y: f32,
    gap: f32,
}

impl VStack {
    pub fn new(bounds: Rect, gap: f32) -> Self {
        Self { bounds, cursor_y: bounds.y, gap }
    }

    pub fn next(&mut self, height: f32) -> Rect {
        let r = Rect::new(self.bounds.x, self.cursor_y, self.bounds.w, height.max(0.0));
        self.cursor_y += height.max(0.0) + self.gap;
        r
    }

    pub fn space(&mut self, px: f32) {
        self.cursor_y += px;
    }

    pub fn cursor_y(&self) -> f32 {
        self.cursor_y
    }

    pub fn remaining(&self) -> Rect {
        let h = (self.bounds.bottom() - self.cursor_y).max(0.0);
        Rect::new(self.bounds.x, self.cursor_y, self.bounds.w, h)
    }
}

/// Left-to-right linear cursor inside a bounding rectangle.
#[derive(Clone, Copy, Debug)]
pub struct HStack {
    bounds: Rect,
    cursor_x: f32,
    gap: f32,
}

impl HStack {
    pub fn new(bounds: Rect, gap: f32) -> Self {
        Self { bounds, cursor_x: bounds.x, gap }
    }

    pub fn next(&mut self, width: f32) -> Rect {
        let r = Rect::new(self.cursor_x, self.bounds.y, width.max(0.0), self.bounds.h);
        self.cursor_x += width.max(0.0) + self.gap;
        r
    }

    pub fn space(&mut self, px: f32) {
        self.cursor_x += px;
    }

    pub fn remaining(&self) -> Rect {
        let w = (self.bounds.right() - self.cursor_x).max(0.0);
        Rect::new(self.cursor_x, self.bounds.y, w, self.bounds.h)
    }
}

/// Uniform column grid helper (used by Store v2 cards, Media library, Photos Crop/Fit).
#[derive(Clone, Copy, Debug)]
pub struct GridLayout {
    pub origin_x: f32,
    pub origin_y: f32,
    pub cols: usize,
    pub cell_w: f32,
    pub cell_h: f32,
    pub gap: f32,
}

impl GridLayout {
    pub fn fit_columns(area: Rect, min_cell_w: f32, aspect_h_over_w: f32, gap: f32) -> Self {
        let cols = (((area.w + gap) / (min_cell_w + gap)).floor() as usize).max(1);
        let cell_w = ((area.w - gap * (cols as f32 - 1.0)) / cols as f32).max(1.0);
        let cell_h = (cell_w * aspect_h_over_w).max(1.0);
        Self {
            origin_x: area.x,
            origin_y: area.y,
            cols,
            cell_w,
            cell_h,
            gap,
        }
    }

    pub fn fixed_columns(area: Rect, cols: usize, cell_h: f32, gap: f32) -> Self {
        let cols = cols.max(1);
        let cell_w = ((area.w - gap * (cols as f32 - 1.0)) / cols as f32).max(1.0);
        Self {
            origin_x: area.x,
            origin_y: area.y,
            cols,
            cell_w,
            cell_h,
            gap,
        }
    }

    pub fn cell(&self, index: usize) -> Rect {
        let col = index % self.cols;
        let row = index / self.cols;
        Rect::new(
            self.origin_x + col as f32 * (self.cell_w + self.gap),
            self.origin_y + row as f32 * (self.cell_h + self.gap),
            self.cell_w,
            self.cell_h,
        )
    }

    pub fn total_height(&self, count: usize) -> f32 {
        if count == 0 {
            return 0.0;
        }
        let rows = count.div_ceil(self.cols);
        rows as f32 * self.cell_h + (rows.saturating_sub(1) as f32) * self.gap
    }
}

/// Input item for the O(n) justified aspect-aware photo gallery layout.
#[derive(Clone, Copy, Debug)]
pub struct JustifiedItem {
    pub width: u32,
    pub height: u32,
}

/// Output rectangle from the O(n) justified layout pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JustifiedRect {
    pub index: usize,
    pub rect: Rect,
}

/// Single-pass O(n) justified row layout (uniform row height, natural aspect widths,
/// clamped extreme ratios `0.35..=4.5`, left-aligned final incomplete row).
pub fn layout_justified(
    items: &[JustifiedItem],
    origin_x: f32,
    origin_y: f32,
    available_w: f32,
    target_row_h: f32,
    gap: f32,
) -> (Vec<JustifiedRect>, f32) {
    let available_w = available_w.max(64.0);
    let target_row_h = target_row_h.max(48.0);
    let mut out = Vec::with_capacity(items.len());
    let mut y = origin_y;
    let mut row_start = 0usize;
    let mut aspect_sum = 0.0f32;

    for (i, item) in items.iter().enumerate() {
        let asp = if item.width > 0 && item.height > 0 {
            (item.width as f32 / item.height as f32).clamp(0.35, 4.5)
        } else {
            1.333
        };
        let count_in_row = i - row_start + 1;
        let next_sum = aspect_sum + asp;
        let row_w_at_target = next_sum * target_row_h + (count_in_row.saturating_sub(1) as f32) * gap;

        if row_w_at_target >= available_w {
            // If adding this wide item would shrink the row too much and we already have items
            // in the current row, flush the previous items first so rows stay balanced.
            let prev_count = i - row_start;
            let flush_end = if prev_count > 0 && (available_w / next_sum) < target_row_h * 0.75 {
                i - 1
            } else {
                i
            };
            let flush_sum = if flush_end < i { aspect_sum } else { next_sum };
            let flush_cnt = flush_end - row_start + 1;
            let gaps = (flush_cnt.saturating_sub(1) as f32) * gap;
            let row_h = ((available_w - gaps) / flush_sum).clamp(target_row_h * 0.65, target_row_h * 1.45);
            let mut x = origin_x;
            for (idx, it) in items.iter().enumerate().take(flush_end + 1).skip(row_start) {
                let a = if it.width > 0 && it.height > 0 {
                    (it.width as f32 / it.height as f32).clamp(0.35, 4.5)
                } else {
                    1.333
                };
                let w = if idx == flush_end {
                    (origin_x + available_w - x).max(16.0)
                } else {
                    a * row_h
                };
                out.push(JustifiedRect { index: idx, rect: Rect::new(x, y, w, row_h) });
                x += w + gap;
            }
            y += row_h + gap;
            if flush_end < i {
                row_start = i;
                aspect_sum = asp;
            } else {
                row_start = i + 1;
                aspect_sum = 0.0;
            }
        } else {
            aspect_sum = next_sum;
        }
    }

    // Final incomplete row: left-aligned at target height.
    if row_start < items.len() {
        let mut x = origin_x;
        for (idx, it) in items.iter().enumerate().skip(row_start) {
            let a = if it.width > 0 && it.height > 0 {
                (it.width as f32 / it.height as f32).clamp(0.35, 4.5)
            } else {
                1.333
            };
            let w = (a * target_row_h).min(available_w);
            out.push(JustifiedRect { index: idx, rect: Rect::new(x, y, w, target_row_h) });
            x += w + gap;
        }
        y += target_row_h;
    } else if y > origin_y {
        y -= gap;
    }

    (out, (y - origin_y).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn justified_handles_mixed_ultrawide_and_portrait() {
        let items = [
            JustifiedItem { width: 3440, height: 1440 }, // ultrawide
            JustifiedItem { width: 900, height: 1600 },  // portrait
            JustifiedItem { width: 1920, height: 1080 }, // 16:9
            JustifiedItem { width: 4000, height: 100 },  // extreme strip (clamped)
        ];
        let (rects, total_h) = layout_justified(&items, 0.0, 0.0, 900.0, 180.0, 10.0);
        assert_eq!(rects.len(), 4);
        assert!(total_h >= 180.0);
        for r in &rects {
            assert!(r.rect.w >= 16.0 && r.rect.h >= 48.0);
        }
    }
}
