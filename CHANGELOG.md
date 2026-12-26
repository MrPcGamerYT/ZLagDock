# Changelog

What changes for the people who use Z LAG Dock, newest first. A release's notes are the lines added here
since the release before it ([how](CONTRIBUTING.md#versions-and-releases)).

## 2026-12-25

### New

- **Real glass**: the bar shows the windows that are behind it, blurred as much as you like, instead of a picture of the wallpaper. The blur needs Windows 11; on Windows 10 it's still the wallpaper's.
- **Liquid effect**: the bar's edges bend what's behind and catch the light, like a drop. It comes with the Liquid Glass style and template, and any other can have it in Settings > Appearance > Adjust this style.

### Improved

- Z LAG Dock uses **about a third of the processor it did** when nothing happens, and much less while windows move behind the glass or the player's waves dance to your music.
- **Menus, Start, folders, previews and panels** open and close more smoothly, and menus and previews now fade out instead of vanishing. With Windows' animation effects off, they open at once.
- The magnifier answers the pointer sooner, a bar that hides by itself comes back landing softly, and Start scrolls evenly even when the PC is busy.
- The **liquid effect** now really bends what's behind the bar, like a thick piece of glass: the edges mirror and stretch it, with a hint of color. The white line around is gone, and so is its frost, unless you add some.
- On a small screen, a bar with bubbles that don't fit moves as a whole: turn the wheel over it, or click the end that's cut off. What runs past the edge fades out.
- Tray icons take the middle click, and the apps that show a panel of their own when you point at their icon can do it.

### Fixed

- Windows shuts down, restarts and signs out without waiting for Z LAG Dock: it no longer says that Z LAG Dock prevents it.
- With the liquid effect on, windows behind the bar no longer blink, and the rest of the screen moves as smoothly as without it.
- When Windows leaves the bar behind another window, it comes back to the front by itself, and Start and Alt + Tab no longer open behind the apps.
- The tray icons of apps that add theirs only once, such as NVIDIA's, are still there after Z LAG Dock updates or restarts.
- An app's progress no longer shows up as a red number over its icon.
- Programs and scripts that ask the taskbar for something, such as minimizing every window or opening Run, get it.

## 2026-12-24

### New

- **Shift + Enter in Z LAG Dock's Start menus** opens the app as administrator.

### Improved

- Win + 1, Win + 2... can be turned off in Settings > Taskbar > Keyboard: they go back to opening what's pinned to the Windows taskbar.
- Start opens with its icons already there. Z LAG Dock gets them ready in the background when it starts, so the first time is as quick as the rest.
- Start's icons are sharp when the bar's are small, most of all in the full screen one.
- Templates: fewer and better, 37 instead of 79. The ones that only changed the color are gone. macOS, Liquid glass, KDE, Studio, Arena and Dracula are new designs, and most of the others are cleaner, without the shine along the top.
- Windows 11, design and template: the tray and the clock are at the right end of the bar, with your apps still in the middle, as in Windows.

### Fixed

- The Windows key opens Z LAG Dock's Start, not Windows', while an app running as administrator is in front, on the latest Windows 11 too.
- On a light bar, the tray's icons are dark instead of white, so they can be seen.

## 2026-12-23

### New

- **Your own Alt + Tab.** Turn it on in Settings > Alt + Tab: live thumbnails, big icons or a list, in the size you like. Type to find a window without letting go of Alt, close one with Delete, or use Alt and the key above Tab to go only through the windows of one app. The keys are written along its bottom; you can hide them. It appears in the center, at the top or at the bottom of the screen; with the Islands design it pours out of the island with your apps, as Start does.
- **Open panels only on click.** One switch in Settings > Widgets makes every widget and tray icon open its panel when you click it, not when you pass over it. It stays open until you click again, click elsewhere or press Escape. Turn it off and each one goes back to its own way.
- **Islands, a new bar design.** Start, your apps, the tray and each widget sit on islands of their own. Click a widget and its island grows into its panel while the others make room. Pick it in Settings > Taskbar; go back to another design and your widgets are where you had them. Settings > Templates has two ready-made ones.
- **Move things on the bar by dragging them.** There's no arranging mode any more: press a widget or an island, drag it, and the bar shows where it will go. Drop it on another to group them. To keep everything in place, right-click the bar and choose Lock the bar.
- **Start pours out of its island.** In Islands, Z LAG Dock's Start menus rise from the island their button is on and stay joined to it, while the rest of the bar stays where it is. So do Search and the Dashboard.
- **A date and time panel worth opening.** The time in big, the whole date and a calendar you can turn month by month, with the wheel too. Press a day to see how far it is and its week.
- **Thinner bars.** Settings > Taskbar > Bar height now goes below what the icons need, and in a thin bar the widgets put what they say on one line.
- **Three new Start menus.** Quick search, a box in the middle of the screen to type and go; Dashboard, your apps with the clock, the calendar, your folders and recent files; and Side panel, all your apps from A to Z down one side of the screen.
- **A Start menu you put together: Blocks.** Your pinned apps, the most used, recent files, folders and the panels of your widgets, each in a block. Press the pencil to pick one of six templates, or drag the blocks where you want, pull a corner to resize them, take them out or add others; what's inside fills the block. Pick it in Settings > Start.
- **See what's new in motion.** This update opens with a presentation of its own: the Islands, the Start menus, Alt + Tab and the templates at work over your wallpaper. Play it again from Settings > General > What's new.
- **AI usage: 46 providers.** Plans, APIs and balances, with a search to find yours.
- **Sign in to AI providers from Z LAG Dock.** It opens the provider's page and, for those that need one, installs its command-line app.
- **Several accounts of the same AI provider.** Each row shows its account and plan, and you can switch account or sign out there.
- **Change the account Claude Code or Codex uses, in one click.** When one runs out, pick another in the AI usage panel, which shows how much of each is used, and it's the one used in the terminal, VS Code and the rest of your PC. Your settings, history and projects stay as they are.
- **Window previews inside folders.** Point at an open app in a folder's panel to see its windows, as on the bar.
- **Drag apps out of a folder.** In a folder that opens as a panel, drag an app onto the bar, into another folder, or to another place in the panel.
- **The bar can hide by itself.** Settings > Taskbar > Automatically hide the bar: it leaves the screen when you leave it, and comes back when you take the pointer to its edge. It can come over full screen apps too, such as a video or the browser with F11.
- **Win + 1, Win + 2...** open the first app on Z LAG Dock's bar, the second, and so on, up to Win + 0 for the tenth. Until now they opened what was pinned to the Windows taskbar.
- **Battery of many more peripherals.** More mice, keyboards, headsets and controllers, including Sony, Nintendo, 8BitDo and HORI controllers over Bluetooth.

### Improved

- Islands: an island melts into its panel and springs open, instead of the panel appearing above it. One wider than its panel shrinks to it, and a click where the island was closes it.
- AI usage panel: each limit says how much is left, whether you're on track or when it runs out, and when it resets. Pick bars or big rings; the options that only added noise are gone.
- Islands: the notifications panel, folders, the hidden icons and the panels of the tray's icons rise from the island you click and stay joined to it, as Start does.
- Islands: Start, Alt + Tab and every panel that rises from an island move at the full rate of fast displays (144 Hz, 240 Hz).
- Moving things on the bar: the bar makes room as you drag, as if you had dropped it there, and what you're holding floats beside the bar so it never covers anything.
- Every widget and the tray use the same size of text and icons by default, whatever the bar's height. Sizes you set yourself stay.
- Islands: Show desktop by itself is just its line, without an island behind it.
- AI usage and System draw their rings the same size on the bar.
- Window thumbnails stand clear of the bar at any height, so moving up a little no longer lands on them.
- AI usage: a one-line format, with a small ring and the percentage of each provider.
- System: on one line, each name goes beside its ring or graph. CPU usage per core can be small rings, bars, dots or columns, or the busiest core's number or history.
- Islands and the bar's glass fill their whole shape on screens scaled to 125 % or 150 %.
- Islands: the bar shapes that don't go with the design (full width and edge to edge) can't be picked while it's on, instead of turning it off.
- With the bar on top, the dots of the open apps are under their icons.
- Quick search keeps its size while you type.
- Every widget keeps its text and icons inside the bar at any height, on one line when it's thin.
- Taking a widget off the bar shrinks it away while the others close the gap.
- Settings: Widgets is now under Personalization, and Notifications and Alt + Tab under System, as in Windows.
- System: Style per metric lists only the metrics you give a style of their own; add them one by one.
- AI usage: percentage used or remaining is now one choice for all your providers.
- Editing a widget in Islands shows it on the bar, and its panel only while you're in the Panel tab.
- Settings: Line after Start is now with the bar's options.
- One peripheral that doesn't answer no longer delays the battery of the others.
- AI usage: limits have room for their full name, and the panel's two columns are filled evenly.
- Settings: editing a widget, a tray icon, an app icon or a folder shows only its own preview, and you can fold it away to leave more room on a small screen.
- Antigravity: limits are listed by group of models, and the newest Gemini models are no longer missing for some accounts.
- Window thumbnails look like the other panels and follow their opacity.
- Folders that open as a panel show a mark for each window of an app, and a click on the app in front goes on to its next window.
- Dropping an app on a folder that opens as a panel works however long you hold it there.
- Win + N opens Z LAG Dock's notifications panel, when that's the one you use, instead of Windows'.
- Four bar designs instead of five: Bar (attached to the edge), Dock, Minimal and Islands. The two attached ones were nearly the same.
- A row of options that doesn't fit whole, as in the bar's widget editor, is now a list to pick from.
- Start and the notifications panel open again if you click while they're still closing.
- Optimizer: when you use Z LAG Dock's Start and notifications, Windows' own are put to sleep, without taking RAM or CPU. They wake up by themselves if something opens them.
- The music waves and the rings on the bar take less CPU, and look the same.
- Settings: every option has an icon, so it's quicker to find.
- Settings: an option that can't be changed says why in amber.
- Version numbers tell stable from preview: `0.5.0` is a stable release and `0.5.0-nightly.356` a preview of it.
- Signing in to an AI provider: a code from another page is explained instead of showing a technical error.

### Fixed

- After signing in, Z LAG Dock waits until the desktop is there before it takes the taskbar's place, and starts Explorer if it isn't running. On some PCs the screen stayed black with only the bar on it.
- An open menu no longer stays where the bar was when you move the bar to another edge.
- Antigravity could go back to an earlier account about an hour after you switched.
- The bar no longer freezes while an app takes long to open (for example, when it updates itself first): its icon shows that it's loading.
- The hidden icons close when you open another panel, such as the sound's, instead of staying behind it.
- Islands: a click anywhere on an island with a single icon, such as the bell alone, counts, not only one on the icon.
- An app no longer stays marked as open in a folder after you close it from its preview.
- Icons in the notification area, Steam's above all, no longer go and come back: Z LAG Dock was asking every app for its icon again and again.
- Islands: a panel going back into its island no longer leaves a square outline around it.
- Z LAG Dock's Start always takes what you type. Sometimes it opened without the keyboard, and clicking its search box did nothing.
- The wheel and the scroll bar no longer stop working in the widget editor after a screenshot or another shortcut.
