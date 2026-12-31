# Devices

Devices of this PC.

| File | What it holds |
| --- | --- |
| `audio_devices.rs` | speakers and microphones: which one is used, and the level of the microphone |
| `battery.rs` | how much the battery can still hold |
| `screen_tint.rs` | the color of the screens (night light) |
| `printers.rs` | printers for paper, labels and things |
| `wifi.rs` | joining a network |

## What must stay as it is

- Asking a device can take seconds. None of this belongs on the thread of a window unless it says that it is quick.
- `screen_tint` stays after the program ends: whoever changes it must put it back.
