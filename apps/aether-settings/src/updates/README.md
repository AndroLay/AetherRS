# Updates

| Part | What it does |
|---|---|
| `kinds` | an update, how far it is, how it ended |
| `fetch` | downloads a setup with winget's own data, checks it, pauses and goes on |
| `apps`, `winget_api` | asks the package manager of Windows what is newer, and installs it |
| `windows_update` | the same for Windows itself |
| `pending` | whether Windows waits for a restart |
| `installed`, `bundle` | the installed programs, and the list of programs for a new PC |
| `state` | what is known and what is being done; the only data the page reads |
| `texts` | what the page says |
| `elevated` | one update with administrator rights, in a copy of this program |
| `aetherrs` | a new version of AetherRS; `may_start` decides whether its setup is started |
| `programs`, `system` | looking, installing, pausing: programs, and Windows |
| `reminder` | the daily look, for a notification of the shell |
| `demo` | made-up updates, to look at the page (debug builds) |

A part uses the parts above it (`programs` and `system` use `state`, never the other way round). Nothing here needs a window: a page that
wants to know gives its window to `state::set_window` and reads `state::with`.
