# Contributing to Z LAG Dock

Thanks for your interest in Z LAG Dock! Bug reports, ideas, translations and code are all welcome.
This guide explains how to report problems, how to get the project running, and what we look
for in a pull request, so your time is well spent.

By contributing you agree that your work is released under the project's [MIT License](LICENSE).

**Contents**

1. [Reporting bugs](#reporting-bugs)
2. [Suggesting features](#suggesting-features)
3. [Setting up](#setting-up)
4. [How the code is organized](#how-the-code-is-organized)
5. [Guidelines](#guidelines)
6. [Pull requests](#pull-requests)
7. [Use of AI](#use-of-ai)
8. [Versions and releases](#versions-and-releases)

## Reporting bugs

Search the [issues](https://github.com/MrPcGamerYT/ZLagDock/issues) first: someone may already have
reported it. If so, add what's different about your case instead of a "+1" (use the 👍 reaction
for that).

A good report has:

- **Z LAG Dock's version**: it's at the bottom of *Settings → General*.
- **Windows version** (e.g. Windows 11 24H2) and **your monitors**: how many, their scaling and
  refresh rate.
- **Steps to reproduce**, what you expected and what happened instead.
- **A screenshot or a short clip** for anything visual.
- If it's a regression: the last version where it worked.

Two quick checks before reporting:

- **Is it Z LAG Dock?** If a third-party app misbehaves (a tray icon's menu, a game, a launcher),
  see whether the same happens with the Windows taskbar. If it does, it's not a Z LAG Dock bug.
- **Taskbar gone after a crash?** Run `%LOCALAPPDATA%\Z LAG Dock\Z LAG Dock.exe --restore-taskbar`
  and include what happened before the crash in your report.
- **Did it crash?** Attach `%APPDATA%\Z LAG Dock\crash.log`: it says where in the code it stopped.

## Suggesting features

Open an issue that describes **the problem you want solved**, not only the solution you have
in mind. That makes it easier to find the design that fits Z LAG Dock best.

**Please discuss a feature in an issue before writing code for it.** Small fixes can go
straight to a pull request, but new features, new widgets and larger changes need agreement on
the approach first, so nobody's work gets turned down at review.

Things we'll most likely decline:

- Features that keep the CPU busy while nothing on screen changes.
- Options that only make sense for a very small number of people.
- A new dependency for something a few lines of code can do.
- Large refactors or style-only rewrites that weren't discussed first.

New to the project? Issues labeled
[`good first issue`](https://github.com/MrPcGamerYT/ZLagDock/labels/good%20first%20issue) and
[`help wanted`](https://github.com/MrPcGamerYT/ZLagDock/labels/help%20wanted) are good places to start.
Leave a comment saying you're on it, so two people don't fix the same thing.

## Setting up

You need Windows 10 or 11 (x64) and:

- [Rust](https://rustup.rs) stable with the MSVC toolchain (it needs the Microsoft C++ Build
  Tools)
- [NSIS](https://nsis.sourceforge.io) 3, only to build the installer

```sh
git clone https://github.com/MrPcGamerYT/ZLagDock.git
cd Z LAG Dock
```

Every command runs from the repository root:

| Command | What it does |
| --- | --- |
| `cargo run -p zlagdock-dock --profile quick -- --dev-overlay` | Builds and runs the dock with `--dev-overlay`, which leaves your taskbar alone. The `quick` profile is release speed without LTO: a change in Rust takes seconds, one in a `.slint` file a few minutes (use `live.ps1` for those). |
| `cargo run -p zlagdock-dock --profile quick -- --settings` | Opens Settings. While the dock runs, starting it again (no flags) opens Settings too. |
| `cargo run -p zlagdock-dock --profile quick -- --dev-overlay --config-dir apps/dock/dev/widgets` | The dock with one of every widget, without touching your own settings. |
| `.\scripts\live.ps1 --settings` | The fastest way to look at a change (any of the flags above work). The `.slint` files are read from disk, so a change there needs no build; one in Rust takes about 20 seconds. |
| `cargo test -p zlagdock-core -p zlagdock-dock` | The tests. CI runs them too. |
| `.\scripts\new-widget.ps1 <type> "Name" "Nombre"` | Scaffolds a widget type from `scripts/widget-template/` and registers it everywhere (`-DryRun` to preview). |
| `cargo build --release -p zlagdock-dock` then `makensis -DVERSION=6.6.0 installer\installer.nsi` | Writes `target/release/bundle/nsis/ZLagDock_<version>_x64-setup.exe`. |

Good to know:

- **Shell mode.** Without `--dev-overlay` (`cargo run -p zlagdock-dock --profile quick`) the dock
  hides the taskbar, reserves the screen edge and hosts the tray icons. Only one shell-mode dock
  can run at a time, so quit an installed Z LAG Dock first. Stop it with
  `taskkill /IM ZLagDock.exe` (without `/F`) so it gives the taskbar back.
- **One exe, two windows.** Settings is the same `Z LAG Dock.exe` started with `--settings`, in its
  own process. It and the dock share `%APPDATA%\Z LAG Dock\settings.json`: change an option in
  Settings and the running dock picks it up.

## How the code is organized

```
apps/
  dock/          Z LAG Dock.exe (Rust + Slint): the dock, and Settings with `--settings`
    src/         main.rs, app.rs (the main loop), platform/ (Win32 + rendering), bar/ (the dock
                 window, magnifier, glass), apps/ (app icons), popups/ (menus, previews, Start,
                 notifications, banners, charms, volume indicator, the quick widget editor),
                 tray.rs, widgets/ (one file per widget, options/<type>.json), settings_app/
                 (the Settings window, one file per page)
    ui/          the .slint files, in the same folders; kit/ is the UI kit Settings is built on
    assets/      the icon, What's new (news.json)
crates/
  core/          zlagdock-core, the backend both apps share (no UI): shell/ (windows, taskbar,
                 tray, run at startup), media/ (now playing, audio levels, volume),
                 sources/ (AI usage: ai/, one file per provider; system stats, batteries and
                 devices, notifications, wallpaper, weather...), update (new versions),
                 bus, settings
installer/       the NSIS script and sidebar image
docs/            architecture.md, installer.md
assets/          the app logo
```

The Rust crates are one Cargo workspace (one `Cargo.lock`, one `target/`).
[docs/architecture.md](docs/architecture.md) (in Spanish) explains
how everything fits together, including **how to add a widget**.

### Adding a widget, in short

1. `.\scripts\new-widget.ps1 uptime "Uptime" "Tiempo encendido"` creates a minimal working
   widget (it shows a text) and registers it in the dock and core.
2. Declare the options once in `apps/dock/src/widgets/options/<type>.json`: defaults and
   migration come from it. Then edit `apps/dock/src/widgets/<type>.rs` (what the card shows:
   implement `Widget`) and `apps/dock/ui/widgets/<type>.slint` (how it's drawn). Its form in the
   widget editor is `apps/dock/src/popups/quick/<type>.rs` with `ui/quick/<type>.slint`.
3. Run the dock with `--config-dir apps/dock/dev/widgets` to see it, and the tests before the
   pull request. The test `widget_types_agree` tells you if a registry is missing your type.

In a popover, react to clicks with `action("id", value)` in Slint and `Widget::pop_action` in
Rust instead of hit-testing coordinates. Open an issue before writing a new widget (see
[Suggesting features](#suggesting-features)).

## Guidelines

Z LAG Dock replaces a part of Windows that is always on screen, so it has to be light and never get
in the way. These rules come from that:

- **Idle means idle.** With nothing moving, Z LAG Dock should use 0 % CPU. Redraw only what changed,
  and only while something animates.
- **React to events, don't poll.** Use the OS notification when there is one. If there truly
  isn't, poll as slowly as you can and leave a comment saying why and what would replace it.
- **Never block the dock's UI thread** with network calls, WinRT calls or heavy icon work. Do it
  on a worker thread and come back with `slint::invoke_from_event_loop` or a bus `Event`.
- **Keep changes small and focused.** Fix the cause, not the symptom. Prefer what the standard
  library, Windows or an existing dependency already provides.
- **One source for each setting.** A widget option is declared once in
  `apps/dock/src/widgets/options/<type>.json`. A setting outside a widget lives in
  `crates/core/src/settings.rs`. Migrate old settings instead of breaking them.
- **A broken widget never takes Settings down.** Options that fail to migrate are kept as saved.
  Keep it that way.
- **Every string in English and Spanish.** Both strings sit side by side and the `lang` setting
  picks one. Settings' UX rules (where
  an option goes, how to name it) are in [`.claude/skills/Z LAG Dock-ux`](.claude/skills/Z LAG Dock-ux/SKILL.md).
- **Test the logic you add** (parsing, layout, formatting) with a small unit test next to it.
- **Match the style around you**: naming, comment tone, how errors are handled.

## Pull requests

1. Branch from `main`, and keep each pull request about **one thing**.
2. Run `cargo test -p zlagdock-core -p zlagdock-dock`, and try your change by hand: the dock with
   `--dev-overlay`, Settings with `--settings` (see [Setting up](#setting-up)).
3. In the description, say **what** changed, **why**, and **how you tested it**. For visual
   changes, add before/after screenshots or a short clip.
4. Review your own diff before asking anyone else to.

CI builds the installer for every pull request. You can download it from the run's artifacts
and try the change on a real install.

Commit messages: a short summary line in the imperative, with the area first
(`Tray: send WM_CONTEXTMENU to old-style icons`), a blank line, then the *why*, including what
you measured or tried when it matters.

Opening a pull request doesn't guarantee it will be merged. Discussing it first in an issue
gives it the best chance.

## Use of AI

You may use AI tools to help you write code, but **you are responsible for every line you
submit** and must understand it well enough to explain it and change it during review.

- Write pull request descriptions and review replies yourself. The reviewers are people and
  want to hear from you. Using a translator is fine.
- If you share AI-generated text (an analysis, a summary), put it in a quote block and say
  that it is AI-generated.
- Pull requests opened by autonomous agents with no human behind them will be closed.

## Versions and releases

- **Versions** follow [SemVer](https://semver.org): `major.minor.patch`, and `-nightly.build` on a
  nightly. `0.5.0-nightly.356` is the 356th commit, on the way to `0.5.0`, which comes after all of
  its nightlies.
- **Nightly builds.** Every push to `main` builds the installer and publishes it as a GitHub
  pre-release.
- **Stable releases** are published by hand: *Actions → Build installer → Run workflow*, choose
  `main` or the tag of the nightly you tested, and tick *Publish a stable release*. It's built
  again with its own version, so don't untick *Set as a pre-release* on a nightly.
- **The next version** is worked out by CI: after `0.5.0` come the `0.5.1` nightlies. To jump to a
  new minor or major, change the version in `apps/dock/Cargo.toml`.
- **How many are kept.** The 7 newest nightlies and the 3 newest stable releases. A new one of
  each kind deletes the oldest of its own kind, never of the other.
- **Release notes** come from [`CHANGELOG.md`](CHANGELOG.md), in English. A change people will
  notice adds its line there, in the same commit, under today's date and *New*, *Improved* or
  *Fixed*: one sentence on what they can do now or what no longer goes wrong, not how it's done.
  Changes nobody notices (docs, refactors, tests) add none. A nightly lists the lines since the
  build before it; a stable release, all since the last stable one.
- **Updates.** Settings checks GitHub Releases when it opens and shows an *Update available*
  card in the sidebar, and installs it in one click. In *Settings → General* you choose between
  all updates (the default) and stable releases only.

## Be kind

Assume good intent, be patient with newcomers, and keep discussions about the work. Thank you
for helping make Z LAG Dock better!
