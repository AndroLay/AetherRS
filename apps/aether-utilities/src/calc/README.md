# Calculator

`aethercalc.exe`. The calculating itself is in `crates/aether-shell-core/src/calc/`, because Start and Fast Search use it too.

| File | What it holds |
| --- | --- |
| `mod.rs` | the window: its state, and what Windows says to it |
| `act.rs` | what a button, a key or a menu entry does (`BtnAct`, `run_act`) |
| `edit.rs` | typing into the number that is shown |
| `keys.rs` | which key of the keyboard does what, without anything of Windows |
| `pads.rs` | the buttons: what is written on them, what they do, where they stand. Nothing here draws |
| `view/` | what the window shows, one file for each surface |

To add a button, add it in `pads.rs`. To give it a new job, add a `BtnAct` and what it does in `act.rs`.

## What must stay as it is

- Drawing changes nothing about a calculation. It notes where the buttons are (`hits`), and a click looks there.
- While the list of modes or units is open, nothing under it reacts to the mouse.
- The window draws when something has changed. There is no timer except the one that takes a short message away.
