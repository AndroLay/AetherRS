# Known issues in 0.8.0

What we know and have not solved yet. Something else? [Tell us](https://github.com/AndroLay/AetherRS/issues/new/choose).

## Desktop

- A video as live wallpaper keeps the processor and the graphics card at work while you can see it. It rests while a window covers it, in games, and when you choose so in *Settings > Background*.
- The menu of the desktop shows a still picture of what is behind it. A live wallpaper does not move under it.
- A window that you snap again beside a neighbor whose edge you moved gets half the screen and can lie over it. Pull the shared edge once more.
- A few places only use the main screen when there is more than one.
- Languages written from right to left are not supported.

## Apps

- **File Explorer:** `Ctrl+V` while search results are shown pastes into the folder behind them. A deleted search result that you bring back with Undo appears again only after a new search.
- **Photos:** in Quick Look, the mouse and `Tab` still reach what lies behind.
- **Task Manager:** Startup apps does not list tasks of the Windows Task Scheduler. Changing an entry for all users needs administrator rights.
- **Store:** the online catalog is not open yet. The built-in packs and files from your PC work.

## Compatibility

- Some apps from the Microsoft Store need Windows Explorer. AetherRS starts it for them in the background, so the first one takes a few seconds.
- Windows can start its own `ShellHost.exe` again. It uses about 6 MB and does not show anything.
- Windows 10 22H2 has not been tested. The programs for ARM64 were never tried on a real device.
- Windows SmartScreen may warn about the installer, because it has no paid certificate.

How to get back to the Windows desktop at any time is in [RECOVERY.md](RECOVERY.md).
