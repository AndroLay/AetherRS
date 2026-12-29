# 2. Code from others never runs in the desktop

**State:** accepted on 2026-12-30. One known exception remains, see below.

## The problem

A desktop that takes somebody else's code into its own process crashes with it, and gives it everything it can do itself.

## The decision

Code that isn't ours runs in another process, or not at all.

| What | How it is done |
| --- | --- |
| Add-ons | They send text through a named pipe, and AetherRS draws it |
| Packages from the Store | Data only: colours, pictures, arrangements. No programs and no scripts |
| File previews and menus of other programs | In `aetherfiles`, the only program built to survive a fault in them |
| Pictures from a package | Decoded by Settings or the Store, never by the shell |

Two more rules for the pipes:

1. Who is speaking is asked from Windows, not read from the message.
2. A name shown for a program is a help for the user, not a wall. A program of the same Windows account can pretend to be
   another one, and we don't promise otherwise.

## What still breaks it

The right-click menu of a desktop icon (`desk_icons.rs`) loads the menu entries of other programs into `aethershell`. It moves
into a small helper that starts for the menu and ends with it. Until then, a faulty menu extension can end the desktop;
`aetherboot` starts it again.

## What was rejected

Plugins as DLLs or scripts inside the shell, drivers, and services with administrator rights.
