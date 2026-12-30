# Windows compatibility

What Windows Explorer does for other programs, done by AetherRS while Explorer does not run. What each program sees and how
it was measured: [COMPATIBILITY.md](../../../../../docs/COMPATIBILITY.md).

| File | What it answers | Threads |
| --- | --- | --- |
| `taskbar_api.rs` | `ITaskbarList` (progress, badges, hidden buttons), balloon messages, "may I notify now?" | none |
| `desktop.rs` | the desktop as a COM object, for "start as the normal user" | `w12-desktop-com`, until `withdraw` |
| `immersive.rs` | Microsoft sign-in, pairing, sharing: hands over to Explorer | `w12-immersive-com`, until `withdraw` |
| `virtual_desktops.rs`, `wallpaper.rs` | `IVirtualDesktopManager`, `IDesktopWallpaper` | on the thread of `immersive.rs` |
| `store_host.rs` | lends the shell to a hidden Explorer while a Store app is open | short ones for waiting, launching and cleaning up |
| `store_watch.rs` | Store apps that other programs open | `w12-appwatch`, as long as the shell runs |
| `stop_hosts.rs` | `stopHosts=`: ends the background programs of Windows' own shell | none, every 10 s from the status timer |

## The order matters

1. The desktop window exists: `desktop::publish`, `immersive::publish`, `store_watch::start` (`desktop/window.rs`).
2. Before the hidden Explorer starts, `store_host` calls `immersive::withdraw` and `desktop::withdraw`: Explorer registers the
   same classes.
3. When Explorer has gone and the desktop is ours again, `store_host` publishes both again.
4. The shell ends: `store_host::on_exit`, then both `withdraw`.

## Rules here

- COM objects stay on the thread that registered them. `immersive::withdraw` waits up to half a second for its thread, so that
  the class is really gone before Explorer starts.
- `store_host` keeps its phase on the main thread. Other threads read `explorer_up`, `ready` and `off`, which are atomic.
- Nothing here is written into Windows for good. What is changed about Explorer's taskbar is put back, by `aetherboot` too when
  the shell crashed.
