# Pictures, sound and video

Pictures, sound and video.

| File | What it holds |
| --- | --- |
| `img.rs` | reading and writing pictures (WIC), the clipboard, printing |
| `picfile.rs` | a picture that another program has open |
| `icon_convert.rs` | an icon theme of Linux into an icon pack |
| `qr.rs` | writing and reading QR codes |
| `media_engine.rs` | playing (Media Foundation) |
| `media_meta.rs` | titles, artists, covers and the order of files |
| `tones.rs` | what rings when a time is over |
| `screen_pictures.rs` | a picture of its own for one of several screens |
| `wall_library.rs` | the user's own pictures and videos for the desktop |

## What must stay as it is

- A picture of a page or a list is made in the size that is shown, not in the size of the file.
- `wall_library` keeps places of files, never copies of them.
