# 5. Animations that Windows moves by itself

**State:** open. A trial in the notch decides. Nothing of it is in the code yet.

## The problem

For many animations the shell draws every frame into memory and hands it to Windows (`UpdateLayeredWindow`). That costs
processor time, and the animation stutters while the shell is busy.

## The idea

With DirectComposition the picture is drawn once. Windows moves, scales, and fades it on its own, also while our thread works.

## Why it isn't decided

- It keeps a graphics device alive in a program that always runs. That may cost more memory than
  [decision 3](0003-budgets-are-gates.md) allows.
- Transparent areas have to let clicks through. Today's windows do that by themselves; with this way we would have to.

## The trial

Opening and closing the notch, nothing else. It stays only if all of this is true, measured on the same PC:

1. Less processor time during the animation.
2. The shell stays within its memory budget at rest.
3. Clicks beside the notch reach the window behind it.
4. It works after the graphics driver restarts, and on a PC without a graphics card.

If one fails, the trial is removed and this page says why.
