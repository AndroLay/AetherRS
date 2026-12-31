# AetherRS Add-ons & Store Developer Guide (`v2`)

AetherRS add-ons are **100% out-of-process**. No third-party DLL or code is ever loaded into `aethershell.exe` or `aethersettings.exe`. When an add-on is turned off, it spawns **0 processes** and uses **0 RAM / 0% CPU**.

---

## 1. Two-Stage Safety Model

| Stage | Kind | Default | Capabilities |
| --- | --- | --- | --- |
| **Stage 1 (Default)** | `"kind": "data"` | Enabled | Global Themes, Icon Themes, Cursor Themes, Sound Themes, Widget Presets, and `"If X, then Y"` Automation Rules (`rules.json`). Zero executable code. |
| **Stage 2 (Opt-in)** | `"kind": "program"` | **Off by default** | External processes communicating over local named pipes (`\\.\pipe\aether-widgets`, `\\.\pipe\aether-island`) with explicit permission scopes. They run with the rights of your account: limits for memory and processor time, and an AppContainer, are researched but not used yet. See [ADDON_SANDBOX.md](ADDON_SANDBOX.md). |

### Built-in Safety Net (`X10`)
- **Rate limit:** > 60 IPC messages per 10 seconds are dropped.
- **Circuit breaker:** 3 malformed payloads or errors within 5 minutes automatically disables the offending add-on and notifies the user.
- **Resource limits:** none yet. A program add-on can use as much memory and processor time as any other program. The code for limits exists (`apply_addon_job_limits`) but nothing calls it in 0.8.0.
- **Safe Mode:** Start `aethershell.exe --safe-mode` or toggle **Settings > Apps > Store & Add-ons > Add-ons Safe Mode** to pause all external add-ons instantly.

---

## 2. Package Format (`.aetheraddon`)

An `.aetheraddon` file is a standard ZIP archive containing a mandatory `addon.json` manifest at its root:

```json
{
  "schema": 2,
  "id": "author.my-calm-pack",
  "name": "My Calm Pack",
  "version": "1.0.0",
  "kind": "data",
  "category": "global_theme",
  "author": "Your Name",
  "license": "MIT",
  "source_url": "https://github.com/author/my-calm-pack",
  "min_aether": "0.7.0",
  "description": "Clean glass theme preset.",
  "permissions": [],
  "files_sha256": {
    "theme.aethertheme": "<lowercase-64-char-sha256>"
  }
}
```

Supported categories: `global_theme`, `icon_theme`, `cursor_theme`, `sound_theme`, `widget_pack`, `rules_pack`, `addon_program`.

**Mandatory checks on install (`aether addon check` & Store UI):**
- Valid `id` (`[a-z0-9._-]`, 3–64 chars), `author`, and `license`.
- Zero path traversal (`..`, absolute paths, or drive letters rejected).
- Every file hash matches `files_sha256` (computed with Windows BCrypt SHA-256).
- Data-only packs cannot contain executables/scripts (`.exe`, `.dll`, `.ps1`, `.bat`, `.cmd`, `.vbs`, `.js`, `.msi`).
- Protected OS system assets (`imageres.dll`, `shell32.dll`, `segoeui.ttf`, etc.) are rejected.
- Packages listed in `revoked.json` are blocked.

---

## 3. Widget Protocol `v: 2` (`\\.\pipe\aether-widgets`)

Protocol `v: 1` (up to 32 KiB per line) remains 100% supported. Protocol `v: 2` accepts up to **64 KiB** per UTF-8 JSON line and adds six declarative UI nodes:

- `canvas`: bounded vector drawing (`line`, `rect`, `round_rect`, `circle`, `text`; max 64 ops, max `720×640`).
- `image`: relative package asset (`asset`) without path traversal.
- `input`: single-line text input (max 200 chars; `"password": true` is strictly rejected).
- `toggle`: boolean switch (`id`, `label`, `checked`).
- `slider`: bounded numeric slider (`id`, `label`, `min`, `max`, `value`, `unit`).
- `select`: dropdown selector (`id`, `label`, `value`, `options`, max 24 entries).

Two-way events emitted by AetherRS:
```json
{"v":2,"event":"click","widget":"dev-panel","control":"btn-refresh"}
{"v":2,"event":"change","widget":"dev-panel","control":"calm","value":"false"}
{"v":2,"event":"visibility","widget":"dev-panel","visible":true}
```

### What the user decides for each program (*Settings > Store & Add-ons*)
- **Where it appears:** desktop and notch, only one of them, or nowhere. At most 4 widgets per program (`desktop.widget`, `notch.card`).
- **Its links open:** whether a click on its widget or card opens a web page, a page of Settings, or a program. When it is off, a click says so.
- **It announces its news:** whether the notch opens for a moment when a new card arrives. When it is off, the card is just there.

All of it is allowed until the user switches it off. Buttons that only answer to the program's own `reply_pipe` always work: they do nothing in AetherRS.

Reserved names for later, which nothing uses yet: `taskbar.pill`, `explorer.menu`, `settings.schema`, `search.provider`, `desktop.control`. The last two will never be allowed without being chosen by name.

---

## 4. Data-Only Automation Rules (`rules.json`, `X9`)

Rules require zero code and can be packaged in a `rules_pack`:

```json
{
  "schema": 2,
  "rules": [
    {
      "id": "my.battery-saver",
      "name": "Battery below 20% -> Pause Live Wallpaper",
      "enabled": true,
      "trigger": "battery_below:20",
      "action": "livewall_pause"
    }
  ]
}
```

- **Triggers:** `battery_below:<5-95>`, `battery_charging`, `ac_power`, `time_range:HH:MM-HH:MM`, `fullscreen_app`, `dnd_active`, `network_metered`.
- **Actions:** `livewall_pause`, `livewall_resume`, `theme_dark`, `theme_light`, `dnd_on`, `dnd_off`, `power_saver`, `notify:<message>`.

A rule acts once, when its condition begins. `livewall_pause`, `dnd_on` and `power_saver` last only as long as the
condition and end with it, unless you changed them yourself in between. The desktop looks at the rules when the minute, the
charger, the network, the settings or the program in front change; nothing runs for them in between.

---

## 5. Creator CLI (`aether addon`)

```powershell
# Scaffold a new data pack, rules pack, or v2 widget (PowerShell / Python / Rust)
aether addon new author.my-pack --kind data
aether addon new author.my-rules --kind rules
aether addon new author.my-widget --kind widget --lang py    # or ps | rust

# Validate manifest and build a SHA-256 verified .aetheraddon archive
aether addon check ./author.my-pack
aether addon pack ./author.my-pack ./author.my-pack.aetheraddon
aether addon check ./author.my-pack.aetheraddon

# Install, list, roll back to previous version, or cleanly remove
aether addon install ./author.my-pack.aetheraddon
aether addon list
aether addon rollback author.my-pack
aether addon remove author.my-pack

# Verify Windows AppContainer sandbox availability on this PC
aether addon sandbox-probe
```
