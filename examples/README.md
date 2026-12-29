# AetherRS Community Starter Examples

Ready-to-copy templates for creating AetherRS themes, desktop widgets, and Dynamic Island scripts:

| Folder | What it demonstrates | How to validate / run |
|---|---|---|
| [`starter-theme-pack/`](starter-theme-pack/) | Declarative `.aetherpack` theme bundle (zero executables) | `aether pack export examples/starter-theme-pack my-theme.aetherpack` |
| [`starter-widget/`](starter-widget/) | Declarative desktop widget manifest for Desktop Studio | Copy into `%LOCALAPPDATA%\AetherRS\widgets\` |
| [`starter-island-script/`](starter-island-script/) | PowerShell Pomodoro timer driving the top Dynamic Island via `aether-island-ctl.exe` | `powershell -File examples/starter-island-script/pomodoro-island.ps1` |

You can also scaffold a fresh `.aetherpack` from scratch using:

```powershell
aether pack init my-cool-theme
aether pack export my-cool-theme my-cool-theme.aetherpack
aether pack check my-cool-theme.aetherpack
```
