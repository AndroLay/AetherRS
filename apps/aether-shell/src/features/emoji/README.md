# Emoji

The panel of `Win+.` and `Win+;`. `mod.rs` is the window: the grid, the tabs, the search, and putting the chosen emoji into
the window that was in front before. `data.rs` is the list.

To add an emoji, add a line to `EMO_ITEMS` in `data.rs` with its category and search words (English and Indonesian, lower
case). Every category must have a tab in `EMO_CATS`.

Everything runs on the UI thread. Take what is needed out of the panel's data before closing the window or sending keys:
both bring messages back to the panel.
