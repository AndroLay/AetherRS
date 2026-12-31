# AetherRS for AI agents

AetherRS works with Claude Code, Codex, Antigravity (agy) and any other agent or script.

## Nothing to set up

These open in AetherRS File Explorer, although Windows Explorer is not running:

- `explorer <folder>`, `explorer /select,<file>`
- `start .`, `Invoke-Item .`, `Start-Process <folder>`
- "Show in folder" in browsers and editors

They take a second or two, because Windows first starts its own program. `aether open` takes about a tenth of a second.
Turn it off in Settings > File Explorer > **Open folders from other apps**.

## The `aether` command

`aether.exe` is in the AetherRS folder. `aether help` lists every command, `aether doctor` checks this PC.

| Goal | Command |
| --- | --- |
| Show a folder | `aether open D:\Projects` |
| Show it in a new tab | `aether open D:\Projects --tab` |
| Show files selected in their folder | `aether reveal a.txt b.txt` |
| What did the user select? | `aether selection --json` |
| Which windows are open? | `aether windows --json` |
| Tell a script what happens | `aether watch --json`, `aether watch media battery` |
| What does AetherRS use? | `aether cost --json` |
| Which settings changed, and by whom? | `aether history settings --json` |
| What can every app do? | `aether do` |
| Use an app | `aether do notepad.read`, `aether do volume.set 40 app=spotify` |

## Every app, without its window

`aether do` lists all actions. Most of them answer in 50 to 200 ms and open nothing.

| App | Actions |
| --- | --- |
| File Explorer | select, focus, close, recycle |
| File Transfer | start (copy or move, with the progress window) |
| Search | find, always from the disk as it is now |
| Notepad | read (also unsaved text and the selection), open at a line, insert (Ctrl+Z undoes it) |
| Calculator | eval, convert |
| Clock | list, timer, alarm |
| Media (any player) | status, play, pause, next, previous, seek, info |
| Volume | list, set, mute, for the PC or one app |
| Photos | info; export: convert, resize, turn into a new file |
| Snipping Tool | capture the screen or one window; the notch tells the user |
| Camera | open; only the user takes pictures |
| Windows | list, arrange |
| Task Manager | top, find, end |
| Cleanup and System Tools | scan; drives, services, events, devices |
| Calendar, notes, notch | upcoming; list, add; status |
| Settings | find, change |

Values go in the listed order, or as `name=value`.

`--json` prints one line of JSON. Exit codes: 0 done, 1 failed (reason on standard error), 2 wrong use.

## As tools (MCP)

`aether connect claude`, `aether connect codex` and `aether connect agy` add AetherRS with the agent's own command.
Restart the agent afterwards. Other agents: add a local (stdio) server with the program `aether.exe` and the argument `mcp`.

There are only seven tools, because an agent pays for the whole list in every session. It costs about 1,200 tokens:

- `open_folder`, `reveal_files`, `list_windows`, `get_selection` for File Explorer
- `app_read` for every action that only looks. It is safe to allow always.
- `app_do` for actions that change something
- `app_remove` for the Recycle Bin and for ending programs

Lists come back as short tables, so names are not repeated for every row.

You can then say things like "look at the files I selected" or "open the folder you just made".

## Safety

- Only programs of the signed-in user can send requests. Nothing listens on the network.
- There is no command that deletes for good. `files.recycle` refuses drives without a Recycle Bin.
- New pictures and screenshots never replace an existing file. Every screenshot is announced in the notch.
- `taskmanager.end` refuses Windows programs and the desktop itself.
- Settings accept only the values shown in the Settings app.
