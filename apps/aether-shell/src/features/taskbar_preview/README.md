# Taskbar preview

Live pictures of a program's windows, above its button on the taskbar. A click brings a window to the front, the X or a
middle click asks it to close, and the wheel or the arrows go on when there are more than four.
It has the shape of [decision 1](../../../../../docs/decisions/0001-features-in-the-shell.md).

## Where things are

| File | What it holds | Calls Windows |
| --- | --- | --- |
| `state.rs` | what is shown, where the cards and buttons are, the way from the button to the window | no |
| `update.rs` | what each message changes, and the effects that follow; its tests | no |
| `window.rs` | the window, its live pictures and timers; carries the effects out | yes |
| `view.rs` | drawing | yes |
| `mod.rs` | the functions that the taskbar may call | |

## What comes in

| From | What happens |
| --- | --- |
| The taskbar (`dock/tooltip.rs`): `show_for_app` | opens, or changes to another program; `false` = there is nothing to show, so the name is shown |
| The taskbar: `icon_left` | starts `T_LEAVE` unless the pointer is on its way to the window |
| `T_LEAVE`, every 340 ms while the window is there | closes when the pointer is neither inside, nor on the way, nor on the button of a program with windows; lays out again when the window of a card is gone |
| `T_FIT`, once, 220 ms after a window was asked to close | lays out what is left, or closes |
| Pointer, wheel, clicks | see `update.rs` |

The setting is `tb_previews` in `[shell]`; the taskbar reads it.

## Rules here

- The window never takes the focus (`MA_NOACTIVATE`).
- The preview closes before the chosen window comes to the front.
- A window that is asked to close may ask whether to save. Nobody waits for it: its card goes, and `T_FIT` looks later.
- Every live picture is given back exactly once. A card that leaves the state is handed to the code that does it.

## What it costs

| | |
| --- | --- |
| Threads | none |
| Timers | two, only while the window is there |
| Memory | one window and at most four live pictures, drawn by Windows |
| Switched off | nothing |

## Trying it

One, four and seven windows of a program: wheel, arrows, X, middle click, a click on a card. Close a document that is not
saved and cancel. Move slowly from the button into the preview, with the taskbar at the bottom and at the top.
