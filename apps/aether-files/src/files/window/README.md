# window: the start, messages, keys

| File | What it does |
|---|---|
| `run.rs` | `fm_main`: the start, the command line, and the loop that waits for messages |
| `proc.rs` | what each message of Windows means |
| `keys.rs` | keys, side buttons of the mouse, wheel |
| `theme.rs` | what a window makes at its start, and its colors |

This is the top: it may use every other part, and none uses it. `run.rs` fills the table in `asks.rs`.
