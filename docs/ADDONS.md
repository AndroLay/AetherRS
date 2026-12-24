# Add-ons: your own widgets and notch cards

An add-on is an ordinary program or script of yours that sends AetherRS a line of text. AetherRS draws it: as a widget on
the desktop, or as a card in the notch at the top of the screen. Any language works, and nothing has to be installed.

**Nothing of an add-on runs inside AetherRS.** It can send texts, numbers, and links, no more. If it crashes or hangs, the
desktop goes on. The first time a program sends something, the user gets a message, and in **Settings > Add-ons** they
choose where it may appear: everywhere, only in the notch, only on the desktop, or nowhere.

## A widget in one minute

Paste this into PowerShell while AetherRS is running:

```powershell
$line = '{"v":1,"op":"upsert","id":"hello","title":"Hello","size":"300x148","nodes":[
  {"type":"header","title":"Hello","badge":"NEW"},
  {"type":"progress","label":"Coffee","value":"60%","percent":60},
  {"type":"actions","items":[{"id":"open:https://github.com/AndroLay/AetherRS","label":"Open"}]}]}' -replace "`r?`n", ''
$pipe = [IO.Pipes.NamedPipeClientStream]::new('.', 'aether-widgets', 'Out')
$pipe.Connect(2000)
$out = [IO.StreamWriter]::new($pipe); $out.WriteLine($line); $out.Flush(); $pipe.Dispose()
```

To take it away, send `{"v":1,"op":"remove","id":"hello"}` the same way.

## Widgets: `\\.\pipe\aether-widgets`

Each message is one line of UTF-8 JSON, 32 KB at most. The same `id` again replaces the widget.

| Field | Meaning |
| --- | --- |
| `op` | `upsert` (show or change), `remove`, or `clear` (all of yours) |
| `id` | Small letters, digits, and `-`; 40 characters at most |
| `title` | Its name in the list of widgets |
| `size` | `small`, `medium`, `large`, `wide`, or `300x148` (140x80 to 720x640) |
| `surface` | `glass`, `tinted`, `solid`, `transparent` |
| `opacity`, `corners`, `accent`, `border` | `30` to `100`; `sharp`, `rounded`, `soft`; `#RRGGBB`; `true` or `false` |
| `nodes` | What is in it, from top to bottom |

| Node | Fields |
| --- | --- |
| `header` | `title`, `subtitle`, `badge` |
| `big_stat` | `value`, `label`, `accent` |
| `text` | `text`, `muted`, `bold` |
| `progress` | `label`, `value`, `percent`, `accent` |
| `ring_row` | `items`: `label`, `value`, `percent`, `accent` |
| `kv` | `rows`: `k`, `v` |
| `actions` | `vertical`, `items`: `id`, `label`, `accent` |
| `divider`, `spacer` | `height` for the spacer |

A button's `id` says what it does: `open:https://...` or `open:ms-settings:...` opens a page, and `app:files`,
`app:search`, `app:settings`, or `app:taskmgr` opens a program of AetherRS. Other links are ignored.

Leave out colors where you can: the widget then follows the user's theme.

In Rust, [`aether-widget-sdk`](../crates/aether-widget-sdk) does the writing for you and has no dependencies. Its example
shows the finished line without sending it: `cargo run -p aether-widget-sdk --example custom_widget -- --dry-run`.

## Cards in the notch: `\\.\pipe\aether-island`

The quickest way is the small program that comes with AetherRS:

```powershell
aether-island-ctl push --id build --app cargo --category developer --title "Building" --progress 40 --ttl-ms 8000
aether-island-ctl dismiss --id build
```

`aether-island-ctl --help` lists everything. `--dry-run` shows the line without sending it.

Give a card a `--ttl-ms` (1000 to 60000) when your program ends right away. A card without one stays as long as the
program that sent it is running.

From Rust, use [`aether-island-sdk`](../crates/aether-island-sdk). Buttons that answer your program, and the full message
format, are described in [the notch blueprint](ISLAND_BLUEPRINT.md).

## Good manners

- Send something when it changes, not on a timer. More than 60 messages in ten seconds are dropped.
- One program can show four widgets.
- Say what happens in few words, and take a card away when it is done.
- After AetherRS has started again, send your widget once more: it doesn't keep what others sent.
- Never send passwords, tokens, or messages of other people: everybody who looks at the screen sees them.

## Share it

Show it in [Discussions](https://github.com/AndroLay/AetherRS/discussions), with a picture and a link to the source.
AetherRS doesn't install programs of others, and there is no store. That keeps it safe: people see what they run.
