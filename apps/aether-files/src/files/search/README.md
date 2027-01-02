# search

| File | What it does |
|---|---|
| `start.rs` | the search box: what is typed becomes a search |
| `filters.rs` | the menu beside it; a filter is a word in the box |
| `words.rs` | the filters under the names that Windows knows in every language |
| `results.rs` | the list of results, which covers the Windows list |
| `content.rs` | reads files when words inside them are wanted |
| `flat.rs` | all files of the folders below in one list |

Names come from the index in `aether-index`, which Start and Fast Search use too, so the same words find the same files. While typing,
only the names in the open folder are filtered (`view/filter.rs`); Enter searches.
