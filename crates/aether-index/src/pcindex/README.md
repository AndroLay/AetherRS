# The list of all file names

One list of every file on the fixed drives, kept in `%LOCALAPPDATA%\AetherRS\names-<number>.idx`; the highest number is the
newest. Nothing runs between two searches: when one starts, the change journal of Windows tells which folders changed, and only those
are read again.

| File | What it does |
| --- | --- |
| `mod.rs` | The list itself: folders, files, names, and how an item becomes a path |
| `read.rs` | Reads folders on several threads, and which folders are left out |
| `journal.rs` | Which folders changed since the last look |
| `update.rs` | Makes the list and brings it up to date |
| `order.rs` | The order of the folders, and which numbers are inside a folder |
| `disk.rs` | Saves and loads it; a damaged file is refused |
| `map.rs` | Numbers and names that are in memory or in a file mapped into it |
| `find.rs` | Finds names in it: candidates, check, score, keep the best |
| `marks.rs` | What is in the files of chosen folders, so that `content:` opens fewer of them. Off unless somebody chooses a folder |
| `trail.rs` | Remembers which folders have nothing with the words, so that the next letter looks only at the others |
| `plain.rs` | Names with letters outside plain Latin, once more in the form they are compared in |
| `tags.rs` | The tags of File Explorer, only read here |
| `store.rs` | The one list of this PC, who holds it in memory, and the small program that makes it |

Rules:

- Children always come after their parent in `dirs`; `sound` checks it after loading. Much of the code depends on it. Each folder is
  also followed by everything inside it (`order.rs`), so whatever makes a list ends with that order.
- The file is mapped, not read: every program that searches shares it, and Windows can take the memory back. A list on disk is
  never changed. An up-to-date one keeps the names on disk (`base`) and has its own table of folders and the names of those that changed
  (`more`). Only `aether index` and Fast Search's "read again" write a new file.
- Whoever calls `last_known` or `cached_current` also calls `release_cache` when the search closes.
- `find_tests.rs` compares the quick search with a slow one that only follows the rules. Whatever makes the search quicker has to
  give the same list.
- A file's date is known only on drives with a change journal: writing to a file doesn't change its folder's date. Elsewhere
  `modified:` asks the disk.
