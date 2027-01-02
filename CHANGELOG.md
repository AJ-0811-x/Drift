# Changes

## 1.3.0

Drift Taskbar only. In Drift nothing changes but the number of the version.

### Added

- **Claude needs you, until you have looked.** For people who work with Claude in T3 Code: the island names the project that needs you and how long it has been waiting. A click opens that chat, and "Back to ..." then brings back the window you had before.
- **One piece of the line for each agent:** blue works, white is done, and amber needs you. From six agents on there is one piece for each of these colors instead. The line always keeps the same size. Point at it to read the numbers in words. Without T3 Code the line stays as it was.
- **A cross to put things away.** Every piece of the island has a small cross while the mouse lies on it. It puts that piece away until something new happens in it. On a call it only hides the piece: the call goes on, and your microphone stays as it is. Esc or a click somewhere else closes an opened piece too.
- **Right-click the island** to close a piece, to say "Don't show this again", or to open the settings.
- **Others do not see the island while you share your screen.** On at first. Your own screenshots and recordings miss it, too. The same switch counts for widgets that show names: Settings > Island > "Hide from screenshots and shared screens".
- **Six new widgets for the desktop.** The first three come, each in three sizes: "Your agents" (who needs you, works or is done), "Claude limit" (how much of the 5 hours and of the week is left) and "Today" (the time, the date and your next meetings). Those for Claude are offered only when T3 Code is installed. Others do not see them while you share your screen when they show names of projects or meetings.
- **Music, Timer and Battery** are the other three. Music shows what plays in any app, with its picture, play and next. Timer is the same timer as the one in the island: start it at either place. Others do not see what plays while you share your screen. Battery says how full it is and about how long it lasts. Music and Timer need the island to be on.
- **One place to add widgets.** Right-click an empty place of the dock and choose "Add widgets", or open Settings > Widgets. Every widget shows there as it will look: click it, or drag it to where you want it. Under "In the bar" the same widgets come as one small number between the clock and the icons; Music comes as a play button.
- **Widgets in any size.** Pull at an edge or a corner. Timer and Battery grow only in width above the middle size. There is also a fourth size, Mini, and "Always on top" for a widget that should not lie behind your programs.
- **A cross on every widget** while the mouse lies on it. "Undo" brings the widget back for 6 seconds, also after "Remove all" in Settings > Widgets.
- **Live pictures of an app's windows.** When an app has two or more, rest the mouse on its icon and they come above it, small and with their names. A click brings them too, instead of a list of names. If all of them are minimized, a click opens the one you minimized last. Rest the mouse on a picture to see the real window in its place, click to open it, or close it with the cross. Esc puts the pictures away. Windows itself draws the pictures; Drift never stores them.
- **Windows grow out of their icon** on the dock and go back into it when you minimize them there. Press a key on the way and the window is there at once. Not with "Animation effects" off in Windows, and not for full-screen windows and programs that run as administrator.
- **Icon size for Standard, Rounded and Split:** Small or Normal, in Settings > Taskbar. It uses Windows' own "Taskbar size", and your setting comes back when you choose Glass, quit or uninstall. If your Windows has no small taskbar, the row is not there.

### Improved

- **Claude's limits say what is left,** everywhere, and they are the same numbers as in T3 Code.
- **The widgets you already have are a little smaller now** and stay where you put them. The gaps between them are a little wider for that reason; drag a widget to close one.
- An icon hops while its app starts, and stops when its window is there. Dots and the icons of closed apps go softly, and a pressed icon gets darker. With "Animation effects" off in Windows there are only short fades.
- **The island has one look now:** solid black, one row, one size of text, the same in light and dark. It grows out of its own piece and goes back into it. A call and a question of Claude are told for a few seconds; then the line alone says them, green in a call, red while you are muted, amber until the question has its answer.
- Rest the mouse on the line, and the quick tools open at once. Music lies beside them as a round piece.
- The panel of the temperatures is one quiet list, with the pin in its lower right corner. The corner stays in its place when the panel grows.
- The island is quieter. Music shows when you point at the line, and the week of Claude only from 20 % left. The island leaves out the time when the dock shows it.
- When you muted yourself with the island, the red sign always leads back to the microphone, whatever else the island shows.
- The settings are shorter. "Low battery", "Microphone and camera" and the small pieces over windows need no switch any more, and your next meeting shows as soon as you add a calendar. What you had switched off stays off: one line in Settings > Island names it and brings it back. What is on the dock is one step deeper, and "Always animate" shows only if you had it on: otherwise Drift Taskbar moves as Windows does.
- The dock also comes while an app is in full screen: press the mouse against the bottom edge for a moment. It does that only where it is surely a normal app: a browser or an app made like one, or a window that had a title bar before it went to full screen. In doubt it stays away, and always while you hold a mouse button.

### Fixed

- "Claude needs you" was gone after 8 seconds, also when nobody had seen it.
- With the switch for Claude off, the island went on reading the files of T3 Code until the dock started again. Now it stops at once.
- While the computer slept, the time until the next look at your calendar stood still, so a reminder could come late or not at all.
- A menu, a panel or the window "Widgets" could close at once when the keyboard went from one window to another in that moment.
- **Some clicks on an icon of the dock did nothing:** when the hand moved a little, when the icons were just sliding, or when you saw the window but had clicked somewhere else last. Now every click counts. It puts the window away when nothing covers it, and brings it to the front when another app covers a part of it.
- A click on the icon of Task Manager, or of another program that runs as administrator, puts its window away, too.
- When an app waits for an answer, a click on its icon brings the question to the front. Before, the click could close the question of some programs.

### Removed

- From the island: the messages about copied files, volume, brightness, Bluetooth and the charger, with their switches. "Battery low" stays.
- The message for every chat of Claude that is finished. Its piece of the line turns white instead.
- The temperatures in the island, and the switch "Temperature of the processor". The temperatures are a widget now, for the desktop or for the bar. If you had them in the bar, add them there once more: right-click an empty place of the dock and choose "Add widgets".
- "Which goes first" in the settings of the island. There is one order now: a call, who needs you, your next meeting, a timer, the microphone, messages.

### Known faults

- When you call up the dock over a program in full screen, the numbers of the widgets in the bar can be old for a moment.
- In full screen the dock stays away from a few normal apps, too: those from the Microsoft Store, Remote Desktop, and apps that start straight in full screen. The other way round, it can come in a game that you first played in a window with a title bar if Windows does not know it as a game, in a game in the browser that leaves the mouse free, and over the full screen of VirtualBox, VMware, Parsec or AnyDesk, where it covers the taskbar of the other computer. Not tried with real games or with the overlays of Discord and Overwolf, only with windows made like them.
- While a timer or new messages show in the island, pointing at it does not bring the music.
- If a program had switched off Windows' own opening animation for its window, it is on again after the window has grown out of its icon once.
- Claude Code in a terminal is not on the line, only chats in T3 Code. When T3 Code changes how it stores its chats, the island can show nothing about them until a new version of the dock.
- Microsoft does not promise the hiding as security, and it is not tried in a real call yet. Windows 10 before version 2004 shows a black area where the island is.
- With very many windows of one app (about 20), the window pictures can run a little unevenly while the mouse slides over the dock.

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
