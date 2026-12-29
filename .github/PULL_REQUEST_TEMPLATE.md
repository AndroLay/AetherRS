## What is different now

<!-- What changes for people, and why. A related issue: Fixes #123 -->

## Which part

- [ ] A theme, a translation, or documentation
- [ ] One app: <!-- which one -->
- [ ] The desktop: <!-- which feature, for example tray, dock, Start, notch -->
- [ ] A shared crate: <!-- who uses it? -->
- [ ] The foundation, a file format, or a message: <!-- link the page in docs/decisions -->

## How it was tried

<!-- What you did by hand, and what you could not try. "Not tried with two monitors" is a good answer. -->

<!-- For everything that can be seen: a picture before and after. -->

## What it costs

<!-- Only for parts that always run (shell, notch, widgets): processor time and memory before and after, same PC. -->

## Checked

- [ ] `.\scripts\check-layers.ps1` and `cargo check --workspace --bins` pass
- [ ] What is switched off has no window, timer, or thread
- [ ] Works in light and dark, at 100 % and 150 %, and with the keyboard
- [ ] New texts are in all files in `lang/`
- [ ] It is my own work: no code, icons, or names from Windows or other projects
