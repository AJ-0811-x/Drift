# Drift and Drift Taskbar

**[Download for Windows 11](https://github.com/AJ-0811-x/Drift/releases/latest)**: Drift (wallpapers) and Drift Taskbar (the dock), about 1 MB each.

Two small programs for Windows, written in Rust. Each one works without the other.

- **Drift** puts videos and pictures on your desktop as a wallpaper, one for each screen if you like. It comes with "Ridgeline", mountains in mist whose light follows the clock.
- **Drift Taskbar** changes the look of the Windows taskbar, or replaces it with a glass dock with big icons. At the top of the screen it can show an "island": calls, a timer, your next meeting, a low battery, and music when you point at it. If you work with Claude in T3 Code, its thin line has one piece for each agent, and it says which one needs you. Over a window it is a small piece with the one thing that matters. A small cross puts a piece away until something new happens in it, and a right-click has "Don't show this again".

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

It sends nothing about you anywhere. At most once a day, and not in the first minutes after the start, the island asks GitHub for the number of the newest version, so that it can tell you about it. It is a plain request without any data about you or your computer, but GitHub sees your internet address, as with every page you open. To switch it off: settings, General, "Tell me about new versions". Nothing is downloaded or installed by itself. If you give it the private link of a calendar, it fetches that calendar from that address about every 10 minutes; the link is kept in the Windows Credential Manager. Everything else stays on your computer. It reads:

- **Microphone and camera:** the list that Windows itself keeps of which app uses them right now. That is for the dot and the call timer. It does not listen, look or record. The mute button switches your microphones off and on in Windows.
- **Titles of open windows:** a Google Meet call is found by the title of its browser window, so the island looks through the titles of all windows. It also reads the titles of the app that uses the microphone, to name the call. With the switch for calls off, it reads no titles for this. When you click on the music, it looks for the window or the browser tab that plays. Titles can hold names of pages, mails and files. They are only compared; none is saved or sent. With T3 Code installed and "Claude in T3 Code" on, there is one more use, also without a call: the title of the window in front, as told below under T3 Code. "Back to ..." can show such a title on the island for up to 10 minutes.
- **The mute button of a running call:** while you are in a call in Google Meet, Teams, Slack, Zoom, WhatsApp, Discord, Signal or Jitsi Meet, the island looks every 2 seconds whether the app shows you as muted, so that its line can turn red. Red means that the button is seen as muted right now. It uses the interface that Windows has for screen readers and asks the window of the call only for buttons with words like "Mute", "Unmute" and "Leave". While a browser uses the microphone or the camera and no call is known, the island also looks for a call in the tabs of all windows of that browser, about every 10 seconds and when you go to another page or window. Once a call in a browser was seen, and until it ends, it looks for its tab every few seconds when another page is in front. For both it compares the titles of the browser's windows, which are the names of their front tabs, and asks for tabs with a name like "Meet - " or "Microsoft Teams". No name of another tab behind is read. So that the time of a call in Meet does not begin again when you look at another page, the island remembers the code of its room, or the name of the meeting, until 10 minutes after the call was last seen. It keeps them longer only while the browser goes on with the same microphone, or while that page of Meet is still in front. They stay in memory and are never written, shown or logged, and the switch for calls throws them away. In Google Meet's small floating window it looks for the same button. A window that does not answer within a second counts as not seen. Nothing is saved or sent. A browser does a little more work while it is asked. This works with English button names only; in other languages the line stays green, or grey with a "?" for a call that was found in a tab behind others. With the switch for calls off, nothing is looked at.
- **New messages:** off until you switch it on in Settings > Island, and it shows nothing until you choose programs there. While it is on, the island asks Windows every few seconds for the list of your notifications. Windows always hands over all of them. What comes from a program you did not choose is dropped at the name of its sender, before its text is read. Of the others the island reads the title and the first line, and shows the program, the place and a first name, never what the message says. Nothing of it is saved or sent. Only the programs you chose, and words you typed to choose titles, are kept in the settings.
- **Music and battery:** what Windows tells about them. The widget "Music" shows it, too. As long as one is there, the island reads what plays also when Music is switched off in the island. Title, artist and picture of the song go only from the island to the dock, and are never saved or sent.
- **T3 Code, a program for working with Claude:** if it is installed, the island reads its database, its log files and two small files (`server-runtime.json`, is it running, and `environment-id`, for the link to a chat) in your user folder (`.t3\userdata`). From them it knows the names of your projects, the titles of your chats, which of them work, are done or wait for you, since when, whether you have looked at them, and how much of Claude's 5 hours and of the week is left. Those files hold your chats, too. So that it shows the same numbers as T3 Code, it also reads `.t3\caches\claudeAgent.json`, where T3 Code keeps what it knows about your Claude account. Only the limits are taken from it: how much is used and when they start new. Everything else in that file is passed over and not kept. Nothing you or Claude wrote in a chat is taken from them. The island changes nothing there and sends nothing. While a chat is done or waits for you, it also reads the title of the window in front, to see whether that is T3 Code with this chat, and asks Windows when the mouse or the keys were last used, so that a chat in front of an empty chair does not count as seen. A click on "needs you" opens a link that starts with `t3code://`, which T3 Code answers itself. "Back to ..." shows the title of the window you came from, until you go back, open another window, or 10 minutes have gone by; it is never saved.
  This is on from the start, like the rest of the island. Switch it off with "Claude in T3 Code" in Settings > Island. When it is off, nothing of this is read, unless you put the widget "Your agents" or "Claude limit" on your desktop: as long as one is there, the dock reads the projects, chats and limits itself.
  You can give chats a name of your own, in a file `team.json` beside the program or in the settings folder `%LOCALAPPDATA%\app.drift.wallpaper`: `{"managers": [{"projects": [{"name": "My project", "chat": "id of the chat"}]}]}`. Without this file nothing is missing.
  While the quick tools of the island are open, it also shows who is working, by project. For this it also reads the files in `.claude\sessions` in your user folder, where Claude Code notes which of its sessions run. The project that leads the others stands on top if `team.json` has `"lead": {"chat": "id of one of its chats"}`.
- **Widgets on the desktop:** On the desktop or in the bar, "Your agents", "Claude limit" and "Today" show what the island read, as told above, and the calendar you gave it. What is switched off in the island, the dock reads itself while such a widget is there, in the same way; for "Today" that means it also fetches your calendar. Which widgets you have, where they are, and the names of projects that you switch off in one are kept in `widgets.json` in the settings folder, names of meetings never.
- **Temperatures:** from [HWiNFO](https://www.hwinfo.com), if it runs with "Shared Memory Support" on. Without it the dock shows how busy the processor is.
- **Is it a game?** When you press the mouse against the bottom edge over an app in full screen, the dock looks in the list of games that Windows keeps in your registry (`System\GameConfigStore`), so that it stays away from games. It reads only that, changes nothing there and keeps nothing of it.
- **Your own buttons:** up to six in the island's quick tools, for an app, a website, a file or folder, a shortcut or a script. There are none until you make one in the settings. They are kept in `island-buttons.dat` in the settings folder, closed with a key that only your Windows account has, so a file from somewhere else makes no buttons. A script runs only after you saw exactly what will start and said yes, and never with administrator rights. A file that could start something asks in the same way; pictures, music, films, plain documents and folders open at once. A website opens in your browser. Nothing else is sent.
- **Open windows and pinned apps,** as every taskbar does. A click on the icon of an app with one open window sends the window away when nothing lies over it, and brings it to the front when another window covers a part of it or when it is minimized. A window that waits for an answer stays, and its question comes to the front. When the mouse rests on the icon of an app with two or more open windows, small live pictures of them come. When it rests on a picture, the real window shows in its place. Windows draws these pictures. A window you open from the dock grows out of its icon: at the end of its way the dock copies that part of the screen for a moment, only in memory, so that nothing flashes, and throws the copy away at once. Nothing of it is saved or sent. On the way the dock also asks whether any key is down, not which one, and if so shows the window at once. While Windows' own animations are on, `taskbar-flights.txt` in the settings folder holds the numbers of the windows on their way, no names, so that a dock that was ended by force can put them right at its next start. Private browser windows are shown like all others, as in the taskbar of Windows. A window that hides itself from pictures of the screen, as some password managers do, shows only its icon.

### When you share your screen

"Hide from screenshots and shared screens" in Settings > Island is on at first. Windows then leaves the island and the widgets that show names ("Your agents", "Music", and "Today" while it shows names of meetings) out of what others see, and out of your own screenshots and recordings. This is a setting that Windows offers for windows (`WDA_EXCLUDEFROMCAPTURE`, from Windows 10 version 2004; older versions show a black area instead). Microsoft does not promise it as security: another program can find a way around it, and a camera pointed at your screen sees everything. If Windows refuses, the line in Settings says so, the island then shows no names of projects, chats, windows, people or meetings, and the widgets show "Project 1", "Music" and "Meeting" instead. Switch it off and the island and these widgets are on your own screenshots, and others see them too, with all names. It counts at once, and for the widgets also while the island is off. The dock itself and the other widgets are never hidden.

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
| `tools` | The flags for a build that you give to others, and a trial of the mute button with made-up pages |

## What is not tested

- The mute button in real calls. It is tested with made-up pages in Chrome and Edge. The words of the buttons in WhatsApp and Discord are a guess. Webex, Skype and Telegram are not supported: a call there stays green.
- Muted with the window of the call minimized or another browser tab in front, or fully behind another window: the button can't be read then. If you were muted, the line stays red but dimmed, and the island says "Was muted in ... Can't see it now". If you were muted, the call itself stays, also when the app has let go of the microphone, until its tab or window is closed or its buttons are gone. That can take about 30 seconds while the browser has another window. A tab in a folded tab group counts as closed then. With so many tabs that the browser has no room for all of them (about 65 in a window 1265 wide), it does not say which ones it leaves out. If the tab of the call is not among those it names, the call ends after about 30 seconds once the microphone is free. When the other side ends a call while you are muted and its page is out of sight, the island sees that only when you look at the page again. Outside Google Meet any tab in the same window with the name of the app in it counts as its page.
- Finding the tab of a call, and the button in Meet's small floating window: tested only with made-up data, not yet in a real call. In other languages than English a call in a tab behind goes on only while the browser uses the microphone.
- A call in a tab behind when the dock starts, or that begins there: tested only with made-up data. The island looks through the tabs of a browser that uses the microphone or the camera, at most once a second and at least every 10 seconds, and keeps no name. It knows the tab by the words "microphone recording", "camera recording" or "desktop content shared" (you share your screen), which only Chrome and Edge in English are known to add. In other browsers and languages it finds only a room of Google Meet, and only as long as it has seen no call since it started, so an old room can look like a call while another tab records. Muted with the camera off, the browser uses nothing, and the call shows only when you open its tab.
- Two pages that can hold a call, open at the same time. "Open" can take you to an old room of Google Meet that is still open, and not to the one you are in. If the page of WhatsApp, Slack, Discord, Teams, Zoom or Webex is in front in a window of the browser while your call runs in a tab behind and the island has not seen it yet, the island takes that page for the call until the call ends. Another room of Meet in front counts as the call, with its own time, until you look at the first one again.
- The time of a call. Another call in the same app within about 20 seconds goes on with the time of the first one; in Google Meet only a room with the same code does, or a meeting whose name begins the same, for 10 minutes. A meeting whose code the island never saw can pass its time on to a room opened within about 20 seconds. If you are muted and were on other pages for more than 10 minutes after a look at another room, or the dock starts again during a call while you are muted, the time can begin at 0:00. Tested only with made-up data.
- A browser with administrator rights. Windows keeps its tabs from the dock, and the island says so once. If a rule of your company turns off the accessibility interface of the browser, the island can't tell, and shows a call only when its tab is in front.
- The small piece over windows, your own buttons and the list of who is working: tried on one real screen at 100 %, by a script. Other scales are checked only in pictures, a second screen not at all.
- Windows that grow out of their icon, the live pictures of windows, and the dock over a program in full screen: tried on one real screen at 100 %, by a script with test windows. Not tried with real games, on a touch screen or over Remote Desktop.
- Widgets on the desktop and the icon size: tried on two real screens at 100 %, by a script. Other scales are checked only on invented screens and in pictures.
- Agents on the line: only chats in T3 Code. Claude Code in a terminal is not on the line. T3 Code can change its database or its links with any new version; then the island shows nothing about agents, or a click only brings T3 Code to the front.
- Hiding the island while you share: tried with pictures of the screen made by Windows itself, not in a real call.
- New messages: tried with notifications that a test program sent, not with real ones of Slack, Teams or other programs. Where a message came from is read from its title, so a program that builds its titles in another way can show an odd name. A message counts only as long as its notification lies in the notification center of Windows.
- Windows 10, other processors than 64-bit Intel and AMD, and computers other than the one they are made on.
- The setup files themselves. Earlier builds of both programs are in daily use, this exact build is not.
- Sleep, screens that change, and a restart of Windows Explorer are only partly tested.

## What does not work yet

- There are seven kinds of widgets. How to write another: `dock/src/widgets/README.md`.
- Widgets on the desktop are there only while the Glass look is on. They can't be moved with the keyboard, and the list to add them needs the mouse, too. Settings > Widgets removes them without it.
- The programs speak English only.
- Videos that Windows cannot decode are not played.
- There are no automatic updates. Drift Taskbar tells you when a new version is out (Drift does not); you download and install it yourself.

## Take it away

Uninstall in the Windows settings, under Installed apps. Both put back what they changed in Windows. They ask whether your own things (library, pinned apps, calendars, keys) should go too.
If something goes wrong, `dock/installer/recovery.txt` and `drift/installer/recovery.txt` say how to put Windows back by hand.

## Licence

[MIT](LICENSE).

What others made is in [THIRD-PARTY.md](THIRD-PARTY.md).
