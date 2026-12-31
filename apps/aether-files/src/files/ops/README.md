# ops: what is done to files

| File | What it does |
|---|---|
| `delete.rs` | to the Recycle Bin |
| `undo.rs` | Ctrl+Z: remembers what was done here and takes it back |
| `create.rs` | new folder, new file, duplicate |
| `rename.rs` | one file in the list, or many with a pattern |
| `transfer.rs` | copy and cut, and sending files to the other pane |
| `unblock.rs` | takes the note "from the internet" off a file |
| `rating.rs` | stars and tags in the files themselves |

Everything that changes files goes through `IFileOperation`: Windows asks, shows how far it is, and can undo it. A long copy runs in
`aethercopy.exe`, which writes down what it did, so `undo` can take that back too.
