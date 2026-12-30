# Wi-Fi

The Wi-Fi panel: the connection, the networks nearby, the switch for the radio, and the cable when one is plugged in.
It has the shape of [decision 1](../../../../../docs/decisions/0001-features-in-the-shell.md).

## Where things are

| File | What it holds | Calls Windows |
| --- | --- | --- |
| `mod.rs` | what others may call, and the clicks | yes |
| `state.rs` | what was found last, the command that runs and the one that waits | no |
| `update.rs` | what a click, a result and the radio change; its tests | no |
| `worker.rs` | the thread `w12-wlan`: one command, then it ends | yes |
| `wlan.rs`, `portal.rs` | reading the networks and the address; does the network want a sign-in first | yes |
| `view.rs` | drawing | yes |

## How a command travels

`ask` or `join` in `update.rs` gives back a `Request`, or keeps it as `waiting` while the worker is busy. `worker::start`
carries it out on a thread and sends what it found with `WM_W12_WLAN`. `arrived` puts that in; after the last result of a
command the one that waited is started. A scan sends two results: what Windows remembers, and what it finds now.

## What comes in

| From | What happens |
| --- | --- |
| The panel (`features/panel/contents.rs`): `measure`, `draw`, `activate`, `wheel` | `measure` also starts a scan |
| `WM_W12_WLAN` (`shell/messages.rs`): `arrived` | see above |
| Quick Settings (`qs.rs`): `radio_changed` | off empties the list, on scans when the panel is open |
| The notch (`net_watch.rs`): `current_ssid` | the name of the network that was just connected |

## Rules here

- One thread at a time. A scan is left out while it runs; any other command replaces the one that waits.
- "Unable to connect" only comes when the command to connect has ended and another network, or none, is connected.
- `joining` stays when the next command that waits connects too.
- When nobody can receive the last result, the worker takes back the mark for "busy" itself. The same happens when no thread
  could be started. Otherwise the panel would scan for ever.
- Passwords are typed in AetherRS Settings, never here.
- Drawing holds no part of the state: the list is shared (`Rc`) and the rest is copied first.

## What it costs

A thread for at most 5 seconds after opening the panel (12 when connecting). No timer. `wlanapi.dll` and `winhttp.dll` are
loaded with the first scan.

## Trying it

A known and a new network, a hotel's sign-in page, flight mode, the switch while a scan runs, a PC without Wi-Fi, a cable
with and without Wi-Fi, Windows not allowing apps to see the location.
