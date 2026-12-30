# Panel area

What every content of the panel draws with: `pan_hit` adds a click box, `pan_hover` also shows that the pointer is over it or
holds it down, `pan_hit_at` finds the box at a point. The boxes are set anew with every picture (at most `PAN_MAXHIT`), and the
last one drawn wins.

A content that wants something from the window (another size, another panel, closing) leaves an `Ask`. The window does it
when the content has returned. Start still calls `panel_close` itself; that ends when Start gets its own folder.

It knows neither the window nor any content. That is what lets both use it without depending on each other.
