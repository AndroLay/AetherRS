# Calendar

The panel behind the clock: the notifications on top, then the month, the events of the chosen day and the focus timer.
It has the shape of [decision 1](../../../../../docs/decisions/0001-features-in-the-shell.md).

## Where things are

| File | What it holds | Calls Windows |
| --- | --- | --- |
| `state.rs` | the month, the chosen day, what is unfolded, and the numbers of what can be clicked | no |
| `update.rs` | what each click changes, and the effect that follows; its tests | no |
| `effects.rs` | does it: fetch, open, copy, delete, the focus timer | yes |
| `view.rs` | measuring, the month, the events and the focus timer | yes |
| `notifications.rs` | drawing the list of notifications | yes |
| `mod.rs` | the functions that the panel and the clock may call | |

It owns no data of others. The notifications belong to `aether-shell-rt/src/notifications`, the events to
`aether-shell-rt/src/calendar_sync`, the timer to `crate::focus`.

## What comes in

| From | What happens |
| --- | --- |
| The panel (`features/panel/contents.rs`): `measure`, `draw`, `activate`, `wheel` | see `update.rs` for the clicks |
| The panel: `reset` | it closes, or shows something else: everything starts afresh next time |
| The clock (`shell/timers.rs`) and new settings (`shell/settings_reload.rs`): `show_today` | a new day, another time zone |

## Rules here

- Drawing writes down which notification is in which row (`shown_ids`, `shown_groups`). A click looks there, and copies what
  it needs before anything is measured or drawn again.
- A click on something that is gone meanwhile does nothing.
- The panel closes first, then the program, the form for an event or the message in the notch opens.
- One click unfolds a notification, a double click opens its program. How fast that is comes from Windows, but never less
  than 350 ms.
- Focus goes from 5 to 180 minutes in steps of 5.

## What it costs

No thread, no timer and no window of its own. While the panel is closed: one small struct.

## Trying it

None, one and 50 notifications; several of one program, unfolded and deleted; February of a leap year; the week starting
on Sunday and on Monday; December to January; signed out while calendars are fetched.
