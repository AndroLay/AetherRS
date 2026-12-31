# Wallpaper

What is behind the icons: a picture, a slideshow or Spotlight, our own live wallpaper, or the picture of a wallpaper
program such as Wallpaper Engine or Lively.

| File | What it does |
| --- | --- |
| `picture.rs` | the picture itself: which file, how it lies on the screens, and decoding it on a thread of its own |
| `desk_picture.rs` | a picture of its own for a virtual desktop |
| `slideshow.rs` | runs the slideshow and Spotlight that are set in Windows, which stop without Explorer |
| `live.rs` | starts and stops `aetherwall.exe`, our own live wallpaper |
| `choice.rs` | the last choice wins: a picture chosen in Windows ends a live wallpaper, a live one chosen later comes back |
| `host.rs` | AetherRS is the shell: gives wallpaper programs the windows they look for, and notices when a picture arrives or leaves |
| `windows.rs` | those windows, and which window belongs to a wallpaper program |
| `stack.rs` | the order at the bottom of the screen: icons, live wallpaper, shell window |
| `pills.rs` | keeps the widgets above all of that and below every program |
| `glass_picture.rs` | the picture behind the glass, read again after a change |
| `programs.rs` | AetherRS runs beside Explorer: which wallpaper programs run, and where their picture is |

`desktop::window::desk_wall_apply` puts the finished picture on the desktop, and the glass reads `slideshow_current`.

## Who calls what

- `shell/shell_mode.rs`: `host::use_desktop` first (how to move the desktop to another window), then `slideshow_start`.
- The desktop window (`features/desktop/window.rs`): `host::wallapps_on_message`, `stack::wallapps_desk_z`,
  `stack::wallapps_keep_below`.
- The main window: `slideshow::slideshow_on_message`, `programs::side_tick`, and `choice::picture_changed` when the
  picture was changed in Windows.
- Settings read again (`shell/settings_reload.rs`): `host::set_allowed`, `slideshow::set_wall_sync`, `live::sync`.

## Rules here

- `windows::st` is a lock. Copy what is needed and let go of it before calling Windows: moving, showing or destroying a
  window sends messages to the desktop, and those read the same state.
- While the order is being changed, hold a `stack::begin_reorder` guard, or the desktop puts itself back in between.
- The slideshow works on threads of its own (one at a time, `GEN` drops an old result). `host` and `programs` only look
  now and then: slowly while nothing is live.
