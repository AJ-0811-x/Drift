# Drift and Drift Taskbar

**[Download Drift for Windows 11](https://github.com/AJ-0811-x/Drift/releases/latest)** (wallpapers, 1 MB). The dock follows with version 1.1.

Two small programs for Windows, written in Rust. Each one works without the other.

- **Drift** puts videos and pictures on your desktop as a wallpaper, one for each screen if you like. It comes with "Ridgeline", mountains in mist whose light follows the clock.
- **Drift Taskbar** changes the look of the Windows taskbar, or replaces it with a glass dock with big icons. At the top of the screen it can show an "island": music, volume, calls, a timer, your next meeting.

Both are for one Windows account and need no administrator rights. There is no server of ours and no telemetry.

![Settings of Drift Taskbar: four looks for the taskbar, and what the dock shows](design/img/taskbar-settings.png)

![Settings of Drift Taskbar: what the island shows](design/img/island-settings.png)

## What you need

- Windows 11, or 64-bit Windows 10 from version 1809. Developed and used on Windows 11 only.
- On "N" editions of Windows: the Media Feature Pack, for videos.

**The setup files are not signed.** Windows SmartScreen will warn you about an unknown publisher. Compare the SHA-256 of your file with the one on the download page (`Get-FileHash <file>` in PowerShell), or build it yourself.

## What they read, and what they send

Please read this before you install. Much of it can be switched off in the settings.

### Drift

Drift goes to the internet only when you search or open a page with results, download, or have signed in to Google.

| Service | When | What is sent |
|---|---|---|
| Wikimedia Commons | You search, open a page with results, or download | Search words and page number |
| Pixabay | The same, only with your own key | Search words, page number, your key |
| A source that you add yourself (https, or http on this computer itself) | The same | Search words, and your key if you gave one |
| Google Drive | Only after you sign in, then about every 10 minutes and after changes | See below. It goes into a hidden app folder in your own Drive |

The small pictures in the results come from the image servers of the same services. As with every website, all of them also see your IP address.

**What goes to your Google Drive:** the list of your wallpapers (name, author, licence, size, web addresses), the last 200 wallpapers that were shown and when, which one is on now and since when, and your settings for battery and taskbar. The pictures and videos themselves are not sent. The Google sign-in needs your own client file from the Google Cloud console ("Desktop app"). It asks for your mail address and for this app folder, not for your other files.
Keys and the sign-in are kept in the Windows Credential Manager.

### Drift Taskbar and the island

It sends nothing about you anywhere. If you give it the private link of a calendar, it fetches that calendar from that address about every 10 minutes; the link is kept in the Windows Credential Manager. Everything else stays on your computer. It reads:

- **Microphone and camera:** the list that Windows itself keeps of which app uses them right now. That is for the dot and the call timer. It does not listen, look or record. The mute button switches your microphones off and on in Windows.
- **Titles of open windows:** a Google Meet call is found by the title of its browser window, so the island looks through the titles of all windows. It also reads the titles of the app that uses the microphone, to name the call. With the switch for calls off, it reads no titles for this. When you click on the music, it looks for the window or the browser tab that plays. Titles can hold names of pages, mails and files. They are only compared; none is saved or sent.
- **Music, volume, brightness, battery, Bluetooth, copying files:** what Windows tells about them.
- **T3 Code, a program for working with Claude:** if it is installed, the island reads its log files, its database and the file `server-runtime.json` (is it running?) in your user folder (`.t3\userdata`), to say "Claude finished" or "Claude needs you" and how much of the week is used. Those files hold your chats. The island only looks for these events, changes nothing and sends nothing. This is on from the start, like the rest of the island. If the switch "Claude" in the settings is off when the dock starts, nothing is read. If you switch it off later, the messages stop at once, but the reading stops only when the dock starts again.
  You can give chats a name of your own for these messages, in a file `team.json` beside the program or in the settings folder `%LOCALAPPDATA%\app.drift.wallpaper`: `{"managers": [{"projects": [{"name": "My project", "chat": "id of the chat"}]}]}`. Without this file nothing is missing.
- **Temperatures:** from [HWiNFO](https://www.hwinfo.com), if it runs with "Shared Memory Support" on. Without it the dock shows how busy the processor is.
- **Open windows and pinned apps,** as every taskbar does.

## Build

You need [Rust](https://rustup.rs) (built with 1.100) with the MSVC toolchain, and the Visual Studio Build Tools with "Desktop development with C++" and a Windows SDK. In Git Bash:

```sh
. tools/flags.sh
cargo build --release -p drift -p drift-taskbar
```

`tools/flags.sh` keeps your account name out of the programs. For the setup files you also need [NSIS 3](https://nsis.sourceforge.io). In PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -File drift\installer\build.ps1
powershell -ExecutionPolicy Bypass -File dock\installer\build.ps1
```

They end up in `drift\installer\out` and `dock\installer\out`.
Wikimedia asks apps for a contact address: set `DRIFT_CONTACT` to yours (a web page is enough) before `cargo build` when you build a version for others.

## Test

```sh
cargo test --release --workspace
```

Some tests measure time and can fail on a busy computer. Run those again alone. The ones marked `ignore` need a screen, devices or the internet.

To try a program without touching your real settings, set `DRIFT_DATA` to an empty folder first.

## The folders

| Folder | What it is |
|---|---|
| `drift` | The wallpaper app: window, library, search, its installer |
| `dock` | The taskbar and dock: windows, tray, widgets, its installer |
| `island` | The island at the top of the screen |
| `engine` | Plays the wallpapers on the graphics card |
| `kit` | The window, text and buttons of the apps |
| `common` | Settings, and every change made to Windows and how it is undone |
| `design` | Pictures for this page and for tests |
| `tools` | The flags for a build that you give to others |

## What is not tested

- Windows 10, other processors than 64-bit Intel and AMD, and computers other than the one they are made on.
- The setup files of 1.0.0 themselves. Earlier builds of both programs are in daily use, this exact build is not.
- Sleep, screens that change, and a restart of Windows Explorer are only partly tested.

## What does not work yet

- **The dock has no download yet.** Its setup file comes with version 1.1. Until then you have to build it yourself.
- **The Windows key may stay pressed.** A click on the clock, Wi-Fi or sound in the dock presses it for you, and the dock does not check that it was let go. We saw a stuck key once and could not prove that this was the cause. If letters start to act as shortcuts, press the left Windows key once. Version 1.1 checks it.
- **Free widgets on the desktop are half built.** `dock/src/desk` has their rules and drawing, but no window. They do nothing.
- The dock has one widget, the temperatures. How to write another: `dock/src/widgets/README.md`.
- The programs speak English only.
- Videos that Windows cannot decode are not played.
- There are no automatic updates.

## Take it away

Uninstall in the Windows settings, under Installed apps. Both put back what they changed in Windows. They ask whether your own things (library, pinned apps, calendars, keys) should go too.
If something goes wrong, `dock/installer/recovery.txt` and `drift/installer/recovery.txt` say how to put Windows back by hand.

## Licence

[MIT](LICENSE).

What others made is in [THIRD-PARTY.md](THIRD-PARTY.md).
