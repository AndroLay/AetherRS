# Notifications

Reads the notifications of Windows, keeps the last fifty for the Notification Center and the notch, and opens the program
behind one. The shell, the notch, the widgets and `aetherisland.exe` use it, so it lives here and not in the shell.

## Where things are

| File | What it holds |
| --- | --- |
| `mod.rs` | the settings, the start, and what other code may call |
| `state.rs` | the queue, the history, and what was put away |
| `labels.rs` | names and times in words |
| `worker.rs` | the thread `w12-notif` that reads the toasts |
| `messages.rs` | notifications of a phone that NectarLink writes to a file |
| `history.rs` | `notif_history.txt`: format, reading, saving |
| `banners.rs` | Windows' own banners, off and back on |
| `open.rs` | a click on a notification |
| `defender.rs` | warnings of Windows Security that came without a toast |

## How one arrives

```mermaid
sequenceDiagram
    participant W as w12-notif (thread)
    participant Q as queue
    participant U as UI thread
    W->>Q: new toasts
    W->>U: WM_W12_NOTIF
    U->>Q: deliver: take all, drop doubles, add to the history
    U->>U: a card in the notch, or beside it (popups)
```

## What must stay as it is

- `[shell] notchnotif` and `notchonly`. When either is switched off, `restore_banners` puts back what
  `Software\AetherRS\BannerBackup` remembers. Without that the person's banners would be gone for good. The same when
  the thread can't be made or Windows refuses access.
- The reading doesn't depend on the notch. The notch only decides where a notification is shown.
- Alarms and calls keep the banner of Windows.
- At most 32 waiting, 50 in the history, 512 that were put away, 400 characters of text in the file, 512 KB of file.
- The same notification is not shown twice: same key, same text of the same program, or the same title within 20 seconds.
- The thread that saves sleeps until something changed. `save_now` writes what is left when the program ends.
- `start` may be called again. There is one thread that reads, one that saves, and one subscription to the log of
  Windows Security.
- Only the UI thread touches cards and the notch. A thread puts something in the queue and posts `WM_W12_NOTIF`.
- Nothing in Windows is called while the lock is held.
