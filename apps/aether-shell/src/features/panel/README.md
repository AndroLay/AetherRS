# Panel

One window for Start, Quick Settings, Wi-Fi, Battery and Calendar. Only one of them is open at a time.

| File | What it holds |
| --- | --- |
| `mod.rs` | opening, closing, and changing the size |
| `state.rs` | what the window knows, and its rules without Windows, with tests |
| `contents.rs` | which content is asked to measure, draw, and act |
| `view.rs` | the place, the picture, and the rise into place |
| `window.rs` | the messages, and Start's edges that change its size |
| `uia.rs` | what a screen reader is told |

`features/panel_area` is what the contents draw with: click boxes, and what the pointer holds down. It knows no content.

```mermaid
flowchart LR
    U["Taskbar, shortcuts"] --> P["panel"]
    P --> C["Start, Quick Settings,<br/>Wi-Fi, battery, calendar"]
    C --> A["panel_area"]
    P --> A
```

`PANEL_OPEN`, `PAN`, `PAN_HOV`, `PAN_DRAG` and `PAN_N_HIT` are still in `aether-shell-rt`, because the notch, the glass and
others read them.

## The order that must stay

**Opening:** the desktop menu closes → `PANEL_OPEN` → `apply_pills` → measure → place → take the picture for the glass →
`SetWindowPos` → draw → show → take the focus → start timer 1. The glass is taken before the window shows; otherwise the panel
would photograph itself.

**Closing:**

1. `PANEL_OPEN = -1` and the pointer's data, before anything else. Hiding sends `WM_ACTIVATE`, which asks to close again.
2. The capture and timer 1 end, the window hides.
3. The content lets go of what it holds: Start its timers and search, Quick Settings the brightness connection.
4. The glass is restored, memory is given back, and `apply_pills` comes last.

## Timers of the window

| Number | What for |
| --- | --- |
| 1 | the rise (180 ms) |
| 2 | a tile held for 350 ms opens its page; releasing it then does nothing |
| 3 | moving content of Quick Settings |
| 88 | a short message has to go |

Start's right-click menu sees every message first (`START_CONTEXT_MENU_OPEN` at the top of the procedure).
