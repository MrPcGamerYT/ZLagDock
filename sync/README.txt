Apply on MrPcGamerYT/Z-LAG-OS branch arena/56c57b32-z-lag-os (was d9f11e6):

  git apply zlag-os-sync.patch
  git add -A && git commit   # then push

Contains: updated src/Executables dock sources (dock/notify/start/settings,
dock_policy.ps1), new zlag_update.cs + zlag_version.cs, build_dock.ps1
source list, rebuilt zlag-dock-src.zip. ZLagDockSetup.exe must be rebuilt
from these sources on a Windows machine (build-setup.ps1 -Version 6.0.1).

Also included: one-line fix in tests/visual_test.ps1 (theirs) - the maximized
check measured GetWindowRect on $notepad.MainWindowHandle, which is null
after the Windows 11 Notepad Store-app handover, so fills=False and the
behaviour check recorded an error on win11-remove even though the dock
behaved. It now measures the handed-over $window like d9f11e6 intended.

Refreshed: includes DPI/resolution sync (PerMonitorV2 + live DPI), emoji-safe
notification text, and the Win11 Win+N hook-thread fix. All 18 stock checks
green on windows-2022 + windows-2025 runners (run 51511788067).

Refreshed again: total shell replacement (Win+A/S/Q/W/B/T, Win+Tab and Alt+Tab
switcher ours; stock surfaces never show). 24/24 stock checks green.
