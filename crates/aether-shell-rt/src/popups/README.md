# Popups

Notifications as cards at the edge of the screen, and the display of volume, brightness, and short messages. Both are used
when the person chose them in Settings, and whenever there is no notch. The shell, the notch, and `aetherisland.exe` use
them, so they live here.

| File | What it holds |
| --- | --- |
| `mod.rs` | what other code calls: `card`, `volume`, `brightness`, `message`, `reload`, `end` |
| `state.rs` | the settings, the cards, what waits, the two windows |
| `update.rs` | the rules, without Windows and with tests |
| `window.rs` | the windows, their timers, and the mouse |
| `view.rs` | sizes, places, and drawing |

## What must stay as it is

- Three cards at once, six more wait. A card stays `notifsecs` long, and two seconds more after the mouse has left it.
  A reminder of the calendar has the buttons Snooze and Done, stays a minute, and is always a card, also with a notch.
- One window for the cards and one for the display. They are made when something comes and destroyed when it has gone, so
  nothing is held and no timer runs in between.
- `T_MOVE` runs only while a window comes or goes (170 ms).
- Over a program that fills the screen nothing shows, unless the setting for the notch allows it. With Do Not Disturb the
  cards are only counted, and one message says how many there were.
- Nothing is borrowed while a window is made, moved, drawn, or destroyed: each of these can deliver messages.
