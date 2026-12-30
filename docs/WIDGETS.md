# Widgets on the desktop

Clocks, calendars, the state of the PC, music, notes, weather and more: 42 widgets that come with AetherRS, and those of
other programs.

## Add and arrange

Right-click the desktop and choose *Widgets > Add widgets*, or open *Settings > Widgets*. In *Edit Desktop* you click a
widget in the library or drag it to its place. While you move one, lines show where it lines up with others. *Undo* takes
back every step, and *Cancel* everything.

## Make it yours

Click a widget in *Edit Desktop*, or right-click it on the desktop:

| | |
|---|---|
| **Design** | Another look for the same widget. The *Digital Clock* has a large time with the week under it, *Today* and the *Monthly Calendar* a large day, the *System Monitor* lines or blocks, *Network* one curve, the *Mini Player* a slim bar |
| **Background** | Glass, tinted, solid, none, or only an outline |
| **Layout** and **Size** | Some widgets come in three formats. Each can be made larger or smaller, also with `Ctrl` and the mouse wheel |
| **Colors** | Accent, text, background and border |

Without a background the text is light or dark after the wallpaper behind that widget, with a soft shadow where that alone
is not enough. A text color you chose stays.

Widgets you already have never change their look with an update. New designs are for widgets you add from then on.

## What they cost

- A widget that a window covers, on any screen, is not drawn and reads nothing.
- Once a second something is only drawn when it moves every second: a second hand, a song that plays, the focus timer.
- Load, memory and network are read every three seconds, and only while a widget shows them.
- With *Desktop widgets* turned off there is no window and no timer for them.

## What goes to the internet

Only widgets that need it, and only while they are on the desktop: *Weather* (also in the *Digital Clock* when you turn it
on there), *News*, *Markets* and *Sports*. They ask the source you chose, without an account and without a name.

## The file behind it

`widgets.ini` in the AetherRS folder has one part for each widget. *Edit widgets.ini* in the same menu opens it.

```ini
[widget:clock]
enabled=1
x=40
y=40
scale=100
surface=transparent
design=1
weather=1
```

`design` counts from 0, the look the widget always had. A number this version doesn't know counts as 0.

To write a widget of your own, see [Add-ons](ADDONS.md).
