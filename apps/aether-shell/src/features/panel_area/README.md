# Panel area

What every content of the panel draws with: `pan_hit` adds a click box, `pan_hover` also shows that the pointer is over it or
holds it down, `pan_hit_at` finds the box at a point. The boxes are set anew with every picture (at most `PAN_MAXHIT`), and the
last one drawn wins.

It knows neither the window nor any content. That is what lets both use it without depending on each other.
