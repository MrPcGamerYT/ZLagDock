# NOTICE — Z LAG Dock

Z LAG Dock is based on **[lumbak](https://github.com/Joansitoh/lumbak)**,
by Joansitoh and lumbak contributors, used under the MIT License
(see [LICENSE](LICENSE)) and redistributed with its copyright notice.

Branding (Z LAG Dock / ZLagDock name, Z logo icon, `ZLagDock.exe`),
packaging (NSIS installer, release workflow) and the changes listed
below are by the Z LAG Dock contributors (MrPcGamerYT).

Differences from upstream lumbak in this edition:

- Product rebrand: `ZLagDock.exe`, settings under `%APPDATA%\ZLagDock`,
  releases and updates from `MrPcGamerYT/ZLagDock`.
- The Settings panel is included **without** its settings-backup
  feature (the "Your setups" save/export/import page), removed at the
  maintainer's request.
- The logon scheduled task also repeats every minute as a temporary
  watchdog (see `crates/core/src/shell/autostart.rs`).

Third-party notices for bundled dependencies: [THIRD-PARTY.md](THIRD-PARTY.md).
