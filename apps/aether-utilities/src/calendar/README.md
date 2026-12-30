# Aether Calendar

`aethercalendar.exe`: events and calendars on this PC, without an account. It runs only while its window is open.
Reminders, and fetching calendars from links, are the work of the shell (`aether-shell-rt/src/calendar_sync`).

| File | What it does |
| --- | --- |
| `mod.rs` | The state of the window, what each button does, and how the window reacts |
| `mouse.rs`, `keys.rs` | Clicks and the wheel; everything the mouse can do, from the keyboard |
| `drag.rs` | A task put onto its time, an event moved or made longer, and the question for a series |
| `data.rs` | The events, calendars and tasks as they are now, and which of them fall on some days |
| `layout.rs` | Where events stand, as numbers: bars, blocks side by side, free time. Knows no window |
| `when.rs` | Days, weeks and months, and how Windows writes a date or a time |
| `paint.rs` | What every part draws with, and the list of everything that can be used (`Hit`) |
| `month.rs`, `hours.rs`, `year.rs` | The month, a day or a week hour by hour, and twelve months at once |
| `find.rs` | Search, and the menu behind the three dots |
| `files.rs` | Import and export of `.ics` files, with the dialogs on a thread of their own |
| `side.rs`, `top.rs` | The panel on the left; the title, the buttons and the line "Event deleted" |
| `tasks.rs` | The panel on the right with the tasks and tomorrow, and the small window of a task |
| `form.rs` | The small windows: an event or a focus time, a calendar, the list of a day |

## Where the data is

- `Agenda` in `aether-shell-core/src/agenda` reads and writes the person's own events and calendars. The clock panel of the
  shell uses the same code, so a form means the same in both.
- `cal_cache.ics` and `cal_oauth_cache.tsv` hold what the shell fetched from links and accounts. `agenda::linked` reads them,
  on a thread of its own, and they are never changed here. From accounts only about three months are there.
- After a change `say_changed` tells the other windows of AetherRS, and they read again.

## Rules

- Whatever can be used is given to `Painter::hit` while it is drawn. Mouse, Tab and screen readers all use that list.
- A `Shown`, `Hit::Event`, `Hit::End` or `Hit::Done` is a number in the present list. After reading again it means something else:
  `App::again` and `App::other_events` take care of it.
- What can be dragged is used when the button goes up, everything else when it goes down (`App::take`).
- One time of a series that moves alone becomes an event of its own, and its old day goes into `except`.
- A focus time is an event with `focus`. The shell starts and stops the one focus timer for it
  (`calendar_sync/remind.rs`); nothing counts here.
- Texts of the person never go through `tr`.
- One timer at most: for the next minute, or for the end of the line at the bottom. None while the window is minimized.

## From outside

`--day=2026-12-31` shows a day, `--new` begins with a new event, `--tasks` with a new task. When the window is open already, it gets the same as the
message `AetherRS.CalendarShow`: four times the day since 1970, and `NEW` or `TASKS`.
