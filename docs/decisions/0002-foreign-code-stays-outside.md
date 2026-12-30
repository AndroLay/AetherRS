# 2. Code from others never runs in the desktop

**State:** accepted on 2026-12-30.

## The problem

A desktop that takes somebody else's code into its own process crashes with it, and gives it everything it can do itself.

## The decision

Code that isn't ours runs in another process, or not at all.

| What | How it is done |
| --- | --- |
| Add-ons | They send text through a named pipe, and AetherRS draws it |
| Packages from the Store | Data only: colours, pictures, arrangements. No programs and no scripts |
| Previews of documents | In `prevhost.exe`, which Windows starts for them. `aetherfiles` shows the result and gives up after 5 seconds |
| Menu entries of other programs | In a helper, `aetherfiles --menu-host`, for the desktop, for Start and for the windows of File Explorer |
| Pictures from a package | Decoded by Settings or the Store, never by the shell |

Two more rules for the pipes:

1. Who is speaking is asked from Windows, not read from the message.
2. A name shown for a program is a help for the user, not a wall. A program of the same Windows account can pretend to be
   another one, and we don't promise otherwise.

## What still breaks it

The program that shows a menu draws it from the texts and pictures the helper sends (`foreign_menu.rs`, `menu_link.rs`).
`catch_unwind` is no protection here: it stops a panic of our own Rust code, never a memory fault in somebody else's DLL.

Still inside `aethershell`:

- Dropping something on a desktop icon. Windows hands the drag over as an object of the process under the pointer, and the
  program that takes the file (a zip tool, for example) is loaded there.
- The *New* menu of the desktop, which is Windows' own.

Still inside `aetherfiles`:

- What Windows' own folder view loads: small signs on icons, extra columns, and folders that a program adds.
- Dropping files, the *New* menu, *Share*, and the menu of the Recycle Bin.

A fault there ends that File Explorer window's process, not the desktop.

`aetherboot` starts the shell again if one of them ends it.

## What was rejected

Plugins as DLLs or scripts inside the shell, drivers, and services with administrator rights.
