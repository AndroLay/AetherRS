# Notch

The small window at the top of the screen. Closed it is idle, or a peek at a song or a volume bar; a click or a pointer
that rests on it opens its pages. It is one layered window with per-pixel alpha, drawn anew only when something changed.

| File | What it does |
| --- | --- |
| `window.rs` | the window, its messages and timers, start and stop, when it steps aside for full screen |
| `state.rs`, `ids.rs` | the data that several parts need; the numbers of everything that can be clicked |
| `place.rs` | its size and place in each state, the movement between them, and the edge of the screen |
| `render.rs`, `parts.rs` | one picture of it; the buttons, bars and rings the pages are made of |
| `hud.rs` | the closed notch: song, state of the PC, volume, brightness, charger |
| `pages.rs`, `home.rs` | which pages and cards there are; the cards of Home |
| `song.rs`, `calendar.rs`, `focus.rs`, `notes.rs`, `downloads_tab.rs`, `shelf.rs`, `settings_tab.rs` | a page each |
| `messages.rs` | messages of programs: showing one, its sound, the page with all of them |
| `choices.rs` | the controls for what can be chosen: names, limits and first values are in `aether_schema::notch_look` |
| `spoken.rs` | what a screen reader hears: each number that can be clicked, as a button, switch or slider with a name |
| `hint.rs` | says once, on a new installation, where the notch is |
| `edit.rs` | arranging pages and cards in the notch itself |
| `studio.rs` | the panel below it while arranging: rows for the look, sliders, Undo, Cancel, Reset. It has its own place in the window (`hit_space`) |
| `open.rs`, `act.rs`, `keys.rs` | opening and closing; what a click does; typing |
| `shelf_drag.rs` | dragging files in and out |
| `preview.rs` | a picture without a window, to check a build (`--notch-preview`, debug builds) |

What it shows comes from elsewhere: songs from `media_worker.rs` and `lyrics.rs`, downloads from `shell_downloads.rs`,
activities of other programs from `island_host.rs`, messages from `notifications/`, the rules of the timer from
`focus.rs`. All of these are in `crates/aether-shell-rt/src`.

## Rules here

- **No timer while nothing moves.** The timers are numbered in `nt_timer` (`window.rs`): movement stops at its target, the
  bars beside a song run only while it plays and is in view, the once-a-second one only while the notch is open, and the
  focus session has one that fires at its end. While the PC is locked or the screen is off (`crate::away`) nothing moves.
- **The notch decides where something is shown, not whether it works.** With `notch=0` the shell waits for the end of the
  focus session (`T_FOCUS`), messages and cards come through `popups`, and Win+Alt+N opens the list behind the clock.
- What several parts need is in one place, `NOTCH` (`state.rs`). Each page declares its part in its own file, as
  `EditState` in `edit.rs`. What only one file needs stays private there. Copy a value out before a call that can send a
  message.
- A new thing to click gets its number in `ids.rs`; two things with the same number don't compile. `nt_act` in `act.rs` asks `messages.rs`, `choices.rs`, `edit.rs` and
  `settings_tab.rs` first; each says whether the click was theirs.
- The shelf holds up to 64 files. It only keeps their paths: nothing is copied before the files are dropped somewhere.
  While files are dragged to the top edge it shows itself without getting in the way of Snap Layouts.
- Notes are in `notes.txt` (UTF-8), one per line. They belong to the user: never empty that file because reading failed.
- The notch is in this crate because messages, popups and the widgets use it too. It reaches the shell through
  `crate::hooks`.
