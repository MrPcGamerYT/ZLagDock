<p align="center">
  <img src="docs/media/banner.svg" alt="Z LAG Dock" width="100%">
</p>

<p align="center">
  <a href="https://github.com/MrPcGamerYT/ZLagDock/releases/latest"><img src="docs/media/button-download.svg" alt="Download for Windows" height="48"></a>&nbsp;&nbsp;
  <a href="https://buymeacoffee.com/joancabrera"><img src="docs/media/button-coffee.svg" alt="Buy me a coffee" height="48"></a>
</p>

<img src="docs/media/divider.svg" alt="" width="100%">

## What it is

Z LAG Dock is a free, open-source replacement for the Windows taskbar, Start menu, tray and
notification banners on Windows 10 and 11. It is written in Rust with [Slint](https://slint.dev),
so it runs as one small executable with no web view.

You choose the look: a classic Windows bar, a floating dock, a full-width bar, or a minimal bar
with only the clock. Every part can be changed separately: the bar, the Start menu, the tray,
the widgets and the notifications.

## Install

Open PowerShell and run:

```powershell
irm https://raw.githubusercontent.com/MrPcGamerYT/ZLagDock/main/install.ps1 | iex
```

It installs for your user only (no admin rights) and starts Z LAG Dock with Windows. Run the same
command again to update, repair or remove it. The script downloads the latest release from this
repository and checks its SHA-256 hash before it runs the installer. You can read it first:
[`install.ps1`](install.ps1).

Prefer to do it yourself? Download `ZLagDock_<version>_x64-setup.exe` from
[Releases](https://github.com/MrPcGamerYT/ZLagDock/releases) and run it.

- `$env:ZLAGDOCK_STABLE = 1` installs the latest stable release instead of the latest nightly.
- `$env:ZLAGDOCK_YES = 1` skips the questions and uses the defaults.

## Features

- **Designs.** Windows 7, 8.1, 10 and 11 styles, a floating dock, a full bar and a minimal bar.
- **Taskbar.** Apps grouped by program, window previews on hover, media and volume controls,
  drag a file onto an app to open it there, and folders for groups of pinned apps.
- **Start menus.** Classic, tiled, grid, full screen, quick search or side panel, opened with the
  Win key or the Start button. Search covers apps, Settings pages, files and folders.
- **Tray and notifications.** All tray icons, our own notification banners with quick reply, a
  volume indicator, and Do Not Disturb.
- **Widgets.** Clock, media, volume, system stats, battery, network, weather, displays,
  Bluetooth, peripheral batteries, notifications and calendar meetings.
- **Setups.** Save your whole configuration and share it as a file.
- **Languages.** 14 languages, from English to 한국어.

## Light on your PC

The bar and Settings are native Rust and Slint, and they react to events instead of polling.
When nothing is moving, the bar uses no CPU. Settings only runs while its window is open.

## FAQ

**Does it change Windows?**
No system files are changed. Z LAG Dock hides the taskbar while it runs and shows it again when it
quits. Full-screen apps hide the bar. Startup is set up for your user only, and the uninstaller
removes it.

**My taskbar didn't come back.**
If Z LAG Dock was closed unexpectedly, run this from PowerShell:

```
%LOCALAPPDATA%\Z LAG Dock\Z LAG Dock.exe --restore-taskbar
```

**Windows warns me, or Defender removes it.**
The app isn't code-signed yet, so Windows doesn't know its publisher. On the SmartScreen warning,
choose *More info → Run anyway*. Defender may flag `Z LAG Dock.exe` as `Trojan:Win32/Bearfoos.A!ml`.
That is a false positive caused by an unsigned program that starts with Windows. You can restore
the file in *Windows Security → Virus & threat protection → Protection history*, report it to
Microsoft, or [build it yourself](#build-from-source).

**How do I uninstall it?**
Use *Settings → Apps → Installed apps → Z LAG Dock → Uninstall*, or run the install command again
and pick *Uninstall*. Your settings stay in `%APPDATA%\Z LAG Dock` in case you come back.

## Privacy

- No account, no telemetry.
- Z LAG Dock connects to GitHub for updates, to [Open-Meteo](https://open-meteo.com) for weather,
  and to the AI providers and calendars you add to their widgets.
- Each release is built from this repository by
  [GitHub Actions](.github/workflows/release.yml).

Code signing is planned through [SignPath Foundation](https://signpath.org), once the project is
approved.

## Build from source

You need Windows 10 or 11 (x64), [Rust](https://rustup.rs) with the MSVC toolchain, and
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

| Folder | Contents |
| --- | --- |
| [`apps/dock`](apps/dock) | The bar, Start menus, tray, widgets and Settings |
| [`crates/core`](crates/core) | Shared backend: windows, tray, notifications, media, system, settings |
| [`installer`](installer) | The NSIS installer and the one-line install script |

More details: [architecture](docs/architecture.md) (Spanish), [roadmap](ROADMAP.md) and
[contributing](CONTRIBUTING.md). Translations live in [`apps/dock/lang`](apps/dock/lang), one JSON
file per language.

## License

[MIT](LICENSE). See also [third-party notices](THIRD-PARTY.md).
