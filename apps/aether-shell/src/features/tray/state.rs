//! What the tray knows. Only data and arithmetic: nothing here calls Windows, so all of it works without a desktop.

use windows::Win32::Foundation::RECT;

/// Most tray icons kept.
pub const MOST_ICONS: usize = 64;

/// One icon, as its program registered it. The picture is kept in `view.rs` under `id`.
#[derive(Clone)]
pub struct TrayIcon {
    pub id: u32,
    /// The window that gets the clicks. Handles have 32 bits in these messages, also for 64-bit programs.
    pub hwnd: u32,
    pub uid: u32,
    /// Programs that register with a GUID are found by it alone.
    pub guid: Option<u128>,
    /// The process that owns the icon (from the sender's window), used to avoid duplicate icons.
    pub pid: u32,
    pub callback: u32,
    pub version: u32,
    pub hidden: bool,
    pub tip: String,
}

/// The window with the icons.
pub struct Flyout {
    pub open: bool,
    pub rect: RECT,
    /// How far it still has to slide in, in pixels.
    pub slide: f32,
    pub hot: Option<usize>,
    pub tracking: bool,
    pub grid: Grid,
    /// The icon in each cell.
    pub cells: Vec<u32>,
    pub from: From,
    /// The process whose icon was right-clicked, 0 for none. While it is set, the flyout stays open under the
    /// program's menu.
    pub hold: u32,
    /// The window that was in front when that menu was asked for.
    pub hold_front: isize,
}

/// Where the flyout was opened from.
#[derive(Clone, Copy)]
pub struct From {
    pub x: i32,
    pub bottom: i32,
    /// The edge of the taskbar: 0 bottom, 1 top, 2 left, 3 right.
    pub edge: i32,
}

/// The cells of the flyout.
#[derive(Clone, Copy)]
pub struct Grid {
    pub cell: i32,
    pub pad: i32,
    pub cols: i32,
    pub n: i32,
}

pub struct Tray {
    pub icons: Vec<TrayIcon>,
    pub last_id: u32,
    /// Another program had the tray for a while: some icons may have gone there.
    pub lost: bool,
    /// When the programs were asked for their icons, in milliseconds since Windows started. 0 = not yet.
    pub asked: u64,
    /// The `mark` of what `tray-icons.dat` holds. None until the icons of the last start are back.
    pub kept: Option<(u32, usize)>,
    pub flyout: Flyout,
}

impl Grid {
    pub fn new(n: i32, cell: i32, pad: i32) -> Grid {
        Grid { cell, pad, cols: n.clamp(1, 5), n }
    }

    /// Width and height. An empty flyout is `empty` wide and one cell high, for its text.
    pub fn size(&self, empty: i32) -> (i32, i32) {
        let rows = if self.n > 0 { (self.n + self.cols - 1) / self.cols } else { 1 };
        let w = if self.n > 0 { self.cols * self.cell + 2 * self.pad } else { empty };
        (w, rows * self.cell + 2 * self.pad)
    }

    /// The top left corner of cell `k` inside the flyout.
    pub fn corner(&self, k: usize) -> (i32, i32) {
        let k = k as i32;
        (self.pad + k % self.cols * self.cell, self.pad + k / self.cols * self.cell)
    }

    /// The cell at a point of the flyout.
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        if x < self.pad || y < self.pad || self.cell <= 0 {
            return None;
        }
        let (col, row) = ((x - self.pad) / self.cell, (y - self.pad) / self.cell);
        let k = row * self.cols + col;
        (col < self.cols && k < self.n).then_some(k as usize)
    }
}

impl Flyout {
    /// The middle of cell `k` on the screen.
    pub fn center(&self, k: usize) -> (i32, i32) {
        let (x, y) = self.grid.corner(k);
        (self.rect.left + x + self.grid.cell / 2, self.rect.top + y + self.grid.cell / 2)
    }

    /// The cell of an icon on the screen, while the flyout is open.
    pub fn cell_of(&self, id: u32) -> Option<RECT> {
        if !self.open {
            return None;
        }
        let (x, y) = self.grid.corner(self.cells.iter().position(|&c| c == id)?);
        let (l, t) = (self.rect.left + x, self.rect.top + y);
        Some(RECT { left: l, top: t, right: l + self.grid.cell, bottom: t + self.grid.cell })
    }
}

impl Tray {
    pub const fn new() -> Tray {
        Tray {
            icons: Vec::new(),
            last_id: 0,
            lost: false,
            asked: 0,
            kept: None,
            flyout: Flyout {
                open: false,
                rect: RECT { left: 0, top: 0, right: 0, bottom: 0 },
                slide: 0.0,
                hot: None,
                tracking: false,
                grid: Grid { cell: 1, pad: 0, cols: 1, n: 0 },
                cells: Vec::new(),
                from: From { x: 0, bottom: 0, edge: 0 },
                hold: 0,
                hold_front: 0,
            },
        }
    }

    /// Another value after an icon came or went.
    pub fn mark(&self) -> (u32, usize) {
        (self.last_id, self.icons.len())
    }

    /// The icon a program means: by its GUID when it gave one, else by window and number.
    pub fn find(&self, hwnd: u32, uid: u32, guid: Option<u128>) -> Option<usize> {
        self.icons.iter().position(|t| match guid {
            Some(g) => t.guid == Some(g),
            None => t.hwnd == hwnd && t.uid == uid,
        })
    }

    /// The icon in cell `k`.
    pub fn in_cell(&self, k: usize) -> Option<&TrayIcon> {
        let id = *self.flyout.cells.get(k)?;
        self.icons.iter().find(|t| t.id == id)
    }
}
