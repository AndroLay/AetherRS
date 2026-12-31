# In place of Explorer

Taking the place of Explorer, and giving it back.

| File | What it holds |
| --- | --- |
| `logon_task.rs` | the task that starts AetherRS at sign-in |
| `watch.rs` | what `aetherboot` decides: whether the shell is frozen, and which desktop is running |
| `restart.rs` | what `aetherboot` decides when the shell has ended: start it again, wait, or bring Explorer back |
| `snap_popup.rs` | Windows' own popup with window layouts: off while AetherRS shows its own, given back afterwards |
| `to_windows.rs` | "Switch to Windows" and the way back |
| `explorer_takeover.rs` | folders that other programs open |
| `handlers.rs` | who opens folders and unknown files without Explorer |
| `apps_triggers.rs` | what is watched when only the apps are used |
| `uwp_cleanup.rs` | windows that Store apps leave before Explorer ends |
| `win_components.rs` | optional parts of Windows, to save memory |
| `diag_bundle.rs` | the report for a problem, and the backup of a profile |

## What must stay as it is

- There is always a way back to the desktop of Windows, also when the shell does not start.
- Whatever is changed in Windows is noted first, so that it can be put back.
- The report leaves out sign-ins, passwords and mail addresses: `redact_sensitive` goes over every text in it.
