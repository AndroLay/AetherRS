# Alt+Tab, Task View and virtual desktops

| File | What it does |
| --- | --- |
| `state.rs` | what is open, which card is chosen, how far an animation is. Private to this feature |
| `window.rs` | the hidden message window (`AetherRSTasks`), the windows of the views, start and stop, the keyboard hook's part |
| `cards.rs` | which windows get a card, in which order, and what is written on it |
| `thumbs.rs` | the live pictures on the cards, which Windows (DWM) draws |
| `alttab.rs`, `alttab_draw.rs` | Alt+Tab: stepping and going to a window; its size, styles and drawing |
| `icons_blur.rs` | large icons and the blurred background of Alt+Tab |
| `taskview.rs`, `draw.rs` | Task View: opening, closing, animation, menus; its layout and drawing |
| `input.rs` | mouse and keys while a view is open |
| `desktops.rs`, `desktop_hud.rs` | virtual desktops, and the short message "Desktop N" |
| `accessibility.rs` | what a screen reader hears in Alt+Tab |

The decisions without a window (which key does what, how cards flow into rows, the reel styles) are in
`tasks_logic.rs` and `switcher_logic.rs` of `crates/aether-schema/src/`, with tests in `tests/suite/`.

## Who calls what

- `shell/shell_mode.rs`: `window::tasks_start` and `tasks_stop`. Stopping shows all hidden windows again.
- The keyboard hook: `window::tasks_key`. It runs on a thread of its own, so it only reads `Overlay::alt_tab` and posts
  `WM_W12_TASK` to the message window; `window::tk_task` does the work.
- Shortcuts, touchpad gestures and programs that move a window to another desktop post the same message.
- The taskbar button and the self-check: `taskview::tv_toggle`.

## Rules here

- `Overlay` holds only plain values, because the hook reads it. Whatever owns memory goes into `Lists`.
- Copy what is needed out of `Lists` before a call that can send a message (activating, closing or destroying a window).
- Nothing is kept while no view is open: the windows, pictures and large drawing area are freed in `window::ov_close`.
- Every change to which windows are hidden ends with `desktops::vd_save`. A window missing from `vdesk-hidden.txt` stays
  hidden when the shell stops suddenly.
