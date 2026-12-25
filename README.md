# HDR Snip

**English** | [Español](README.es.md)

Screenshots with correct colours on HDR displays (standard displays work too).
Modified version of [HDR Snip](https://github.com/Junior774/hdr-snip) by Junior774, MIT licensed.

## Getting started

1. Download `HDR-Snip-Instalador.exe` from [Releases](https://github.com/crozasc/HDR-snip/releases/latest) and open it. Choose your language (English or Spanish) and follow the steps. No administrator rights needed. If you were using the portable version, your settings are kept.
2. An icon appears in the tray, next to the clock.
3. Press **Print Screen**, drag to crop (or click a window), then press **Enter** to copy or **S** to save.

If you prefer not to install anything, download `HDR-Snip.zip`, unzip it somewhere permanent and open `hdr-snip.exe`.

The program is not signed, so Windows may show a warning the first time you open it.

## Keys while capturing

| Key | What it does |
|---|---|
| Click a window | Selects it. Double-click copies it |
| Enter, C or double-click | Copies the selection |
| S | Saves as PNG and also copies |
| Arrow keys | Move the selection 1 pixel; with Shift, 10 |
| Ctrl + arrow keys | Resize it |
| F | Selects the screen under the cursor. Again: all screens |
| Esc or right-click | Cancels |

With nothing selected, **Enter** copies and **S** saves the screen under the cursor. While you drag, a magnifier helps you hit the exact edge.

You can also click the buttons and the hints at the top with the mouse.

With several monitors, all of them are captured at once: crop on any of them or drag from one to another.

## Options

Right-click the tray icon:

- **Change key:** accepts keys such as F9 or End, and combinations such as Ctrl + Shift + S.
- **Open screenshots folder** and **Change folder:** the default is `Pictures\Screenshots`. A folder is created inside for each day.
- **Exclude from clipboard history:** what you copy or save can still be pasted, but Windows does not keep it in the clipboard history (Win + V) or send it to your other devices. Off by default.
- **Start with Windows** and **Show in Start menu:** if you move the program, these are fixed automatically the next time you open it.
- **Pinning it:** the program is added to the Start menu the first time you open it. Find it there, right-click it and choose **Pin to Start**.
- **Pause hotkey:** the key goes back to its normal function until you unpause it.
- **Language / Idioma:** English or Spanish. The change is immediate. The program starts in English unless you choose Spanish in the installer.

## If something goes wrong

Next to the program there is a file called `hdr-snip.log` with the time of each capture and any errors, written in Spanish. It contains no images. The version is shown in the first line of the tray menu.

## Privacy

- **No internet:** the program contains no network code. It does not check for updates or send any data.
- **Keyboard:** to receive Print Screen before Windows does, the program uses a keyboard hook, so Windows passes it every key you press while it is open. It only checks whether the key is the capture key; it does not store or send any of them. The same applies if you choose Page Up, Page Down, End, Home, Insert, Delete, F12, a combination with Win, or a key another program is using. With other keys, such as F9, the hook is only active while a capture is open or you are changing the key. **Pause hotkey** also turns it off.
- **Clipboard:** copying, and also saving, puts the image on the clipboard. If clipboard history (Win + V) or syncing across devices is on in Windows, the image may be kept there or sent to your other devices. To prevent it, turn on **Exclude from clipboard history** in the tray menu. It applies from the next copy; earlier ones stay in the history until you delete them. Other clipboard managers may ignore this request.
- **Files:** besides your screenshots, it only writes `hdr-snip.ini` (settings), `hdr-snip.log` and its shortcuts. The log does not contain keys, window titles or images.

## Limitations

- In HDR games and videos, anything brighter than normal white appears white.
- If the active window was opened as administrator, Print Screen does not respond (or opens the Windows snipping tool). Use the tray icon or choose another key, such as F9.
- It needs 64-bit Windows 10 (1903 or later) or 11.

## Uninstalling

Use **Settings > Apps** in Windows. Your screenshots are not deleted.

If you use the portable version, turn off **Start with Windows** and **Show in Start menu**, click **Exit** and delete the folder.

## Building

You need [Rust](https://rustup.rs) on Windows and PowerShell 7:

```powershell
pwsh -ExecutionPolicy Bypass -File .\compilar.ps1
```

To run the tests: `cargo test`.

To create the installer and the zip, install Inno Setup (`winget install JRSoftware.InnoSetup`) and run `empaquetar.ps1` the same way. They are placed in `target\publicar`.

## License

[MIT](LICENSE). The original program and the HDR conversion method are by [Junior774](https://github.com/Junior774/hdr-snip).
