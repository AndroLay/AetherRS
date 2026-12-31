# Power

The battery panel: the charge and the time left, battery saver, the power mode, and the last 24 hours.

It is a small feature, so it has no `update.rs`: nothing here waits for anything, and what a click does is one call to
Windows. (`docs/decisions/0001-features-in-the-shell.md`)

## Where things are

| File | What it holds | Calls Windows |
| --- | --- | --- |
| `mod.rs` | what others may call, the clicks and the two menus | yes |
| `state.rs` | the history and its file format, the plan as it was read last; its tests | no |
| `plan.rs` | reads and changes the power plan, asks the battery | yes |
| `view.rs`, `icons.rs` | drawing | yes |
| `ways.rs` | the ways to leave the PC (sign out, sleep, restart …) for Start and Win+X; its tests | yes |

## What comes in

| From | What happens |
| --- | --- |
| The panel (`features/panel/contents.rs`): `measure`, `draw`, `activate` | `measure` also reads the plan |
| The battery timer (`aether-shell-rt/src/battery.rs`, through `hooks.rs`): `note` | the charge of this hour |
| Quick Settings (`features/quick_settings/switches.rs`): `mode`, `set_mode` | the same modes on its page |

## Rules here

- `battery-history.dat` stays 144 bytes: 24 hours, 24 charges, 24 marks for charging. It is written once an hour.
- The hours are counted in UTC, so nothing jumps when the clock changes.
- Nothing is made up: a PC without a battery, or one that doesn't say how much it draws, shows no number.
- The menus of Start and Win+X offer only what this PC can do: `Can::now`, asked when a menu opens.
- With a power plan of its own there are no modes; a click leads to the page that says why.

## What it costs

No thread, no timer, no window. `powrprof.dll` is loaded when the panel or the page in Quick Settings first asks.

## Trying it

With and without a battery, plugged in and not; each mode; saver at 20 %, always and never; a plan of the manufacturer;
after a night asleep the hours in between are empty.
