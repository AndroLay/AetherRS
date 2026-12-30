# Agenda

What people write into AetherRS's own calendar. The shell (clock panel, reminders) and Aether Calendar use the same code
and the same files, so there is one calendar and not two.

| File | What it holds |
| --- | --- |
| `mod.rs` | the folder, and how a file is changed safely |
| `events.rs` | `events.ics` |
| `calendars.rs` | `calendars.json`: names, colors, and which ones Aether Calendar shows |
| `draft.rs` | an event while it is typed, and what becomes of it. Every form uses it |
| `reminders.rs` | `snoozed.json`: reminders that come once more |

## What must stay as it is

- Files are only changed through `Agenda::change`: it reads, changes and writes while no other program can, and
  another program sees the old or the new file, never a part of one.
- A file that can't be read completely is copied (`events-damaged-….ics`) before it is written. Without the copy nothing
  is written.
- Whoever changes something calls `say_changed`, and whoever shows something reads again when `changed_message` comes.
- Calendars from links are not kept here. They stay in `cal_cache.ics`.
- The folder belongs to the person: neither an update nor uninstalling deletes it.
