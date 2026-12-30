# Links between programs

What the programs of AetherRS say to each other.

| File | What it holds |
| --- | --- |
| `shell_ipc.rs` | requests to the running shell |
| `agent_link.rs` | requests to the running File Explorer |
| `rpc.rs` | a request to a program that is started for it (`--agent-rpc`) |
| `agent_json.rs` | the JSON of these requests |
| `menu_link.rs` | what is said to the helper that holds the menu entries of other programs |
| `foreign_menu.rs` | the menu with these entries, for the shell and File Explorer |

## What must stay as it is

- Text from outside is never trusted: a length, a kind and a sender are checked before anything is done.
- Nobody waits for another program without a limit.
