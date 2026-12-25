# Z LAG Dock

**Every Windows taskbar. And a dock. And the Start menu, tray and notifications to go with it.**

Z LAG Dock replaces the Windows 10/11 taskbar with a dock that is yours to
change: its design, what sits on it, and what Start finds. It is built on
[lumbak](https://github.com/Joansitoh/lumbak) (MIT, by Joansitoh) — see
[NOTICE.md](NOTICE.md) — rebranded as Z LAG Dock.

## Install

Download `ZLagDockSetup.exe` (or `ZLagDock_<version>_x64-setup.exe`) from
[Releases](https://github.com/MrPcGamerYT/ZLagDock/releases) and run it, or
in PowerShell:

```powershell
irm https://raw.githubusercontent.com/MrPcGamerYT/ZLagDock/main/install.ps1 | iex
```

That downloads the newest release from this repository only, checks the
installer against the SHA-256 GitHub lists for it, and runs it. Options:
`$env:ZLAGDOCK_STABLE = 1` for the newest stable release only,
`$env:ZLAGDOCK_YES = 1` for no questions when installing or updating.

Then right-click the bar → **Settings** to pick a design. Z LAG Dock tells
you when a new version is out and updates itself in one click.

## Features

- **Templates and designs.** Windows 7, 8.1, 10 and 11 as they were, a
  floating dock, a full bar, a grid and a minimal one. One click sets it
  all; then change any piece. Six looks (Liquid Glass, Clear, Frosted,
  Midnight, Black, White) with your accent colour, tint, blur and opacity.
- **The taskbar.** Apps grouped as Windows does, thumbnails with peek,
  media and volume controls on them, drag a file onto an app to drop it
  there, pinned apps, folders on the bar (grid, stack, fan or icon), and
  right-click menus.
- **Start.** One Start menu per design, on the Win key: classic, tiles,
  grid, full screen, quick search or side panel. Search finds apps,
  Settings pages, files and folders.
- **Tray and notifications.** Every tray icon (including the ones Windows
  11 draws itself), notification banners with quick reply, a volume
  indicator, and the dock's own notification panel. On Windows 10 the volume
  icon first tries the real stock flyout (`sndvol.exe -f`), falling back to this panel.
- **Widgets.** Clock, music, volume, system, battery, network, weather
  and more, on the bar or in bubbles, each with its own options.
- **Settings panel.** The full native Settings app (`ZLagDock.exe
  --settings`): Templates, Look, Dock, Widgets, Folders, Start, Tray,
  Notifications, Alt+Tab and General. In this edition the panel has **no
  settings-backup/export feature** (upstream's "Your setups" page is
  removed).

## Light on your PC

Native Rust + Slint, events instead of polling: no timer runs while
nothing moves, and nothing polls faster than the display refresh while
something animates. Z LAG Dock is its own process, so explorer.exe does
not grow; the CI `memory` job logs explorer.exe's working set before and
after starting the dock, the dock's own working set, and its idle CPU on
every run (Actions → CI → memory → step summary).

The "at log on" scheduled task also repeats every minute as a
**temporary watchdog**: it launches the dock, which exits at once when
already running, so a crashed or killed dock comes back within a minute
instead of at next sign-in. Remove the repetition once sign-in hiding is
verified on a real Windows 11 machine.

## Uninstall and restore

Uninstall from the installer (`uninstall.exe` in the install folder) or
Settings → General. To just give the stock taskbar back without
uninstalling: `ZLagDock.exe --restore-taskbar`.

Note: settings live under `%APPDATA%\ZLagDock`. The previous C#-based
ZLagDock's settings do not carry over, as this is a new codebase.

## Build from source

On Windows with Rust stable and NSIS:

```powershell
cargo build --release -p zlagdock-dock
makensis -DVERSION=6.3.0 installer\installer.nsi
```

`ZLagDock.exe` lands in `target\release\`, the installer in
`target\release\bundle\nsis\`. Tests: `cargo test -p zlagdock-core -p
zlagdock-dock`. Releases are cut by `.github/workflows/release.yml`
(tag a `v*` version or run it by hand and type the version); the version
typed there is stamped into `ZLagDock.exe` and the installer, and the
workflow refuses to publish if the EXE reports a different one.

## License

[MIT](LICENSE) © Joansitoh and lumbak contributors; © Z LAG Dock
contributors for the rebrand and packaging. Based on
[lumbak](https://github.com/Joansitoh/lumbak) — see [NOTICE.md](NOTICE.md)
and [THIRD-PARTY.md](THIRD-PARTY.md).
