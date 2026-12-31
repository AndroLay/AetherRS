# 6. The desktop is one process

**State:** accepted. Written down on 2027-01-01; it has been like that from the beginning.

## The problem

The taskbar, Start, the notch, and the widgets could each be a program. A crash in one would then not touch the others.

## The decision

What is always on the screen runs together in `aethershell`. What can be closed is a program of its own.

- The parts always need each other. They share the list of open programs, the icons, the colors, the picture behind the glass,
  and the settings.
- Each process has a price that is paid all day: its own graphics, its own icons, its own copy of the settings, and messages to
  keep all of it the same.
- Apps are different. They are only open while they are used, and then they give everything back.

The notch and the widgets are in a crate of their own (`aether-shell-rt`), so they can also run without the shell, as `aetherisland`
and `aetherwidgets`.

## What it costs

A crash of one part ends all of them for a moment. That is why

- code from others never runs in here ([decision 2](0002-foreign-code-stays-outside.md)),
- features keep their data to themselves ([decision 1](0001-features-in-the-shell.md)), and
- `aetherboot` starts the shell again. Your programs stay open.

## What was rejected

| Idea | Why not |
| --- | --- |
| One process for each part | More memory at rest, and more work to keep the parts the same |
| Everything in one program, with the apps | An open app would keep its memory in the desktop, and its crash would end the desktop |
