# Files

Work on files that more than one program needs.

| File | What it holds |
| --- | --- |
| `file_ops.rs` | Recycle Bin, showing a file in its folder, opening it |
| `file_locks.rs` | what went wrong with a file, in words, and what can be done |
| `picker_watch.rs` | file dialogs of other programs, when AetherRS shows its own |
| `cleanup_scan.rs` | what takes space and what may be cleaned |
| `cleanup_walk.rs` | reading folders quickly |

## What must stay as it is

- Nothing is deleted without the question of the program that calls this.
- `cleanup_scan` deletes for good, so it only takes the kinds of files in its own list, and only the ones that were ticked.
