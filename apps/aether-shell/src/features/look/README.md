# Look

What the desktop looks like as a whole. The three parts do not use each other.

| File | What it does | Data | Thread |
| --- | --- | --- | --- |
| `icon_pack.rs` | the icons, frames and pointers of the theme pack in use | names of the pack in use, frame | none; `icon` is called by the icon worker |
| `day_night.rs` | dark at night, light by day, or one theme for each | the last minute it looked at | `day-night`: one change, then it ends |
| `trial.rs` | "Keep this look?", with an answer after 15 seconds | is a question open | `look-trial` asks, `look-count` counts; both end with the question |

## Who calls what

- The start and the timers (`shell/run.rs`, `shell/timers.rs`): `trial::finish_old` and `icon_pack::reload` at the start, `day_night::look(false)`
  once a minute, `trial::begin` after new settings, `icon_pack::pointers_again` when Windows loaded its own pointers,
  `icon_pack::stop` at the end.
- `settings_reload` (`shell/settings_reload.rs`): `icon_pack::reload_only` and `day_night::look(true)`.

## Rules here

- Nothing is written into Windows. Pointers are lent until signing out and given back when the pack is given up or the shell
  ends.
- A choice made by hand stays until day changes to night or back.
- The old look comes back through `aethersettings.exe --bg-theme-back`, also after a crash.
