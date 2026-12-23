# Getting back to Windows

AetherRS never replaces Windows files, and it does not change which program Windows starts as its desktop.
That is still `explorer.exe`. AetherRS is one entry under your account's startup programs: about 20 seconds
after you sign in, `aetherboot.exe` closes Explorer and starts `aethershell.exe`. Remove that entry and the
next sign-in is plain Windows.

Try the steps from the top. Each one works without the ones before it.

## 1. AetherRS still responds

**Settings › Home › Windows only.** Windows comes back at once and stays after a restart.

If the taskbar is gone but shortcuts work, press **Win+R** and run:

```
"%LOCALAPPDATA%\AetherRS\aethersettings.exe"
```

## 2. The screen is empty or the taskbar is frozen

1. Press **Ctrl+Alt+Del** and choose **Task Manager**. This one belongs to Windows and works without AetherRS.
2. Open **Details**. End `aetherboot.exe` first, then `aethershell.exe`. In the other order, `aetherboot.exe`
   starts the taskbar again.
3. Choose **Run new task**, type `explorer.exe`, and press Enter.

The Windows desktop and taskbar are back for this session.

If you do nothing, AetherRS also helps itself: when the taskbar stops with an error, it is started again. After
more than three crashes within two minutes, `aetherboot.exe` starts Explorer instead.

## 3. Keep Windows after the next sign-in

In Task Manager, choose **Run new task**, type `cmd`, and enter:

```
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v AetherRS /f
```

Task Manager › **Startup apps** › **AetherRS** › **Disable** does the same.

## 4. You cannot sign in properly

Start Windows in **Safe Mode**: on the sign-in screen, hold **Shift** while you choose **Power › Restart**, then
**Troubleshoot › Advanced options › Startup Settings › Restart**, and press **4**. Startup programs do not run in
Safe Mode, so you get the Windows desktop. Then do step 3 and restart.

## 5. Remove AetherRS

**Windows Settings › Apps › Installed apps › AetherRS › Uninstall**, or run:

```
"%LOCALAPPDATA%\AetherRS\aethersetup.exe" --uninstall
```

Your documents are not touched.

## Turn AetherRS on again

Run `"%LOCALAPPDATA%\AetherRS\aethersettings.exe"` and choose a mode under **Home**.

## Finding out what happened

`%LOCALAPPDATA%\AetherRS\boot.log` holds the last starts, errors, and one line per hour with the memory and
processor use of the taskbar. Settings › About › **Open log** shows it. Please attach the last part of it when you
[report a problem](https://github.com/AndroLay/AetherRS/issues), after checking that it holds nothing private: it
can contain names of apps and folders.
