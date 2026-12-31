# Translate AetherRS

Every language is one text file in [`lang/`](../lang). You need a text editor, no Rust and no build.

## Try it on your PC

1. Open the AetherRS folder: press `Win+R` and enter `%LOCALAPPDATA%\AetherRS\lang`.
2. Change a line in a file, for example `de.txt`, and save it.
3. In **Settings > Colors & appearance**, choose another language and then yours again.

For a new language, copy an existing file and name it after the language: `fr.txt`, `pt-BR.txt`, `zh-CN.txt`. The first
line is the name shown in Settings, written in that language:

```
# Français
```

## One line, one text

```
English text = Translation
```

The left side has to stay exactly as it is, with capitals, dots, and spaces: it is how AetherRS finds the text.
While you work, a text without a line is simply shown in English. A language that comes with AetherRS has every line.

| In the English text | What to do |
| --- | --- |
| `{}` | A part that changes, such as a name or a number. Keep it: `Copied {} files = {} Dateien kopiert` |
| `{}` more than once | Use `{0}`, `{1}` when your language needs another order: `{} of {} = {1}, davon {0}` |
| `\n` | A new line. Keep it where a break makes sense |
| `Ctrl+Shift+F` | Keys keep the names they have on keyboards of your language |
| Names such as AetherRS, Spotify, Bluetooth | Leave them |

## Write as people talk

- Short beats exact: buttons and taskbar texts have little room.
- Say what happens, not how it works inside.
- Use the words Windows uses in your language, so people recognize things.
- Address people the way Windows does in your language.

## Send it

Open a pull request with only your language file, or open an issue and attach the file. Please say whether the
language is your own. Not finished yet? Send it anyway and say so: others can go on from there.

The checks on GitHub look for missing lines, texts that appear twice, and lost `{}` parts. If you have Rust, you can run
them yourself: `cargo test -p aether-core shipped_files`. For a new language, a maintainer adds the file to the installer
(`PAYLOAD_EXES` in `apps/aether-settings/src/installer/mod.rs`) and to the number in that check.
