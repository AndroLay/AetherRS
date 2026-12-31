# Quick Settings

The panel with the switches, brightness and volume, and a page behind every switch that has more to choose. Nothing in it
opens Windows' Settings, except connecting a wireless display: Windows gives that list to nobody but itself.

| File | What it holds |
| --- | --- |
| `mod.rs` | what others may call: opening, closing, a click, the clock; short messages |
| `state.rs` | everything that is remembered, without Windows, with tests |
| `layout.rs` | the sizes of the first page |
| `tiles.rs` | the tiles: which there are, which are hidden, what each does |
| `view.rs` | the drawing of the first page |
| `levels.rs` | the sliders for volume and brightness: dragging and the wheel |
| `brightness.rs` | the brightness of the screen with the taskbar, and its thread |
| `ddc.rs` | the same for a screen with a cable of its own (DDC/CI) |
| `radio.rs` | Wi-Fi and Bluetooth on and off |
| `parts.rs` | what the pages are drawn with: cards, rows with a switch, choices, sliders, buttons |
| `form.rs` | text that is typed on a page, and the keys for it |
| `bluetooth.rs` | the Bluetooth page: devices, pairing, searching |
| `sound.rs` | the sound page: devices, and the volume of every program |
| `vpn.rs` | the VPN page: connections, signing in, adding, removing |
| `pages.rs` | the frame around a page: header, scrolling, and who gets a key, a click or a drag |
| `screen.rs` | the pages for refresh rate and orientation, and which screens are used |
| `night.rs` | the Night Light page: warmth and hours |
| `access.rs` | the pages for accessibility, nearby sharing, and connected devices |
| `switches.rs` | the pages for colours, airplane mode, hotspot, power, microphone and location |
| `preview.rs` | pictures with made-up data (debug builds only) |

What talks to Bluetooth, VPN and the hotspot is in `crates/aether-shell-core/src/quick/`.

## What must stay as it is

- Page numbers 1 to 15 and the ids 700 to 899: other parts open a page by its number.
- The thread `w12-bri` lives only while the panel is open. When the panel closes, the last value still reaches the screen.
- Brightness and warmth are written to the settings once: when the slider is let go, a moment after the wheel, or when the
  panel closes. Never at every step.
- While the slider is dragged, the thread does not read back, and an answer of an older thread is dropped.
- Without a screen that can be dimmed there is no slider, and the thread ends after its first look.
- Opening waits for nothing: brightness, Bluetooth, VPN, hotspot and radios are read beside the panel, which shows what
  was known last. The slider's level is kept in `HKCU\Software\AetherRS\ScreenLevel` for the first panel after signing in.
- Bluetooth looks for devices on its own only while none is connected: a headset would stutter.
- The panel closes the page first (typed text, a pairing that waits), then the brightness thread.
- A password or PIN is a `Secret` and erases itself. Drawing gets dots, never the text.
- Windows is asked before or after the state is borrowed, never meanwhile; a text field works on a copy that is taken out.
