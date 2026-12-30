# The list of all file names

One list of every file on the fixed drives, kept in `%LOCALAPPDATA%\AetherRS\names.idx`. Nothing runs between two searches: when one
starts, the change journal of Windows tells which folders changed, and only those are read again.

| File | What it does |
| --- | --- |
| `mod.rs` | The list itself: folders, files, names, and how an item becomes a path |
| `read.rs` | Reads folders on several threads, and which folders are left out |
| `journal.rs` | Which folders changed since the last look |
| `update.rs` | Makes the list and brings it up to date |
| `order.rs` | The order of the folders, and which numbers are inside a folder |
| `disk.rs` | Saves and loads it; a damaged file is refused |
| `find.rs` | Finds names in it: candidates, check, score, keep the best |
| `trail.rs` | Remembers which folders have nothing with the words, so that the next letter looks only at the others |
| `plain.rs` | Names with letters outside plain Latin, once more in the form they are compared in |
| `tags.rs` | The tags of File Explorer, only read here |
| `store.rs` | The one list of this PC, who holds it in memory, and the small program that makes it |

Rules:

- Children always come after their parent in `dirs`; `sound` checks it after loading. Much of the code depends on it. Each folder is
  also followed by everything inside it (`order.rs`), so whatever makes a list ends with that order.
- Whoever calls `last_known` or `cached_current` also calls `release_cache` when the search closes.
- `find_tests.rs` compares the quick search with a slow one that only follows the rules. Whatever makes the search quicker has to
  give the same list.
