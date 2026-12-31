# Contributing to AetherRS

Thank you for being here. AetherRS is a light desktop for Windows, written in Rust, and it is in **beta**: things still
change, and every report, translation, and idea helps.

## Without writing Rust

| You want to | Start here |
| --- | --- |
| Report something that doesn't work | [Bug report](https://github.com/AndroLay/AetherRS/issues/new/choose). The file `%LOCALAPPDATA%\AetherRS\boot.log` helps; look through it first, it can contain names of your windows and files |
| Translate | [docs/TRANSLATING.md](docs/TRANSLATING.md) |
| Make a theme | [docs/THEMES.md](docs/THEMES.md) |
| Show your own data on the desktop or in the notch | [docs/ADDONS.md](docs/ADDONS.md) |
| Suggest or ask something | [Discussions](https://github.com/AndroLay/AetherRS/discussions) |

Found a security problem? Please report it [privately](SECURITY.md), not as an issue.

## With Rust

You need Windows 10/11 (x64) and [Rust](https://rustup.rs) with its default `x86_64-pc-windows-msvc` toolchain, and the
Visual Studio Build Tools with the C++ tools and a Windows SDK. Releases are built with this toolchain. The build scripts
also know `x86_64-pc-windows-gnu` (with `windres` from [MSYS2](https://www.msys2.org)), but nobody checks that one anymore.

Because AetherRS uses a pure 3-Layer Cargo workspace (`crates/*` + 10 independent `apps/aether-*` clusters), you only
need to check or run the single cluster you are working on:

```powershell
git clone https://github.com/AndroLay/AetherRS
cd AetherRS

# Fast single-cluster iteration (seconds instead of building the whole desktop)
cargo check -p aether-store
cargo run -p aether-utilities --bin aethercalc
cargo run -p aether-studio --bin aethernotepad
cargo run -p aether-ui-demo

# Full workspace checks before opening a PR
cargo check --workspace --bins
cargo test --workspace
```

Where everything is: [docs/REPO_MAP.md](docs/REPO_MAP.md). Why it is built like that, and how to suggest something else:
[docs/decisions](docs/decisions/README.md).

**Architecture rules for contributors** (`scripts/check-layers.ps1` checks most of them):
- Keep `crates/aether-schema` 100% pure Rust (zero `windows` crate dependency).
- Never import across Layer 2 `apps/aether-*` clusters; lift shared primitives to the appropriate Layer 0/1 crate in `crates/`.
- Never add heavy external crates or WebView/Electron dependencies.
- Say in a `// SAFETY:` line why each new `unsafe` block is right: who owns the memory, and how long it is. What comes from
  another program or a file is read by the checked readers: `aether_core::copydata`, `clipboard`, and `pe_info`.
- Sort short lists with `sort_few_by` (`aether_core::few`): the standard library's sort adds 3 to 4 KB to the program for every type.

Apps can be started next to an installed AetherRS. Be careful with `aethershell` and `aetherboot`: they are the desktop
itself. Try changes to them in a virtual machine, and read [how to get Windows' desktop back](docs/RECOVERY.md) first.

New here? Look for [good first issues](https://github.com/AndroLay/AetherRS/labels/good%20first%20issue), and for the map
of the code in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). For something large, open an issue before you start, so
nobody works for nothing.

## What we look for

1. **Light.** No Electron, no web view, no large dependency. What is switched off costs nothing: no window, no timer.
2. **Quiet.** React to what Windows reports instead of asking again and again. Animations use
   `aether_core::anim::beat` or `on_frames`, never a timer of their own.
3. **The desktop never waits.** Nothing slow on the thread that draws: files, icons, and the network go to a thread.
   Short work uses `aether_core::background::aside`. Work that goes on keeps a `Background`, and dropping that ends the thread.
4. **Everybody can use it.** Light and dark, any scaling, the keyboard, screen readers. Texts are short, plain English in
   the code; translations are in `lang/`.
5. **Safe to try.** What is changed in Windows can be taken back, and files are never deleted without asking.
6. **Your own work.** No code, icons, or names taken from Windows, KDE, or other projects.

Comments and documents are in English. A comment says why, not what.

## Commits and pull requests

One topic per commit, and a first line that says what is different now:

```
taskbar: Let it stand at the left or right side

Panels, tips, and menus open next to it, and other programs are told
through the app bar API where it is.
```

- Area, colon, then a sentence without a full stop, 72 characters at most. Areas are, for example, `taskbar`, `start`,
  `notch`, `widgets`, `files`, `settings`, `installer`, `notepad`, `docs`, `build`.
- The text below says why, and what somebody has to know. Leave it out when the first line is enough.
- Please add a line to `CHANGELOG.md` under `[Unreleased]` when people will notice the change.
- For everything that can be seen: a picture before and after.
- If an AI helped, that is fine. You are the author: you have read it, understood it, and tried it.

By contributing you agree that your work is published under the [Apache License 2.0](LICENSE). Please follow the
[code of conduct](CODE_OF_CONDUCT.md).
