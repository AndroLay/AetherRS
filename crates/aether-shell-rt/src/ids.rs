//! The numbers of window messages and timers. One list, so that no two things share a number.

use crate::prelude::*;

// ---- Window messages (WM_APP + n) ----
pub const WM_W12_RENDER: u32 = WM_APP + 40;
pub const WM_APPBAR: u32 = WM_APP + 1;
pub const WM_VOLCHG: u32 = WM_APP + 2;
pub const WM_NETCHG: u32 = WM_APP + 3;
pub const WM_PEEK: u32 = WM_APP + 10;
pub const WM_SETMODE: u32 = WM_APP + 11;
pub const WM_WINKEY: u32 = WM_APP + 12;
pub const WM_W12_BRI: u32 = WM_APP + 13;
pub const WM_W12_APPIDX: u32 = WM_APP + 14;
pub const WM_W12_RADIO: u32 = WM_APP + 15;
pub const WM_W12_WLAN: u32 = WM_APP + 16;
pub const WM_W12_MEDIAEV: u32 = WM_APP + 17;
pub const WM_W12_NLRESULT: u32 = WM_APP + 18;
pub const WM_W12_SHELLKEY: u32 = WM_APP + 19;
pub const WM_W12_TASK: u32 = WM_APP + 20;
pub const WM_W12_WALL: u32 = WM_APP + 21;
pub const WM_W12_FXHITS: u32 = WM_APP + 23;
pub const WM_W12_WALLCHG: u32 = WM_APP + 24;
pub const WM_W12_DIAG: u32 = WM_APP + 25;
pub const WM_W12_NEEDEXP: u32 = WM_APP + 26;
/// New Windows notifications wait in the notifications' queue.
pub const WM_W12_NOTIF: u32 = WM_APP + 27;
/// Volume keys or wheel: wp = APPCOMMAND_VOLUME_UP/DOWN/MUTE. Sent by the keyboard hook (`keyboard_hook.rs`), which swallows
/// the key, so Windows' own volume display doesn't appear.
pub const WM_W12_VOLKEY: u32 = WM_APP + 28;
/// The lyrics of this song have arrived (lyrics.rs); the UI only has to draw the notch again.
pub const WM_W12_LYRIC: u32 = WM_APP + 29;
/// The shell's message about the Start Menu folders/AppsFolder (start.rs `st_idx_register_notify`).
pub const WM_W12_STARTNOTIFY: u32 = WM_APP + 30;
/// UWP host events (windows_compat/store_host.rs): WPARAM = event, LPARAM = event data.
pub const WM_W12_UWPHOST: u32 = WM_APP + 31;
/// "Open this target" request from another AetherRS program; LPARAM = Box<String> (receiver frees it).
pub const WM_W12_OPEN: u32 = WM_APP + 32;
/// Desktop slideshow worker finished (wallpaper/slideshow.rs): WPARAM = 1 when the image changed, LPARAM = next step in ms
/// (0 = slideshow off).
pub const WM_W12_SLIDESHOW: u32 = WM_APP + 33;
/// Ctrl+Shift+Esc intercepted by keyboard hook when `[apps] taskmgr` is enabled.
pub const WM_W12_TASKMGR: u32 = WM_APP + 34;
/// Calendar iCal feeds finished syncing on a background thread (calendar_sync.rs).
pub const WM_W12_CALSYNC: u32 = WM_APP + 35;
/// External desktop widget IPC message arrived on `\\.\pipe\aether-widgets` (widgets.rs).
pub const WM_W12_WIDGET_IPC: u32 = WM_APP + 36;
/// A launch worker handed targets back (`hotkeys::open_rest_deliver`).
pub const WM_W12_OPENREST: u32 = WM_APP + 44;
/// An icon from the thread that reads them (icon_worker.rs).
pub const WM_W12_ICON: u32 = WM_APP + 46;
/// The small picture of a new wallpaper is ready.
pub const WM_W12_GLASS: u32 = WM_APP + 47;
pub const WM_W12_ISLAND: u32 = WM_APP + 37;
/// From aetherboot at sign-in, while the shell runs beside Explorer. wParam: 1 = Explorer is about to go, 2 = it has
/// gone, become the desktop, 3 = it stays after all.
pub const WM_W12_TAKEOVER: u32 = WM_APP + 45;
/// A short message from another thread waits to be shown (`shell/toast.rs`).
pub const WM_W12_TOAST: u32 = WM_APP + 48;
/// Print spooler status/job-count changed (event-driven from `FindFirstPrinterChangeNotification`).
pub const WM_W12_PRINTER_UPD: u32 = WM_APP + 49;
/// What was copied has been read (features/clipboard).
pub const WM_W12_CLIP: u32 = WM_APP + 50;
// ---- Timer ----
pub const T_CLOCK: i32 = 1;
pub const T_STATUS: i32 = 2;
pub const T_MEDIA: i32 = 3;
pub const T_MEDIA_FAST: i32 = 4;
pub const T_REFRESH: i32 = 5;
pub const T_ANIM: i32 = 6;
pub const T_TIP: i32 = 7;
pub const T_TRIM: i32 = 8;
pub const T_PEEK: i32 = 9;
pub const T_FGPOLL: i32 = 10;
pub const T_TRAYSYNC: i32 = 11;
pub const T_MINANIM: i32 = 12;
pub const T_QUIET: i32 = 13;
pub const T_SYSW: i32 = 14;
pub const T_NL: i32 = 15;
pub const T_NL_ICON: i32 = 16;
pub const T_WALLPAPER: i32 = 17;
pub const T_START_TRIM: i32 = 18;
pub const T_FSSTART: i32 = 19;
pub const T_DIAG: i32 = 20;
/// Internet check (net_watch.rs).
pub const T_NETCHK: i32 = 21;
/// Smooth scrolling and entrance of "All apps" (`features/start/scroll.rs`).
pub const T_ALLSCROLL: i32 = 22;
/// Waits after a change of the Start Menu before the programs are scanned (start.rs).
pub const T_APPIDX_DEBOUNCE: i32 = 23;
/// Regular scan of the programs, for Store apps and packages that send no message.
pub const T_APPIDX_POLL: i32 = 25;
/// Desktop widgets that move every second (second hand, running focus timer).
pub const T_WGSEC: i32 = 27;
/// One look at the window in front, a moment after it moved (`window_events::look_now`).
pub const T_LOOK: i32 = 31;
/// 15-second safety rollback timer for live Store look previews (`WPARAM 0x5242` arms, `0x4B50` keeps).
pub const T_LOOK_ROLLBACK: i32 = 33;
/// One-shot work-area window refit after Side-by-Side `SHAppBarMessage(ABM_SETPOS)` commits on Explorer's thread.
pub const T_WA_REFIT: i32 = 32;
/// Maximize-button hover Snap Layouts dwell probe (only active in Full Shell mode; ~0% CPU outside top-right caption corner).
pub const T_SNAP_HOVER: i32 = 34;
/// The work area changed a moment ago: widgets that keep a distance to its edges go along, once.
pub const T_WGAREA: i32 = 35;
/// The end of the focus session on a desktop without a notch. Runs only while a session does.
pub const T_FOCUS: i32 = 36;
pub const W12_KBSIG: usize = 0x5731_3253;
pub const NT_HOTKEY: i32 = 0x4E54;
