# 3. Size, memory, and processor time have limits

**State:** accepted on 2026-12-30. Sizes are checked by CI. Memory and processor time are measured by hand before a release.

## The problem

"Light" is a promise nobody can check. Each change costs a little, and nobody notices the sum.

## The decision

Two numbers for everything that counts. The **goal** is where we want to be. The **limit** is where we are now: no change may go
above it by accident. It moves down whenever something got smaller. It may move up only when the maintainer agrees, and the commit
says what the users get for it and what it costs.

| `aethershell`, notch and widgets off | Goal | Checked |
| --- | ---: | --- |
| Memory of its own, at rest, clean Windows 11 | 28 MB | before a release |
| Memory of its own, at rest, PC in daily use | 40 MB | before a release |
| Processor, nobody at the PC, 5 minutes | 0.25 % of one core | before a release |
| Threads of our own | 10 | before a release |
| A feature that is switched off | no window, timer, or thread | in review |

The sizes, goal and limit, are in [`scripts/measure-budget.ps1`](../../scripts/measure-budget.ps1) and nowhere else, so that two
documents can't disagree:

```powershell
.\scripts\measure-budget.ps1                          # sizes
.\scripts\measure-budget.ps1 -Live -IdleSeconds 300   # also memory and processor time of the running shell
.\scripts\trace-wakeups.ps1                           # what wakes the shell (as administrator)
```

Rules:

1. A change to a part that always runs says what it costs, measured before and after on the same PC.
2. Small differences mean nothing. Measure three times, and compare like with like.
3. No feature is removed and nothing is made uglier only to reach a number.
4. `SetProcessWorkingSetSize(-1, -1)` is forbidden. It moves memory out of sight and makes the PC slower.
5. A number we didn't measure isn't published.
