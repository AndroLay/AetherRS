# Clipboard history

What was copied, in a window that opens with Win+V. It also pastes for the emoji panel and for Win+Shift+V (plain text).
It has the shape of [decision 1](../../../../../docs/decisions/0001-features-in-the-shell.md).

## Where things are

| File | What it holds | Calls Windows |
| --- | --- | --- |
| `state.rs` | the entries, the limits, the window's cards and buttons, the check of a picture | no |
| `update.rs` | what each message changes, and the effects that follow; its tests | no |
| `effects.rs` | carries the effects out, pastes | yes |
| `reader.rs` | the thread that reads the clipboard | yes |
| `pack.rs` | large pictures as PNG, with a small one for the card | yes |
| `panel.rs` | the window: place, pointer, keys | yes |
| `view.rs` | drawing | yes |
| `mod.rs` | the functions that the rest of the shell may call | |

## How a copy arrives

```mermaid
sequenceDiagram
    participant W as Windows
    participant U as update.rs
    participant R as reader.rs (thread)
    W->>U: WM_CLIPBOARDUPDATE
    U->>R: Read
    R->>R: private? too large? a picture that lies about its size?
    R->>U: WM_W12_CLIP, the result waits in `answers`
    U->>U: add it, drop the oldest
```

Reading has its own thread because the program that copied may make the data only when it is asked for. A program that hangs
would otherwise stop the taskbar.

## Rules here

- Nothing is written to disk, and nothing that a password manager marks as private is kept.
- A text or picture is kept whole or not at all.
- Data on the clipboard comes from other programs. A picture goes to GDI only after `Picture::check`.
- Lengths in `state.rs` are for 96 DPI. `panel.rs` and `view.rs` convert.

## What it costs

| | |
| --- | --- |
| Threads | one while something is read or pasted, then none |
| Timers | none |
| Memory | texts up to 2 MB together, 5 pictures of at most 4 MB, together 10 MB, 12 pinned entries on top |
| A large picture | packed on the reader's thread and unpacked on the one that pastes |
| Switched off | no listener, no window, no entries |

## Trying it

Run the shell and copy: text, a link, a small picture, a picture of the whole screen, a password from a password manager (must not appear), a large range in
Excel (the taskbar must not stop). Open Win+V: search, filters, pin, delete, Enter, a click elsewhere. Win+Shift+V into Word.
