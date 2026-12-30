# Quick Settings

The panel with the switches, brightness and volume, and a page behind every switch that has more to choose. Nothing in it
opens Windows' Settings, except connecting a wireless display: Windows gives that list to nobody but itself.

| File | What it holds |
| --- | --- |
| `frame.rs` | the first page: tiles, sliders, the row below, short messages, radios |
| `pages.rs` | the pages: Bluetooth, sound, VPN, projecting, display, Night Light, accessibility, nearby, devices |
| `more.rs` | more pages: colours, airplane mode, hotspot, power, privacy, and adding a VPN |
| `preview.rs` | pictures with made-up data (debug builds only) |

What talks to Bluetooth, VPN and the hotspot is in `crates/aether-shell-core/src/qs_ops.rs`.

## What must stay as it is

- Page numbers 1 to 15 and the ids 700 to 899: other parts open a page by its number.
- The thread `w12-bri` lives only while the panel is open. When the panel closes, the last value still reaches the screen.
- While the slider is dragged, the thread does not read back, and an answer of an older thread is dropped.
- Without a screen that can be dimmed there is no slider and no thread.
- Bluetooth looks for devices on its own only while none is connected: a headset would stutter.
- The panel closes the page first (typed text, a pairing that waits), then the brightness thread.
