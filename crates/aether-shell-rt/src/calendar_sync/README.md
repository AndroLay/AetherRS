# Calendar sync

Fetches the calendars and answers questions about them. The calendar, the notch, the widgets, `aetherisland.exe` and
`aetherwidgets.exe` use it.

| File | What it holds |
| --- | --- |
| `mod.rs` | what other code may call, the time, and the message to the window |
| `store.rs` | the events, and the questions about them |
| `remind.rs` | which reminders are due |
| `files.rs` | `calendars.txt`, `cal_cache.ics` and `cal_oauth_cache.tsv` |
| `sync.rs` | fetching, signing in and out |
| `edit.rs` | the form for an event of Google |
| `own_form.rs` | the form for an event of AetherRS's own calendar |

Signing in itself, the tokens and Google's and Microsoft's answers are in `aether-shell-core/src/cal_oauth.rs`.

## What must stay as it is

- Nothing is fetched on the UI thread. When a thread is done it posts `WM_W12_CALSYNC`, which the shell **and**
  `standalone.rs` handle.
- Signing out has the last word: it raises `signed_out`, and what was fetched under an older number is thrown away
  before the cache is written. A request during a sync makes it run once more.
- The lock is held only to read or to put in the result, never while fetching or while a message is posted.
- Without a network the last events stay, from the cache.
- A token or a private calendar address never gets into a log.
- The events of AetherRS's own calendar come from `aether-shell-core/src/agenda`. Their `uid` begins with `local:`.
  Neither a sync nor signing out takes them away.
- Reminders of a link come 10 minutes before and at the start, those of an own event when the person wants them, once
  each. `remind.rs` looks at all that fell due since the last look, so sleep, a restart or two events at the same time
  lose none. While the PC is locked, the screen is off or a program fills the screen, they wait.
- When another program changed the calendar, `heard` reads it again. Whoever changes something here says so with
  `agenda::say_changed`.
- `CalendarLooked` in the registry keeps the last look over a restart; it is written after a reminder and at the end, not
  every minute. Snoozed reminders are in `snoozed.json`.
