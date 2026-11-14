# AetherRS — Early Prototypes Archive (Oct 29 – Nov 14, 2026)

This orphan branch preserves the pre-Git origins of **AetherRS**, from the very first desktop taskbar experiments on **October 29, 2026**, through the C#/C/C++ native shell prototypes, right up to the full native Rust port on **November 15, 2026** (commit `12c7d6d` on `master`).

> Looking for the active Rust desktop shell and native app suite? Switch back to the [`master`](../../tree/master) branch.

## Chronological Timeline

| Date | Milestone | Artifacts in this Archive |
| :--- | :--- | :--- |
| **2026-10-29** | Earliest desktop taskbar styling & reversible restore scripts | [`taskbar/apply-taskbar.ps1`](taskbar/apply-taskbar.ps1), [`taskbar/restore-taskbar.ps1`](taskbar/restore-taskbar.ps1), [`taskbar/wallpaper-taskbar.png`](taskbar/wallpaper-taskbar.png) |
| **2026-11-04 (21:16)** | First custom Win32 AppBar top bar, floating dock & widget panel (C#) | [`taskbar-bar/taskbar-bar.cs`](taskbar-bar/taskbar-bar.cs), [`taskbar-bar/desktop-look.ps1`](taskbar-bar/desktop-look.ps1), [`taskbar-bar/dock.txt`](taskbar-bar/dock.txt) |
| **2026-11-04 (21:21)** | Rewritten from C#/.NET to pure Win32 C for minimal RAM | [`taskbar-bar/taskbar-bar.c`](taskbar-bar/taskbar-bar.c), [`taskbar-bar/taskbar-shell.ps1`](taskbar-bar/taskbar-shell.ps1) |
| **2026-11-04 (21:46)** | Standalone native C floating dock with running-app indicators | [`concept/win12-dock.c`](concept/win12-dock.c), [`concept/dock.txt`](concept/dock.txt), [`concept/win12-settings.ps1`](concept/win12-settings.ps1) |
| **2026-11-05** | Procedural wallpaper generator & interactive HTML desktop mockup | [`shell/make-wallpaper.ps1`](shell/make-wallpaper.ps1), [`shell/mockup/desktop.html`](shell/mockup/desktop.html), [`shell/review/`](shell/review/) |
| **2026-11-06** | Desktop visual design specs, notch concept & initial configs | [`shell/docs/design-brief.md`](shell/docs/design-brief.md), [`shell/mockup/notch-design.html`](shell/mockup/notch-design.html), [`shell/config/`](shell/config/) |
| **2026-11-08** | Initial product specification | [`shell/PRODUCT.md`](shell/PRODUCT.md) |
| **2026-11-11** | Full Windows Explorer shell replacement (`win12boot` + `--shell`, 683 MB -> 111 MB RAM) | [`shell/docs/full-shell-plan.md`](shell/docs/full-shell-plan.md) |
| **2026-11-12** | Standalone tabbed File Explorer replacement (Phase 6) & Phases 1–8 roadmap | [`shell/docs/plans/`](shell/docs/plans/), [`shell/scripts/win12-files-assoc.ps1`](shell/scripts/win12-files-assoc.ps1), [`shell/tests/`](shell/tests/) |
| **2026-11-13 – 14** | C++ implementation ledger (`--switch` mode), RAM governor & HAGS utilities | [`shell/docs/plans/ledger.md`](shell/docs/plans/ledger.md), [`shell/tools/ram-governor.ps1`](shell/tools/ram-governor.ps1), [`shell/tools/hags-toggle.ps1`](shell/tools/hags-toggle.ps1) |
| **2026-11-15+** | Native Rust port and evolution into **AetherRS** | Continued on the [`master`](../../tree/master) branch |

## Archive Hygiene Notes

- Kept on an isolated orphan branch so `master`, release tags (`v0.1.0`+), and commit hashes remain completely untouched.
- Compiled `.exe` binaries, local runtime logs (`boot.log`, `battery-history.dat`), machine-specific backup/state JSON, and extracted third-party application icons are excluded for repository cleanliness, privacy, and licensing hygiene.
- Local user profile paths in historical notes were sanitized to `<USERPROFILE>`.
- Note: The original C++ `.cpp`/`.inc` source files from Nov 5–14 were superseded by the Rust port on Nov 15 and were no longer present on disk when this archive was assembled; all surviving C#/C source, design specs, plans, implementation ledger, mockups, tools, and tests are preserved here.
