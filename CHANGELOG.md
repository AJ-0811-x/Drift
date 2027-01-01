# Changes

## 1.2.0

### Added

**Drift Taskbar**

- **Widgets on the desktop:** temperatures and use, as small glass windows in three sizes that lie behind your programs. Right-click the temperatures in the dock and choose "Add widgets". Press Win + D to see them, click one to change it, drag it to another place.
- **Icon size:** a slider in the settings of the Glass look, from small to large. The dock shows each size while you move it.
- **New messages:** the island says for 5 seconds where a message came from, never what it says, and then how many wait in which program. A click opens the program. Off at first; choose the programs in Settings > Island.
- **New versions:** the island tells you when one is out. It asks GitHub once a day and installs nothing. Switch: Settings > General.

**Drift**

- **Lock screen:** "Use on lock screen" shows a still picture of the wallpaper on your main screen, and changes with it. Off at first. Drift keeps your old picture and can put it back.
- Drift keeps a copy of its library, so that your list comes back after an older Drift was installed over a newer one.

### Improved

- An own button that opens a program file asks before it does so the first time, also when the file is only named ".exe".
- Removing an app together with its own files takes the widgets and the island's buttons along.

### Fixed

- A muted call ended in the island when the tab row was almost full.
- Pictures, widgets and lock screen settings were gone from the list after Drift 0.4.0 had been installed over 1.0 or newer.

### Removed

- Nothing.

## 1.1.0

Drift Taskbar only. Drift stays at 1.0.0. The changes of 1.0.1, which was never published, are in here.

### Added

- **Mute is seen everywhere.** The whole line of the island is red when you are muted, green in a call when you are not, and blue without a call. It does not matter whether you muted with the dock or in the app of the call.
- The island looks at the mute button of Google Meet, Teams, Slack, Zoom, WhatsApp, Discord, Signal and Jitsi Meet, with English button names.
- **Calls stay.** A call goes on in the island when you look at another tab, minimize its window or share your screen, also when the dock starts in the middle of it. "Open" finds the tab of the call.
- **Small pieces over windows:** the time of a timer or a call, how far a copy is, when the meeting starts, which song plays, or that Claude needs you. Switch: Settings > Island > "Show details over windows".
- **Your own buttons** in the quick tools, up to six. Each opens an app, a website, a file or a folder, presses a shortcut, or runs a script.
- **Who is working:** how many Claude chats in T3 Code work or need you, and a click shows them by project.

### Improved

- Opened cards are one small row now, about a third of their old height.
- The time belongs to the call: back in the same room of Google Meet within 10 minutes, it goes on with its first time.
- A timer is white. Orange only means that something needs you.
- The crossed microphone and the words "Muted in ..." are red, like the line.
- When the mute button can't be seen, the line is dimmed and the island says so, instead of showing an old state.
- Buttons and signs keep an even distance to the round edges.

### Fixed

- A call vanished when you were muted and looked at another tab.
- The dock could leave the Windows key pressed. Now it lets go of a key that stays down, and sends nothing while you hold a key or a program with administrator rights is in front.
- An app that hangs no longer holds up the look at the mute button.

### Removed

- No feature. The large opened cards are replaced by the small row, and the plain coloured line over windows by the small pieces. The switch "Show details over windows" brings the line back.

### Known faults

- A muted call can end in the island after about 4 seconds when your tab row is almost full. Fixed in 1.2.0.

## 1.0.0

First public version of both apps.

### Drift

- Live and still wallpapers, for each screen, with search in Wikimedia Commons, Pixabay (with your own free key) and your own sources.
- Many repairs in search, library, settings and playback.

### Drift Taskbar

- Four looks: Standard, Rounded, Split and Glass.
- The dock moves evenly. Its glass keeps a still picture of what is behind it.
- Icons slide to their place when apps open and close.
- Temperature chip with a panel: processor, graphics card, SSD, memory and mainboard, how busy they are, and the last hour. The panel can be pinned.
- A right click on the chip opens a menu with what to show.
- On an upright screen more apps fit in one row beside the clock. An app's name no longer covers the clock.
- The dock and the island stay out of the way while you mark an area with the Snipping Tool.
- A message tells you when settings could not be saved.

### Island

- New look with a blue line.
- A paused song is no longer shown as news.
- The end of a timer is right.
- It asks less often for things that failed.
