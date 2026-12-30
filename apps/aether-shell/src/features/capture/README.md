# Capture

Pictures of the screen and recordings, without Windows' Snipping Tool.

| File | What it does |
| --- | --- |
| `area.rs` | `PrtScn`, `Win+Shift+S`, `Win+Shift+R`: the frozen screen on which an area, a window or a shape is chosen |
| `toolbar.rs` | the toolbar on it |
| `picture.rs` | its bitmaps, and cutting out the chosen part |
| `recorder.rs` | the bar with start, stop, sound and microphone, and the thread that records |
| `screen.rs` | the whole screen or the active window; every finished picture is saved, copied and shown here |
| `encode.rs` | sound capture, mixing, and the MP4 file (Media Foundation) |

The finished picture goes to `hk_publish_shot_ex` in `screen.rs`, which saves it, copies it and shows it.

## Rules here

- A click first finds out what is wanted (`Act`), then the overlay's data is let go, and only then `run` does it: closing
  the window sends messages that need the same data.
- The screen is copied before the overlay exists, and the bar and the outline are kept out of the recording, so neither is
  ever in the result.
- Recording works on a thread of its own. It ends with `stop` or `discard` and leaves its result in `RESULT`.
- `tests/suite/rec_encode.rs` makes a real file from made-up frames; nothing on the screen is captured.
