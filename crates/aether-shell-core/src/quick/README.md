# Quick Settings

What Quick Settings switches and lists. Settings uses the same code, so both always say the same.

| File | What it holds |
| --- | --- |
| `bluetooth.rs` | the list of devices, connecting, pairing and removing (`BluetoothAPIs.dll`) |
| `bt_le.rs` | Low Energy devices: mice, keyboards, many earbuds. The older interface does not see them |
| `bt_ask.rs` | what a device asks for while it is paired, and what is said about it |
| `vpn.rs` | connections (`rasapi32.dll`): the list, adding, removing, connecting |
| `hotspot.rs` | the mobile hotspot |
| `display.rs` | which screens are used, how often they draw, which way up |
| `hdr.rs` | HDR of the connected screens |
| `access.rs` | Magnifier, Narrator, color filters, contrast, sticky keys, mono sound, captions |
| `switches.rs` | Do Not Disturb, battery saver, the microphone, nearby sharing |
| `printer_list.rs` | the names of the printers, for the panel. Everything else about printers is in `devices/printers.rs` |
| `panel.rs` | the panel that shows all this: whether it is open, and telling it that something is new |
| `sample.rs` | made-up devices for pictures, only in debug builds |
| `winrt.rs` | waiting for the newer interfaces of Windows, and work beside the window |
| `secret.rs` | text that must not stay in memory: passwords and PINs |

They use each other in one direction: `switches` → `bluetooth` → `bt_le` → `bt_ask` → `panel`.

## What must stay as it is

- What waits for Windows runs on a thread of its own (`winrt::beside`) and ends after a time. A list is shown at once with what
  is known, and `panel::invalidate_panel` says when there is more.
- A password or a PIN is a `Secret`: it is overwritten when it is dropped, and it is never written to a log.
