<div align="center">

<img src="docs/media/banner.svg" alt="Z LAG Dock: every Windows taskbar, and a dock" width="100%">

### Your taskbar, your Start menu, your notifications. Rebuilt in Rust.

Z LAG Dock replaces Windows' taskbar, Start menu, tray and notification banners with its own, and
every piece is yours to change: how it looks, what's on the bar, what Start finds.

<a href="https://github.com/MrPcGamerYT/ZLagDock/releases/latest"><img src="docs/media/button-download.svg" alt="Download for Windows" height="48"></a>&nbsp;&nbsp;
<a href="https://buymeacoffee.com/joancabrera"><img src="docs/media/button-coffee.svg" alt="Buy me a coffee" height="48"></a>

<br>

[![Release](https://img.shields.io/github/v/release/MrPcGamerYT/ZLagDock?include_prereleases&label=release&color=2563ff)](https://github.com/MrPcGamerYT/ZLagDock/releases)
[![CI](https://github.com/MrPcGamerYT/ZLagDock/actions/workflows/ci.yml/badge.svg)](https://github.com/MrPcGamerYT/ZLagDock/actions/workflows/ci.yml)
[![Downloads](https://img.shields.io/github/downloads/MrPcGamerYT/ZLagDock/total?color=2ea44f)](https://github.com/MrPcGamerYT/ZLagDock/releases)
![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-2563ff)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Listed on Rustyard](https://rustyard.store/badge.svg)](https://rustyard.store/apps/Z%20LAG%20Dock/)

[**Install**](#install) · [Why](#why-z-lag-dock) · [Features](#features) · [Designs](#designs) · [FAQ](#faq) · [Privacy](#security-and-privacy) · [Build](#build-from-source) · [Roadmap](ROADMAP.md)

<img src="docs/media/showcase.webp" alt="Z LAG Dock in motion: the bar changes from Windows 7 to 8.1, 10, 11 and a dock, then folders, widgets, Start, search and replying from a notification" width="100%">

</div>

<img src="docs/media/divider.svg" alt="" width="100%">

## Install

Open **PowerShell** and paste:

```powershell
irm https://raw.githubusercontent.com/MrPcGamerYT/ZLagDock/main/install.ps1 | iex
```

Z LAG Dock installs for your user (no admin rights), starts, and opens with Windows. Run the same
command again to update, repair or uninstall it.

<details>
<summary>What the command does, and its options</summary>

<br>

It downloads the newest release from this repository's
[Releases](https://github.com/MrPcGamerYT/ZLagDock/releases) only, checks the installer against the
SHA-256 GitHub lists for it, and runs it silently. If Z LAG Dock is already installed it offers to
update, reinstall or uninstall it instead. Read it first if you like: [`install.ps1`](install.ps1).

| Before running it | |
| --- | --- |
| `$env:ZLAGDOCK_STABLE = 1` | The newest stable release instead of the newest nightly |
| `$env:ZLAGDOCK_YES = 1` | No questions: install or update with the defaults |

Every change to `main` is published as a nightly (a *Pre-release*, like `0.5.0-nightly.356`); stable
releases (`0.5.0`) are the tested ones.

</details>

<details>
<summary>Install by hand</summary>

<br>

1. Download `ZLagDock_<version>_x64-setup.exe` from [Releases](https://github.com/MrPcGamerYT/ZLagDock/releases).
2. Run it. It isn't code-signed yet: on the SmartScreen warning, *More info → Run anyway*
   ([why](#windows-warns-me-or-defender-removes-it)).

</details>

Then right-click the bar → **Settings** to pick a design. Z LAG Dock tells you when a new version is
out and updates itself in one click.

<img src="docs/media/divider.svg" alt="" width="100%">

## Why Z LAG Dock

- **Every Windows, not a macOS clone.** Windows 7, 8.1, 10 and 11 as they were, plus a floating
  dock, a full bar, a grid and a minimal one. One click switches; then change any piece.
- **The whole shell, not just the bar.** Its own Start menus, tray, notification banners and
  charms bar, so every piece matches the design you picked.
- **Light and native.** One exe in Rust + Slint: no web view, ~26 MB of memory, 0 % CPU when
  nothing moves.
- **Free and open.** MIT licensed, no accounts, no telemetry, every release built in the open.

| | Z LAG Dock | StartAllBack | Start11 | Windows 11 |
| --- | :---: | :---: | :---: | :---: |
| Price | **Free, open source** | Paid | Paid | Included |
| Runs on | Windows 10 and 11 | Windows 11 | Windows 10 and 11 | |
| Taskbar designs | Windows 7, 8.1, 10, 11, dock, bar, minimal | Windows 7 / 10 style | Windows' own, tweaked | Its own |
| Start menus | Windows 7, 10, 8.1's Start screen, grid, full screen, quick search, dashboard, side panel | Windows 7 style | Several styles | Its own |
| Floating dock with a magnifier | ✅ | | | |
| Folders on the taskbar | ✅ | | | |
| Its own notification banners, with quick reply | ✅ | | | |
| Widgets on the bar | ✅ 15 | | | Weather |
| Saved setups you can share | ✅ | | | |
| Restyles File Explorer and context menus | | ✅ | | |

<sub>From each product's own page, December 2026. Something out of date? Open an issue.</sub>

<img src="docs/media/divider.svg" alt="" width="100%">

## Features

<img src="docs/media/shots/hero.jpg" alt="A floating glass dock with magnified icons and widget bubbles on a Windows desktop" width="100%">

- **Templates and designs.** Windows 7, 8.1, 10 and 11 as they were, a floating dock, a full
  bar, ready-made setups for work or gaming. One click sets it all; then change any piece.
- **The taskbar.** Apps grouped as Windows does, thumbnails with peek, media and volume
  controls on them, drag a file onto an app to drop it there, right-click menus with *Run as
  administrator* and *Open file location*.
- **Folders on the bar.** Drag an app onto another and hold it: they make a folder, shown as a
  grid, a stack, a fan or an icon, with its own name, colour and icon. It opens on the bar or as
  a panel.
- **Start.** Windows 7, Windows 10, Windows 8.1's Start screen, a grid, full screen, a quick
  search box, a dashboard or a side panel, on the Win key. Search finds apps, Settings pages, files
  and folders, and the text inside files.
- **Tray and notifications.** Every tray icon, Windows' own panels or Z LAG Dock's, notification
  banners with quick reply, a volume indicator, Windows 8.1's charms bar.
- **Widgets.** Clock, music, volume, system, battery, network, weather, AI usage, displays,
  Bluetooth, peripheral battery, meetings and more, on the bar or in their own bubbles.
- **Optimizer.** While Z LAG Dock runs, the parts of Windows it replaces sit in efficiency mode and
  give their memory back.
- **Saved setups.** Save, switch, export and share your whole configuration as a `.Z LAG Dock` file.
- **14 languages.** English, Español, Deutsch, Français, Italiano, Português, Nederlands,
  Polski, Türkçe, Русский, Українська, 日本語, 中文 and 한국어.

## Designs

| Design | What you get |
| --- | --- |
| **Windows 7** | Left-aligned Aero bar, taskbar buttons, classic Start menu, show desktop |
| **Windows 8.1** | Flat bar tinted purple, boxed buttons, the Start screen |
| **Windows 10** | Flat black bar, its Start menu with tiles |
| **Windows 11** | Flat bar with centred icons; opens Windows' own Start |
| **Dock** | Centred floating dock with a magnifier |
| **Bar** / **Grid** | Full-width bar with the classic or the grid Start menu |
| **Minimal** | A small floating dock with just the time |

Shapes (centred, full width, edge to edge; top or bottom), bubbles for Start, the tray or widgets,
icon size, corners, indicators, and six looks (Liquid Glass with edges that bend what's behind,
Clear, Frosted, Midnight, Black, White) with your accent colour, tint, blur and opacity. Any app can
take a name and icon of your own, with an outline, glow, shadow, background or one colour, and a
global look gives those effects to every app at once (the ones you change apart keep theirs).

<img src="docs/media/shots/styles.jpg" alt="The same dock in the six styles" width="100%">

<details>
<summary><b>Apps on the bar</b></summary>

<br>

Pinned and running apps grouped by app as Windows does (each browser profile its own), drag to
reorder, drop a program, shortcut, folder, file or the Recycle Bin on the bar to pin it. Window
thumbnails with peek, play/pause and a volume slider for apps with sound (Space and the mouse wheel
work over them), and a file dragged over an app brings its window up to drop it there.

Group pinned apps into folders: drag an app onto another and hold it there, or onto a folder to
put it in. A folder shows its apps as a grid, a stack, a fan or a single icon, with a count if you
like, and each can have its own name, colour, emoji or image. It opens on the bar, its apps
sliding out beside it, or as a panel over it; on click or on hover, one at a time if you want.
Apps that are running stay inside their folder or come out to the bar.

<img src="docs/media/shots/previews.jpg" alt="Window thumbnails over the bar, with one window shown through peek" width="100%">

</details>

<details>
<summary><b>Start menu</b></summary>

<br>

The Start button and the Win key open the menu you pick, on the screen with the mouse; Win+E,
Win+R and other shortcuts keep working. Pin apps, see the most used and recently added ones, and
search everything: apps, Settings pages, files, folders and programs (from Windows' index and the
folders you add), or type `>` and a text to search inside files. Right-click a file for *Open file
location*, *Copy as path*, *Properties* and more. *Pin to Start* from the desktop works too.

<table>
  <tr>
    <td width="33%"><img src="docs/media/shots/start-classic.jpg" alt="Windows 7 style Start menu"></td>
    <td width="33%"><img src="docs/media/shots/start-grid.jpg" alt="Grid Start menu"></td>
    <td width="33%"><img src="docs/media/shots/start-full.jpg" alt="Full screen Start menu"></td>
  </tr>
</table>

</details>

<details>
<summary><b>Tray and notifications</b></summary>

<br>

- Every notification area icon, including the ones Windows 11 draws itself (network, battery,
  Bluetooth, input language, the bell). Drag the ones you want onto the bar.
- Windows' icons are yours to set up: on hover, Sound, Network or Battery panels; on click, mute,
  Wi-Fi, power mode or anything else.
- The microphone and *Keep awake* as icons of their own, always there or only while they matter;
  the bell turns Do not disturb on and off.
- Z LAG Dock's own notification panel and banners, in your design's look, with Do not disturb,
  a calendar and quick reply.
- A volume indicator over the bar, and Windows 8.1's charms bar on Win+C.

<img src="docs/media/shots/tray.jpg" alt="Windows 7 style tray with the hidden icons panel open" width="60%">

</details>

<details>
<summary><b>Widgets</b></summary>

<br>

| Widget | Shows |
| --- | --- |
| **Clock** | Time and date, calendar, extra time zones |
| **Now playing** | Cover, title, controls and audio waves (Space plays or pauses, the wheel sets the volume) |
| **Volume** | Volume, microphone, output device and per-app mixer |
| **System** | CPU, GPU, temperatures, memory, disk, network, battery |
| **Battery** | Charge, time left, power draw, power mode, what drains it |
| **Network** | Wi-Fi signal, name or speed; address and live speeds on hover |
| **Weather** | Current conditions and the next hours |
| **AI usage** | Plan limits, spend or balance of more than 40 providers: Claude, Codex, Cursor, Copilot, Antigravity, Gemini, Grok, OpenRouter, the Anthropic and OpenAI APIs... |
| **Display** | Brightness of every screen; contrast, input, refresh rate and HDR where supported |
| **Bluetooth** | On / off and connected devices with their battery |
| **Keyboard layout** | The input language; a click changes it |
| **Peripheral battery** | Mouse, keyboard, headset or gamepad, Bluetooth or USB receivers |
| **Notifications** | How many wait, and Do not disturb |
| **Show desktop** | As a strip or an icon, anywhere |
| **Meetings** | Next meeting with a countdown and one-click Join, from Outlook or your calendar |

Every widget has its own options and hover panel; right-click → *Configure widget…* opens them
beside it.

<img src="docs/media/shots/widgets.jpg" alt="Widgets in glass bubbles with a hover panel open" width="100%">

</details>

<img src="docs/media/shots/settings.jpg" alt="Z LAG Dock Settings on the Templates page: Windows 7, 8.1, 10 and 11" width="100%">

<img src="docs/media/divider.svg" alt="" width="100%">

## Light on your PC

The bar and Settings are native Rust + [Slint](https://slint.dev): no web view, and events
instead of polling.

| Private memory | CPU, nothing moving | CPU, every widget live |
| :---: | :---: | :---: |
| ~26 MB | 0 % | ~0.2 % |

<sub>Measured on the maintainer's PC. Settings only runs while its window is open.</sub>

<img src="docs/media/divider.svg" alt="" width="100%">

## FAQ

<details>
<summary><b>Does it change Windows?</b></summary>

<br>

No system files are touched. Z LAG Dock hides the taskbar while it runs and brings it back when it
quits; full-screen games and videos hide the bar. With Z LAG Dock's banners on, it turns off Windows'
own banners per app (notifications still reach the notification center) and turns them back on
when you go back. Starting with Windows adds a startup entry and a scheduled task for your user;
the uninstaller removes both.

</details>

<details>
<summary><b>My taskbar didn't come back</b></summary>

<br>

If Z LAG Dock was killed, run:

```
%LOCALAPPDATA%\Z LAG Dock\Z LAG Dock.exe --restore-taskbar
```

</details>

<details id="windows-warns-me-or-defender-removes-it">
<summary><b>Windows warns me, or Defender removes it</b></summary>

<br>

Z LAG Dock isn't code-signed yet (see [Code signing](#code-signing)), so Windows doesn't know the
publisher. SmartScreen: *More info → Run anyway*. Microsoft Defender may quarantine `Z LAG Dock.exe`
as `Trojan:Win32/Bearfoos.A!ml`: a false positive (`!ml` is a machine-learning guess about an
unsigned program that starts with Windows and listens for the Win key). Restore it in *Windows
Security → Virus & threat protection → Protection history*,
[report it to Microsoft](https://www.microsoft.com/en-us/wdsi/filesubmission), or
[build it yourself](#build-from-source).

</details>

<details>
<summary><b>How do I uninstall it?</b></summary>

<br>

*Settings → Apps → Installed apps → Z LAG Dock → Uninstall*, or run the install command again and
choose *Uninstall*. Your taskbar comes back; your settings stay in `%APPDATA%\Z LAG Dock` in case you
return.

</details>

<img src="docs/media/divider.svg" alt="" width="100%">

## Security and privacy

- **No accounts, no telemetry.** Z LAG Dock connects to GitHub (updates), [Open-Meteo](https://open-meteo.com)
  (weather), your AI providers (AI usage widget, with the sign-ins their apps keep on your PC, or
  keys kept in Windows' Credential Manager; a second account's sign-in stays in Z LAG Dock's own
  folder until you use that account), and the calendars you add (meetings widget). Outlook and
  Logitech G HUB are read on your own PC, never online.
- **Built in the open.** Every release is built from this repository by
  [GitHub Actions](.github/workflows/release.yml), never on a personal machine.

### Code signing

Free code signing provided by [SignPath.io](https://signpath.io), certificate by
[SignPath Foundation](https://signpath.org), once the project is approved; until then releases
are unsigned. Author, reviewer and approver: [Joansitoh](https://github.com/Joansitoh).

<img src="docs/media/divider.svg" alt="" width="100%">

## Build from source

You need Windows 10 or 11 (x64), [Rust](https://rustup.rs) (MSVC), and
[NSIS](https://nsis.sourceforge.io) 3 for the installer.

```sh
git clone https://github.com/MrPcGamerYT/ZLagDock.git
cd ZLagDock
cargo run -p zlagdock-dock --profile quick -- --dev-overlay   # the bar, without touching your taskbar
cargo run -p zlagdock-dock --profile quick -- --settings      # Settings
cargo test -p zlagdock-core -p zlagdock-dock                  # tests
cargo build --release -p zlagdock-dock                        # then the installer:
makensis -DVERSION=<version> installer\installer.nsi
```

| Folder | |
| --- | --- |
| [`apps/dock`](apps/dock) | `Z LAG Dock.exe`: the bar, Start menus, tray, widgets and Settings: Rust + Slint on Win32 |
| [`crates/core`](crates/core) | Shared backend: windows, tray, notifications, media, system, devices, settings |
| [`installer`](installer) | The NSIS installer, and [`install.ps1`](install.ps1) the one-line install |

How it all fits together: [docs/architecture.md](docs/architecture.md) (Spanish). What's next:
[ROADMAP.md](ROADMAP.md). Want to help? Read [CONTRIBUTING.md](CONTRIBUTING.md); `scripts\new-widget.ps1`
scaffolds a widget. Translations live in [`apps/dock/lang`](apps/dock/lang): one JSON file per
language, English text → translation; `node scripts/i18n-extract.mjs` lists every text. Fixes from
native speakers are very welcome.

<img src="docs/media/divider.svg" alt="" width="100%">

## License

[MIT](LICENSE) © Joansitoh and Z LAG Dock contributors. [Third-party notices](THIRD-PARTY.md).

<div align="center">
<a href="https://slint.dev"><img src="docs/media/made-with-slint.png" alt="Made with Slint" height="64"></a>
</div>
