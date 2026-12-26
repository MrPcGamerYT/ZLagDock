# Installs Z LAG Dock. Run as the signed-in user, elevated.
#   .\install.ps1              dock HOSTED INSIDE explorer.exe + neon File Explorer (default:
#                              the dock runs in-process in File Explorer via the one-shot loader)
#   .\install.ps1 -NoHosted    dock as a standalone ZLagDock.exe process instead
#   .\install.ps1 -NoExplorer  hosted dock only
#   .\install.ps1 -Hosted      (accepted, already the default) dock inside explorer.exe
#   .\install.ps1 -NoDock      neon File Explorer only
#Requires -RunAsAdministrator
param([switch]$NoDock, [switch]$NoExplorer, [switch]$Hosted, [switch]$NoHosted)
# The shipped experience is the dock living inside File Explorer: hosted
# unless explicitly opted out with -NoHosted.
$Hosted = $Hosted -or (-not $NoHosted)
$ErrorActionPreference = 'Continue'

function Set-ThemeValue {
    param([string]$Path, [string]$Name, $Value, [string]$Type = 'DWord')
    if (-not (Test-Path -LiteralPath $Path)) { New-Item -Path $Path -Force | Out-Null }
    New-ItemProperty -LiteralPath $Path -Name $Name -Value $Value -PropertyType $Type -Force -ErrorAction SilentlyContinue | Out-Null
}
# Park+hide+layer the stock taskbar cross-process (used around
# the Explorer restart below so the reinstall window never
# shows the stock bar; the loader repeats this the moment it
# starts and the hosted clamp owns it after).
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ZLagTrayPark {
    private struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] private class MonitorInfo { public int CbSize; public Rect Monitor; public Rect Work; public uint Flags; }
    [DllImport("user32.dll")] private static extern IntPtr FindWindow(string c, string t);
    [DllImport("user32.dll")] private static extern IntPtr FindWindowEx(IntPtr p, IntPtr a, string c, string t);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr w, out Rect r);
    [DllImport("user32.dll")] private static extern bool SetWindowPos(IntPtr w, IntPtr a, int x, int y, int cx, int cy, uint f);
    [DllImport("user32.dll")] private static extern bool ShowWindow(IntPtr w, int c);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] private static extern IntPtr GetWindowLongPtr(IntPtr w, int i);
    [DllImport("user32.dll", EntryPoint = "SetWindowLongPtrW")] private static extern IntPtr SetWindowLongPtr(IntPtr w, int i, IntPtr v);
    [DllImport("user32.dll")] private static extern bool SetLayeredWindowAttributes(IntPtr w, uint k, byte a, uint f);
    [DllImport("user32.dll")] private static extern IntPtr MonitorFromWindow(IntPtr w, uint f);
    [DllImport("user32.dll", CharSet = CharSet.Auto)] private static extern bool GetMonitorInfo(IntPtr m, MonitorInfo i);
    private static void One(IntPtr w) {
        if (w == IntPtr.Zero) { return; }
        Rect r; if (!GetWindowRect(w, out r)) { return; }
        int parkY = r.Bottom - 2;
        try {
            IntPtr mon = MonitorFromWindow(w, 2);
            MonitorInfo mi = new MonitorInfo(); mi.CbSize = Marshal.SizeOf(mi);
            if (mon != IntPtr.Zero && GetMonitorInfo(mon, mi)) { parkY = mi.Monitor.Bottom - 2; }
        } catch { }
        try { if (r.Top < parkY) { SetWindowPos(w, new IntPtr(-1), r.Left, parkY, 0, 0, 0x91u); } else { ShowWindow(w, 0); } } catch { }
        try {
            IntPtr ex = GetWindowLongPtr(w, -20);
            if ((ex.ToInt64() & 0x80000) == 0) { SetWindowLongPtr(w, -20, new IntPtr(ex.ToInt64() | 0x80000)); }
            SetLayeredWindowAttributes(w, 0, 0, 2);
        } catch { }
    }
    public static void ParkAll() {
        try { One(FindWindow("Shell_TrayWnd", null)); } catch { }
        try {
            IntPtr w = FindWindow("Shell_SecondaryTrayWnd", null);
            while (w != IntPtr.Zero) { One(w); w = FindWindowEx(w, IntPtr.Zero, "Shell_SecondaryTrayWnd", null); }
        } catch { }
    }
}
'@

function Park-StockTray {
    try { [ZLagTrayPark]::ParkAll() } catch { }
}


$fxTaskbar = -not $NoDock
$fxExplorer = -not $NoExplorer
$assets = Join-Path $PSScriptRoot 'assets'
$ZLagKey = 'HKLM:\SOFTWARE\Z-LAG-OS'
if (-not (Test-Path -LiteralPath $ZLagKey)) { New-Item -Path $ZLagKey -Force | Out-Null }
$shellIcons = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\Shell Icons'

$toolDir = Join-Path $env:ProgramFiles 'Z LAG\Dock'
$tool = Join-Path $toolDir 'ZLagDock.exe'
$startMenu = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs'
$toolLink = Join-Path $startMenu 'Z LAG Dock.lnk'
$undoLink = Join-Path $startMenu 'Remove Z LAG Dock.lnk'
$taskName = 'Z-LAG Dock'
$eventTaskName = 'Z-LAG Dock (explorer-restart)'
# Hosted mode: the dock lives inside explorer.exe (StartAllBack-style).
# Explorer creates it via a COM shell service object where supported
# (Windows 10); a one-shot loader injects once and exits elsewhere.
$bandGuid = '{7C3A9E52-4D6B-4F1A-9E8D-2B5C6A7D8E9F}'
$bandKey = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\DeskBands'
$ssoKey = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects'
$ssoDelayKey = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad'
$bhoKey = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\Browser Helper Objects'
$hostDll = Join-Path $toolDir 'ZLagDockHost.dll'
$loaderExe = Join-Path $toolDir 'ZLagDockLoader.exe'
$regasm = Join-Path $env:SystemRoot 'Microsoft.NET\Framework64\v4.0.30319\RegAsm.exe'
$appKey = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\ZLagDock'   # older builds
# Built into Control Panel, not listed as an app.
$panelId = '{6F0B7C2E-3A44-4E0B-9C7D-5A1C0E8B2F31}'
$panelClass = "HKLM:\SOFTWARE\Classes\CLSID\$panelId"
$panelItem = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ControlPanel\NameSpace\$panelId"

function Copy-WithRetry {
    param([string]$From, [string]$To)
    for ($try = 1; $try -le 4; $try++) {
        try { Copy-Item -LiteralPath $From -Destination $To -Force -ErrorAction Stop; return $true }
        catch { Start-Sleep -Seconds 1 }
    }
    return $false
}

# Start clean, so unticking an effect on a reinstall removes it.
Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue
Unregister-ScheduledTask -TaskName 'Z-LAG Dock (watch)' -Confirm:$false -ErrorAction SilentlyContinue
Unregister-ScheduledTask -TaskName $eventTaskName -Confirm:$false -ErrorAction SilentlyContinue
# Any earlier loader (watch-era or hung) ends now, wherever it
# was started from -- replacing files alone never restarts a
# running process, and no separate loader may outlive an install.
Stop-Process -Name ZLagDockLoader -Force -ErrorAction SilentlyContinue
if (Test-Path -LiteralPath $tool) {
    Start-Process -FilePath $tool -ArgumentList '--stop' -Wait
    Start-Sleep -Seconds 2
    Stop-Process -Name ZLagDock -Force -ErrorAction SilentlyContinue
    Stop-Process -Name ZLagDockLoader -Force -ErrorAction SilentlyContinue   # hosted loader stragglers (one-shot now)
    Start-Process -FilePath $tool -ArgumentList '--restore' -Wait
    & (Join-Path $PSScriptRoot 'dock_policy.ps1') -Remove
}
Remove-Item -LiteralPath $toolLink, $undoLink -Force -ErrorAction SilentlyContinue
# Unregister a previously hosted band (and restart Explorer so its
# copy of the DLL unloads) before the folder is replaced.
# Loader-era hosted installs leave no DeskBand value behind, so also
# treat the Hosted registry flag / a present host DLL as "was hosted":
# without the restart the old DLL stays loaded and locked in Explorer
# while the folder is replaced, corrupting the update (missing logo,
# settings shortcut pointing at a deleted exe).
$wasHosted = ((Get-ItemPropertyValue -LiteralPath $bandKey -Name $bandGuid -ErrorAction SilentlyContinue) -ne $null) `
    -or ([string](Get-ItemPropertyValue -LiteralPath $ZLagKey -Name 'Hosted' -ErrorAction SilentlyContinue) -eq '1') `
    -or (Test-Path -LiteralPath $hostDll)
if (Test-Path -LiteralPath $hostDll) { & $regasm /u /nologo $hostDll 2>$null | Out-Null }
Remove-ItemProperty -LiteralPath $bandKey -Name $bandGuid -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath "$ssoKey\$bandGuid" -Recurse -Force -ErrorAction SilentlyContinue
Remove-ItemProperty -LiteralPath $ssoDelayKey -Name 'ZLagDock' -Force -ErrorAction SilentlyContinue
Remove-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\ShellServiceObjectDelayLoad' -Name 'ZLagDock' -Force -ErrorAction SilentlyContinue   # pre-fix junk key
Remove-Item -LiteralPath "$bhoKey\$bandGuid" -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath "HKLM:\SOFTWARE\Classes\CLSID\$bandGuid" -Recurse -Force -ErrorAction SilentlyContinue
if ($wasHosted) {
    Park-StockTray
    Stop-Process -Name explorer -Force -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 3
    Start-Process explorer.exe
    # Park the new shell's bar the instant it exists; the
    # dock takes over when registration + the loader run
    # below finish (never release it to the screen).
    for ($i = 0; $i -lt 20; $i++) { Park-StockTray; Start-Sleep -Milliseconds 250 }
}
for ($try = 1; $try -le 3; $try++) {
    Remove-Item -LiteralPath $toolDir -Recurse -Force -ErrorAction SilentlyContinue
    if (-not (Test-Path -LiteralPath $toolDir)) { break }
    Start-Sleep -Seconds 1
}
Remove-Item -LiteralPath $appKey, $panelClass, $panelItem -Recurse -Force -ErrorAction SilentlyContinue
Remove-ItemProperty -LiteralPath $ZLagKey -Name 'FxInstalled' -ErrorAction SilentlyContinue

foreach ($index in '3', '4') { Remove-ItemProperty -LiteralPath $shellIcons -Name $index -Force -ErrorAction SilentlyContinue }

$toolArguments = @()
if ($fxTaskbar) { $toolArguments += '--dock' }
if ($fxExplorer) { $toolArguments += '--glass' }

if ($toolArguments) {
    try {
        New-Item -ItemType Directory -Path $toolDir -Force | Out-Null
        # A release ships the program ready built; from source it is compiled here.
        $prebuilt = Join-Path $PSScriptRoot 'ZLagDock.exe'
        # The shipped build's real version, stamped into ZLagDock.exe.
        # Any install-time rebuild must carry it too: an unstamped hosted
        # DLL reports 6.0.0 forever, so the updater keeps offering the
        # version that is already installed as if it were new.
        $installVersion = ''
        if (Test-Path -LiteralPath $prebuilt) { $installVersion = [string](Get-Item -LiteralPath $prebuilt).VersionInfo.FileVersion }
        if (Test-Path -LiteralPath $prebuilt) { [void](Copy-WithRetry $prebuilt $tool) }
        elseif ($Hosted) { & (Join-Path $PSScriptRoot 'build.ps1') -Output $tool -Version $installVersion -HostedDll $hostDll }
        else { & (Join-Path $PSScriptRoot 'build.ps1') -Output $tool -Version $installVersion }
        Copy-Item -LiteralPath (Join-Path $assets 'zlogo.png'), (Join-Path $assets 'folder.ico') -Destination $toolDir -Force
        if ($fxExplorer) {
            foreach ($index in '3', '4') { Set-ThemeValue $shellIcons $index (Join-Path $toolDir 'folder.ico') 'String' }
        }
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'dock_policy.ps1') -Destination $toolDir -Force

        # Sign-in start, once, with no watchdog: a plain AtLogOn task
        # runs the starter a single time at every sign-in and exits.
        # Hosted mode: the starter is the one-shot loader. Where
        # Explorer honors the deskband shell service object below it
        # creates the dock itself in-process and the loader's
        # injection is a guarded no-op that exits at once; where the
        # shell ignores that enrollment (Windows 11) the loader
        # injects once and exits -- there is no repetition, no retry
        # chain and no resident helper of any kind. Mid-session
        # Explorer crashes are covered by the event-triggered task
        # below (Application Error 1000 for explorer.exe) firing the
        # same one-shot starter; clean restarts without a fault rely
        # on the shell-service-object enrollment.
        # Stock mode: the task launches the standalone tool itself.
        if ($Hosted) {
            $action = New-ScheduledTaskAction -Execute $loaderExe -Argument ('"' + $hostDll + '"')
        } else {
            $action = New-ScheduledTaskAction -Execute $tool -Argument ($toolArguments -join ' ')
        }
        if ($action) {
            $trigger = New-ScheduledTaskTrigger -AtLogOn
            $principal = New-ScheduledTaskPrincipal -GroupId 'S-1-5-32-545' -RunLevel Limited
            $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
                -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew -Priority 0 -StartWhenAvailable
            try {
                Register-ScheduledTask -TaskName $taskName -Action $action -Trigger $trigger -Principal $principal `
                    -Settings $settings -Force -ErrorAction Stop | Out-Null
            } catch {
                # A rejected registration must never abort the install.
                try { Register-ScheduledTask -TaskName $taskName -Action $action -Trigger (New-ScheduledTaskTrigger -AtLogOn) -Principal $principal -Settings $settings -Force -ErrorAction Stop | Out-Null } catch { }
            }
        }

        # Explorer-crash start, once, still no watchdog: a plain
        # event-triggered task (nothing resident) runs the same
        # one-shot starter when Explorer faults -- Application Error
        # 1000 for explorer.exe. The loader parks the new shell's
        # bar and injects, or exits at once where the shell already
        # recreated the band itself. A clean restart produces no
        # fault event and relies on the enrollment below.
        if ($action) {
            try {
                $escExe = $action.Execute.Replace('&', '&amp;').Replace('<', '&lt;').Replace('>', '&gt;')
                $escArgs = $action.Arguments.Replace('&', '&amp;').Replace('<', '&lt;').Replace('>', '&gt;')
                $eventTaskXml = @"
<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Name>Z-LAG Dock (explorer-restart)</Name>
    <URI>\Z-LAG Dock (explorer-restart)</URI>
    <Description>One-shot: fires the Z-LAG Dock starter when Explorer crashes (Application Error 1000). Nothing resident; the starter exits after its single run.</Description>
  </RegistrationInfo>
  <Triggers>
    <EventTrigger>
      <Enabled>true</Enabled>
      <Subscription>&lt;QueryList&gt;&lt;Query Id="0" Path="Application"&gt;&lt;Select Path="Application"&gt;*[System[Provider[@Name='Application Error'] and (EventID=1000)] and EventData[Data[@Name='AppName']='explorer.exe']]&lt;/Select&gt;&lt;/Query&gt;&lt;/QueryList&gt;</Subscription>
    </EventTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <GroupId>S-1-5-32-545</GroupId>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <ExecutionTimeLimit>PT5M</ExecutionTimeLimit>
    <Priority>0</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>$escExe</Command>
      <Arguments>$escArgs</Arguments>
    </Exec>
  </Actions>
</Task>
"@
                # Hard-capped registration via schtasks /xml (a
                # separate code path from the Register-ScheduledTask
                # cmdlet, which stalled on CI runners after this task
                # was added): wait at most 25 s, then kill the child --
                # a wedged Task Scheduler service can never hang the
                # install itself.
                $tmpXml = Join-Path $env:TEMP 'zlag-event-task.xml'
                $regLog = Join-Path $env:TEMP 'zlag-eventreg.log'
                try {
                    [IO.File]::WriteAllText($tmpXml, $eventTaskXml, [Text.Encoding]::Unicode)
                    $regOut = Join-Path $env:TEMP 'zlag-eventreg.out'
                    $regErr = Join-Path $env:TEMP 'zlag-eventreg.err'
                    $regProc = Start-Process schtasks -ArgumentList ('/create /tn "Z-LAG Dock (explorer-restart)" /xml "' + $tmpXml + '" /f') -PassThru -NoNewWindow -RedirectStandardOutput $regOut -RedirectStandardError $regErr -ErrorAction Stop
                    $regState = 'TIMEOUT-KILLED after 25s'
                    if (-not $regProc.WaitForExit(25000)) { try { $regProc.Kill() } catch { } } else { $regState = 'exit=' + $regProc.ExitCode }
                    $regText = ''
                    foreach ($f in $regOut, $regErr) {
                        if (Test-Path -LiteralPath $f) { $regText += ((Get-Content -LiteralPath $f -Raw -ErrorAction SilentlyContinue) -replace '\s+', ' ') }
                    }
                    if ($regText.Length -gt 300) { $regText = $regText.Substring(0, 300) }
                    [IO.File]::AppendAllText($regLog, "$regState $regText`r`n")
                    Remove-Item -LiteralPath $regOut, $regErr -Force -ErrorAction SilentlyContinue
                } catch {
                    try { [IO.File]::AppendAllText($regLog, "THREW $($_.Exception.Message)`r`n") } catch { }
                }
                Remove-Item -LiteralPath $tmpXml -Force -ErrorAction SilentlyContinue
            } catch { }
        }

        if ($Hosted) {
            # Explorer loads the dock itself: the class implements
            # IOleCommandTarget and is enrolled as a shell service
            # object (AutoStart), so every shell startup creates it
            # in-process. No loader process or task is involved.
            $prebuiltDll = Join-Path $PSScriptRoot 'ZLagDockHost.dll'
            if (Test-Path -LiteralPath $prebuiltDll) { [void](Copy-WithRetry $prebuiltDll $hostDll) }
            $prebuiltLoader = Join-Path $PSScriptRoot 'ZLagDockLoader.exe'
            if (Test-Path -LiteralPath $prebuiltLoader) { [void](Copy-WithRetry $prebuiltLoader $loaderExe) }
            if (-not (Test-Path -LiteralPath $hostDll) -or -not (Test-Path -LiteralPath $loaderExe)) {
                & (Join-Path $PSScriptRoot 'build.ps1') -Output $tool -Version $installVersion -HostedDll $hostDll -LoaderExe $loaderExe
            }
            # Register the COM class (RegAsm /codebase points the
            # CLSID at this DLL via mscoree) and enroll it under
            # ShellServiceObjects with AutoStart so Explorer
            # creates the dock in-process at every shell startup where
            # the shell honors it. Nothing polls or retries after that:
            # the AtLogOn task above fires the one-shot loader once per
            # sign-in and exits; no watchdog chain, nothing resident.
            if (Test-Path -LiteralPath $regasm) { & $regasm /codebase /nologo $hostDll 2>$null | Out-Null }
            # Canonical shell-service-object threading model
            # (RegAsm writes "Both"; SSOs are Apartment).
            Set-ThemeValue "HKLM:\SOFTWARE\Classes\CLSID\$bandGuid\InProcServer32" 'ThreadingModel' 'Apartment' 'String'
            Set-ThemeValue "$ssoKey\$bandGuid" 'AutoStart' '' 'String'
            Set-ThemeValue $ssoDelayKey 'ZLagDock' $bandGuid 'String'
            Set-ThemeValue $ZLagKey 'Hosted' 1
        }

        $undo = Join-Path $toolDir 'Remove Z LAG Dock.cmd'
        $undoLines = @(
            '@echo off',
            'fltmc >nul 2>&1 || (powershell -NoProfile -Command "Start-Process -Verb RunAs -FilePath ''%~f0''" & exit /b)',
            ('schtasks /delete /tn "' + $taskName + '" /f >nul 2>&1'),
            'schtasks /delete /tn "Z-LAG Dock (watch)" /f >nul 2>&1',
            ('schtasks /delete /tn "' + $eventTaskName + '" /f >nul 2>&1'),
            '"%~dp0ZLagDock.exe" --stop',
            'timeout /t 2 /nobreak >nul',
            'taskkill /f /im ZLagDock.exe >nul 2>&1',
            '"%~dp0ZLagDock.exe" --restore',
            "reg delete `"$($shellIcons -replace '^HKLM:', 'HKLM')`" /v 3 /f >nul 2>&1",
            "reg delete `"$($shellIcons -replace '^HKLM:', 'HKLM')`" /v 4 /f >nul 2>&1",
            ('reg delete "' + ($panelClass -replace '^HKLM:', 'HKLM') + '" /f >nul 2>&1'),
            ('reg delete "' + ($panelItem -replace '^HKLM:', 'HKLM') + '" /f >nul 2>&1'),
            'powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0dock_policy.ps1" -Remove',
            'echo Z LAG Dock removed. The Windows taskbar is back.',
            'timeout /t 3 >nul 2>&1',
            'cd /d "%SystemRoot%"',
            'start "" /min cmd /c "ping -n 3 127.0.0.1 >nul & rd /s /q "%~dp0.""')
        if ($Hosted) {
            $undoLines += ('reg delete "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\' + $bandGuid + '" /f >nul 2>&1')
            $undoLines += ('reg delete "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad" /v ZLagDock /f >nul 2>&1')
            $undoLines += ('reg delete "HKLM\SOFTWARE\Classes\CLSID\' + $bandGuid + '" /f >nul 2>&1')
            $undoLines += 'taskkill /f /im ZLagDockLoader.exe >nul 2>&1'
            $undoLines += 'taskkill /f /im explorer.exe >nul 2>&1'
            $undoLines += 'timeout /t 2 /nobreak >nul'
            $undoLines += 'start explorer.exe'
        }
        Set-Content -LiteralPath $undo -Encoding Ascii -Value $undoLines

        Set-ThemeValue $panelClass '(default)' 'Z LAG Dock' 'String'
        Set-ThemeValue $panelClass 'InfoTip' 'Taskbar, Start menu, notifications and File Explorer look' 'String'
        Set-ThemeValue $panelClass 'System.ControlPanel.Category' '1' 'String'   # Appearance and Personalization
        Set-ThemeValue "$panelClass\DefaultIcon" '(default)' "$tool,0" 'String'
        Set-ThemeValue "$panelClass\Shell\Open\Command" '(default)' ('"' + $tool + '" --settings') 'String'
        Set-ThemeValue $panelItem '(default)' 'Z LAG Dock' 'String'
        Set-ThemeValue $ZLagKey 'FxInstalled' 1
        if ($fxTaskbar) { & (Join-Path $PSScriptRoot 'dock_policy.ps1') }

        if ($Hosted) {
            # One-shot, at install time only: inject the dock into the
            # already-running Explorer so it appears right now (a
            # guarded no-op when the shell service object already
            # loaded it). The loader exits at once and nothing
            # watches afterwards. Later Explorer starts recreate the dock
            # via the enrolled shell service object where honored, else
            # via the sign-in task at the next sign-in.
            try { Start-Process -FilePath $loaderExe -ArgumentList ('"' + $hostDll + '"') -WindowStyle Hidden } catch { }
        } elseif ($action) { Start-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue }
    } catch {
        Write-Output ('[Z-LAG] Z LAG Dock was not installed: ' + $_.Exception.Message)
        exit 1
    }
}
exit 0
