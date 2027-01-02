# Changelog

All notable changes to **AetherRS** are documented in this file.

## [Unreleased]

## [0.8.0] - 2027-01-02 (public beta)

### Added
- **File Explorer Instant Quick Look (`Space`):** instant preview overlay supporting WIC images, Shell thumbnails (PDF/video/audio/Office/PSD/RAW), ZIP archive content inspection (`aether-zip`), scrollable numbered text/code/Markdown viewer, folder summaries, and `Left`/`Right` sibling navigation without closing.
- **Snipping Tool Pro studio editor:** Pin to Screen always-on-top floating capture (`Ctrl+P` with drag, mouse-wheel opacity `30%–100%`, double-click/Esc close), Pixelate/Blur censor brush, Numbered Step Callouts (`1, 2, 3...`), ClearType Text Label pills, interactive Crop, 1-click Beautify (rounded card + drop shadow + Aurora backdrop), and full Undo/Redo (`Ctrl+Z` / `Ctrl+Y`).
- **Daily Tools full-featured PDF & Scanner suite:** multi-tab PDF workspace (`Ctrl+Tab`, `Ctrl+W`, drag-and-drop images to PDF), Single / Two-Page book / Contact Sheet Grid views, 4-tab sidebar (`Pages`, `TOC` outline, `Marks` bookmarks/annotations, `Hits`), per-page reorder/delete/permanent rotate/bookmark controls, markup tools (`Highlight`, `Underline`, `Fill Text`, `Note`, `Sign` freehand ink, saved 1-click `Stamp Signature`, `Stamp Today's Date`) + permanent pixel-burning `Redact`, diagonal Watermark & automatic Page Numbers (`1 / N`) on save, lossless `Save Edited PDF` (`Ctrl+S`), `Compress PDF` (`Balanced`/`Compact`/`Small`), ISO 32000-1 RC4-128 `Protect with Password`, `New from Clipboard` (`Ctrl+N`), and Scanner auto-crop document edge detection + clipboard import.
- **Photos Pro formats, cutouts, histogram, markup & batch export:** native Direct2D `SVG` rendering, camera `RAW` (`CR2`/`CR3`/`NEF`/`ARW`/`DNG`/`RAF`/`ORF`/`RW2`) embedded JPEG preview fallback, pure-Rust native decoders for `PSD`, `TGA`, `Radiance HDR`, and `ICNS` (with multi-resolution layers), multi-resolution `ICO` layer inspection, persistent-canvas animated `GIF` compositing (up to 120 frames) with Play/Pause/Frame stepping & Export Frame PNG, built-in `Arrow` / `Box` / `Text` markup tools, live RGB/Luminance histogram + 1-click `Auto Levels` + `Sharpness` & `Sepia` sliders, `Rect | Ellipse` crop shapes, 1-click `Remove Background` & `Instant Alpha` color cutout (saving to transparent PNG), `Adjust Size & Convert` (`px/cm/in`, DPI, `PNG`/`JPG`/`BMP`/`TIFF`/`PDF` with quality slider & live size estimate), batch folder/selection export to `_export`, `New from Clipboard` (`Ctrl+N` / `Ctrl+Shift+V`), and enhanced Inspector with Lens, ICC color profile, and vector GPS mini-map.
- **Sound Recorder Pro studio tools:** waveform Trim & Cut (`In [` / `Out ]` / `Save Trim` to M4A), Timestamp Markers (`M`) during both recording and playback with clickable amber waveform pins and `[`/`]` jump, 1-click Auto-Normalize to -1 dB, and dual M4A/AAC ↔ lossless WAV export.
- **Media Player Pro playback tools:** Picture-in-Picture always-on-top 16:9 floating video mode (`Ctrl+Shift+P`), A-B Loop (`Shift+[` / `Shift+]` / `\`) with highlighted seekbar span, Frame-by-Frame stepping (`.` / `,`), 1-key Snapshot Frame to PNG + clipboard (`S`), and Subtitle Sync Offset (`Alt+Left` / `Alt+Right` / `Alt+0`).
- **Live per-app audio meters in Volume Mixer:** smooth 144 Hz peak bars with peak hold on each active audio stream so you can see at a glance which apps are making sound, while staying idle when closed or silent.
- **Notepad Markdown & Settings upgrade:** searchable, scrollable Settings popup with 45+ built-in themes and installed Windows fonts; horizontally scrollable tab strip (wheel, horizontal trackpad, and overflow arrows) with unsaved dot and middle-click close; hanging list indents, smart list continuation, selection auto-wrap, `Centered` / `Full Width` toggle, interactive status bar, and floating Find/Replace with Case, Whole Word, and Regex.
- **Fast File Search overhaul:** vector category icons, hover/selection quick actions (`Open`, `Reveal`, `Copy Path`), sortable `Modified` and right-aligned tabular `Size` columns, unified `User | All PC` scope pill, newest-first empty state, query match highlighting, two-tone paths, formatted counters, and an optional Quick Details / Preview Pane.
- **Store visual previews & WIC screenshot cache:** upgraded theme-matched procedural previews (`Desktop`, `Explorer`, `Notch`), 5-color labeled palette swatches, balanced `Pack Details` + `What's new` + `Feedback` layout, `Discover / <Pack>` breadcrumb, and an on-demand Windows WIC PNG/JPEG/WebP preview cache (40 MB LRU cap, zero extra crate dependencies).
- **Updates bring what is new:** programs that a version adds are ticked and marked in the setup, also when you come from an older version. What you left out yourself stays out.
- **What's new:** the most important changes in six points, in the setup and in Settings, Home. After an update one notification leads there.
- Settings, System Apps: programs that are not on this PC have an "Install" button. Aether Calendar and Daily Tools have a switch like the others.
- Notch: while music plays it can show the title in one small line.
- **Light glass** (Settings, Personalization): clearer, greyer glass for the taskbar, panels, and widgets in dark mode. The desktops on the taskbar can also be shown as wide numbers.
- Taskbar: Start and the clock can stand in the upper bar of "Top bar and dock" (the clock in its middle), the weather at the left end with words, desktops as Roman numerals, and a frame in a color of your own.
- Ready-made desktops fill the screen: a poster of the time or the date, cards that belong together, and letters of their own
- Widgets have 31 more designs: meters, calendars with the next events, tasks, a card with network and music, sliders for volume and brightness
- Widgets can have narrow letters or letters of one width, and corners of 14 px
- **Start finds the tools of Windows**: Device Manager, Services, Registry Editor, Event Viewer, Disk Management, and about twenty more, by name or by what they are for. Tools that your edition of Windows does not have are not shown.
- Start and taskbar: "Change icon" in the menu of a program puts a picture of yours there; Settings, Themes saves all of them as an icon pack.
- Task View: A virtual desktop can have a wallpaper of its own; right-click its card.
- Settings, Notch: "Hide notifications from recordings" keeps them out of recordings, video calls and streams that show the screen.
- Quick Settings: The hotspot page shows a QR code next to the password, so that a phone connects without typing.
- The preview over a taskbar button also shows the snap groups its windows belong to. A click brings the whole group to the front and leaves other groups where they are.
- Snap layouts: `Win+Z` shows numbers, so `Win+Z`, `4`, `2` puts a window in its place without the mouse. The place a window is in now has a colored edge, and there is a 70 / 30 layout.
- Choosing another layout for a window that is snapped takes its partners along. When a place stays empty, you can choose one of the open windows for it; when every place is taken, nothing is asked.
- Windows snapped beside each other share their edges: pull at one and every window along that line follows, while the others stay where they are. It stops where a window can't get smaller. Hold Alt to change only the one window. It works with automatic arrangement too, and the arrangement keeps what you pulled.
- The notch groups notifications by program, like the calendar panel: one line per program that opens to show all of its messages, with a button to clear the whole group.
- **A window on every virtual desktop:** "Show on all desktops" in the menu of a program on the taskbar and of a window in Task View.
- **Copies take turns** on hard disks and USB sticks, which is quicker than all at once. "Start now" skips the wait. Fast disks and network folders never wait.
- **Shortcuts one by one:** Settings → Multitasking switches each built-in shortcut off, so that another tool can have its keys. The list also shows sixteen shortcuts that were missing.
- **Arranging without a mouse:** in Edit Desktop, Tab chooses a widget or a part of the taskbar, the arrow keys move it (Shift for one pixel, Ctrl+Up and Ctrl+Down for the size), Delete puts it away, and Ctrl+Tab goes from widgets to the taskbar. The notch moves its cards and pages with the arrow keys too.
- **Task Manager** copies the command line of a process, saves its memory in a file for its developer, and disconnects or signs out users.
- **Settings** can now switch HDR, show the number of each screen on the screens, mark a Wi-Fi network as metered, switch Developer Mode, and
  change the touchpad: speed, sensitivity, taps, scrolling and zoom (Windows 11 24H2 and newer).
- **Disk images** in File Explorer: *Mount* opens an `.iso`, `.img`, `.vhd` or `.vhdx` as a drive, also when another program opens such
  files. The drive can be ejected again from the sidebar and from This PC.
- **Linux** in the sidebar of File Explorer, with every system of WSL. Linux starts only when you open one.
- *Unblock* in the menu of files from the internet, for one file or a whole selection.
- **Microphone** in the sound page of Quick Settings and in Volume Mixer: choose which one is used, set its level, and mute it. In Volume Mixer a click on the name of the speaker offers the others too.
- **Signs on the screen** for the touchpad and airplane mode when a key switches them, and for Num Lock and Scroll Lock when you want it (*Settings > Taskbar, dock & top bar*).
- **Taskbar shortcuts of Windows**: `Shift` and a click start an app once more, `Ctrl+Shift` and a click as administrator (also `Win+Ctrl+Shift+1` to `9`), and `Shift` with a right click opens the window's own menu. In the full taskbar, a click at its very end shows the desktop, unless that is switched off in Windows.
- **Power menu** in Start and Win+X: *Sign out*, *Switch user* (when somebody else uses the PC), *Hibernate* (when the PC can), and restarting to recovery or to the UEFI settings. Shift with *Restart* goes to recovery, as in Windows.
- **Brightness of external screens**: the slider in Quick Settings sets the screen with the taskbar, also one with a cable of its own that supports it (DDC/CI). On a desktop PC the slider appears for the first time.
- **A background for each screen**: with more than one screen, *Settings > Background > Choose for* says which one gets the picture. What was chosen per screen in Windows is taken over, and programs that set a picture for one screen work too. A picture chosen for all screens replaces them, as in Windows.
- **What another program may do**: besides where its widgets and cards appear, *Settings > Store & Add-ons* now says for each program whether its links open and whether the notch announces its news.
- **`aether watch`** prints one line for each window that opens, closes or comes to the front, each changed setting, each song and each change of the battery, so a script can answer to it. The desktop does nothing for it.
- **What changed**: *Settings > Home > What changed* lists every setting that changed, when, and by which program, also `aether history settings`. One click puts a change back, or everything a theme set. Passwords and accounts are never written down.
- **What AetherRS uses**: processor time and memory of every program, and of each part of the desktop such as the taskbar, the notch and the widgets. *Settings > Performance > What AetherRS uses*, or `aether cost`. Nothing is counted until you ask.
- **An arrangement for each screen**: the taskbar can have another style, edge, size and visibility on each screen it comes to, for example a dock that hides on the laptop and a full taskbar on the large screen. Off by default; *Settings > Taskbar, dock & top bar*.
- **Screen of the taskbar**: with more than one screen, choose which one has the taskbar and the notch under *Settings > Taskbar, dock & top bar*. AetherRS knows the screen again after it was unplugged, also when the order has changed. Widgets and windows that *always open like this* remember their screen in the same way.
- **Without a mouse**: in Clock, Calculator, Camera, Sound Recorder, Volume Mixer, Disk Cleanup, Daily Tools, Fast Search, Snipping Tool, Task Manager, the copy window and Edit Desktop, `Tab` goes from button to button, `Enter` or the space bar uses it, and the arrow keys move a slider. Photos and Media do it as well. In Notepad `Tab` stays part of the text: `F6` goes to the buttons.
- **Without a mouse in the taskbar's windows**: `Tab` and `Enter` reach every tile, slider and button of Quick Settings, Start, the calendar, the clipboard and the hidden icons. The menu of the desktop has its quick actions and sub menus on the arrow keys, `Win+Z` chooses a place for the window with the arrows, and a screenshot can be cut out with the arrows and `Enter`. `Esc` closes the Volume Mixer.
- **File Explorer without a mouse**: `F6` goes from the files to the places at the left, the bar, and the Details pane, and back. There `Tab` or the arrow keys choose a button, `Enter` presses it, and `Esc` returns to the files. Screen readers hear the names of tabs, buttons, folders and search results. After `Alt+Tab` the keyboard is where it was.
- **The Store without a mouse**: `Tab` reaches the search, the pages, every pack and every button, `Enter` uses it, `Ctrl+F` searches, `Esc` goes back, and the arrow keys and `Page Down` scroll. A screen reader hears what everything is. The search is a real text field now: you can choose, copy, paste, and write Chinese or Japanese in it.
- **Contrast themes** of Windows: the taskbar, Start, the notch, widgets, the names on the desktop and all programs take on their few strong colors, without glass, draw a line around everything that can be pressed, and follow at once when you change the theme.
- **Problem reports** in *Settings > System > Windows & shortcuts*: what was written down when a program ended by a fault. Read it, copy it, delete it, or open the form on GitHub to report it. Nothing is sent by itself.
- **Aether Horizon**, a whole desktop to choose under *Settings > Themes* or in the Store: a full taskbar with a search field, a large clock, and cards for the PC, your day and your music. Your own widgets are kept and come back with *Previous look*; no wallpaper is changed.
- **Aether Mist** is a whole desktop now too: a bar at the top, a floating dock that grows under the pointer, a large date, thin lines for the PC, and the month. It follows day and night.
- **Aether Stratos**, a new desktop: a bar at the top and a dock that both float, the virtual desktops and the network speed always in view, and cards for every core of the processor, the network, memory and storage.
- **Aether Dusk**, a new desktop for quiet work: the dock stands at the left, a slim bar lies at the top, and the desktop has only a large clock, one thin line for the PC, a focus timer, your music and your tasks.
- **Aether Aurora**, a new desktop for the keyboard: the top bar in groups with a thin line in the accent color, monospace numbers, a wide search bar instead of a dock with only what is open beside it, and cards for the processor, the network and the busiest apps.
- **Strip**, another design of the *System Monitor* widget: processor, memory, and battery in one thin row.
- **The dock at the side with a bar at the top**: in *Top bar and dock* the dock can stand at the left or right. *Settings > Taskbar > Position of the dock*, or *Edge* while you arrange the taskbar.
- The **search field on the taskbar** can be up to 420 wide, and **pinned apps** can stay away until they are open. Together they make the dock a search bar with a short list of what runs. Both are in *Edit Desktop* after a click on the part.
- **Monospace numbers**: the time, percentages and speeds on the taskbar and in widgets can use the font of the Windows terminal. *Edit Desktop > Dock > Numbers*.
- **The top bar in groups**: instead of one bar, the things at its left, the notch, and the things at its right each stand on a plate of their own. *Settings > Taskbar > Top bar in groups*.
- **A floating top bar**: in *Top bar and dock* the upper bar can keep away from the edges of the screen, with round corners like the dock. *Settings > Taskbar > Distance of the top bar from the edge*; 0 is as before.
- The **mark of running apps** can stand on the other side of the icons, above them for a dock at the bottom. *Edit Desktop > Dock > Side of the mark*.
- **Virtual desktops on the taskbar**: a number or a dot for each. Click one, turn the wheel over them, or press + for a new one. Off by default; you find it in *Edit Desktop* with the other parts of the taskbar.
- **Designs for widgets**: a second look for the same widget, chosen in *Edit Desktop* or with a right click under *Design*. The Digital Clock can show a large time with the date and the week under it, without a card, and the weather if you want. *Today* and the *Monthly Calendar* can show the day of the month large. The *System Monitor* can be a list with thin lines or blocks, with the disk and the battery in it, *CPU* can show every core, and *Network* one curve with what was received so far. The *Mini Player* can be a slim bar that hides while nothing plays, if you want. Widgets you already have stay as they are.
- **Busiest Apps**, a new widget: the five programs that use the processor and the memory most, looked up every three seconds while you can see it.
- The **Storage** widget also comes as a small card with the disk Windows is on.
- **Dock styles**: nine built-in ones, chosen by picture in *Edit Desktop* or in the Store (*Dock Styles*). Save your own, share it as an `.aetherpack`, or install one from a file; a style can only set how the dock looks.
- **Edit Desktop** shows the settings of what you click: the dock, the top bar, one part of the taskbar, or one widget. The battery can show its percentage inside, beside, or alone; music has its cover, artist, time, progress line, buttons and longest length; clock, search, weather, speed and others have their own.
- The library shows real pictures of widgets and taskbar parts in their true proportions, and both side panels can be made wider or narrower.
- Themes saved with *Save my look* keep the shape and magnification of the dock too.
- **Tasks in Aether Calendar**: lists for today, for what is not sorted yet and for later. Type a line like `Call Sam 15m #home !high` and press Enter. The desktop widget "To Do" shows the same list; what was in its `todo.txt` is taken over, and the file stays where it is.
- **Aether Calendar** can be left out in the installer, is found in Start (also as "agenda" or "tasks"), and opens with a click on a reminder.
- **Year, search and calendar files** in Aether Calendar: twelve months at once, with stronger colors on fuller days (`Y`); `Ctrl+F` finds events and tasks by title, place, note or tag; `.ics` files of other calendars can be imported, with Undo, and all your events exported.
- **Drag to plan** in Aether Calendar: put a task onto its time in the day or the week, move events, and pull their lower edge to make them longer, in steps of 15 minutes (hold `Alt` for any minute). `Ctrl` with the arrow keys does the same. Of a repeated event, you choose whether one time or all of them move, and everything can be undone.
- **Focus time** in Aether Calendar: an event that starts the focus timer when it begins and stops it when it ends.
- **Aether Calendar**, a program of its own: month, week and day, several calendars with colors, repeats, reminders and Undo, all of it on this PC and from the keyboard. Free time of a day is one click away from an event, and calendars from links are shown beside your own.

### Improved & Fixed
- **Security, stability, regional & multi-monitor hardening:** wrapped all 22 File Explorer Win32 callbacks with `catch_unwind`, replaced `MAX_PATH` PIDL buffers with dynamic paths, switched saves and pack installs to atomic temp-and-replace with rollback, hardened ZIP/backup validation and UTF-8/UTF-16 slicing, added `WSearch`-disabled search fallback and no-audio-device state in Volume Mixer, added regional decimal/date parsing and non-English Windows API/OEM decoding across Calculator, Start, Search, Settings, and CLI, wrapped long Quick Settings labels cleanly, and adopted cursor-monitor DPI initialization across 11 apps.
- **Obsidian Standard polish across all 16 native apps:** unified WCAG high-contrast accent ink, right-aligned tabular numerals, thousand-separated counters, crisp active navigation indicators, visible subtle scrollbars, and structured empty states across Disk Cleanup & Storage (5-tab consistency, non-auto-checked Recycle Bin with `Permanent` badge, `Stale` Developer badges, categorical treemap, Applications search/sort), File Explorer, Settings, Photos, Media Player, Snipping Tool, Task Manager, Daily Tools, Calendar, Clock, Calculator, Camera, Sound Recorder, Copy Dialog, Notepad, and Store.
- **Idle CPU, RAM, and GPU efficiency:** widgets, overlays, and auxiliary surfaces stay dormant when unused or minimized, releasing GPU surfaces cleanly and resuming immediately on demand.
- **Daily Tools**: letters arrive in the search box of a PDF and in the boxes for a QR code again; each key took the focus away before.
- **Media Player keeps answering**: waiting for the screen no longer holds up the window, so changing to another app or a full-screen game does not freeze it.
- **PDF pages no longer stay white**: pages are drawn one after the other, and a page that comes out empty is drawn a second time in another way.
- **The calculator key and All apps** open the Calculator and Camera of AetherRS when they replace those of Windows, also under their names in other languages.
- **Daily Tools has a new look**: one slim bar with the four pages, PDF pages below each other with a list of thumbnails at the side and fit to width or page, and QR codes for text or Wi-Fi made inside the page with a live picture.
- **Programs started from AetherRS** may come to the front, so Sound Recorder and others no longer open behind a maximized window.
- **Maximize and restore** in Volume Mixer, Clock, Daily Tools, and the other small apps: the content takes the new size at once. Before, parts of the old picture could stay, with a second title or a cut-off right side.
- **One look for the apps**: they stand on the same ground, in the colors of the AetherRS sign: black with its purple in dark mode, white with its blue in light mode. Before, Daily Tools, Volume Mixer, Clock, Notepad and others were gray beside Settings. File Explorer keeps its calm gray. The small windows that ask for a text, such as the name of a Wi-Fi network, follow dark and light mode and the scale of the screen.
- **Daily Tools and Aether Calendar** are in the list of all apps in Start, are found by their name, can be pinned, and have their own icon in Settings. When they are switched off, Start no longer finds them.
- **Text boxes** — A new text box shows its text from the beginning. The start and end time of a new event in Aether Calendar showed only their last digit.
- **Tray icons stay after a restart of AetherRS.** Some programs, many games among them, do not add their icon again when the taskbar restarts, for example after an update. Their icons now come back by themselves while the program is running.
- Taskbar: a running AetherRS app stays on the pinned icon of the Windows app that it replaces, instead of getting an icon of its own.
- Taskbar: the pictures of a program's windows close when its window is closed, and when the pointer is on Start, the clock, or a program that isn't running.
- The help under F1 names what is really there: Settings and Photos described buttons of older versions. Aether Calendar has a page of its own.
- **Screen readers** no longer hang in Edit Desktop, where some buttons had the same number.
- **Desktop menu**: its glass shows what is really behind it, an open window or the live wallpaper, instead of the first wallpaper.
- **Start menu size** in Settings works again after Start was resized by hand.
- **Task Manager**: Startup apps also lists the apps from the Store, and one very long entry no longer hides the ones after it.
- **Signing in**: on a slow PC the desktop could stay black, without icons and Win shortcuts, because Explorer was closed before AetherRS was ready. It waits now.
- **Edit Desktop**: adding Desktops to "Top bar and dock", or anything while the clock is in the middle, no longer says that there is no room left on the taskbar. What a small screen leaves out is named as such.
- **Start**: pulling its edge toward the middle now leaves the other edge where it is, so Start can be put lower or higher. It keeps that place; close to the taskbar it snaps back.
- **Start search**: "More options" below Open unfolds buttons: Run as administrator, Open file location, Pin to Start, Pin to taskbar, Copy path, and Uninstall.
- **Live wallpaper**: opening Start over an app no longer makes a wallpaper move that is set to pause while an app is in use.
- The setup shows which parts take the place of Windows Explorer and which are optional. Everything is ticked at first, and a note says so when an important part is left out.
- Notch: turning "Show media by itself" on or off in Settings now counts at once, not only from the next song.
- **Start search:** a tool of Windows is listed once, and the one with exactly the typed name comes first ("services" opens Services).
- A window that cannot get as small as half the screen goes to a corner with Win+Up and Win+Down after it was snapped, instead of being minimized.
- File Explorer: the search box no longer shows leftovers of its old text when the window gets narrower.
- **System Tools is gone.** It had become a list of buttons for the tools of Windows, and Start finds those directly. Control Panel, Device Manager, and Services are those of Windows again; an update removes the old program, its shortcut, and its pin. Task Manager, Disk Cleanup, Volume Mixer, and Daily Tools stay.
- **Less work at rest:** The notch and the maximize-button popup no longer ask for the mouse all the time while it lies still, and the System widget is drawn only when a number changes.
- **Media Player:** A video no longer stops by itself. A click that only brings the window to the front, a click beside a button or on an empty place of the queue, and a held Space key don't pause it any more; a media key counts once even when Windows sends it twice; and moving the mouse over the time bar doesn't freeze the picture.
- **Media Player:** After the graphics driver restarts, the video goes on where it was.
- Task View shows each desktop with the picture of its own.
- The glass of the classic taskbar follows at once when another wallpaper shows, for example on another virtual desktop.
- Only one popup with window layouts appears over the maximize button. Windows' own came up on top of it; its setting is given back when AetherRS ends.
- Themes: The style of numbers is kept when a look is saved, opened, or taken from a preset.
- Task View: When a virtual desktop is closed, the names of the later ones stay with their desktops.
- The search no longer stops a program when the last folder of its list changed. It also finds names by their first letters sooner ("oc" for "Org chart"), and forgives two letters in each other's place ("recepi").
- Settings are never lost when two programs save at the same moment on a busy disk.
- With OneDrive or moved folders, Camera saves in the real Pictures folder, Media Player and Photos find what is there, and the backup of the settings lands on the real desktop.
- A download that breaks off is never taken for the whole file, and a new version of AetherRS is checked before it gets to the disk.
- Snapped windows fill their areas again when a bar gets another size or place, and stay in their group.
- The snap layouts open over the maximize button of every window, also of one beside the window in use.
- A window dragged out of its snap area gets back the size it had before, and keeps its area when it moves to another screen. Snapping a window twice no longer forgets its first size.
- Pulling at the top edge of a window no longer opens the bar with layouts. The notch makes room for that bar.
- Windows of a fixed size, and those of programs that run as administrator, are no longer offered layouts that can't work.
- Several snap groups can exist at once on one screen: a new pair in front of an older one no longer mixes with it or breaks it up. A minimized window keeps its place in its group.
- *Natural scroll direction* in Settings showed Off on a PC where nobody had changed it, although Windows starts with it on.
- Chinese, Japanese and Korean: the list of characters opens at the text cursor in the boxes AetherRS draws itself, such as
  Start, Notepad, the terminal, Settings and the note in the notch. It used to open in a corner.
- **Caps Lock** was shown twice while the notch was hidden, and also when its sign was switched off. *Settings > Network* now knows whether airplane mode is on.
- **Clipboard history** (Win+V) also keeps pictures of the whole screen. They used to be left out for their size. The window speaks your language, and what you copied is never translated.
- The clipboard history and the emoji panel have the right size on a screen with another scale.
- **The frame around icons** is now the same for pinned and running programs, in Start and in Alt+Tab, and icons of an icon pack show in Start and Alt+Tab too. A whole theme takes away the frame, the icons and the pointers of the theme before it, unless you untick them.
- The switch *Highlight tagged files* is gone: Windows draws the list of files, so it never colored anything. Tags work as before.
- **An update** now also changes the live wallpaper, the governor and the shortcuts of *Apps only* to the new version at once. They used to stay the old ones until the next sign-in.
- **Automation rules** in *Settings > Store & Add-ons* could be switched on but were never carried out. Now they are, and do not disturb, a resting live wallpaper or saving energy end together with the condition.
- **Glass on another screen**: with the taskbar on a screen that isn't the main one, the glass shows the part of the wallpaper that is really behind it.
- **The Store** remembers the packs you mark with the heart and shows them under *Saved*. Packs you installed from a file are listed, and a pack can be removed again. A download no longer holds up the window, and each pack says plainly what it changes. A pack for mouse pointers that changed nothing is gone.
- **Backup of your setup** in the Store: a new backup no longer writes over an older one, and it is saved to the desktop also when OneDrive has moved it. *Disk Cleanup*, problem reports, and exported packs use the moved folders too.
- **The Store speaks your language**: its texts, the descriptions of the packs, and its messages are in all seven languages now, and the search finds them.
- **Smaller programs**: starting other programs takes less code, which saves 40 to 60 KB in each program that does it.
- **Store**: *Keep* works for a preview that was started on the first page; it only closed the question before, and the look went back after 15 seconds. The line that says what happened goes away by itself, and labels in the menu are not cut any more.
- **Search results in File Explorer**: `Enter`, `Delete`, copy, cut, *Properties* and the buttons of the bar now use the result you chose. Before, they could use a file that was still selected in the folder behind the results. The Details pane keeps showing the chosen result too.
- **After a crash**, every program of AetherRS writes one line about it into `logs\crash.log`, also when another program's code caused it. The file stays on this PC and stays small.
- *Report* for an add-on opens the right page on GitHub.
- **Rename several files**: a `#` that belongs to a file's own name, as in `C# notes`, stays as it is.
- **Store**: a download that breaks off is no longer taken for a whole file, a damaged list can't close the Store, and a pack with an unreadable checksum isn't installed.
- The **emoji panel** follows the light theme, your accent color and the scaling of the screen; before it was always dark, and tiny on a sharp screen.
- A file with a wrong description of itself, or a program that leaves unfinished text on the clipboard, can no longer close the taskbar or Notepad.
- Widgets made by other programs show emoji that were written as `\u` codes, and long texts from the internet are read much faster.
- A click on the **Now Playing** widget opens the media player again.
- **Nothing fails in silence anymore**: tags, open tabs, favorites, playlists, alarms and layouts are written whole, so a full disk or a power cut keeps the old ones, and what could not be saved or opened is said or written to the log. Notepad shows in its status bar when your notes can't be kept.
- **Themes leave your notch alone**: *Notch* is a part of its own when you use a theme, and it isn't ticked if you changed yours. Themes no longer change the pages and cards of the notch, or what it does
- **The notch says where it is**, once, after a new installation. Opening it before that ends the matter
- **Three shapes for the notch**: *Inline* lies in the upper bar, *Attached* hangs below it, *Floating* stands on its own. With or without curves at the top, and slim, medium or thick. After an update your notch looks as before
- **Arranging the notch has a panel that stays where it is**: rows with names, four presets, and sliders under *Fine-tune*. *Undo* (or Ctrl+Z) takes back one change, *Cancel* all of them
- **In the notch, the pencil changes how it looks and the gear how it behaves**; nothing is in both any more. The sliders take every value instead of five, and *Try it* plays the notification sound you chose.
- **Widgets without a card are readable on every wallpaper**: each one takes light or dark text after the part of the picture behind it, with a soft shadow where that is not enough. A text color you chose stays, and now also counts for music and for widgets of other programs.
- **Widgets keep their corner**: one you move keeps its distance to the edges or the middle of the screen when the resolution, the scale or the taskbar changes, and returns to a second screen that was unplugged.
- The Monthly Calendar on the desktop marks the new day at midnight.
- Times, percentages and speeds on widgets no longer move sideways while they change, and the colors of the widgets are a little calmer in the dark theme.
- **Widgets that nobody can see rest**, also on a second screen and when several windows cover one together. When one comes into view again, it shows the right time and values at once.
- **Widgets beside the Windows desktop** (`aetherwidgets.exe`) appear. The program ran, but never put its widgets on the screen; music, volume and transparency work there now as well.
- Pictures of windows above the taskbar show the icon of the program, and the X stands exactly in the middle of its button at every screen scaling.
- Themes leave the Start button alone.
- Some built-in themes have new names: *Aether Mist* and *Familiar Classic*. Your look stays the same, and links to the old names still work.
- The themes in *Settings > Store & Add-ons* can be used again; four of them led nowhere.
- Events of your own without an account: "+ Add" in the calendar of the clock is always there and saves on this PC, with repeats and reminders. A Google calendar still works as before.
- Reminders of events are cards with Snooze and Done. None is lost any more when the PC was asleep, locked or off, or when two events begin at the same time.
- Calendar links (`.ics`): an event over several days is shown on each of them, meetings in countries with daylight saving time are at the right hour, and one meeting of a series that was moved or cancelled no longer appears twice.
- Settings > Start & input > Search: choose folders the search leaves out, whether caches and packages such as `node_modules` are left out, and folders whose files are searched inside quickly (`content:`).
- When nothing has the words, the search tries what the same keys give in the other keyboard layouts of this PC: `ghbdtn` finds `привет`.
- Search inside files (`content:`) reads text files of any size, not only up to 32 MB. Accents make no difference, several `content:` words can be combined, and typing on stops it in the middle of a large file.
- `modified:` answers at once for the whole PC. It used to ask the disk about every file and stopped after 1.5 seconds, so files could be missing. `created:` still asks the disk.
- The list of file names is shared by all programs that search, instead of a copy of it in the memory of each. The first search after this update makes a new list.
- File search forgives slips: "laporna" finds *Laporan.docx*. The first letters of the words are enough too: "lkb" finds *Laporan Keuangan Bulanan*.
- File search knows where the words of a name start also in *MyReport2025*, so "report" and "2025" put it higher.
- Search in Start learns: what you open often and lately moves up, also settings and files, and what you chose for the same words comes first. It stays on this PC, without names, and *Settings > Start & input* can clear it.
- Quick Settings opens without waiting for Windows to answer about brightness, Bluetooth and VPN, which held up the whole shell for a moment.
- Passwords and PINs typed in Quick Settings for a VPN or a Bluetooth device are erased from memory as soon as they were used or given up.
- Moving the brightness or the warmth of Night Light in Quick Settings writes the settings once, when the slider rests, instead of at every step.
- Signing out of your calendars while they are being fetched keeps you signed out; before, the account and its events could come back. An event changed during a sync shows up right after it.
- Closing a window from the taskbar preview fits the other pictures again, and can no longer end the shell. A middle click on a picture closes its window too.
- Opening Night Light while its window is minimized can no longer end the shell.
- The screen gets its true colors back when AetherRS closes, crashes for good, or is removed while Night Light is on.
- Going back from a look that was only tried removes the settings it added, instead of leaving them.
- Another program on the desktop can no longer make AetherRS free memory of its choosing: windows of AetherRS exchange numbers instead of pointers.
- With two File Explorer windows, results always reach the window that asked for them.
- *Run as administrator* from Start, the taskbar, `Win+X` and `Ctrl+Shift+Enter`: Windows' question comes to the front and the taskbar keeps working meanwhile. A question that waits in the background gets a taskbar button, a failure is reported, and declining no longer asks again for the next terminal.
- `Ctrl+Shift+Enter` on a program found in Start runs it as administrator.
- *Run as administrator* works for apps from the Store such as PowerShell 7 and Terminal, and is in their taskbar menu too.
- Tasks that programs offer for administrators, such as *Run ISE as Administrator*, really start as administrator, and *Run as administrator* is in the menus only once.
- Start: *More options* is right below *Open* in the right-click menu and no longer repeats what the menu already has.
- The shell no longer looks at the pointer seven times a second while the mouse rests.
- **Dock magnification** redrawn from one formula: icons stay sharp up to 200 %, the icon under the pointer no longer drifts, sizes no longer tremble, Start, Search and Task View grow too, and docks at the left and right side magnify as well.
- **Live wallpaper**: a newly chosen video or picture always replaces the last one, the first and later screens run from one player, playback is paced by the screen instead of a timer, and Settings says why it stands still. A video that is gone is marked *File not found* and can be located again.
- Right-clicking and dragging on the desktop work while a live wallpaper runs.
- The notch returns to its place when the taskbar has been at the top, left or right and moves back.
- A pinned program that is being moved in Start no longer sticks to the pointer when something else takes over the mouse.
- Start finds the same files as File Explorer and *Fast Search*, with the same words and filters (`ext:pdf`, `size:>10mb`, `in:photos`). Your own folders come first; the rest of the PC fills the rows that are left. The second list of file names it kept, and the two threads and nine folder watchers that went with it, are gone.
- Sorting the results of a search in File Explorer by name, folder or size looks at all of them. With more than 600 it only sorted the ones on the screen, so the largest file could be missing.
- Searching in File Explorer works the same while the list of file names is still being made and in folders outside it: `tag:`, `content:`, `created:`, `hidden:` and `date:this week` count there too.
- A search stops as soon as you type the next letter, in Start, File Explorer and *Fast Search*. *Fast Search* no longer stands still while it searches; Enter waits for the answer to what you typed. Every further letter looks only in the folders that can still have something.
- Search looks at every word you type to decide what comes first, not only at the first one. A name that is exactly what you typed comes before longer ones, also without its ending (`readme` finds `README.md` first), and files are not pushed back by others deep in folders.
- The buttons of the calendar in the notch do what they say. Previous, next, today and the events used to change the notch's colour, opacity or style.
- *More options* is always there in the right-click menu of apps in Start.
- **Search** in File Explorer, Start and Fast Search finds names in any case and with or without accents, in Russian, Greek and other alphabets too, ranks them the same way, and says when results may be missing.
- Right-click menus on the desktop and *More options* in Start: entries of other programs run in a helper, so one that crashes no longer ends the desktop.
- A notification that you delete in AetherRS leaves the list of Windows too, doesn't come back after a restart, and is no longer there twice.
- Dragging a slider in Quick Settings ends when a dialog or another program takes the pointer.
- With *Show notifications* turned off, the Notification Center still lists what arrived, also after the next sign-in.
- Switching off the notch, its downloads, or the desktop widgets also ends what watched and listened for them in the background.
- Going from Quick Settings to Wi-Fi ends what Quick Settings had begun: pairing a device, a half typed VPN sign-in, and reading the brightness.
- *Keep Awake* ends after the chosen time.
- Notes, calendar addresses and Start's shortcuts are no longer lost when their file is in use for a moment.
- Start's Quick Access keeps every shortcut and shows up to 16; the taskbar has room for 96 apps with 64 windows each, and says when it or the desktop is full.
- Uninstalling from Disk Cleanup no longer asks a second time after you said no, and says why an uninstaller did not start.
- Closing, minimizing or hiding a window that runs as administrator says when Windows does not allow it.
- Tasks and recent files in the menus of apps say when they could not be opened.
- The printer menu no longer holds up the taskbar while a printer takes long to answer.
- *Cancel* in Edit Desktop, actions of screen corners and dragging over folders in File Explorer can no longer end the program.
- Releases can be signed, and AetherRS then accepts only updates with the right signature (`scripts/sign-release.ps1`).
- **File Explorer search filters on non-English Windows**: `kind:`, `size:`, `date:`, and `modified:` now map to language-neutral `System.*` property names so filter queries work on every Windows display language (#22, thanks to @diogomcasado).
- **Sound Recorder**: stopping a recording immediately no longer leaves behind an empty 0-byte `.m4a` file.

### Community Contributors
- **@diogomcasado** — language-neutral File Explorer search filters (`kind:`, `size:`, `date:`) and hardware-independent Settings tests (#22).
- **@guilhermedemelocabral** — Brazilian Portuguese (`lang/pt-BR.txt`) translation improvements across 258 entries (#20).
- **@zuxx50** — Indonesian (`lang/id.txt`) translation improvements (#21).
- Copying from a slow or hung program no longer holds up the taskbar: the clipboard history (`Win+V`) reads on its own thread, tries again when another program is in the way, and refuses pictures whose header is false.
- `Win+Shift+V` pastes long texts completely, and waits until the keys of the shortcut are up. The history keeps a text whole or not at all.
- The clipboard window fits the size of text set in Windows and small screens.
- When copying text fails, the clipboard keeps what it had, in all AetherRS programs.
- *Show more options* in File Explorer runs in the same helper as on the desktop. *Delete* there goes to the Recycle Bin again, *Rename* in the toolbar works for one item, and a preview that hangs gives up after 5 seconds.
- While the PC is locked, another user is signed in, or the screen is off, the shell, notch and widgets stop their timers. When memory runs low they free their caches.
- The shell can be recorded with Windows' own tracing (`scripts/trace-wakeups.ps1`), without titles or file names.

## [0.7.1] - 2026-12-28 (public beta)

### Added
- **Live Behind-Window Acrylic Glass**: Start Menu, Quick Settings, and Floating/Classic Taskbar sample and blur open windows directly behind them (`SRCCOPY` without `CAPTUREBLT` + 2-pass blur) while preserving rounded corners and dock magnification.
- **Taskbar Dock Magnification**: smooth parabolic hover wave across dock icons with adaptive layout spacing and instant toggle in Edit Desktop and Settings.
- **Desktop Studio v2 (`Edit Desktop`)**: 3-panel visual studio with Left Library (Widgets + **Taskbar Parts** with miniature visual previews), Center Live Desktop Preview, Right Contextual Properties Inspector, and clean *Get more in AetherRS Store* handoff.
- **AetherRS Photos Gallery + Built-in Windows 11-Style Image Editor (`aetherphotos.exe`)**: fast `IShellItemImageFactory` thumbnail cache for 4K/OneDrive photos, scrollable sidebar, accurate gallery right-click, and `Ctrl+E` editor with **8-handle draggable Crop & Rotate**, **9 Light & Color adjustments**, **Filters**, and *Save a copy*.
- **AetherRS Media Player Visual Library Gallery (`aethermedia.exe`)**: Photos-style `All media / Videos / Music / Recent / Folders` sidebar with 16:9 thumbnail cards and `← Library` navigation.
- **AetherRS Store — *Preview · In Development* (`aetherstore.exe`)**: crisp PerMonitorV2 HD app with embedded custom icon (searchable from Start Menu), 5 curated Global Themes, 3-slide detail preview, local pack install/browse, and inline Bug Reporter.
- **Data Safety, File Explorer & Shell Productivity**: File Lock Inspector, Smart Conflict Comparison, 4,096-char Long Path support, Double-Extension security guard, Advanced Copy Path, Batch Rename templates, CNG SHA-256/MD5 Checksum Verifier, Universal Bluetooth Pairing (`bthprops.cpl` + WinRT, fixing Error 127), Core Audio Per-App Volume Mixer with real names & icons, Inline Mobile Hotspot QR inside Settings, Accounts > Your info subpage, Docked Contextual Guide, and Taskbar DWM Live Previews with close (`×`) buttons.

### Improved & Fixed
- **Eliminated Unintended Notification Replays & Alarm-Like Sounds**: monotonic 512-ID seen-ring and 20s burst deduplication in `notif_worker.rs`, 5-minute cooldown in `defender_watch.rs`, 5s shell startup grace, 4s charger/battery sound debounce, and softened `low`/`alert` chimes.
- **CPU, RAM & GPU Efficiency**:
  - `aethernotepad.exe` stops `TIMER_CARET` on `WM_ACTIVATE(WA_INACTIVE)` and `WM_SIZE(SIZE_MINIMIZED)` -> idle CPU drops from ~1.56–3.45% to **`0.00%`** (`2.43 MB` private RAM).
  - `aethershell.exe` throttles passive behind-window glass captures to `2000 ms` while keeping `force=true` instant when opening panels (`25.6 MB` private RAM idle on clean Win11 VM, `0.0%` GPU idle).
  - `aethergov.exe` uses adaptive idle backoff at `tier == 0` (`1.7 MB` private RAM, `~0.12%` avg CPU).
- **Accessibility & Settings Controls**: fixed Mouse Pointer Size (`SPI_SETCURSORSIZE` + `CursorBaseSize`), Text Size, Magnifier actual-state verification, reliable Narrator On/Off toggle + UIA throttling, 120fps slider previews, fixed-anchor Reset buttons, and mouse-wheel adjustment across all sliders/steppers.
- **Stability**: eliminated `RefCell already borrowed` panic in `studio.rs`, eliminated per-frame `EnumWindows` lag in Desktop Studio v2, and verified `CRASH_BYTES=0` across all 288 tests and clean VMware 1440×900 showcase runs.

### Detailed 0.7.1 Engineering Notes

### Added
- **Data Safety & File Protection (P0):**
  - **File Lock Inspector (`What's using this file?`)**: read-only Windows Restart Manager inspection for both files and folders in File Explorer's right-click menu and via `aether locks <path> [--json]`.
  - **Smart File Conflict Comparison**: file copy/move clash dialog compares source vs. destination size and modification time, adding a **Replace only if newer** choice.
  - **Long Path Awareness**: replaced 260-char path buffers in File Explorer PIDL resolution with 4,096-char `SHGetPathFromIDListEx` and added length warnings (`>= 240/260` chars) plus symlink/junction targets in the Details pane.
  - **Double-Extension Security Warning & Safe Archive Inspection**: default-No confirmation before launching suspicious disguised executables (e.g. `.pdf.exe`, `.docx.scr`) plus `aether_zip::single_root_dir()` alongside Zip-Slip path guards.
- **File Explorer Productivity (P1/P2):**
  - **Advanced Copy Path (`Copy path as...`)**: copy unquoted path, filename only, parent folder, `file:///` URI, or WSL `/mnt/...` path.
  - **Expanded Batch Rename (`batch_rename_plan`)**: supports `#` numbering, `{name}`/`{n}` templates, `s/find/replace/`, `lower:`, `upper:`, invalid-character validation, and pre-flight duplicate/collision blocking.
  - **File Checksum Verifier (`Verify checksum (SHA-256)...` & `aether hash`)**: zero-dependency streaming Windows CNG (`bcrypt.dll`) SHA-256, SHA-1, and MD5 calculation with `--expect` matching and one-click clipboard copy.
  - **Folder Size on Demand (`Calculate folder size`)**, **Smart Address Bar** (`~`, `file:///` URI decoding, relative paths, Recycle Bin aliases), **Enhanced Selection Summary** (files/folders + largest file), **Recent Locations** ring (O(1) memoized), **USB Eject Lock Inspector**, and **Universal Quick Look Format Classifier** (`.blend`, `.psd`, `.ai`, `.fig`, `.dwg`, `.pdf`, ZIP root-folder peek).
- **Shell, Clipboard, Network, Audio & System Diagnostics:**
  - **Universal Bluetooth Pairing Fix (eliminates Error 127)**: resolved `BluetoothAuthenticateDeviceEx` from `bthprops.cpl` (fixing `ERROR_PROC_NOT_FOUND` on Windows 10/11), added a two-stage WinRT (`BluetoothDevice::FromBluetoothAddressAsync` + `GetDeferral()`) → Classic `bthprops.cpl` pairing pipeline, auto-accepted SSP *Just Works* for wireless controllers/headsets, added native Win32 PIN/password/passkey/numeric-compare prompts when pairing from *Settings > Network and Internet > Bluetooth*, and enabled HID/Audio/Serial service profiles automatically.
  - **Clipboard History Enhancements**: screen-capture exclusion (`WDA_EXCLUDEFROMCAPTURE`), pin/unpin entries (`P` in `Win+V`), and **Paste as plain text** (`Win+Shift+V`).
  - **Start Command Palette (`>`), Smart Unit Conversion & Resizable Start**: built-in instant commands (including temporary **Keep Awake** overrides via `SetThreadExecutionState`), smart unit conversion (`150 kg to lb`, `25 C to F`, `1024 MB to GB`, with dimensional-mismatch warnings), and persisted Start menu size presets (`Compact` / `Standard` / `Wide` + custom `startW`/`startH`).
  - **Taskbar, Notifications, Settings & Apps Polish**: **Taskbar Live DWM Window Previews** with per-window close (`×`) buttons, Smart Tiling original-position restore on exit, configurable taskbar middle-click (`Open new window` / `Close window` / `Minimize window`), **native Gaming-safe Caps Lock indicator** (always uses Fluent keyboard glyph, never a game logo), **Desktop Edit Mode live Properties Inspector** (`Pos` & `Size`), post-DND notification digest summary, Settings 30-step session undo (`Ctrl+Z`), customizable Quick Settings tile hiding (`[qs] hidden`), Active Camera & Microphone app inspection (`ConsentStore`, zero idle polling, `aether privacy`), Recent Action History (`aether history`), Per-Monitor Brightness Memory, Volume Mixer *App routing* (`ms-settings:apps-volume`), Task Manager *Restart app*, Photos **Favorites (`Ctrl+D`) & Sort (Date/Name/Size)**, Snipping Tool auto-naming (`Screenshot-YYYY-MM-DD-HHMMSS.png`), and `smart_dialog_rect` work-area clamping.
  - **Network & Wi-Fi Diagnostics + Quick Copy**: on-demand step-by-step adapter → IPv4/DHCP → gateway → DNS → internet reachability check and one-click details copy in *Settings > Network and Internet*.
  - **Sleep & Wake Diagnostics (`aether wake` & System Tools)**: inspects `powercfg /requests` and `/lastwake` with honest administrator-privilege reporting.
  - **Self-Healing Repair (`aether doctor --repair`)**: re-syncs app handlers and cleans stale `.prev` backup files after Windows Feature Updates.

### Improved & Hardened
- **Architecture & Security Hardening**: contiguous 2-allocation `lang.rs` translation table (eliminating ~10,000 per-process `String` allocations), debug-only UI thread check on `SyncCell`, MCP `settings.change` deny-list for sensitive shell/add-on/policy keys, privacy-safe token & path redaction (`aether_core::diag::redact_sensitive`) wired into diagnostic exports, adversarial parser tests (`aether-widget-sdk`, `aether-ical`, `agent::json`, `themes`), and updated `docs/AETHERRS_OVERVIEW.md`, `docs/ARCHITECTURE.md`, and `docs/REPO_MAP.md`.

## [0.7.0] - 2026-12-27 (beta)

### Added
- **Store & Add-ons (`Settings > Personalization > Store & Add-ons`)**: offline-first catalog for Global Themes, Icon Themes, Sound Themes, Widgets, and data-only *"If X → Y"* automation rules; `.aetheraddon` ZIP installer with SHA-256 verification, version rollback, revocation check, Safe Mode (`--safe-mode`), circuit breaker, Win32 Job Object caps, and `aether addon` creator CLI (`new`, `check`, `pack`, `install`, `list`, `rollback`, `remove`, `sandbox-probe`).
- **Expanded Windows-like Settings**: unified *Storage & Disk Cleanup*, live *Performance* telemetry, *Network & Internet* (Wi-Fi, Ethernet, Bluetooth, VPN, Mobile Hotspot with real QR code, Proxy, Dial-up), *About* hardware overview & Rename PC, *Notification sounds* with volume & preview, *Notch visual editor*, *Default apps* under *Apps & files*, and opt-in *Save memory* Windows component controls with automatic restore on uninstall.
- **10-category Global Theme personalization**: independent Icon, Cursor, Color, Wallpaper, Desktop & Shell, Widget, Typography, Sound, Animation & Effects, and Splash categories, with a per-component confirmation dialog when applying Global Themes so personal overrides stay intact.
- **Responsive compact & half-screen Settings**: Settings and System Tools collapse their navigation sidebar into a slim icon rail below 740 DIP and resize down to `460×400` DIP cleanly.
- **Installer compatibility grouping**: larger initial window (`1080×660` DIP, DPI-adaptive) clearly separating *Independent Applications* from *Applications Requiring Windows Explorer* with a Side-by-Side explanation.
- **The Start button** can show the logo of AetherRS or a custom PNG/ICO/SVG picture instead of the four panes (included in Backup & Restore). Accounts in the calendar have plain signs of our own.
- **Licenses** of everything AetherRS is made with come with the installation; Settings > System opens them.
- **Set up AetherRS**: after the first installation, a few steps to choose how much of Windows it replaces, a style, the taskbar, colors, and a picture, with a small desktop that shows each choice. Skip is always there, everything can be put back at once, and Home opens it again.
- **Apps for a new PC**: apps for every day, school, games, and design from the Windows Package Manager. None is chosen beforehand, and the terms come first.
- **Workspaces**: a desktop for work, one for studying, one for games, and your own. Each keeps its look, background, widgets, and taskbar, and opens its apps. Change them in Settings, with a right-click on the taskbar, or with a shortcut.
- **Your old PC comes along**: *Back up settings* now also saves your themes and the list of your apps; the new PC installs what is missing. Passwords and accounts are not in the file.
- **Daily Tools**: read, search, and print PDF files, take pages out, and join files without losing their text; scan documents and read their text; copy your files to a USB drive; read and make QR codes, also for your Wi-Fi.
- **Apps only**: the apps of AetherRS in place of those of Windows, with the desktop and taskbar of Windows.
- **Printers & devices** in Settings: find and add printers, see the queue and why it stopped, drivers, and a sign on the taskbar while something is printed.
- **Your own pictures and videos for the background**, up to 50 of each: pictures in groups, videos by the time of day, in turn, or at random, with speed, sound, and pause. Files are never moved or deleted.
- **Keyboard language** on the taskbar, with a list to change it. Win+Space works without Explorer too.
- **Always on top** in the right-click menu of an app, and as a shortcut of your own.
- **Move a window from anywhere on it** while holding Alt or the Windows key. Off until you choose it.
- **Do not disturb by itself**: at certain times, and during games.
- **The notch is smaller and yours to arrange**: choose its size, its pages, and the cards of the main page. A right-click moves or hides them.
- **Space between groups and things on the taskbar**, icons that grow more or not at all under the mouse, and sounds in several styles.
- **Markdown looks like what it means while you write** in Notepad: bold, italic, headings, code, and links, with the signs still there but paler.
- **Battery health** in Settings, where the battery tells it.
- **Tags** can be highlighted in File Explorer, renamed, and given any color. **Disk Cleanup** finds more caches, build folders of finished projects, and the size of each app.
- **Settings shows what matters first.** The rest of a page is under *More settings*, and the search finds everything. *Always show all settings* on Home is for those who like to set everything themselves. Settings that do nothing at the moment stay out of the way.
- **Guide**: F1 in every app of AetherRS tells what it is for, how it is used, and what to do when something is wrong. Settings has all of it in one place, with a search, and a question mark beside the title of every page. A new app says once that F1 is there.
- **Arranging the taskbar explains itself**: point at anything on the shelf to read what it does.
- **A theme is now the whole look**: also the notch, what is on the taskbar and in which order, corners, widgets, and window gaps. Choose which parts a theme may change. Older themes still open and leave the rest alone.
- **New themes**: *Familiar* (taskbar along the bottom, no notch), *Morning* (light and warm), *Plain*, *Top bar and dock*, and *Game*.
- **See a theme before you use it**: every theme has a small picture of the whole desktop, the large one follows the mouse, and a label says how much it asks of the PC. A theme from a file is shown first and only used when you choose *Use*.
- **Notifications as cards** at the edge of the screen, like in Windows: in the corner you like, for as long as you like. Without a notch they are always cards.
- **Volume and brightness in a style of their own**: in the notch, as a bar, upright at the side, or as a large square, on glass, solid, or in the accent color. Themes bring theirs along.
- **Keep the shape of your taskbar** and still use the colors of a theme: AetherRS asks when the two differ, and remembers your answer if you like.
- **A look with its own icons and pointers is saved in one file**, ready for another PC or for others.
- **Day and night**: light and dark, or a theme for each, by the clock or by the sun. Windows and its apps can follow.
- **A theme with missing parts says so**: what is gone, what that changes, and what is used instead. Icons and pointers can be brought back.
- **Switch to Windows** in the power menu of Start, the right-click menu of the taskbar, Quick Settings, and Task Manager: for now or from now on. Your open programs stay open. *Back to AetherRS* on the desktop and in the Start menu brings AetherRS back.
- **The last wallpaper you choose is the one you see**, also with Wallpaper Engine or Lively running: a picture chosen in Windows or AetherRS covers the live wallpaper, and choosing something in the wallpaper app brings it back.
- **Long work in the background keeps its full speed**: printing, rendering, slicing, and backups are noticed by what they do, whatever the program is called. *Settings › Performance* has a list of apps that are never slowed down.
- **Games**: a game keeps its speed after Alt+Tab, whatever its name is, and calendar, file search, and updates of AetherRS wait until it is over.
- **An app that does not work can be opened with the Windows desktop**, also always. AetherRS comes back when you close it. The AetherRS apps have *Open the Windows version* in their right-click menu on the taskbar.

### Improved
- **Settings is much lighter while it is open**: the kite on Home flies when you arrive and under the mouse, not all the time, and page backgrounds no longer pile up on the graphics card.
- **Less work in the background**: Windows tells the taskbar when a window moves or fills the screen instead of being asked twice a second, names of programs are remembered, and the background app optimizer reads all programs in one question.
- **The live wallpaper gives its memory back** when nobody can see it: the part with the video ends, and a small one holds the last picture. Large videos get a copy in the size of the screen once.
- **Search This PC** uses the index and has filters. The size and resolution of print files (TIFF, PSD, PDF, EPS) are shown without opening them, and the PC stays awake while it prints.

### Fixed
- **Programs installed or removed through Windows are noticed at once**, apps from the Store too. Pins of removed programs go by themselves, and a pin follows a program that moves with an update.
- **Notifications, reminders and the song on the taskbar also work without the notch.** With the notch off, notifications of other programs were not shown at all.
- **The open notch no longer covers the top bar.** It glides to a place just below it, so the clock and the tray stay in reach.
- **A see-through notch stays readable**: where the wallpaper behind it is too bright (or too dark in the light theme) its glass gets just strong enough. Your setting stays as it is.
- **Arranging the notch** no longer hides the titles of its cards: grip and `×` have a strip of their own above them. The quick note stays in view in a dashed frame and can be put away or brought back there.
- **The open notch doesn't repeat the top bar.** Time, date, battery, and network are left out of its head while the bar on the same screen shows them.
- **The greeting fits the hour**: "Good night" after midnight, "Good morning" from four. The notch and Settings now say the same.
- **Without the notch** a focus session also ends with a message and its sound, and `Win+Alt+N` and a click on the notification widget open the list behind the clock.
- **The notch can be turned on and off without a restart**, and without it notifications, volume, and messages have a place of their own.
- **The glass follows the wallpaper that is really there**, also beside the Windows desktop and per screen. Live wallpapers are recognized by where they are, not by the name of their program. Start, Quick Settings, and other panels no longer show a covered picture.
- **No white flashes** while File Explorer is resized, and Shift with the wheel scrolls sideways everywhere.
- **Game Bar** is found and repaired for your account.
- **The memory of the live wallpaper no longer grows** when screens or the desktop change.

## [0.6.1] - 2026-12-25 (beta)

### Fixed
- **The desktop comes back at once after an update**, also when a hidden Explorer was helping a Windows app at that moment. The new starter took it for the real desktop and stopped.
- **Windows' Settings, which wake up in the background every hour or two, are left alone** in nearly every case. No hidden Explorer is started for them.
- **No pause of up to two seconds when a hidden Explorer starts**: a new wallpaper color no longer makes the desktop read all of its settings and icons again.
- **App updates** say so when an app needs an administrator or is still open.

### Improved
- **Notepad**: tabs can be dragged into another order. Notes without a file are named after their first words, in the tab and in *Save As*. Lines break between words. Up, Down, Page Up, and Page Down move by the lines on the screen, also with Shift.
- **File Explorer**: Shift and the wheel scroll to the side. The details pane has no close button of its own any more; the *Details* button closes it.

## [0.6.0] - 2026-12-25 (beta)

### Files, media, and tools
- **Compress and extract right in File Explorer**, also several files at once: ZIP, TAR.ZST (the fastest), TAR.XZ (the smallest), and RAR when WinRAR is installed. A folder of 1.1 GB became a ZIP in about 3 seconds; WinRAR took 18 seconds and Windows 71 on the same PC. Esc stops it.
- **The Registry Editor looks and works like the one of Windows**: tree, address bar, menus, the same keys, and *Find Next* through the whole registry. New: *Find All*, and Ctrl+Z takes every change back.
- **Media Player** keeps playing smoothly while a menu is open or the window moves, scales the picture more sharply, and has the keys of mpv.
- **Installed apps** in Settings lists everything on this PC with its size and removes it with its own uninstaller.
- **Disk Cleanup measures folders about five times faster** and counts everything instead of stopping at a limit. Temporary files of the last 24 hours stay, and the report says what was really deleted and how much room is free now.
- **Google Calendar**: make, change, and delete events in the calendar of the taskbar, also ones that repeat. Long events are shown on each of their days, and times stay right when summer time begins or ends.

### Start and taskbar
- **Tasks and recent files of an app** are in its right-click menu in Start and on the taskbar, for example a new private window.
- **Edit the taskbar** is in every right-click menu of the taskbar and the dock. The top bar has a height of its own.
- **The window with the hidden icons stays open** while the menu of an icon is open.
- **Start opens more smoothly.**

### Your settings
- **They belong to one Windows account on one PC.** When the folder of AetherRS is copied to another account or shared by several, each account gets its own settings, and nothing is mixed.
- **Restoring a backup is safe**: a damaged one changes nothing, and the settings you had before are kept.

### Arranging, Settings, and the notch
- **Edit mode shows the whole desktop.** It becomes a little smaller and moves up, and all tools are below it, with two clear buttons: *Widgets* and *Taskbar*.
- **Top bar and dock**: Start, search, and task view stay in the dock below. The bar at the top names the active app at its left and has its menu.
- **Corners as you like them**, from square to very round, for the taskbar on its own as well.
- **Choose Wi-Fi, Bluetooth devices, VPN, and the sound output right in Settings**, in the page itself: signal, password, forget, pair, remove.
- **Every tile of Quick Settings has its page in AetherRS Settings** and opens it there: display, sound, hotspot, accessibility, battery, and more. Links of other programs to Windows' pages lead there too; this can be switched off.
- **Date and time** has a page: time zone, 12 or 24 hours, first day of the week, automatic or set by hand.
- **The notch has three shapes**: island, notch, and drawer. A new page shows downloads with speed, progress, and where they come from, and the greeting has its own place beside the music.
- **Another language is there at once**, also in Settings while it is open.

### Notepad
- **Never writes over somebody else's changes.** When a file was changed by another program or on another PC, Notepad loads it again, or asks if you typed something as well.
- **Preview** shows pictures of this PC and colors in code; pictures on the internet are not loaded. *Table of contents* jumps to a heading.
- **Print** and **Save as PDF**.

### Security and updates
- **Warnings of Microsoft Defender always arrive**, also when Windows itself shows none.
- **An update is only started when it matches the checksum** that was published with it.
- **A running AetherRS is replaced at once** by a new version, without signing out.

### Live wallpaper and Quick Settings
- **A live wallpaper of our own**: northern lights, a sky that follows the clock, slow waves, or a video of yours without its sound. Off at first; switch: Settings > Background. It stands still for games and full screen, under large windows, when the screen is locked or off, and on battery. It is a program of its own (`aetherwall.exe`) and steps aside for Wallpaper Engine, Lively, and others.
- **Quick Settings is a third lower and does everything itself.** Hold or right-click a tile for its page: dark mode, night light with a schedule, airplane mode, hotspot, battery and power, microphone and location. Only connecting a wireless display still opens a window of Windows.
- **Bluetooth** lists what is connected, what was paired before, and new devices nearby, now also Low Energy ones such as mice and watches. **VPN** connections can be added, signed in to, and removed there.
- **Changing between light and dark fades** instead of flickering. Night light fades as well, comes back after sleep, and takes over when it is switched on in Windows.

### Taskbar
- **The taskbar can hide itself**: always, or only while the active window is in its way. Touch the edge of the screen to bring it back; it also comes out when a program wants attention. Nothing runs while it waits. Switch: Settings > Taskbar > Hide the taskbar.

### Updates of your apps
- **Much faster downloads.** AetherRS downloads the installers itself instead of through Windows' delivery service. One app of 187 MB came with 1.3 MB/s before; the same file comes with 8.5 MB/s on the same line. The row shows the speed.
- **A paused download goes on where it stopped**, also after a broken connection, or when Settings or the PC was closed. Apps from the Microsoft Store are still downloaded by Windows.
- **An X cancels** a download or a paused update and removes what was downloaded. An installer that is running already is never stopped halfway.
- **The next app downloads while one is being installed.**
- Every file is checked against the catalog twice before it is started, as before.

### Task Manager
- **Far more programs have their icon**: services and helpers that run for Windows or an administrator, apps of the Store, and helpers without an icon of their own, which show that of their program. They have their full name now, too. What really has none gets a small sign instead of an empty window.

### Games
- **Win+G starts Game Bar** when it is installed; before, AetherRS always said that it isn't. In a virtual PC without a graphics card its panel did not appear, so please tell us if it does on yours.

### For developers
- **A new compiler or tool is found at once.** When `PATH` or another environment variable changes, programs and terminals opened from AetherRS get it right away. Before, they kept the old ones until you signed in again.
- **System Tools > Environment** shows your variables and those of the whole PC. The folders of `PATH` are listed one by one: add, move, change, and remove them, and see which are missing or there twice. Every change is saved first and can be undone.
- **Developer tools** shows which Python, Node.js, compiler, and so on Windows takes when there are several, and its version, without starting any of them.
- **27 more of Windows' own tools** in System Tools, such as Resource Monitor, Certificates, Remote Desktop, Group Policy, and Windows features. What your Windows doesn't have isn't shown.

### Windows, disk, and registry
- **Arranging windows automatically keeps its order.** Windows no longer change places when another one comes to the front. Choose between all the same size, one large window, and side by side, and how much space is between them. Drag a window onto another to swap them, or drag the edge of the large one. Dialogs, minimized windows, and programs with a place of their own are left out. Two new shortcuts: make a window the large one, and leave a window out.
- **Disk map > Duplicates** finds files of 1 MB or more that are there more than once, compared byte by byte. Folders of Windows and of programs are left out. Copies go to the Recycle Bin, and one of each always stays.
- **Registry > Before and after** shows what a program changed: remember, install, compare. It works across a restart and changes nothing.
- **Windows starts its Settings by itself every 75 minutes.** AetherRS no longer starts Explorer for that; only when somebody clicked or pressed Enter shortly before. If Settings shows no window, it is opened again.

### Settings and themes
- **About 45 settings of Windows without a detour**: a new page *Mouse & keyboard*, and more under Accessibility, Privacy, Performance, and Windows & shortcuts. Among them some that Windows itself hides, such as making the window under the pointer active.
- **All settings of Windows**: searching in AetherRS Settings now finds everything Windows has, by its name in your language, and opens the right page.
- **Theme packs** (`.aetherpack`) bring their own icons and mouse pointers. They are only data: nothing in them is ever started, and nothing is written into Windows. [How to make one](docs/THEMES.md)
- **Alt+Tab: Right reel**, the reel on the other side.
- **Rainmeter**: a skin as large as the screen no longer hides the taskbar.

### Clock, new from the ground up
- **One way to set every time**: hours, minutes, and seconds as cells. Click one and type, or use the arrows or the mouse wheel. Focus, rest, timers, and alarms all work like this.
- **Focus sessions** have a rest, a long rest, and rounds, each with a length of your own down to the second, and go on by themselves if you like. The notch, the taskbar, the widget, and Clock now show and control the same session; it goes on when Clock is closed.
- **Timers** ring until you answer, with *Stop* and *5 more minutes*, in Clock and in the notch. Used timers stay in the list; click a name to change it.
- **Alarms** can ring on chosen days. They ring with Clock closed as well, also after a restart.
- **World clock**: search 34,000 cities, with summer time from Windows, the difference to here, and day or night.
- **Five ringtones**, a sound of your own (WAV), and a volume.
- **Stopwatch**: the quickest and the slowest lap stand out; Space starts and pauses, L takes a lap.

### Lighter apps
- **Calculator, Clock, Sound Recorder, Camera, Disk Cleanup, System Tools, File Search, and the copy window** keep the picture of their window only while they draw. When nothing moves for a moment, it is given back: up to 8 MB for a window that fills the screen.

### Languages
- **More of AetherRS speaks your language**: almost 950 more texts in Task Manager, Notepad, Media Player, Photos, File Explorer messages, the notch, widgets, Start, and the taskbar's tooltips, in all six translations.
- **Task Manager, File Explorer, and Notepad change their language at once** when you choose another one in Settings, also while they are open. Task Manager follows a new theme and accent color the same way.
- Messages that begin with a name, such as "Word is using it", are translated too.

### Take part
- **All comments and names in the code are in English**, so that everybody can read them.
- **Guides for everybody who wants to help**: [translating](docs/TRANSLATING.md), [themes](docs/THEMES.md), [add-ons](docs/ADDONS.md), and a new [guide for contributors](CONTRIBUTING.md).
- A new translation can be chosen in Settings as soon as its file is in the folder `lang`.

### Safer and faster
- **A frozen desktop comes back by itself.** If the taskbar and desktop stop answering for 10 seconds, AetherRS starts them again. Not after the PC woke up, and not while the whole PC is busy.
- **The desktop appears sooner after signing in.** AetherRS waits until Windows has started your programs, instead of always 20 seconds.
- **When something fails, AetherRS says why and what helps.** A program that ends with an error before its window appears, and a setup that fails, show a message in plain words with the error code.
- **Folders and unknown files that other programs open** go straight to File Explorer and Open with, without Windows' Explorer in between. Switch: Settings > File Explorer > Open folders from other apps. Another file manager you chose stays in charge.
- **AetherRS is on the screen right after signing in.** The installer sets up a task for it. Explorer opens your startup programs behind it and then leaves; the taskbar stays open meanwhile.
- **Files and shortcuts on the desktop are visible** when AetherRS runs without Explorer. They were there and could be clicked, but were never drawn.
- Programs that send widgets or news to the notch: one that stays silent no longer holds up the others, and without a list of who may send, nobody may.
- The taskbar no longer reads its settings and looks for screens each time it is arranged.

- **An emergency shortcut: Ctrl+Alt+Shift+Backspace** brings the Windows desktop back until you sign in again, even when AetherRS is stuck. Switch: Settings > Home.

- **A program that stops with an error is named in the notch**, with what may help. Before, it just disappeared.
- **Add-ons: choose where each program may appear**: everywhere, only in the notch, only on the desktop, or nowhere.
- **The installer makes a restore point** when Windows keeps them, together with the one question for an administrator it asks anyway, and says so when it could not. Its last page names the emergency shortcut.
- When the desktop froze and was started again, what it was doing is kept in a file on this PC, so the reason can be found.
- App updates try again when the Windows Package Manager is not ready yet.
- **Alt+Tab shows windows arranged side by side as one card in every style**, not only in Previews: with live previews in the reel and the carousel, and as a small picture of the layout among the icons and in the list. A short Alt+Tab now really goes to the other window when the one in front belongs to a group.
- **Movements follow the screen**: the taskbar, panels, notch, menus, Alt+Tab, and the shelf draw one picture for every frame, on 60 as on 240 Hz. Before, a Windows timer allowed 100 at most and missed some. The same goes for windows that are snapped, for pop-ups, and for the side bar of File Explorer.
- **Alt+Tab opens faster**: its blurred background is stretched while drawing instead of being computed for every pixel first, it is no longer made again for every frame, and large icons are read beside.
- **Start opens without holding up the taskbar.** Icons are read in the background, and the first ones are kept for the next time.
- Changing something on the taskbar no longer reads every icon, the wallpaper, and the calendar again.
- Registry Editor: importing a file that deletes a key and makes it again keeps all of its values; a change that fails half way is taken back; keys Windows needs can't be deleted as a whole.
- Services: how a service starts can't be changed for those Windows can't do without.
- Settings no longer closes when it is minimized while a message is showing, and Task Manager and Open with no longer close in a very low window.

### For everyone
- **Screen readers can read and use AetherRS**: Settings, the installer, Task Manager, Calculator, Clock, Disk Cleanup, System Tools, and the other apps say what is on them and can be operated. It costs nothing while no screen reader runs. The menus and small windows do it too: the right-click menu of File Explorer, "Open with", the file dialog, tags, default apps, Apply Theme, the screen recorder, the screenshot toolbar, the guide, and Night light. Notepad, Photos, and Media as well; in Notepad the line with the caret is read, not yet single words. The notch and the widgets on the desktop too, and in Start, Quick Settings, and on the taskbar everything has its real name, volume and brightness as sliders with their value.
- **Wallpaper programs work without Explorer**: AetherRS answers the questions that Windows' Explorer answers otherwise.
- The System card in the notch shows how warm the PC is, when the PC tells.
- Messages in Settings are in plain words, and about 340 texts were translated into six languages.

### A sharper look
- **Text is sharp in every AetherRS app**, drawn the same way as in Settings, and the colors of windows, cards, and buttons follow your theme and accent color.
- **Scrolling keeps up with the screen**, also at 120 Hz and more, in all apps including Task Manager.
- **Settings has nine entries instead of nineteen.** Related pages are together, one click further in, with a button to go back.
- The calendar widget starts on the right side, so it no longer lies on top of desktop icons.

### System Tools
- **Event Viewer shows when things happened**: a line of bars above the list; a click goes to the most serious event of that time.
- **Registry Editor reads and writes .reg files.** Before a file is read in, you see what it would change, and Undo takes all of it back at once.
- **Disk Cleanup shows what grew** since an earlier look at the same drive, and every list can be saved as a table.
- **Services, Event Viewer, and Registry Editor are new**: search, plain descriptions, and changes that can be undone. What Windows can't do without is protected.
- **Control Panel has a page of its own** with everything in one place.
- Device Manager and Disk Management are Windows' own again; ours could only show lists.
- Settings: on a small window the list of pages can be scrolled and no longer covers the box below it.

### Make it your own
- **Settings > Windows & shortcuts**: your own keys for 14 actions and 5 programs, actions for the corners of the screen, automatic arranging of windows, and dimming windows in the background.
- **Apps can have their own place.** Arrange a window as you like, right-click its app on the taskbar, and choose Always open like this.
- **Accent color**: from the wallpaper, the one of Windows, one of ten, or any color you like, for all of AetherRS.
- **On the taskbar**: processor and memory use and the weather, icons at the left in the classic style, and the button for all windows can be hidden.
- **The taskbar on every screen.** Panels open on the screen that was clicked.
- **Disk Cleanup has a map of the disk** that shows what takes up the room. It only reads.
- What is switched off has no window, timer, or hook.

### Arrange the taskbar itself
- **Edit desktop now includes the taskbar.** Drag its parts along it, off it, or from the shelf onto it; everything moves aside while you drag. Also from the menu of the taskbar and from Settings > Taskbar.
- **More things for the taskbar**: music, the next event, focus timer, network speed, Recycle Bin, show desktop, spaces, and lines. Volume, network, battery, and the others can be taken off as well.
- **Thickness, length, and side** of the taskbar, on the shelf and in Settings. Themes include them.
- **The taskbar can stand at the left or right side of the screen**, in every style except Top bar and dock. Panels, tips, and menus open next to it, and other programs are told where it is.
- **A second taskbar** at any free edge, for whatever you drag onto it. Empty it isn't shown.
- Many open apps move closer together instead of reaching over the end of the taskbar.
- Undo, redo, and cancel cover the taskbar and the widgets together.

### Taskbar models
- **The taskbar can be at the top of the screen**, in every style. Start, panels, tips, the notch, and widgets follow it, and other programs are told where it is.
- **New style: Top bar and dock.** Start, the tray, and the clock are in a slim bar at the top, your apps in a dock at the bottom.
- **App names**: running apps can show their name next to the icon.
- Themes include these choices.

### A new way to arrange the desktop
- **Edit desktop opens a shelf at the bottom of the screen** with a small live picture of every widget, sections, and a search box. Drag a widget onto the desktop, or click it to have it placed.
- **Undo, redo, and cancel** while arranging. Cancel brings back the desktop as it was.
- **Up to nine of the same widget**, each with its own size and look. A widget has buttons for its options, a copy, and removing it.
- **Lines show what a widget lines up with**: other widgets and the middle and edges of the screen. Hold Alt to place it freely.
- The shelf replaces the separate gallery window and edit bar, and uses no memory outside edit mode.

### Sign in with Microsoft, and more settings without Windows' own pages
- **Windows' own dialogs can open without Explorer**: signing in with a Microsoft account, choosing an account, Bluetooth pairing, sharing. They failed at once before. A hidden Explorer runs while such a dialog is open.
- **Settings > System**: when the screen and the PC go to sleep, and what the lid and the power button do.
- **Settings > Privacy**: camera, microphone, location, and advertising ID.
- **Settings > Network**: join a Wi-Fi network and type its password. Networks of companies and schools still use the dialog of Windows.
- **Settings > Background**: a gallery with your last pictures and those of Windows, and every background option in one place. It is the same setting as in Windows, so both always match. Right-click the desktop and choose Change background to get there.
- **Settings > Themes**: change the whole look with one click, save your own, and share it as a file. A theme file can only change the look.

### Pause updates and see how far they are
- **Windows updates and app updates can be paused and resumed** in Settings > Updates, all at once or one app at a time. A download stops right away. An installation that has begun is finished first, because stopping it halfway could do damage.
- Every update has its own progress bar with percent and size, and the taskbar button of Settings shows the progress of all of them.
- Closing Settings while Windows updates are paused ends the installation; Windows keeps what was downloaded. While it is paused, the PC may go to sleep.
- Fixed: descriptions on two lines stayed in English in other languages, and many messages about updates had no translation.

### AetherRS Paint is gone
- Windows has a good Paint of its own, so AetherRS no longer brings one. "Paint" in Start, search and "Open with" is Microsoft's again; updating removes the old program.
- If Paint is your default app for pictures, File Explorer now opens them in it.
- For AI agents, `paint.export` is now `photos.export`. It keeps transparency in PNG files.

### New logo and icons
- **The AetherRS logo is a kite that is the letter A**: free and light, and its folded peak and two legs make four panes, like a window.
- All app icons are redrawn as one family, with a separate drawing for small sizes so they stay sharp on the taskbar. Volume Mixer shows sliders, Disk Cleanup a broom, System Tools a gear with a checklist, and Setup has an icon of its own.
- File Explorer: a yellow folder with three coloured tabs that shine through its glass front.

### New installer
- One window with a moving picture: the AetherRS kite flies through a night sky and rises above the clouds as the installation goes on.
- Few words and one button. What to install is behind "Customize"; technical messages only appear under "Show details".
- Speaks seven languages, starts in the language of Windows, and AetherRS keeps the one you choose.
- Removing AetherRS has a page of its own that asks first.
- Works with the keyboard alone, and stands still when animations are switched off in Windows.

### New look of AetherRS Settings
- The same sky as in the installer: Home greets you with the flying kite and says how AetherRS is doing. The light theme has a morning sky.
- A small desktop on Appearance, Taskbar, Notch and Widgets shows every change at once, with your own wallpaper.
- Calmer: line icons, soft cards, no title bar, and pictures for the three ways AetherRS can run. Every setting is where it was.
- The sky moves only while you use Home, and rests on battery saver and when animations are off.
- The switch for the Spotify launcher is gone.
- Smooth on every screen: the graphics card draws the window, in step with 60, 120 or more pictures a second. Before, scrolling reached about 20 to 40.
- Messages rise from the bottom with a sign that is drawn, choices and pages glide, and the scrollbar can be dragged.
- The state of AetherRS at the lower left shows its memory and leads to Home.

### Added
- Opening a program is visible from the first click: the notch says that it is opening, more clicks on the same file are ignored, and a setup is followed until it was installed, cancelled, or failed.
- Notch: downloads of any browser and of Steam, with speed, percentage and time left, and buttons to open the finished file or its folder. Other programs that show progress on their taskbar button appear there too.
- Seven languages: English, Bahasa Indonesia, Deutsch, Español, Português (Brasil), Русский and 简体中文. Choose one in Settings › Appearance › Language. A language is one text file in the `lang` folder; texts without a translation stay in English.
- Snipping Tool: copy text out of a picture. The Text button (Ctrl+T) marks the words; drag to select, then copy. It uses the recognizer that comes with Windows, and nothing leaves the PC.
- Search of the whole PC from an index: a search only reads folders that changed since the last one. Used by Fast File Search and by AI agents (`search.find`).
- Weather and world clocks: search for any city (about 32,000 places, on your PC), or choose Automatic to follow where the PC is.
- Sound Recorder: natural sound instead of the telephone sound Windows makes for calls, the PC's own sound, or both mixed for karaoke. Click the microphone below the list to choose.
- AI agents can read the text in a picture, a window or the screen (`snip.text`). You are told when they read a window or the screen.

### Changed
- The taskbar no longer wakes up again and again while a web player flips between playing and paused.
- Settings search also finds settings by their name in the chosen language.

### Fixed
- Two screens: a full-screen video or game on the other screen no longer hides the taskbar and the notch.
- Snipping Tool: the picture no longer flashes while you draw on it.
- Clicking an app, File Explorer or Settings in the taskbar no longer makes it freeze for a moment while Windows starts the program.
- A few labels were still in Indonesian (battery panel, network messages, snap menu).

### Other apps work as they do with Explorer
- **Settings, Microsoft Store and Windows Security open from everywhere.** When another program opened one of them (a browser, an installer, a Windows Update notification), it hung for 45 seconds and then failed. AetherRS now notices the waiting app and starts what it needs.
- Apps start again after their update. Installers ask the desktop to start the app without administrator rights; AetherRS now answers.
- Progress on taskbar buttons: downloads, copies and installations show a bar on their icon, red when something failed, yellow when paused. Badges (unread messages) show too.
- Apps that hide their taskbar button stay hidden.
- Messages from tray icons show as notifications, and a click goes back to the app.
- Apps that ask Windows whether notifications are welcome get a real answer. Before, they were told something that doesn't exist, and many stayed silent. AetherRS' own notification sound was silent for the same reason.

### Sound Recorder
- New app, laid out like the one in Windows 11: record the microphone, pause, play with a picture of the sound, change the speed, rename and delete. Recordings are M4A files in `Documents\Sound Recordings`, the folder of the Windows app, so older recordings show too.
- Closing the window, or shutting down the PC, completes a running recording. When the microphone is unplugged, everything until then is kept.

### Updates
- New page in Settings: **Updates**. It looks for Windows updates and for newer versions of your apps, and installs them with progress. Windows asks for permission before Windows updates are installed.
- Start and Win+X offer "Update and restart" and "Update and shut down" while an update waits for a restart.
- Once a day AetherRS says which apps have an update. Turn it off with "Tell me about app updates".

## [0.5.0] - 2026-12-23

### Copying files
- Copying a folder into itself is also noticed when the destination is a new folder reached through a link or a short name (`NAME~1`). Before, that copy did not end.

### Text boxes
- Every text box now knows the usual shortcuts: Ctrl+A, Ctrl+Backspace and Ctrl+Delete for a whole word, Ctrl+Left/Right, Shift with the arrows to select, Ctrl+C/X/V, Ctrl+Z/Y. This covers the ones AetherRS draws itself (Start, Settings, Open With, emoji panel, quick note, Calculator's formulas, Quick Settings) and Windows' own, including the one for renaming a file. Passwords and PINs are never copied.

### Notepad
- **All new**, grown out of the author's own editor Quillpad: Markdown with a live preview, 28 color themes, a command palette (Ctrl+K), a quick switcher for recent files (Ctrl+P), focus mode, line numbers, export to HTML, and a comparison with the saved file (Ctrl+D). By default it looks like the rest of AetherRS, light or dark.
- Letters show as they are typed. In the old Notepad they could stay invisible until the window was drawn again.
- Notes and unsaved changes are kept without asking and come back at the next start. A file itself changes only when you save it; "Save files while typing" in Notepad's settings changes that.
- Everything careful stays: encodings (UTF-8, UTF-16, ANSI) and line endings are kept, files are saved through a temporary file, and Match case, Whole word, Go to line (Ctrl+G), time and date (F5) and the actions for AI agents work as before.

### Snipping Tool
- A new screenshot showed up as an empty window when the folder is synced, because OneDrive still had the file open. The Snipping Tool, Photos and Paint now read pictures that are in use, and say so when a picture can't be opened.

### File Explorer
- **Search inside files** finds words in Word, Excel, PowerPoint and OpenDocument files, e-books, Markdown, code, JSON and logs, also without the Windows Search service. Files that are only in the cloud are not downloaded; the status bar says how many were left out.
- **This PC** has its own page: cards with the free space of every drive, red when a drive is nearly full. Details, List and the icon views still show the Windows list.
- **Choosing a file for an app**: the window shows the types the app accepts even when Windows hides file name extensions, with "Show every file" to turn that off.

### Widgets
- Three more, 38 in total: **News** (ANTARA, CNN Indonesia, BBC, Al Jazeera), **Markets** (Indonesian and world stocks, currencies in rupiah, crypto; from Yahoo Finance) and **Sports** (football leagues and NBA; from ESPN). Each is off, and connects to nothing, until you choose a source in Settings › Widgets.

### Also
- [docs/RECOVERY.md](docs/RECOVERY.md): every way back to Windows, for when AetherRS doesn't start.
- boot.log gets one line per hour with the memory and processor use of the taskbar.
- The last Indonesian messages are in English, among them the questions before uninstalling an app and after removing a USB drive.
- Shapes are drawn with less work in all apps.
- The installer now includes `aether.exe`, the program AI agents use.

### Copying and moving files
- A file that is in use no longer ends as a red line: the window names the program that has it open and offers Try again, Skip, or Skip all problems. A file held for a moment (virus scan, indexing) is retried by itself.
- Whatever was not transferred is listed at the end with the reason, and can be tried again or copied as a list. Items that vanished and folders that cannot be read are listed too; they used to be left out silently.
- Closing the window during a transfer lets it remove its unfinished file first.

### Save and folder windows of other apps
- AetherRS File Explorer now also stands in for "Save as" and "choose a folder", with a name box and the app's own file types. Windows still asks before replacing a file. Dialogs with extra options from the app stay with Windows.

### Fewer short freezes
- Files, apps and links start on a worker thread, so a sleeping disk or a slow scan no longer holds the taskbar.
- File Explorer's sidebar reads folders and drives in the background when they don't answer at once.
- The desktop keeps the icons of unchanged files instead of reading all of them again, and the taskbar remembers the icons of apps it has seen.
- Anything that still blocks for a quarter second is noted in boot.log ("stall").

### Less work in the background
- New notifications are found with a tiny query. Before, reading the list changed Windows' database, which triggered the next read a few seconds later, all day long. New notifications also show sooner.
- The app list for Start is read again when something is installed or Start opens, not every minute.
- Memory is given back after a panel closes, including Windows' own heap caches, in the taskbar and the apps.
- File Explorer loads its sidebar and the folder at the same time, so its window shows sooner.
- Volume Mixer redraws only when a volume changes.

### Widgets
- 27 new desktop widgets, 35 in total: analog and world clocks, focus timer, today, this week, up next, year progress, CPU, memory, GPU, network, storage, battery ring, this PC, to do, sticky note, folders, recent files, Recycle Bin, notifications, mini player, photos, sound, quick controls, weather, moon phase and a daily thought.
- New gallery with sections, scrolling and a picture of every widget as it will look. Adding one finds free space, leaves the others where they are, and says so when there is no room.
- Weather is off until you pick a city in Settings. Then only that city's position goes to Open-Meteo.
- To Do is a plain text file (`todo.txt`); a click ticks a task off.
- Small, medium and large sizes, a common look for the older widgets, and a photo folder you choose in Settings.

### Alt+Tab
- Five styles in Settings, Taskbar: previews, app icons (one per app), a reel on the left, a carousel and a list. Transitions: fade, slide, zoom or none. The mouse wheel moves through the windows.
- Settings shows the styles as small pictures, and the switcher fades out when it closes.

### Taskbar
- Segmented: the strip and line across the whole screen behind maximized windows are gone, and the bar is slightly larger.
- The pop-up over the volume icon follows the volume while you scroll, and is dark in the dark theme. Battery and network pop-ups update too.

### Paint and Photos
- **Fixed: JPG files saved by Paint, and JPG photos saved after turning them in Photos, had scrambled colors.**
- Photos turns the original at full size instead of the reduced copy on screen, keeps the date, place, camera details and color profile, and leaves the old file alone when anything fails. Turning a photo back upright is saved too.
- Photos crops from the original at full size and never overwrites an earlier crop.
- Paint opens very large pictures (up to 100 million pixels), honors the photo's orientation, has a JPEG quality menu, and says when a picture can't be opened or saved.
- Paint asks about unsaved changes before New, Open and dropping a file, and Undo no longer reaches back into the previous picture.

### Notepad and Media Player
- Notepad: Match case, Whole word and Wrap around in Find and Replace.
- Media Player: choose the audio track of a video.

### Clock, Calculator, Task Manager, Snipping Tool and Search
- Calculator: the graphing keypad has all digits and the decimal point; 3, 4, 5, 6 and "." were missing.
- Clock: timers, alarms and laps scroll with the mouse wheel. Items below the window's edge could not be reached. Buttons no longer overlap in a small window, and alarms are saved safely.
- Snipping Tool and Paint: the toolbar fits narrow windows instead of drawing colors over Undo, Copy and Save.
- Task Manager: names get the room that an empty Status column took.
- Hint text in search boxes is readable in the dark theme.

### Start and notifications
- Start forgives typing mistakes and puts the apps you open most first.
- Notifications show the icon of the app that sent them.

### Wallpaper Engine next to Windows Explorer
- When AetherRS hands the desktop back to Explorer and Windows' own picture stays, the wallpaper app is asked to attach again (up to four times in the first minute), and Windows' picture is moved below the live wallpaper when it covers it.
- Taskbar, notch and widgets notice the live wallpaper in side-by-side mode instead of using colors of the Windows picture.

### AI agents and other programs
- Folders that other programs open now show in AetherRS File Explorer: `explorer <folder>`, `explorer /select`, `start .`, "Show in folder" and similar, with the file selected. The Explorer process Windows starts for this is ended again. Settings > File Explorer > **Open folders from other apps**.
- New `aether` command: open and reveal folders and files, read which files are selected, manage windows and tabs, start apps, change settings, move files to the Recycle Bin, and show status in the notch. `aether help` lists everything.
- Every app can be used without its window: `aether do` lists 45 actions, such as reading unsaved Notepad text, calculating, timers, volume per app, picture conversion, processes, drives, calendar and notes.
- MCP tool server for Claude Code, Codex and Antigravity: `aether connect`. Seven tools cover everything, for about 1,200 tokens per session. See docs/AI-AGENTS.md.
- Fast File Search: searching one folder no longer replaces the index of the usual folders, and folders moved to OneDrive are indexed.

### Notch
- It only opens from the very top edge: the pointer must touch the first row of pixels in the middle and rest there for half a second. Passing by, clicking a browser tab or dragging a tab no longer opens it. Settings > Notch > **Open from the top edge** has Quick, Normal, Slow and Never.
- Music no longer opens the notch by itself unless **Show media by itself** is on.
- New look: media in the colour of its cover, a clock with the date and next event when nothing plays, names on the open tab, bigger Focus and Timer views, and clearer system bars that turn amber and red under load.
- The note field shows on Home and Notes only, so the other tabs have more room. Typing still starts a note anywhere.

### Settings
- Wi-Fi, Bluetooth and Sound are switches that show whether they are on. They were buttons without a state.
- Screen size, refresh rate, scaling and battery level are shown in place instead of behind a button.

### Stability
- Task View no longer crashes when a window sits at the right or bottom edge, or on a monitor further right or down.
- A frozen app can no longer freeze the taskbar, the switcher or the menus when it is clicked, switched to or right-clicked.
- File Explorer keeps working while a document preview loads, and no longer asks a disconnected network drive three times a second.
- Closing the last tab saves the tabs and the window position.
- "Compress to ZIP" and "Extract" never overwrite existing files, and run in the background.
- Undo never touches files that were there before a copy, and asks before deleting for good where there is no Recycle Bin.
- A move never deletes items that could not be copied.
- File tags survive a failed read and a crash while saving.
- Paint asks about unsaved changes when closing and keeps the old file when saving fails.
- Task Manager asks before ending any Windows process in a multiple selection.
- Notification history survives a restart. Start: arrow keys move through pinned and recent items.

### File Explorer: search, sidebar and previews
- Search in subfolders really works (Enter): results come from Windows' own search folders, also with indexing turned off. The magnifier opens filters for type, date and size, and searching inside files.
- Sidebar: right-click menu, drag and drop onto folders, drives, tags, tabs and breadcrumbs (hover to open), keyboard use (F6, arrows, Enter), and the folders pinned to Quick access. Opened branches stay open after a refresh.
- PDF and Office previews are visible. They loaded before, but were hidden right away.
- Details load in the background, so moving through large photos no longer stalls. Photos, music, videos and documents show their own facts. Files that are only in the cloud are not downloaded for a preview.
- The window opens where it was closed. Map and disconnect network drives from the "..." menu. Middle-click a breadcrumb to open it in a new tab.
- Fixed: "Open file location" did not select the file in large folders.
- Removed the Open, Copy path and Properties buttons from the details pane.

### Safety of your files
- Copying or moving a folder into itself is refused. A move into a subfolder could delete the files before.
- A cancelled or failed copy no longer leaves a half-written file, and links inside a moved folder are not followed.
- Notepad saves through a temporary file and keeps attributes, permissions and line endings. It asks about unsaved tabs when Windows shuts down, and reads UTF-16 BE and ANSI files correctly.
- Disk Cleanup never follows a link out of a cache folder and never touches personal folders.

### Apps
- Calculator: percent, repeated equals, division by zero and overflow behave like Windows.
- Clock: a daily alarm could be skipped a month later; alarms and timers survive sleep and daylight saving changes.
- Camera: released while minimized, and a clear message with a button when Windows privacy settings block it.
- Settings: search understands other words, such as "dark mode" or "startup". Two defaults now match what the shell uses.
- Quick Settings shows all rows when the screen has room. The notch shortens long labels instead of overlapping.
- Snapping: closing a window no longer raises windows on another monitor.

### File Explorer redesign
- New look: the file list sits on a rounded card, tabs are floating pills, and the hard grey frame and divider lines are gone. Every corner is anti-aliased, in light and dark.
- Sidebar: the same colored icons as the file list, tags as colored dots, sections, and drive usage with readable text. This PC and Network are highlighted when open.
- Details pane: larger name, Open / Copy path / Properties buttons, tag chips, facts grouped in one block, and information about the open folder when nothing is selected. Image previews are no longer jagged. Dates follow the Windows format.
- Narrow windows: Sort, View and Details shrink to icons instead of overlapping.
- Split view: each side is its own card, and the active one has an accent outline.
- Search hint is readable, and the icon size slider uses the accent color (red and blue were swapped).
- Fixed: a white strip or misplaced panes when the window was resized while busy.
- Fixed: tabs that kept the name "New tab" after their folder loaded.
- Fixed: column headers showing in icon and tile views.

### Added
- **Tags as virtual folders**: opening a tag shows its files in a real folder view (`Tags › <tag>` breadcrumb; sort, group, preview, Open, Open file location), backed by shortcuts in `%LOCALAPPDATA%\AetherRS\Tags`. Deleting a shortcut there removes the tag. The sidebar `Tags` header opens an overview of every tag. (The old `FillFromObject` view returned `E_FAIL` on this host.)
- **Cloud storage in the sidebar**: besides OneDrive, every provider Windows shows in its navigation pane (namespace folders pinned to the tree, such as pCloud, MEGA, Dropbox, Box, iCloud, and Google Drive mirror, plus Cloud Files sync roots), with native sync-status icons. Virtual drives (Google Drive `G:`, pCloud `P:`) stay under This PC.
- **Address bar opens files**: typing a file path (or a name relative to the current folder) opens it with its app instead of failing; folders and `.zip` archives still browse.
- **Recycle Bin in File Explorer**: inside the Recycle Bin the first toolbar button becomes **Restore** (Restore the selected items, Restore all items, Empty Recycle Bin, Recycle Bin properties); the same commands are at the top of the `...` menu, and right-click uses the native menu with Restore.
- **Open With redesign**: Windows 11 layout. Title "Select an app to open this .ext file", single-line app rows grouped as Current default / Suggested apps / More apps, link rows for "Choose an app on your PC" and "Browse apps in the Microsoft Store", right-aligned Always / Just once buttons, and a caption close button. Type to filter apps (the filter box appears only while typing).
- **AetherRS Settings redesign**: a Home dashboard (status, memory, shortcuts, and the three ways to run AetherRS as cards), new Widgets and Calendar pages split out of the taskbar page, colored navigation icons, one card per group with an icon on every row, real app icons, theme and taskbar-style previews, color swatches, dropdowns for long lists, and shorter plain-language text. Turning AetherRS off, restoring a backup, signing out, clearing history, and applying a widget layout ask for a second click. `--page=input` opens the merged Start & input page.
- **Capture overlay like Windows 11**: PrtScn and Win+Shift+S open a toolbar with Rectangle, Window (click the highlighted window), Full screen, Freeform (draw any shape; outside becomes transparent) and Record. The last mode is remembered. Win+PrtScn still saves the full screen straight away.
- **Screen recording**: the overlay's Record button (or Win+Shift+R) records the chosen area to MP4 (H.264, 30 fps, mouse pointer included) in Videos\Screen Recordings. A bar above the area has Start with a 3-2-1 countdown, a timer, Stop and Discard; the bar and the red outline never appear in the video. System sound (on by default) and the microphone (off by default) can be switched on the bar and are remembered.
- **AetherRS File Explorer for uploads**: when an app shows the Windows "Open" dialog (uploads, attachments), File Explorer opens instead with an Open/Cancel bar. Enter, double-click, several files, and the app's file-type filter work; an app that takes one file says so. Nothing is loaded into other apps: the Windows dialog stays hidden and receives the choice, and it reappears if anything goes wrong. Switch: Settings › File Explorer › Use when choosing files.
- **Animations everywhere**: snapped and tiled windows glide into place, the clipboard, emoji, capture, and recording popups fade in, Settings dropdowns unfold, and AetherRS apps open with Windows' own animation over an already painted window.
- **Snipping Tool toolbar**: icons for every tool with their names in the status bar, a dot that shows the line width, and a clearer start screen.
- **More Windows shortcuts**: Win+U (accessibility), Win+Plus (Magnifier), and Win+0 (tenth taskbar app).
- **Screenshot folder setting**: AetherRS Settings › Apps › Screenshots can choose the folder PrtScn, Win+PrtScn, Alt+PrtScn and Win+Shift+S save to (`[capture] folder`), open it, or go back to the Windows Screenshots folder. Picking a folder Windows Security won't let AetherRS write to is refused with an explanation. The Snipping Tool's Save dialog starts in the same folder.

### Fixed
- **Notepad crashed when its window was resized**, losing unsaved text. A message that arrives while the app is busy now gets default handling; the same guard protects System Tools, Calculator, Disk Cleanup, Clock, the copy window, Fast File Search, Setup, Snipping Tool, and Volume Mixer.
- **Volume Mixer** listed real apps as "System Sounds" with a generic icon. It now shows each app's name and icon.
- **Animation preset in apps**: File Explorer and the other AetherRS apps ignored the Quality / Fast / Off setting.
- **Animations "Off"** now also applies to the desktop menu fade, taskbar hover, and scrolling in Start's app list.
- **Idle CPU**: the shell opened every visible window's process twice a second to look for stuck Windows dialogs; it now does so every 3 seconds, and still checks new windows right away.
- **Open With started old copies**: when another AetherRS folder had taken over the Photos, Media Player, or Notepad handlers, they were never corrected. The shell now verifies them at startup and repairs them.
- **Diagonal lines** in app icons were drawn as solid blocks.
- **Layout**: Calculator keys scale with the window, Task Manager's name column uses the free width, and the Clock's Focus label is centered.
- **Settings "Reset this page"** skipped sliders (opacity), so those pages never went back to default.
- **Power mode** shows the active plan even when it is a custom one, and High performance is found by name when the PC uses a different plan ID.
- **Missing icons** in Calculator (Programmer, Temperature, Speed, Mass, Data) and Paint (Flip) that showed as empty boxes.
- **Blurry screenshot preview**: the Snipping Tool editor enlarged images up to 150% on scaled displays and resized them without smoothing. It now shows them at most 1:1 and shrinks them smoothly. Saved files were always full resolution.
- **Flashing while dragging a capture area**: the overlay painted the dimmed and bright layers straight to the screen. It now composes each update off-screen and copies it in one step.
- **Screenshots only went to the clipboard**: Windows Security's Controlled folder access blocks writes to Pictures/OneDrive, so saving failed and only the clipboard copy remained. A blocked save now lands in `%LOCALAPPDATA%\AetherRS\Screenshots` instead, and the notch says where the file went.
- **Details pane / sidebar resize**: dragging a splitter now paints the frame and every child synchronously, so the uncovered strip no longer flashes black or white.
- **Desktop context menu** closes on Alt+Tab, other Alt combinations, system cancel, or when another window takes the foreground.
- **Task Manager search box**: selection highlight and caret no longer draw as an opaque black block on Mica (the edit has its own opaque layered surface).
- **Settings maximized**: content cards stretch with the window like Windows 11 Settings instead of a centered 980 DIP column.
- **Open With "Just once" / "Always"**: the app is launched after the dialog state is released (a re-entrant repaint during launch could break the click); a failed launch now says so and keeps the dialog open instead of closing silently.
- **Open With couldn't be closed**: Windows can start its Open With helper more than once for a single request, and each launch stacked another AetherRS dialog on top, so closing one revealed the next. Only one file-less dialog now opens at a time, and it takes the foreground so Esc and Alt+F4 reach it.
- **Open With "Choose an app on your PC"**: the chosen program now joins the list, selected, and waits for Always / Just once, like Windows. Before, it launched straight away, even when no file was known.
- **Open With without a file**: when Windows doesn't say which file to open, the dialog offers "Choose the file to open" (starting in Downloads) and then lists the apps for it, instead of a dead end.
- **Open With "Always" for Store apps** (Photos, Media Player, etc.): packaged apps without an `.exe` are now remembered by name and re-resolved on open, so the choice sticks.
- **Browse Microsoft Store** with no known file type opens the Store home instead of an empty association search.
- **Smooth app opening**: every AetherRS app (Explorer, Settings, Task Manager, Photos, Media Player, Calculator, Notepad, Paint, Clock, Camera, Snipping, Search, Cleanup, Admin, Volume Mixer) now paints its first frame while cloaked and appears in one step at its final size, with no blank/white client or resize jump.
- **File Explorer keyboard**: Backspace while renaming a file now deletes text instead of going Back (every text box in the window is respected); `Ctrl+Z` is wired explicitly to undo the last file operation.
- **Undo for pastes**: transfers done by `aethercopy` write a small undo journal (`%LOCALAPPDATA%\AetherRS\copy-undo.txt`); `Ctrl+Z` in Explorer reverts the newest one (copies go to the Recycle Bin, moves are moved back) when it is newer than any shell operation.
- **Copy/move conflicts**: `aethercopy` no longer overwrites same-name items silently; it asks once (Replace / Keep both as `name (2)` / Skip). Empty folders are now copied too.
- **F4 terminal**: defaults to PowerShell 7, then Windows PowerShell, then CMD; Nushell only when set with `[files] terminal=nu`.
- **Explorer context menu crispness**: the modern menu is now an opaque, pixel-exact surface like the desktop menu (no acrylic bleeding through), and folder-dropdown menu icons are premultiplied so they have no dark halos or black boxes.

## [0.4.2] - 2026-12-08

### Added
- **Compact Centered 3-Island Segmented Taskbar**: refined compact floating pill geometry with balanced spacing across Start/Apps, Center Dock, and System Tray islands.
- **File Explorer (`aetherfiles`) Power Features**:
  - **File Tags**: color tags stored in `%LOCALAPPDATA%\AetherRS\file-tags.ini`, sidebar `Tags` tree section, right-click `Add / Remove tag...`, and direct in-Explorer file opening via `IExplorerBrowser::FillFromObject`.
  - **Quick Look (`Space`)**: instant rounded Mica preview popup for selected files (`Enter` to open, `Space`/`Esc` to dismiss).
  - **Native ZIP Compress / Extract**: right-click `Compress to ZIP` and `Extract here` via native `tar.exe` without flashing console windows.
  - **Glassmorphism / Mica / Solid Surface + 20–100% Opacity**: customizable Explorer backdrop and transparency in Settings.
  - **Tab Session Restore**: automatically restores open Explorer tabs across restarts when launched without explicit folder arguments.
- **Universal 0–100% Opacity Sliders & 1-Click Backup/Restore (`aethersettings`)**:
  - Smooth draggable sliders (`0–100%`) for Taskbar Opacity, Notch Opacity, and File Explorer Opacity (`20–100%`).
  - Export/Import portable backup (`Desktop\AetherRS-Backup.aether`) covering `settings.ini`, `widgets.ini`, `file-tags.ini`, `start-links.ini`, and `files-session.txt`.
- **Flexible Pomodoro Timer (`aetherclock`)**: unrestricted 1–999 min Focus & Rest durations, quick presets (`25/5`, `50/10`, `90/20`), phase switcher, and automatic Focus ↔ Rest transitions.
- **Screen & Image Color Picker (`aethersnip`)**: `Pick` toolbar tool and `C` hotkey to sample pixels and copy `#RRGGBB` directly to clipboard.
- **Built-in GitHub Releases Updater & Auto-Update (`aethersettings` + `aethershell`)**:
  - Added `[shell] autoupdate` toggle (*Automatic updates*) that checks GitHub Releases natively via WinHTTP on startup (at most once per 12h), downloads `AetherRS-Setup.exe` via Win32 `URLDownloadToFileW`, notifies Aether Island, and applies updates seamlessly.
  - Upgraded *Check & install updates* in Settings to download and launch the latest installer directly.
- **Redesigned Modern Fluent Installer (`aethersetup.exe`)**:
  - Widened 720×624 DIP centered Glassmorphism wizard with dynamic non-overlapping version badge, full-width 2-row package/path card, interactive 2×2 Fluent module cards, pill toggles, and real-time animated threaded progress bars for both **Install** and **Uninstall**.
- **File Explorer (`aetherfiles`) Command Bar & Modern Animated Dropdowns**:
  - Moved **`Details`** toggle button to the far right of the top command bar with active accent indicator (matching Windows 11 File Explorer).
  - Replaced legacy Win32 popup menus for **`New v`**, **`Sort v`**, **`View v`**, **`Tags v`**, and **`...` More** with a unified dark/light rounded Win11 Fluent animated popup (`popup.rs`) featuring smooth slide+fade animation, Fluent icons, and checkmarks.
  - Made the **`View`** toolbar icon dynamically change to reflect the active folder view mode (Icons, List, Details, Tiles, Content).
  - Added optional right-aligned **`Tags v`** dropdown pill on the top toolbar (synced 100% with sidebar Tags; toggleable from Settings or Explorer menus).
- **English Localization & Filename Standardization**:
  - Translated remaining Indonesian UI strings in the Wi-Fi Quick Settings flyout (`src/shell/flyout.rs`) to English and renamed Indonesian documentation files under `docs/port/` to English.
- **Comprehensive English Technical Overview**: added `docs/AETHERRS_OVERVIEW.md` covering architecture, safety guarantees, all 12 Settings pages, modules, benchmarks, and trade-offs.

### Fixed & Optimized
- **Taskbar Maximized Window Restore**: clicking a maximized app in the taskbar minimizes it and clicking again reliably restores it maximized (`SW_SHOWMAXIMIZED` via `GetWindowPlacement` / `WPF_RESTORETOMAXIMIZED`).
- **Silky-Smooth Scrolling & Frame Pacing (`aether-core::Canvas`, `aethersettings`, `aetherfiles`, `aethertaskmgr`)**:
  - Added `Canvas::fill_clear`, integer span blending for translucent rounded rects, hollow `stroke` interior skipping, and tight-bound integer Mica text compositing.
  - Added in-memory INI cache in `Store` and 750 ms TTL cache for live process/startup status in `aethersettings` (eliminating per-frame disk reads and `CreateToolhelp32Snapshot` stalls).
  - Added smooth kinetic wheel scrolling in `aetherfiles` sidebar and `aethertaskmgr` tables, plus immediate `UpdateWindow` frame presentation in `aethersettings`.
- **File Explorer Embedded Terminal (`F4`)**: synced ConPTY initial and live row height with actual panel dimensions and pinned output viewport (`t.view = 0`) so the prompt and typing line stay visible at the bottom.

## [0.4.1] - 2026-12-07

### Release Readiness, Installer & Efficiency
- **Modular Installer, Try-Out Sandbox & Clean Rollback (`aethersetup.exe`):**
  - Added per-module checkboxes (Aether Island & CLI, Desktop Widgets, File Explorer & Search, Native System Apps) alongside Core Shell.
  - Added zero-modification **Try-Out Mode** (`--tryout` / UI button) that launches from `%TEMP%\AetherRS-TryOut` without touching registry keys, Startup, or Start Menu shortcuts.
  - Added optional native **System Restore Point** creation via `srclient.dll!SRSetRestorePointW` (zero PowerShell/WMI) and expanded `--uninstall` rollback to clean `HKCU\Software\Classes\AetherRS.*` ProgIds and Try-Out files.
- **Native Check for Updates (`aethersettings.exe`):** Added WinHttp-based GitHub Releases version check (32 KB cap, 4s timeout, zero `curl.exe`/PowerShell) in Home & Updates settings.
- **Automated Release Pipeline:** Added `.github/workflows/release.yml` to run tests/clippy, build all 24 release binaries, pack `AetherRS-Setup.exe` + `SHA256SUMS.txt`, and publish GitHub Releases on `v*.*.*` tags.
- **Memory & Idle Efficiency:** Made Start file-search indexing lazy on-demand, added `start_trim_icons()` + `fs_icon_free_all()` + lower `MEMDC` release threshold on `T_TRIM`, and added `CHROME_CACHE` DIB cleanup on minimize/idle in `aetherfiles` (cutting idle `aethershell` Private RAM by ~37.5%).
- **Universal Open With, Start Search & Explorer Polish:**
  - Upgraded Explorer status-bar icon size slider to subpixel SDF anti-aliased 32-bit BGRA capsule + Fluent 2 concentric knob.
  - Fixed `.jpg` `"Photo Viewer"` routing, `GetFocusedItem()` double-click fallback in `aetherfiles`, and universal `OpenWith.exe -Embedding` interception in `aethershell`.
  - Fixed Windows 11 `Microsoft.AutoGenerated.{GUID}` Start Search routing for Task Manager, Event Viewer, Computer Management, Photos (`OneDrive.Photos`), Media Player, and File Explorer.

## [0.4.0] - 2026-12-07

### Highlights & Polish
- **Global Per-Monitor V2 DPI Crispness:** Embedded PerMonitorV2 DPI manifests across all binaries (`aetherfiles`, `aetherboot`, `aetherguard`, `aethergov`, `aetherisland`, `aetherwidgets`), eliminated ClearType RGB alpha-mask blur on translucent/Mica surfaces via dual `ANTIALIASED_QUALITY` / `CLEARTYPE_QUALITY` fonts in `aether-core::Canvas`, and replaced blurry `DrawIconEx` icon stretching with exact premultiplied 32bpp BGRA box-area/bilinear icon blitting.
- **Universal Native Open With:** Intercepted file activation directly in `aetherfiles` (`DirectUIHWND`/`SysListView32` double-click & Enter) and `aethershell` so double-clicking `.jpg` or any file never opens a broken Windows 11 `OpenWith.exe` dialog; upgraded icon loading (`SHIL_EXTRALARGE`/`SHIL_JUMBO`, `PrivateExtractIconsW`, high-DPI `.targetsize-48`/`.scale-200` UWP assets) and unified the missing-app / Browse Microsoft Store experience into the crisp Open With list UI.
- **File Explorer Context Menu, Details Pane & F4 Terminal:**
  - Upgraded Explorer right-click menu to match the Desktop menu's Fluent 2 sharpness, Acrylic/Mica translucency, subtle adaptive accent tint, duotone colored icons, and keyboard navigation.
  - Simplified the right-hand pane to two crisp modes — **Details** (with smart preview) and **Icon** — removed redundant `Open`/`Open with`/`Copy path` action buttons, added a header `×` close button with clean `Alt+P` toggle, and fixed black backgrounds around transparent icons/PNGs via premultiplied 32bpp alpha normalization.
  - Fixed F4 integrated terminal auto-scrolling on output/resize and mouse-wheel/precision-touchpad scrolling (even on hover without focus), plus an interactive scrollbar.
- **Native-Speed Copy/Move Dialog:** Added O(1) same-volume directory rename/move, removed blocking sync named-pipe IPC and `NO_BUFFERING`/`WRITE_THROUGH` throttling from the progress callback, added live dynamic speed readout (`B/s`–`GB/s`) + auto-scaling 60-sample speed graph, and enabled clean auto-close on completion.
- **Windows 11 Snap Layouts Bar & Snap Groups:** Added a drag-to-top 6-layout **Snap Layouts Bar** with live translucent zone previews, updated Alt+Tab to display both individual window cards and Snap Group cards side-by-side, and fixed Snap Group z-order restoration so closing one snapped window never hides or buries its surviving sibling.
- **Interactive Scrollable Notifications & NectarLink Integration:** Upgraded both Aether Island Notch and the Taskbar Notification Center with scrollable clipped lists, single-click expand (widening the panel/Notch with full wrapped message body and inline `Open`, `Copy`, and `Delete` actions), double-click to open directly, clickable `App · Source ↗` attribution pills, and live NectarLink sync (Windows toasts + `%LOCALAPPDATA%\Nectarlink\notification-history.json` watcher with phone app attribution and one-click focus/tray launch).
- **Task View Live Desktop Previews & Transitions:** Added live per-desktop wallpaper previews (including live Wallpaper Engine feeds) overlaid with proportional scaled mini-window previews and real app icons for every virtual desktop, plus high-refresh animated enter, exit, and horizontal desktop-switch transitions honoring the active animation preset.
- **Wallpaper Engine, Desktop Edit Mode & Start Logo:**
  - Persisted and restored static wallpapers (with `TranscodedWallpaper` and default Windows fallback) so disabling Wallpaper Engine never leaves a black desktop; locked Wallpaper Engine `WorkerW` layers strictly beneath Desktop Widgets with automatic Z-order self-healing and frosted translucent widget glass when live wallpaper is active.
  - Renamed Desktop right-click `"Widgets"` to `"Edit"` and upgraded the floating `"Edit desktop"` bar with a vibrant interactive `"✓ Done"` button.
  - Updated the Taskbar Start button to a crisp pixel-aligned Windows 11 4-pane blue gradient Start logo.

## [0.3.0] - 2026-12-02

### Security, Safety & Hardening
- **Zero PowerShell / `.NET` Modal Prompts:** Replaced all `Microsoft.VisualBasic.Interaction::InputBox` PowerShell spawns in `aetheradmin`, `aethernotepad`, and `aetherpaint` with a shared, zero-dependency pure Win32 modal prompt (`app_frame::prompt_text`).
- **Zero `curl.exe` Spawns:** Migrated both Calendar Sync (`cal_sync.rs`) and Synced Lyrics (`lyrics.rs`) from external `curl.exe` processes to native Windows **WinHttp** with strict response size caps and timeouts.
- **Native COM Start Menu Shortcuts:** Replaced `powershell.exe` `WScript.Shell` shortcut creation in `aethersetup.exe` with native COM `IShellLinkW` + `IPersistFile`.
- **Hardened Named Pipes (`\\.\pipe\aether-widgets` & `\\.\pipe\aether-island`):** Enforced `PIPE_REJECT_REMOTE_CLIENTS`, explicit current-user-SID-only DACL (`CurrentUserPipeSec`), and strict URI allowlist (`is_safe_action_uri`) on all external `deep_link` / `action_id` targets.
- **JSON DoS Protection:** Added hard line-size limits (32 KB), recursion depth limits (`MAX_JSON_DEPTH = 16`), and node count limits (`MAX_WIDGET_NODES = 24`) in `aether-widget-sdk` and `island_host`.
- **Memory & Concurrency Safety:**
  - Eliminated `&'static mut FmWin` aliasing UB in `aetherfiles` (`Rc<RefCell<FmWin>>` + deferred reentrant COM callbacks).
  - Fixed `w12_lazy!` cross-thread data race using `AtomicPtr` + `Mutex`.
  - Added RAII `MenuHookGuard` for `WH_MOUSE_LL` in `core_c3.rs`.
  - Eliminated 100% of 32-bit `GetTickCount()` wrap-around hazards in favor of `GetTickCount64()`.
  - Replaced manual `PropVariantRaw`, D2D vtable slot calls, and hand-rolled `mod iph` structs in `core_c1.rs` with official `windows 0.61` APIs (`IPropertyStore::GetValue`, `ID2D1DCRenderTarget`, `IpHelper` / `WinSock` / `Ndis`).
  - Installed local-only, zero-telemetry panic crash hooks (`%LOCALAPPDATA%\AetherRS\logs\crash.log`) across all 23 `src/bin/` binaries.
- **Bug Fixes:**
  - Fixed `aetherfiles.exe` view switching & icon sizing: `Details`, `Content`, `Tiles`, `List`, `Small icons` (`FVM_SMALLICON` 16 px), `Medium icons` (48 px logical), `Large icons` (96 px), `Extra large icons` (256 px) without DPI double-scaling, synchronized zoom slider (`Small` through `Extra large`), and live wallpaper-adaptive accent colors matching the taskbar.
  - Upgraded Desktop right-click context menu to Windows 11 immersive dark/light rounded style with crisp 32-bit Fluent icons, `Sort by` (Name, Size, Item type, Date modified), `Open in Terminal`, `Edit desktop widgets`, `Personalize`, and `Show more options`.
  - Made the Start menu right-hand card customizable (`[start] side_card`): defaults to an extensible **Quick access** shortcuts card (`start-links.ini` + interactive `+ Add shortcut` / `×` remove buttons) with NectarLink Phone companion and Hidden mode available as opt-in settings.
  - Added **Desktop Widgets Edit Mode**: widgets stay locked against accidental drag/resize by default; entering `Edit desktop widgets` (from Desktop right-click, Widget right-click, or Settings) displays an adaptive accent outline, resize grip, `×` hide badge, and floating `Editing desktop widgets · [Auto-arrange] [Snap] [Done]` banner.
  - Fixed reversed virtual-key range (`VK_MEDIA_NEXT_TRACK..=VK_MEDIA_PLAY_PAUSE`) in `aethermedia` so hardware media keys dispatch transport commands properly.
  - Fixed PID-bound lease cleanup in `island_host.rs` so transient CLI notifications (`aether-island-ctl push --ttl=...`) persist for their full TTL after the CLI exits while persistent activities still auto-purge on producer crash.
  - Fixed IPC v2 `"actions":[...]` JSON array parsing in `island_host.rs`.
  - Fixed `AetherRS-Setup.exe` payload manifest to bundle all 24 binaries (including `aetherguard.exe`, `aethergov.exe`, `aether-island-ctl.exe`, `aetherisland.exe`, and `aetherwidgets.exe`).
  - Fixed `GlobalFree` clipboard error paths, `ensure_mem` ordering, graceful `WM_CLOSE` shutdown for Notepad/Paint, and Task Manager disk label formatting.

### Performance & Graphics
- **Rasterizer Acceleration (`canvas.rs`):** Static `GAMMA_LUT` (no per-pixel `.powf(0.85)`), fixed-point integer `blend()`, cached quarter-corner alpha masks in `rrect()`, thread-local `Font` caching, and `Canvas::with_cached` + `release_cached_and_trim()` across 7 native apps (`admin`, `calc`, `camera`, `cleanup`, `clock`, `copy_dlg`, `fastsearch`).
- **Cached Explorer Chrome & Direct2D Clipboard History:** Cached per-window `HFONT`s + top-bar DIB + status bitmap in `src/files/chrome.rs` (zero per-frame GDI allocations in steady state) and migrated `src/shell/cliphist_ui.rs` from GDI to Direct2D/DirectWrite + adaptive Mica.
- **Near-0% Idle CPU:** Adaptive timer intervals in `aetherclock` (50 ms stopwatch / 1000 ms timer / minute-aligned idle), on-demand caret timer & snapshot-free `FindWindowW`/`OpenMutexW` live status in `aethersettings`, cached D2D gradient brushes (`SURF_BRUSHES`, `RIM_BRUSHES`) and `DC_BRUSH` zero-alloc painting in `aetherfiles`, plus `mtime`-gated INI reload and fullscreen detection (`SHQueryUserNotificationState`) in `aethergov`.

### Architecture, Ecosystem & Distribution
- **Standalone `aetherisland.exe` & `aetherwidgets.exe`:** New standalone executables that run Aether Island (IPC v2 + Privacy HUD + Media/Lyrics) or Desktop Widgets alongside stock Windows Explorer without replacing the taskbar (auto-deferring if `aethershell.exe` is already active).
- **Real Multi-Monitor Support (`src/shell/monitors.rs`):** `EnumDisplayMonitors` + `MONITORINFO.rcWork` monitor selection (`[shell] monitor`: `0`=primary, `-1`=cursor monitor, `1..N`=index) across Dock, AppBar, Aether Island, and standalone hosts.
- **Full `crates/aether-core` Extraction & Domain Splits:** Moved `sync`, `wide`, `crash`, `reg`, `log`, `fmt_bytes`, `IniStore`/`install_dir`, `app_frame`, and `canvas` into `crates/aether-core` (breaking inverted dependencies on `aether_settings` and `cleanup`), split `src/aether_settings/model/` (`schema`, `win_bg`, `proc_ctrl`, `sys_actions`) and 6 shell monoliths (`core_c1/`, `core_c2/`, `core_c3/`, `core_c3b/`, `notch/`, `widgets/`) into domain submodules, and added `mtime`-cached `windres` in `build.rs`.
- **Aether Island Privacy HUD & IPC v2 UI (`notch/` & `island_host.rs`):** Event-driven Camera (green dot) & Microphone (amber dot) indicators via `RegNotifyChangeKeyValue`, live external Activity cards with progress bar, dismiss button, validated `deep_link`, and clickable IPC v2 action buttons (`reply_pipe` callbacks).
- **2-Way Windows Personalization & Out-of-the-Box Sync:** Native Picture / Solid color / Slideshow / Fit mode sync with Windows Registry & `IDesktopWallpaper`, seeded cleanly from `AetherRS-Setup.exe` without overwriting existing user configs on upgrade.
- **Desktop Widgets & Core Apps:** 7 built-in widgets + `aether-widget-sdk` external pipe host; `aether-ical` `VTIMEZONE`/`EXDATE`/`BYDAY`/`STATUS:CANCELLED`; Notification Center ring buffer; password-manager-safe Clipboard History; native `CopyFileExW`/`MoveFileWithProgressW` in `aethercopy`; `ext:`/`size:`/`folder:` operators + persistent index in `aethersearch`.
- **CI, Crates & Packaging Readiness:** Added workspace `cargo clippy` (`correctness`/`suspicious`) CI gate, full `crates.io` metadata across all 6 reusable crates, and WinGet (`packaging/winget/AetherRS.Suite.yaml`) + Scoop (`packaging/scoop/aetherrs.json`) manifests with release SHA256.

## [0.2.0] - 2026-12-01

- Hardening milestone: P0 security, memory safety, hot-path RAM/CPU optimizations, `crates/aether-core`, `crates/aether-widget-sdk`, WinHttp calendar sync, and IPC v2 `island_host` backend.

## [0.1.0] - 2026-11-28

- Initial public modular monorepo release: 22 native Rust binaries, Direct2D/Mica shell, Aether Island (`aether-island-sdk` + `aether-island-ctl`), adaptive wallpaper accent (`aether-theme`), universal clock (`aether-tz`), iCal sync (`aether-ical`), and per-user `AetherRS-Setup.exe`.
