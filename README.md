# Z LAG Dock

Neon dock that totally replaces the Windows taskbar on Windows 10 and 11,
with the same Z Start menu on both (Z button and Windows key), dock
notification popups and history panel, tray icons in the dock, and optional
see-through File Explorer windows. Used by the Z LAG OS playbook.

## Install
Run `ZLagDockSetup.exe` (build it with `build-setup.ps1`), or:

Open PowerShell as administrator in the unzipped folder:

    powershell -ExecutionPolicy Bypass -File .\install.ps1

Use `-NoExplorer` or `-NoDock` to install only one part. Settings and Uninstall
are in Control Panel > Appearance and Personalization > Z LAG Dock.

## Updates
The dock checks this repository's latest GitHub release once a day in the
background (Settings > Updates turns it off, "Check now" or right-clicking
the Z button checks immediately). Nothing installs by itself: a newer
version is offered as a popup, and clicking it downloads `ZLagDockSetup.exe`,
verifies its published SHA-256 when there is one, and runs it quietly
elevated.

## Release
Either push a tag such as `v6.0.1`, or run the **Build and release** workflow
manually (Actions > Build and release > Run workflow) and type the version
into its textbox, e.g. `v6.0.1`. That one textbox value becomes both the
release tag and the real software version stamped into `ZLagDock.exe` and
`ZLagDockSetup.exe` (file properties, installer title and Settings) — the
workflow refuses to publish if an EXE reports a different version. GitHub
Actions builds the program with `./build-setup.ps1 -Version <version>` and
publishes `ZLagDockSetup.exe`, `ZLagDock.zip` and their SHA-256 files.

## Testing the stock feel on a VM
`tests/stock_test.ps1` only runs on a GitHub runner or a test VM (it installs,
changes policies and uninstalls). In CI use the **Visual test (stock feel)**
workflow. In a fresh Windows 10/11 VM, as administrator:

    .\build-setup.ps1 -Version 6.0.1
    .\ZLagDockSetup.exe /quiet
    powershell -ExecutionPolicy Bypass -File .\tests\stock_test.ps1 -Installed

It checks that the Windows taskbar never shows, the same Start menu opens on
both systems (Z button and Windows key), Win+N opens the dock panel, the
stock taskbar/Start/notification settings are hidden and this Control Panel
page is the only way to configure or remove the dock. Screenshots and a
results table land in `visual-output\`; the script exits non-zero on any
failed check and finishes by uninstalling (pass `-SkipUninstall` to keep
the dock installed).
