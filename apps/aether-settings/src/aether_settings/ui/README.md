# The Settings window

One struct, `App` (in `mod.rs`), holds what the window knows. Each file adds the functions for one kind of work:

| File | What it does |
| --- | --- |
| `window.rs` | opens the window and passes on what Windows says; decides nothing itself |
| `list.rs` | which rows are shown: the page, the search, and what comes new while it is open |
| `choose.rs` | choosing in a row: switches, lists, sliders, and the message about it |
| `acts/` | what the rows with a button do, one function for each |
| `input.rs` | the keyboard and the mouse |
| `pick.rs` | the lists that open over the page |
| `paint.rs` | the whole window from back to front |
| `row.rs`, `cards.rs`, `looks.rs`, `guide.rs` | one row, the large cards, the small pictures of the desktop, the guide |
| `pen.rs`, `place.rs` | lines, text and boxes; where the parts of the window are |
| `motion.rs` | everything that moves; no timer runs while nothing changes |
| `setup.rs`, `hotspot.rs`, `nearby.rs`, `folders.rs` | the first steps, the hotspot card, WLAN and Bluetooth nearby, the user's folders |

What the rows are comes from `../model/`. A new setting usually needs only a line there and nothing here.
