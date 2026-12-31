# Make and share a theme

A theme is the look of AetherRS in one small text file: colors, glass, the taskbar, the notch, and if you like a
wallpaper. **It can only change the look.** A line AetherRS doesn't know is ignored, so opening somebody else's theme can
never start a program or change how Windows works.

## Without writing anything

1. Set everything as you like it in **Settings > Colors & appearance**, **Taskbar**, **Notch**, and **Widgets**.
2. Open **Settings > Themes** and choose **Save my look**. You decide whether your wallpaper is included.
3. If you use icons or pointers of a theme, they are saved with it in one `.aetherpack` file, together with the notes about
   who made them. Look into its `license.txt` before you pass it on.
4. The file is in `%LOCALAPPDATA%\AetherRS\themes`. Give it to somebody, or choose **Open a theme
   file** for theirs.

**Shape and colors of the taskbar are two things.** A theme brings the shape it looks best with: a dock, a full bar, a bar
above and a dock below, or groups. If yours is another one, AetherRS asks whether to use the whole theme or keep your
shape; the colors, glass, and corners of the theme suit every shape. You can also change the shape afterwards.

**What a theme changes** on the same page leaves other parts out. The look from before is always there as **Previous look**.

Each theme has a small picture of the desktop as it would look, with your own wallpaper when it has none, and a label: *Light*, *Medium*, or *Heavy on the PC*. The label is an
order by what the theme uses (glass, animations, widgets, a live wallpaper), not a measurement. Point at a theme and the large picture above the list shows it. A theme opened from
a file is added and shown first; nothing changes until you choose **Use**. The pictures show shapes and colors, not your icons, or the order of things on your taskbar.

For notifications and volume a theme may set `shell.notifstyle` (`0` in the notch, `1` cards), `shell.notifpos` (`0` bottom right, `1` top right, `2` bottom left, `3` top left),
`shell.hudstyle` (`0` in the notch, `1` bar, `2` upright at the side, `3` large square), and `shell.poplook` (`0` glass, `1` solid, `2` accent color). How long cards stay
(`shell.notifsecs`) is a habit of yours and never part of a theme.

**Day and night.** Settings > Colors & appearance > Change by day and night switches between light and dark, or between two themes,
by the clock or by the sun.

## The file

`Evening.aethertheme`:

```
AetherRS theme 1
name = Evening
shell.theme = dark
shell.accent = F97316
shell.mode = 1
shell.barpos = 0
shell.tbcolormode = 2
shell.tbcolor = 12162E
shell.tbopacity = 78
shell.notchopacity = 90
files.surface = glass
```

The first line has to be exactly this one. With the line `whole = 1` a theme describes the entire look, and a setting that
is missing gets its usual value. Without it, that is only true for the settings themes had before 0.7: the notch, what is on
the taskbar, widgets, and corners stay as they are. The clock format and live wallpapers only change when a theme names them.

A theme gives the notch its shape, size and colors, never its pages, its cards, or what it does. A notch that somebody
changed by hand is left alone unless they tick *Notch* when they use the theme.

| Setting | Values |
| --- | --- |
| `shell.theme` | `dark`, `light`, `system` |
| `shell.accent` | A color as `RRGGBB` |
| `shell.glass` | `1` or `0` |
| `shell.animpreset` | `quality`, `performance`, `off` |
| `shell.mode` | Taskbar: `0` segmented, `1` dock, `2` classic, `3` top bar and dock |
| `shell.barpos` | `0` bottom, `1` top, `2` left, `3` right |
| `shell.barsize` | Thickness in percent, `80` to `140` |
| `shell.barlen` | Length in percent of the screen, `0` = as long as needed |
| `shell.baralign` | `0` middle, `1` left, `2` right |
| `shell.small`, `shell.applabels`, `shell.iconsleft` | `1` or `0` |
| `shell.tbcolormode` | `0` from the wallpaper, `1` neutral, `2` your color in `shell.tbcolor` |
| `shell.tbopacity`, `shell.notchopacity` | Percent |
| `files.surface`, `files.opacity` | File Explorer's background and how much shines through |
| `shell.corners`, `shell.barcorners` | Rounding of everything and of the taskbar, `0` to `100` |
| `shell.barhide` | `0` always visible, `1` hides by itself, `2` hides when a window is in the way, `3` windows can cover it |
| `shell.bar2` | Second taskbar: `0` off, `1` top, `2` left, `3` right, `4` bottom |
| `shell.barorder` | What is on the taskbar, in order: `start,search,tasks,apps,gap,clock` and so on |
| `shell.notch`, `shell.widgets` | `1` or `0` |
| `shell.notchshape` | `0` floating, `1` attached to the edge or the bar there, `3` in the upper bar. These are the names since 0.8: say so with the line `#shapes = 2` before it |
| `shell.notchcurve`, `shell.notchthick` | Small curves where the notch begins (`1` or `0`); `0` slim, `1` medium, `2` thick |
| `windows.tilegap`, `windows.tilelayout` | Windows that arrange themselves: `0`, `3`, `8`, `16`, and `grid`, `main`, `columns` |
| `livewall.on`, `livewall.what` | Live wallpaper: `aurora`, `sky`, `waves`, or `video` (the user's own) |
| `widgets` | Which widgets there are and where: `widgets.ini` as Base64. Never what they show |
| `picture` | A wallpaper: a JPG or PNG as Base64, 20 MB at most |

How one part of the taskbar is drawn (`shell.searchform`, `shell.batstyle`, `shell.statform` and the others with a part in
[`bar_fields.rs`](../crates/aether-schema/src/bar_fields.rs)) only changes when a theme names it.

The desktops that come with AetherRS are themes too. They stand in [`presets.rs`](../crates/aether-schema/src/presets.rs) as
plain data; a new one is an entry in that list.

The full list is `LOOK` and `MORE_LOOK` in [`themes.rs`](../apps/aether-settings/src/aether_settings/model/themes.rs).

## A style for the dock only

A dock style changes how the dock looks, never where it is or what is on it. Choose, save, and share one under **Style**
when you click the dock in **Edit Desktop**. It is one small file, `dock.ini`:

```
[dock]
name=Ledge at night
by=Your name
barshape=1
barframe=2
barcorners=30
barzoom=2
barzoom_max=170
```

| Setting | Values |
| --- | --- |
| `barsize`, `bariconsize` | Thickness and size of the icons in percent |
| `barspace`, `bardist` | Space between things and distance from the edge |
| `barshape` | `0` capsule, `1` shelf, `2` line, `3` tiles, `4` clear |
| `barframe` | `0` as the theme, `1` none, `2` thin, `3` bright, `4` accent color, `5` the same one pixel thin |
| `barmark` | Running apps: `0` dot and line, `1` dot, `2` line, `3` wide line, `4` a dot per window, `5` light, `6` nothing |
| `barmarkside` | Side of that mark: `0` usual, `1` opposite (toward the desktop for a dock at the bottom) |
| `barcorners`, `barglow` | Rounding, and light behind the dock (`1` or `0`) |
| `tbstyle`, `tbopacity`, `tbcolormode`, `tbcolor` | What shines through and the color |
| `barzoom` and `barzoom_*` | Magnification: `0` off, `1` subtle, `2` full, and its details |

What is missing gets its usual value. Unknown settings are ignored and numbers that are too large are cut, so a style from
somebody else can do nothing but change the dock. To pass it on, use **Share as a file**: it makes an `.aetherpack` with the
category `dock_style` that others open with **Install** in the Store. All settings are in
[`bar_fields.rs`](../crates/aether-schema/src/bar_fields.rs), marked `styled`.

## A theme with its own icons and pointers

A **theme pack** is a ZIP file with the ending `.aetherpack`. It looks like this:

```
theme.txt               the same lines as above
wallpaper.jpg           or wallpaper.png, 20 MB at most
icons/firefox.png       PNG, 8 to 1024 pixels wide, best 256
icons/file-explorer.png
cursors/default.cur     .cur, or .ani for a moving one
cursors/pointer.cur
license.txt             who made it, and what others may do with it
```

- **Icons** are found by the name of the program, without `.exe`: `chrome.png`, `code.png`, `spotify.png`. Many names from
  Linux icon themes work too, such as `org.kde.dolphin.png`, `utilities-terminal.png`, or `system-file-manager.png`.
  Programs without a picture keep their own. SVG files have to be turned into PNG first.
- To make a pack without looking up names, right-click a program in Start or on the taskbar and choose **Change icon**.
  **Settings > Themes > Save your own icons as a pack** puts all of them into one file.
- **Pointers** have the names of Linux cursor themes or simple ones: `default` (or `arrow`), `pointer` (`hand`), `text`,
  `wait`, `progress`, `crosshair`, `help`, `not-allowed`, `move`, `ns-resize`, `ew-resize`, `nwse-resize`, `nesw-resize`,
  `up-arrow`.
- Open it with **Settings > Themes > Open a theme file**. To try your work, put the folder itself into
  `%LOCALAPPDATA%\AetherRS\themes`.

**What a pack can't do.** Nothing in it is started. Files of any other kind are left out, and pictures and pointers are
checked before Windows sees them. Nothing is written into Windows either: the pointers are only lent, and yours come back
when you choose another theme, close AetherRS, or sign out.

**When a part is gone.** AetherRS says what is missing, what that changes, and what is used instead. It keeps the file of a
pack in `themes\.packs`, so icons and pointers that were deleted can be brought back with one click.

**It costs nothing while you work.** No program runs for a theme. A picture is read once, when its program is shown.

A theme may look like anything, also like another system. Make the pictures yourself or use ones that others may pass on:
the icons and sounds of Windows and macOS belong to Microsoft and Apple, and most icon themes of KDE have a license whose
terms you have to keep.

## Share it

Show it in [Discussions](https://github.com/AndroLay/AetherRS/discussions) with a picture. Only add wallpapers you made
yourself or may pass on, and say where they are from.
