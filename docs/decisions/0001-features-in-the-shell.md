# 1. How the shell is divided into features

**State:** accepted on 2026-12-30, in the code since 0.8.0. Every part of the shell has its own place in `features/`, and the
message loop is in `shell/`. Not every feature is divided into `update`, `view`, and `effects` yet; `features/tray` is the example.

## The problem

AetherRS is divided well between programs, but not inside `aethershell`:

This is how it was before:

- About 900 global variables. `state.rs` alone held 247 of them, and any file could change any of them. (In 0.8.0 there are 521,
  and `scripts/check-layers.ps1` counts them.)
- Most crashes on record had one cause: a `RefCell` was still borrowed when Windows was called, Windows sent a message in the
  middle of that call, and the code that answered borrowed the same cell again.
- Names such as `core_c3` said nothing, so a newcomer couldn't find the part they want to improve.

## The decision

One process, divided into **features**: the tray, the dock, Start, Quick Settings, notifications, and so on.

```text
apps/aether-shell/src/
  shell/      the message loop, start and end, opening programs, what several features need
  features/
    tray/
      README.md   what it does, what it owns, what it may cost, how to try it
      state.rs    its data, private to this folder
      update.rs   message in, effects out; no call to Windows, so it can be tested without a desktop
      view.rs     drawing
      effects.rs  carries the effects out
```

Every message takes the same way:

```mermaid
flowchart LR
    M["Message<br/>from Windows"] --> U["update<br/>changes its own state"]
    U --> E["A list of effects"]
    E --> D["The state is<br/>let go"]
    D --> W["Windows is called"]
```

By then nothing is borrowed any more, so a message that arrives in the middle can't crash the shell.

Rules:

1. A feature changes only its own state. Others ask it through functions. What several features must hear about,
   such as new settings, `shell/` passes on to each of them, in an order that can be read there.
2. A feature that is switched off has no window, no timer, no thread, and no hook.
3. Moving the pointer and drawing a frame read the state directly. The list of effects is for things that happen, not for
   every frame.
4. An effect names what has to be drawn again, not "everything".
5. New code has this shape. Old code gets it when its feature is moved, one feature per commit, so that one can be taken back.

## What it costs

A short list per message, reused where messages come often. A feature is only accepted when the shell needs no more memory and
processor time than before ([decision 3](0003-budgets-are-gates.md)). If it does, the move is taken back.

## What was rejected

| Idea | Why not |
| --- | --- |
| Rewriting the shell | It knows hundreds of quirks of Windows that would be lost |
| One process per feature | Each one needs its own graphics and icon cache |
| A framework of actors or a message broker | More layers for a problem that a rule solves |
| A crate per feature | There are 30 packages already; a folder with private state gives the same protection |
| A limit of 300 lines per file | It scatters code that belongs together. The soft limit stays at 600 to 800 |
