# Night Light

Warmer colours in the evening, on every monitor. It is switched by hand (Quick Settings, a widget, its own window) or by the
hour, and pauses while a design program is in front. Settings: `[nightlight]` in `settings.ini`.

| File | What it holds |
| --- | --- |
| `mod.rs` | what other code calls: `init`, `toggle`, `set_kelvin`, `schedule`, `reapply`, `tick_schedule`, `open_settings`, `end` |
| `state.rs` | the settings, the schedule, the pause, the colours, and Windows' record, without Windows and with tests |
| `screen.rs` | the colour of the screens, at once or over half a second |
| `window.rs` | the settings window |

## What must stay as it is

- The gamma ramp and the magnifier's effect are never active together: the picture would be tinted twice. The effect is only
  for drivers and HDR that refuse the ramp, and it goes back to neutral as soon as the ramp works again.
- Every change takes the next number (`CHANGE`). A fade whose number is out of date stops where it is.
- `SHOWN` is held while Windows is called, so that changes arrive in their order. `State` is never touched meanwhile.
- A slider changes the screens at once, everything else fades. While the slider moves, nothing is written to the settings.
- Drivers forget the tint after sleep and after a change of the monitors: `reapply` puts it back.
- A pause for a design program does not change what is saved.
- Windows' own night light is switched off when it is found on, also once a minute, and this one takes over.
- A gamma ramp stays after the process that set it. `end` takes it off when the shell closes; after a crash that is not
  followed by a new start, and when AetherRS is removed, `aether_shell_core::screen_tint` does it.
- What was switched by hand stays until the hours of the schedule begin or end.
