# Decisions

Why AetherRS is built the way it is. Each page holds one decision, so that nobody has to guess it from the code or discuss it
twice.

| No. | Decision | State |
| --- | --- | --- |
| [1](0001-features-in-the-shell.md) | How the shell is divided into features | Accepted, all parts are in `features/`; some are not divided inside yet |
| [2](0002-foreign-code-stays-outside.md) | Code from others never runs in the desktop | Accepted; dropping a file on the desktop and the *New* menu still break it |
| [3](0003-budgets-are-gates.md) | Size, memory, and processor time have limits | Accepted, only the sizes are checked automatically |
| [4](0004-what-stays-compatible.md) | What stays compatible between versions | Accepted |
| [5](0005-directcomposition.md) | Animations that Windows moves by itself | Open, a trial in the notch decides |
| [6](0006-one-process-for-the-desktop.md) | The desktop is one process | Accepted |
| [7](0007-no-async-runtime.md) | Threads and messages instead of an async runtime | Accepted |
| [8](0008-windows-has-its-own-tools.md) | No copies of the tools that manage Windows | Accepted |

"State" says what is true in the code today, not what is planned.

## Do you see it differently?

Please say so. You don't have to know the whole project for it.

- **A question or an idea:** open an issue or a [discussion](https://github.com/AndroLay/AetherRS/discussions).
- **Another way to do it:** copy the shape of an existing page (the problem, the decision, what it costs, what was rejected) and
  open a pull request with only that page. Code comes after the page is accepted.
- **A measurement beats an opinion.** A number, a crash report, or a line of code settles most questions here.

A page is needed when a change touches `aether-core`, a rule in [ARCHITECTURE.md](../ARCHITECTURE.md), a file format, or a message
that other programs send. Everything else is an ordinary pull request.

An accepted page is not rewritten when we change our mind. A new page replaces it, and the old one says by which.
