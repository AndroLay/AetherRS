# Add-ons

Add-ons: which programs may show something, what may be installed, and what holds a program back.

| File | What it holds |
| --- | --- |
| `mod.rs` | which programs may send live info to the notch and the desktop (`[addons]`) |
| `addon_store.rs` | the catalog, downloading, checking, installing and removing packages |
| `addon_sandbox.rs` | a program add-on in an AppContainer; `docs/ADDON_SANDBOX.md` says what that can and cannot do |

## What must stay as it is

- A package holds data and rules. Programs only run once the sandbox has proved itself.
- A program is known by its file, and the user hears about it the first time.
