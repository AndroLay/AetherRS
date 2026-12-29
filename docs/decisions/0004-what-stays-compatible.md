# 4. What stays compatible between versions

**State:** accepted on 2026-12-30.

## The problem

People write themes, add-ons, and scripts for AetherRS. They need to know what the next version will still understand.

## The decision

| What | The promise |
| --- | --- |
| Settings and widgets of the user | A newer version always reads what an older one wrote. A key that gets a new meaning gets a new name |
| Messages to the notch and the widgets | Within a protocol version, only optional fields are added. Unknown fields are ignored, unknown versions are refused with a reason |
| Packages (`.aetherpack`) | The same rule. A package says what kind it is, and may only change what belongs to that kind |
| The command line (`aether`) | Names and output for scripts stay. Something that has to go is announced one version earlier |
| Rust code in `crates/` | No promise, except for `aether-island-sdk` and `aether-widget-sdk` |

A **look** and a **backup** stay two different things. A look comes from strangers and may only change appearance. A backup is
private: it can hold paths, shortcuts that start programs, and calendar links. The reader decides by the place it was opened
from, not by the name of the file.

A new look is tried first: the old one is saved before, and comes back by itself after 15 seconds without an answer.
