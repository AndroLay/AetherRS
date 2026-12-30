# Agenda

What people write into AetherRS's own calendar. The shell (clock panel, reminders) and Aether Calendar use the same code
and the same files, so there is one calendar and not two.

| File | What it holds |
| --- | --- |
| `mod.rs` | the folder, and how a file is changed safely |
| `events.rs` | `events.ics` |
| `calendars.rs` | `calendars.json`: names, colors, and which ones Aether Calendar shows |
| `draft.rs` | an event while it is typed, and what becomes of it. Every form uses it |
| `tasks.rs` | `tasks.json`: the one list of tasks, for the widget "To Do" and for Aether Calendar |
| `linked.rs` | what the shell fetched from links and accounts last (`cal_cache.ics`, `cal_oauth_cache.tsv`), only to be shown |
| `cal_oauth.rs` | signing in to Google and Microsoft, and fetching from them |
| `reminders.rs` | `snoozed.json`: reminders that come once more |

## What must stay as it is

- Files are only changed through `Agenda::change`: it reads, changes and writes while no other program can, and
  another program sees the old or the new file, never a part of one.
- A file that can't be read completely is copied (`events-damaged-….ics`) before it is written. Without the copy nothing
  is written.
- Whoever changes something calls `say_changed`, and whoever shows something reads again when `changed_message` comes.
- `todo.txt` in the folder of AetherRS is where the widget had its tasks before. It is read until the first change makes
  `tasks.json`, never written, and never deleted.
- Calendars from links are not kept here. They stay in `cal_cache.ics`.
- The folder belongs to the person: neither an update nor uninstalling deletes it.
