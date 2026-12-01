## Summary

<!-- Describe what this PR changes and why. Link any related issue: Fixes #123 -->

## Affected Modules

- [ ] `aethershell` (Desktop Shell / Taskbar / Dock / Notch)
- [ ] `crates/aether-island-sdk` / `apps/aether-island-ctl`
- [ ] `aethersettings`
- [ ] `aetherfiles` / `aethercopy`
- [ ] Standalone apps (`taskmgr`, `photos`, `search`, `media`, `cleanup`, `notepad`, `calc`, `clock`, `snip`, `paint`, `volmixer`, `admin`, `camera`)
- [ ] Installer / Scripts / Docs / CI

## Visual Proof (for UI changes)

<!-- Attach before/after screenshots if this PR modifies UI layout, icons, or colors. -->

## Performance & Safety Checklist

- [ ] No Electron, WebView2, or heavy runtime dependencies added
- [ ] Event-driven (no unnecessary background polling loops)
- [ ] Respects adaptive wallpaper/system accent & Per-Monitor DPI v2 (if UI)
- [ ] No third-party trademarked names/logos or unlicensed assets added
- [ ] `cargo test --workspace` passes locally
- [ ] `cargo check --workspace --bins` passes locally
