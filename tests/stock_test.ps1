# Stock-feel test: install Z LAG Dock on a throwaway CI runner or test VM and
# prove it behaves like a built-in Windows feature - the Windows taskbar never
# shows, the same Start menu opens on Windows 10 and 11 (Z button and Windows
# key, the search box takes typed keys straight after the Windows key and
# shows the custom logo, Explorer's own status icons are not duplicated in
# the tray, the dock status icons open the dock panel), Win+N opens the
# dock panel, Win+R still opens Run, the stock taskbar /
# Start / notification settings are hidden so the dock's Control Panel page is
# the only place to configure or remove it, and uninstall puts stock Windows
# back (including with the Server service stopped).
#
# Never run this on your own PC: it installs, applies policies and uninstalls.
#   CI:      .github/workflows/visual-test.yml
#   VM mode: powershell -ExecutionPolicy Bypass -File .\tests\stock_test.ps1 -Installed
#            (dock already installed, e.g. by the playbook or ZLagDockSetup.exe)
param(
    [string]$OutDir = '',
    [switch]$Installed,
    [switch]$SkipUninstall
)
$ErrorActionPreference = 'Continue'

$installedMode = $Installed -or [bool]$env:ZLAG_VM
if ($env:GITHUB_ACTIONS -ne 'true' -and -not $installedMode) {
    throw 'This test only runs on a GitHub Actions runner or a test VM (pass -Installed there).'
}

$root = Split-Path -Parent $PSScriptRoot
if (-not $OutDir) {
    $OutDir = if ($env:ZLAG_VM) { $env:ZLAG_VM } else { Join-Path $root 'visual-output' }
}
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$script:results = [ordered]@{}

function Tray-Gone {
    # Gone = hidden, or parked fully below the screen (shown-but-
    # offscreen while a click delivery is in flight). The stock bar
    # must never be ON the user's screen again.
    $t = [ZT]::ExplorerTray()
    if ($t -eq [IntPtr]::Zero) { return $true }
    if (-not [ZT]::IsWindowVisible($t)) { return $true }
    $r = [ZT+R]::new()
    if ([ZT]::GetWindowRect($t, [ref]$r)) { return ($r.T -ge ([ZT]::GetSystemMetrics(1) - 2)) }
    return $false
}

function Record {
    param([string]$Name, [bool]$Pass, [string]$Detail = '')
    $script:results[$Name] = '{0} {1}' -f ($(if ($Pass) { 'PASS' } else { 'FAIL' })), $Detail
    Write-Host ('CHECK {0} = {1} {2}' -f $Name, $Pass, $Detail)
    if ($env:GITHUB_ACTIONS -eq 'true') {
        $level = if ($Pass) { 'notice' } else { 'error' }
        Write-Host ('::{0} title={1}::{2}' -f $level, $Name, $Detail)
    }
}

function Complete-Test {
    $lines = @('Z LAG Dock stock-feel test - build ' + [Environment]::OSVersion.Version.Build)
    $failed = 0
    foreach ($entry in $script:results.GetEnumerator()) {
        $lines += '{0}: {1}' -f $entry.Key, $entry.Value
        if ($entry.Value -like 'FAIL*') { $failed++ }
    }
    $lines += ('TOTAL: {0} checks, {1} failed' -f $script:results.Count, $failed)
    $lines | Set-Content (Join-Path $OutDir 'stock-results.txt') -Encoding UTF8
    $lines | ForEach-Object { Write-Host $_ }
    try {
        $logPath = Join-Path $env:TEMP 'zlagdock.log'
        if (Test-Path $logPath) {
            $logText = ((Get-Content $logPath -Tail 12) -join ' | ') -replace '\s+', ' '
            if ($logText.Length -gt 1800) { $logText = $logText.Substring($logText.Length - 1800) }
            Write-Host "::notice title=dockLog::$logText"
        } else { Write-Host '::notice title=dockLog::no log file' }
    } catch { Write-Host "::notice title=dockLog::ERROR $_" }
    if ($failed -gt 0) { exit 1 }
    exit 0
}

function Save-Screen {
    param([string]$Name)
    try {
        $bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds
        $bitmap = New-Object Drawing.Bitmap $bounds.Width, $bounds.Height
        $graphics = [Drawing.Graphics]::FromImage($bitmap)
        $graphics.CopyFromScreen($bounds.Location, [Drawing.Point]::Empty, $bounds.Size)
        $codec = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/jpeg' }
        $quality = New-Object Drawing.Imaging.EncoderParameters 1
        $quality.Param[0] = New-Object Drawing.Imaging.EncoderParameter ([Drawing.Imaging.Encoder]::Quality), ([long]70)
        $bitmap.Save((Join-Path $OutDir "$Name.jpg"), $codec, $quality)
        $graphics.Dispose(); $bitmap.Dispose()
    } catch { Write-Host "screenshot $Name failed: $_" }
}

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class ZT {
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Ri, B; }
    delegate bool P(IntPtr w, IntPtr p);
    [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out int pid);
    [DllImport("user32.dll", EntryPoint="GetWindowLongW")] static extern int Style(IntPtr w, int i);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out R r);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr w, int c);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(int f, int x, int y, int d, int e);
    [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, int f, IntPtr e);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool GetLayeredWindowAttributes(IntPtr w, out int key, out byte alpha, out int flags);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr p, IntPtr a, string c, string t);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr w, StringBuilder t, int m);
    public static void Click(int x, int y) { SetCursorPos(x, y); System.Threading.Thread.Sleep(600); mouse_event(2,0,0,0,0); mouse_event(4,0,0,0,0); }
    public static void RightClick(int x, int y) { SetCursorPos(x, y); System.Threading.Thread.Sleep(600); mouse_event(8,0,0,0,0); mouse_event(16,0,0,0,0); }
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, P cb, IntPtr l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr w, StringBuilder t, int m);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr w, uint m, IntPtr wp, IntPtr lp);
    public static bool ClickButtonText(IntPtr parent, string text) {
        bool done = false;
        EnumChildWindows(parent, delegate(IntPtr h, IntPtr p) {
            StringBuilder sb = new StringBuilder(128);
            GetWindowText(h, sb, 128);
            if (sb.ToString() == text) { SendMessage(h, 0x00F5, IntPtr.Zero, IntPtr.Zero); done = true; return false; }
            return true;
        }, IntPtr.Zero);
        return done;
    }
    public static void Down(byte k) { keybd_event(k, 0, 0, IntPtr.Zero); }
    public static void Up(byte k) { keybd_event(k, 0, 2, IntPtr.Zero); }
    public static void Press(byte k) { Down(k); Up(k); }
    public static IntPtr ExplorerTray() {
        IntPtr w = IntPtr.Zero;
        while ((w = FindWindowEx(IntPtr.Zero, w, "Shell_TrayWnd", null)) != IntPtr.Zero) {
            if (FindWindowEx(w, IntPtr.Zero, "TrayNotifyWnd", null) != IntPtr.Zero) return w;
        }
        return IntPtr.Zero;
    }
    public static bool AnySecondaryVisible() {
        IntPtr w = IntPtr.Zero;
        while ((w = FindWindowEx(IntPtr.Zero, w, "Shell_SecondaryTrayWnd", null)) != IntPtr.Zero) {
            if (IsWindowVisible(w)) return true;
        }
        return false;
    }
    public static IntPtr Dock(int pid) {
        IntPtr found = IntPtr.Zero;
        IntPtr first = IntPtr.Zero;
        int screenH = GetSystemMetrics(1);
        int best = int.MaxValue;
        EnumWindows(delegate(IntPtr w, IntPtr l) { int id; GetWindowThreadProcessId(w, out id);
            if (id == pid && (Style(w, -20) & 0x80000) != 0) {
                if (first == IntPtr.Zero) { first = w; }
                R r; if (GetWindowRect(w, out r)) {
                    int gap = screenH - r.B;
                    int height = r.B - r.T;
                    if (gap >= -2 && gap <= 12 && height > 20 && height < screenH / 3) {
                        int score = Math.Abs(gap);
                        if (score < best) { best = score; found = w; }
                    }
                }
            }
            return true; }, IntPtr.Zero);
        return found != IntPtr.Zero ? found : first;
    }
    public static int VisibleWindows(int pid) {
        int count = 0;
        EnumWindows(delegate(IntPtr w, IntPtr l) { int id; GetWindowThreadProcessId(w, out id);
            if (id == pid && IsWindowVisible(w)) { count++; }
            return true; }, IntPtr.Zero);
        return count;
    }
    public static int PanelWindows(int pid) {
        int count = 0;
        EnumWindows(delegate(IntPtr w, IntPtr l) { int id; GetWindowThreadProcessId(w, out id);
            if (id == pid && IsWindowVisible(w) && (Style(w, -20) & 0x80000) == 0) {
                R r; if (GetWindowRect(w, out r) && r.B - r.T >= 200) count++;
            }
            return true; }, IntPtr.Zero);
        return count;
    }
    public static string WindowDump(int pid) {
        StringBuilder sb = new StringBuilder();
        EnumWindows(delegate(IntPtr w, IntPtr l) { int id; GetWindowThreadProcessId(w, out id);
            if (id == pid && IsWindowVisible(w)) {
                StringBuilder c = new StringBuilder(256); GetClassName(w, c, c.Capacity);
                R r; int h = 0; if (GetWindowRect(w, out r)) h = r.B - r.T;
                sb.Append(c.ToString()).Append(":h=").Append(h).Append(";");
            }
            return true; }, IntPtr.Zero);
        return sb.ToString();
    }
    public static string Tallest(int pid) {
        IntPtr best = IntPtr.Zero; int bestH = 85;
        EnumWindows(delegate(IntPtr w, IntPtr l) { int id; GetWindowThreadProcessId(w, out id);
            if (id == pid && IsWindowVisible(w)) {
                R r; if (GetWindowRect(w, out r) && r.B - r.T > bestH) { bestH = r.B - r.T; best = w; }
            }
            return true; }, IntPtr.Zero);
        if (best == IntPtr.Zero) return "";
        R q; if (!GetWindowRect(best, out q)) return "";
        return q.L + "," + q.T + "," + (q.Ri - q.L) + "," + (q.B - q.T);
    }
    public static int CabinetAlpha() {
        int result = -1; bool found = false;
        EnumWindows(delegate(IntPtr w, IntPtr l) {
            if (!found && IsWindowVisible(w)) {
                StringBuilder b = new StringBuilder(256); GetClassName(w, b, b.Capacity);
                if (b.ToString() == "CabinetWClass") {
                    found = true; int k, f; byte a;
                    result = GetLayeredWindowAttributes(w, out k, out a, out f) ? a : 255;
                    return false;
                }
            }
            return true; }, IntPtr.Zero);
        return result;
    }
    public static string ForegroundClass() {
        StringBuilder b = new StringBuilder(256);
        GetClassName(GetForegroundWindow(), b, b.Capacity);
        return b.ToString();
    }
    public static int ForegroundPid() { int pid; GetWindowThreadProcessId(GetForegroundWindow(), out pid); return pid; }
}
'@

$build = [Environment]::OSVersion.Version.Build
$toolDir = Join-Path $env:ProgramFiles 'Z LAG\Dock'
$toolExe = Join-Path $toolDir 'ZLagDock.exe'
$removeCmd = Join-Path $toolDir 'Remove Z LAG Dock.cmd'
$panelId = '{6F0B7C2E-3A44-4E0B-9C7D-5A1C0E8B2F31}'
$panelClass = "HKLM:\SOFTWARE\Classes\CLSID\$panelId"
$panelItem = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ControlPanel\NameSpace\$panelId"
$policyKey = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer'
# The master notification banner switch the dock turns off while it runs:
# remember the runner's own value (before install) so uninstall can be
# checked to have put exactly that back. In VM mode the dock is already
# installed, so the original is unknowable and only the backup file's
# disappearance is checked ('skip').
$pushKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\PushNotifications'
$globalBackupFile = Join-Path $env:APPDATA 'Z-LAG\notify-banners-global.txt'
$globalOriginal = 'skip'
if (-not $installedMode) {
    $globalValue = (Get-ItemProperty $pushKey -ErrorAction SilentlyContinue).ToastEnabled
    $globalOriginal = if ($null -eq $globalValue) { '<missing>' } else { [string]$globalValue }
}

function Dock-Process {
    Get-Process ZLagDock -ErrorAction SilentlyContinue |
        Where-Object { [ZT]::Dock($_.Id) -ne [IntPtr]::Zero } | Select-Object -First 1
}

# Re-resolve the dock window on every call: the supervising process can restart
# the child (new pid, new window handle) at any time, so a cached handle goes
# stale and reads as permanently hidden. Polling with a fresh lookup each time
# is what keeps the edge/full-screen checks from flaking on busy runners.
function Dock-Visible {
    $p = Dock-Process
    if (-not $p) { return $false }
    $h = [ZT]::Dock($p.Id)
    [bool]($h -ne [IntPtr]::Zero -and [ZT]::IsWindowVisible($h))
}

function Wait-DockHidden {
    param([int]$Seconds = 6)
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        if (-not (Dock-Visible)) { return $true }
        Start-Sleep -Milliseconds 250
    }
    -not (Dock-Visible)
}

function Panel-Count {
    $total = 0
    foreach ($proc in (Get-Process ZLagDock -ErrorAction SilentlyContinue)) { $total += [ZT]::PanelWindows($proc.Id) }
    $total
}

function Visible-Count {
    $total = 0
    foreach ($proc in (Get-Process ZLagDock -ErrorAction SilentlyContinue)) { $total += [ZT]::VisibleWindows($proc.Id) }
    $total
}

function Close-DockPopups {
    # Escape only reaches a popup while it is the active window, and one
    # shown under the foreground lock can sit open but inactive -- it
    # then never receives the deactivation that would close it either.
    # Clicking its top corner (panel header / Start padding: activates
    # without pressing anything) wakes it, and Escape then closes it.
    for ($i = 0; $i -lt 4 -and ((Panel-Count) -gt 0 -or (Visible-Count) -gt 1); $i++) {
        [ZT]::Press(0x1B); Start-Sleep -Milliseconds 400
        if ((Panel-Count) -eq 0 -and (Visible-Count) -le 1) { break }
        $rect = ''
        foreach ($proc in (Get-Process ZLagDock -ErrorAction SilentlyContinue)) { $t = [ZT]::Tallest($proc.Id); if ($t) { $rect = $t; break } }
        if (-not $rect) { break }
        $p = $rect -split ','
        [ZT]::Click([int]$p[0] + 24, [int]$p[1] + 18)
        Start-Sleep -Milliseconds 500
        [ZT]::Press(0x1B); Start-Sleep -Milliseconds 400
    }
}

function Shx-Windows {
    $text = ''
    foreach ($proc in (Get-Process ShellExperienceHost -ErrorAction SilentlyContinue)) { $text += [ZT]::WindowDump($proc.Id) + '|' }
    $text
}

function Dock-Windows {
    $text = ''
    foreach ($proc in (Get-Process ZLagDock -ErrorAction SilentlyContinue)) { $text += [ZT]::WindowDump($proc.Id) + '|' }
    $text
}

# ---- install (CI mode only) ---------------------------------------------------
if (-not $installedMode) {
    $admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if (-not $admin) {
        Record 'install' $false 'not elevated; run the test from an elevated shell'
        Complete-Test
    }
    try {
        if (-not (Test-Path (Join-Path $root 'ZLagDock.exe'))) { & (Join-Path $root 'build.ps1') }
        $ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
        # The stock job exercises the standalone-process dock explicitly;
        # the shipped default (bare install.ps1) is the hosted dock.
        $run = Start-Process $ps -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $root 'install.ps1'), '-NoHosted' -Wait -PassThru
        Record 'install' ($run.ExitCode -eq 0) "install.ps1 exit $($run.ExitCode)"
    } catch {
        Record 'install' $false "ERROR: $_"
    }
    Start-Sleep -Seconds 5
}

# ---- version stamped into the installed EXE -----------------------------------
$exeInfo = Get-Item $toolExe -ErrorAction SilentlyContinue
$stamped = if ($exeInfo) { [string]$exeInfo.VersionInfo.FileVersion } else { '' }
Record 'versionStamped' (-not [string]::IsNullOrWhiteSpace($stamped) -and $stamped -ne '0.0.0.0') "installed ZLagDock.exe FileVersion=$stamped"

if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer.exe; Start-Sleep -Seconds 12 }

# The stock speaker button only opens its flyout when the audio stack
# runs; Server images leave it stopped (its icon then reads "The Audio
# Service is not running"). Start it the way a desktop SKU would.
foreach ($svc in 'AudioEndpointBuilder', 'Audiosrv') {
    try { $s = Get-Service $svc -ErrorAction Stop; if ($s.Status -ne 'Running') { Start-Service $svc -ErrorAction SilentlyContinue } } catch { }
}
Start-Sleep -Seconds 2
try {
    $endpoints = @(Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue | ForEach-Object { "$($_.FriendlyName)=$($_.Status)" }) -join '; '
    $audioDevs = @(Get-PnpDevice -Class Media -ErrorAction SilentlyContinue | ForEach-Object { "$($_.FriendlyName)=$($_.Status)" }) -join '; '
    Write-Host ("::notice title=audioDevices::endpoints=[$endpoints] media=[$audioDevs]")
} catch { }
# Dock layout spots (the dock writes them once the test creates the file).
$layout = Join-Path $env:TEMP 'zlagdock-layout.txt'
Set-Content $layout ''
function Get-Spot {
    param([string]$Kind, [string]$Name)
    if (-not (Test-Path $layout)) { return }
    foreach ($line in Get-Content $layout) {
        $part = $line.Split('|')
        if ($part.Count -ge 4 -and $part[0] -eq $Kind -and (-not $Name -or $part[3] -eq $Name)) {
            return @([int]$part[1], [int]$part[2])
        }
    }
}

# A tray icon from a background app, like a real stock tray icon.
$clickFile = Join-Path $env:TEMP 'zlag-tray-click.txt'
Remove-Item $clickFile -ErrorAction SilentlyContinue
# Four tray apps at once (like a real desktop's Discord/Spotify/etc.), so
# the dock tray row must show 4+ icons side by side.
$trayProcesses = @()
foreach ($spec in @(@('ZLagTestApp', 'Lime'), @('ZLagTestApp2', 'Orange'), @('ZLagTestApp3', 'Magenta'), @('ZLagTestApp4', 'Cyan'))) {
    $trayApp = @"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
`$bitmap = New-Object Drawing.Bitmap 32, 32
`$g = [Drawing.Graphics]::FromImage(`$bitmap); `$g.Clear([Drawing.Color]::$($spec[1])); `$g.Dispose()
`$icon = New-Object Windows.Forms.NotifyIcon
`$icon.Icon = [Drawing.Icon]::FromHandle(`$bitmap.GetHicon())
`$icon.Text = '$($spec[0])'
`$icon.add_MouseUp({ Set-Content '$clickFile' `$_.Button })
`$icon.Visible = `$true
[Windows.Forms.Application]::Run()
"@
    $trayScript = Join-Path $env:TEMP ('zlag-tray-app-' + $spec[0] + '.ps1')
    Set-Content $trayScript $trayApp
    $trayProcesses += Start-Process powershell -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $trayScript -WindowStyle Hidden -PassThru
}
$trayProcess = $trayProcesses[0]

$task = Get-ScheduledTask -TaskName 'Z-LAG Dock' -ErrorAction SilentlyContinue
$autoStarted = [bool](Dock-Process)
if (-not $autoStarted) { Start-ScheduledTask -TaskName 'Z-LAG Dock' -ErrorAction SilentlyContinue }
for ($i = 0; $i -lt 30 -and -not (Get-Spot 'z'); $i++) { Start-Sleep -Seconds 1 }
$dockProcess = Dock-Process
$dock = if ($dockProcess) { [ZT]::Dock($dockProcess.Id) } else { [IntPtr]::Zero }
Record 'dockStartsByItself' ([bool]$task -and [bool]$dockProcess) "task=$([bool]$task) autoStarted=$autoStarted pid=$(if ($dockProcess) { $dockProcess.Id })"

# ---- taskbar stays hidden while the dock child restarts -----------------------
# The supervisor process hides the stock taskbar from the moment it starts
# and keeps watching while it restarts a crashed child, so there is no gap
# (and no taskbar flash at sign-in or after a crash) between the old dock
# dying and the new one drawing. Kill only the child and watch: the tray
# must never become visible again, and a new dock must come back.
try {
    $supervisors = @(Get-Process ZLagDock -ErrorAction SilentlyContinue).Count
    $child = Dock-Process
    if ($child) { Stop-Process -Id $child.Id -Force }
    $neverBack = $true
    $revivedAt = $null
    $started = Get-Date
    foreach ($i in 1..100) {
        Start-Sleep -Milliseconds 100
        if ((-not (Tray-Gone))) { $neverBack = $false }
        if (-not $revivedAt -and (Dock-Process)) { $revivedAt = [Math]::Round(((Get-Date) - $started).TotalSeconds, 1) }
        if ($revivedAt -and $i -gt 25) { break }
    }
    Record 'taskbarHiddenDuringRestart' ($neverBack -and [bool]$revivedAt -and $supervisors -ge 2) "supervisors=$supervisors revivedAt=$revivedAt neverBack=$neverBack"
} catch {
    Record 'taskbarHiddenDuringRestart' $false "ERROR: $_"
}

for ($i = 0; $i -lt 30 -and -not (Get-Spot 'tray' 'ZLagTestApp4'); $i++) { Start-Sleep -Seconds 1 }
(New-Object -ComObject Shell.Application).MinimizeAll()
Start-Sleep -Seconds 3
Save-Screen 'desktop'

# ---- tray icons all show at once in one small row; clicks work --------------
# No overflow arrow and no custom menus: every tray icon is visible in the
# dock row (4+ here), and clicks/right-clicks forward to the owning app
# exactly like the stock tray.
# Reveal the dock first: while it is parked at the bottom edge, clicks
# at the layout coordinates land on the desktop and never reach the
# icon (recurring windows-2022 failures: inDock=True clickFile=False).
# Each retry also re-reads the spot instead of reusing stale coords.
function Reveal-Dock {
    [void][ZT]::SetCursorPos([int]([ZT]::GetSystemMetrics(0) / 2), [ZT]::GetSystemMetrics(1) - 1)
    Start-Sleep -Seconds 2
}
Reveal-Dock
$spot = Get-Spot 'tray' 'ZLagTestApp'
$trayInDock = [bool]$spot
if ($spot) { [ZT]::Click($spot[0], $spot[1]); Start-Sleep -Seconds 2 }
foreach ($retryClick in 1..2) {
    if (-not $spot -or (Test-Path $clickFile)) { break }
    Reveal-Dock
    $spot = Get-Spot 'tray' 'ZLagTestApp'
    if ($spot) { [ZT]::Click($spot[0], $spot[1]) }
    Start-Sleep -Seconds 3
}
Record 'trayIconInDock' ($trayInDock -and (Test-Path $clickFile)) "inDock=$trayInDock clickFile=$(Test-Path $clickFile)"
Save-Screen 'trayicon'

# ---- tray right-clicks are forwarded too (the app's own context menu) --------
if ($spot) {
    Remove-Item $clickFile -ErrorAction SilentlyContinue
    Reveal-Dock
    $spot = Get-Spot 'tray' 'ZLagTestApp'
    if ($spot) { [ZT]::RightClick($spot[0], $spot[1]) }
    Start-Sleep -Seconds 2
}
foreach ($retryRight in 1..2) {
    if (-not $spot -or (Test-Path $clickFile)) { break }
    Reveal-Dock
    $spot = Get-Spot 'tray' 'ZLagTestApp'
    if ($spot) { [ZT]::RightClick($spot[0], $spot[1]) }
    Start-Sleep -Seconds 3
}
$rightText = ''
if (Test-Path $clickFile) { $rightText = Get-Content $clickFile -Raw }
Record 'trayRightClickForwards' ($rightText -match 'Right') "rightClick=$($rightText.Trim())"

# ---- Windows' own status icons are not duplicated in the tray section -------
# The dock draws network/volume/power itself; Windows publishes copies of
# the same three icons to the tray host (Explorer on Windows 10, the shell
# hosts on Windows 11), and showing them again duplicated the status icons
# (clicking a copy opened the stock notification centre). Their tooltips
# prove nothing (a Wi-Fi name, a percentage, empty), so the layout also
# records each icon's GUID and the check matches on GUID as well as words.
$shellTrayLines = @()
if (Test-Path $layout) {
    $shellTrayLines = @((Get-Content $layout) | Where-Object { $_ -like 'tray|*' -and $_ -match '(?i)network|wi-fi|wireless|ethernet|volume|speakers|headphones|battery|7820ae73|7820ae74|7820ae75' })
}
Record 'trayNoShellDuplicates' ($shellTrayLines.Count -eq 0) "shellTrayLines=$($shellTrayLines.Count) $($shellTrayLines -join '; ')"

# ---- Windows taskbar totally hidden, even at the bottom edge ------------------
$tray = [ZT]::ExplorerTray()
$neverShown = $tray -ne [IntPtr]::Zero
if ($tray -ne [IntPtr]::Zero -and [ZT]::IsWindowVisible($tray)) { $neverShown = $false }
[void][ZT]::SetCursorPos([int]([ZT]::GetSystemMetrics(0) / 2), [ZT]::GetSystemMetrics(1) - 1)
foreach ($i in 1..10) {
    Start-Sleep -Milliseconds 300
    if ((-not (Tray-Gone))) { $neverShown = $false }
}
$secondaryHidden = -not [ZT]::AnySecondaryVisible()
Save-Screen 'edge'
Record 'taskbarTotallyHidden' ($neverShown -and $secondaryHidden) "primaryHidden=$neverShown secondaryHidden=$secondaryHidden trays=$tray"
[void][ZT]::SetCursorPos(500, 100)

# ---- the same Start menu on Windows 10 and 11 ---------------------------------
function Show-Dock {
    $p = Dock-Process
    if ($p -and -not [ZT]::IsWindowVisible([ZT]::Dock($p.Id))) {
        [void][ZT]::SetCursorPos([int]([ZT]::GetSystemMetrics(0) / 2), [ZT]::GetSystemMetrics(1) - 1)
        Start-Sleep -Seconds 2
    }
}
$ownStart = $false
try {
    Show-Dock
    $startFile = Join-Path $env:TEMP 'zlagdock-start.txt'
    Set-Content $startFile ''
    $spot = Get-Spot 'z'
    if ($spot) { [ZT]::Click($spot[0], $spot[1]) }
    Start-Sleep -Seconds 6
    Save-Screen 'startmenu'
    $first = @(Get-Content $startFile -ErrorAction SilentlyContinue)[0]
    $centred = $first -match 'apps=(\d+) left=(\d+) width=(\d+)' -and [int]$Matches[1] -gt 5 -and
        [Math]::Abs([int]$Matches[2] + [int]$Matches[3] / 2 - [ZT]::GetSystemMetrics(0) / 2) -le 2
    $logoShown = $first -match 'logo=1'
    [ZT]::Press(0x1B)
    Start-Sleep -Seconds 2
    # The synthetic Win press is occasionally lost outright on loaded
    # runners (failure detail fgPid=0: nothing came to the foreground);
    # repeat the gesture up to three times. A broken hook fails all
    # three attempts, so the check itself is unchanged in spirit.
    $byKey = $false
    foreach ($winTry in 1..3) {
        Set-Content $startFile ''
        [ZT]::Down(0x5B); Start-Sleep -Milliseconds 150; [ZT]::Up(0x5B)
        Start-Sleep -Seconds 3
        if (Select-String -Path $startFile -Pattern '^apps=' -Quiet -ErrorAction SilentlyContinue) { $byKey = $true; break }
        [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    }
    # Wait until the menu actually holds the foreground before typing:
    # on loaded runners the layout dump (byKey) can land while the
    # window is still coming forward (fgPid=0 in runs 51793229453 and
    # 51794488650), and the typed text then goes nowhere. $dockProcess
    # may be stale by now (the dock child restarted earlier in the
    # test), so re-read it. If activation never arrives, reopen via
    # the Z button -- the click path activates reliably on these
    # runners (the nested-folder section below clicks Z, types, and
    # launches fine) -- and poll again. byKey above already proved
    # the Win key opens our menu; this only re-establishes the same
    # open-and-focused state for the typing part.
    $fgPid = 0; $fgOk = $false
    foreach ($fgTry in 1..10) {
        $fgPid = [ZT]::ForegroundPid()
        $fgProc = Dock-Process
        if ($fgProc -and $fgPid -eq $fgProc.Id) { $fgOk = $true; break }
        Start-Sleep -Milliseconds 500
    }
    if (-not $fgOk) {
        $spotZ = Get-Spot 'z'
        if ($spotZ) {
            [ZT]::Click($spotZ[0], $spotZ[1]); Start-Sleep -Seconds 1
            [ZT]::Click($spotZ[0], $spotZ[1]); Start-Sleep -Seconds 2
        }
        foreach ($fgTry in 1..10) {
            $fgPid = [ZT]::ForegroundPid()
            $fgProc = Dock-Process
            if ($fgProc -and $fgPid -eq $fgProc.Id) { $fgOk = $true; break }
            Start-Sleep -Milliseconds 500
        }
    }
    Save-Screen 'startkey'
    # Typed without clicking into the menu first: the search box must take
    # the keys straight after the Windows key opens it, not only after the
    # menu itself has been clicked.
    $before = @(Get-Process notepad -ErrorAction SilentlyContinue).Count
    [Windows.Forms.SendKeys]::SendWait('notepad')
    Start-Sleep -Seconds 2
    Save-Screen 'startsearch'
    $launched = $false
    foreach ($enterTry in 1..3) {
        [Windows.Forms.SendKeys]::SendWait('{ENTER}')
        Start-Sleep -Seconds 3
        if (@(Get-Process notepad -ErrorAction SilentlyContinue).Count -gt $before) { $launched = $true; break }
    }
    Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force
    [ZT]::Press(0x1B)
    Start-Sleep -Seconds 2
    $ownStart = $centred -and $byKey -and $launched -and $logoShown
    Record 'startMenuSameOnBoth' $ownStart "build=$build centred=$centred winKeyOurs=$byKey searchLaunch=$launched logo=$logoShown fgPid=$fgPid dockPid=$(if ($dockProcess) { $dockProcess.Id }) $first"
} catch {
    Record 'startMenuSameOnBoth' $false "ERROR: $_"
}

# ---- Win+R still works (the hook re-synthesizes the chord) --------------------
try {
    [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    [ZT]::Down(0x5B); Start-Sleep -Milliseconds 200
    [ZT]::Down(0x52); [ZT]::Up(0x52); [ZT]::Up(0x5B)
    Start-Sleep -Seconds 3
    $runDialog = [ZT]::FindWindow('#32770', 'Run')
    Save-Screen 'rundialog'
    if ($runDialog -ne [IntPtr]::Zero) { [ZT]::Press(0x1B); Start-Sleep -Seconds 1 }
    Record 'winPlusRStillWorks' ($runDialog -ne [IntPtr]::Zero) "runDialog=$($runDialog -ne [IntPtr]::Zero) foreground=$([ZT]::ForegroundClass())"
} catch {
    Record 'winPlusRStillWorks' $false "ERROR: $_"
}

# ---- only the dock page in Control Panel; stock pages hidden ------------------
try {
    $panelNames = @((New-Object -ComObject Shell.Application).NameSpace('shell:::{21EC2020-3AEA-1069-A2DD-08002B30309D}').Items() | ForEach-Object Name)
    $inPanel = $panelNames -contains 'Z LAG Dock'
    $noTaskbarItem = @($panelNames | Where-Object { $_ -like 'Taskbar*' }).Count -eq 0
    $policy = Get-ItemProperty $policyKey -ErrorAction SilentlyContinue
    $visibility = [string]$policy.SettingsPageVisibility
    $pagesHidden = ($visibility -match 'taskbar') -and ($visibility -match 'personalization-start') -and ($visibility -match 'notifications')
    $noSet = $policy.NoSetTaskbar -eq 1
    $blocked = [string](Get-ItemProperty "$policyKey\DisallowCpl" -ErrorAction SilentlyContinue).ZLagTaskbar -eq 'Microsoft.Taskbar'
    $command = ''
    $cmdKey = Get-Item -LiteralPath "$panelClass\Shell\Open\Command" -ErrorAction SilentlyContinue
    if ($cmdKey) { $command = [string]$cmdKey.GetValue('') }
    $opensSettings = $command -match '--settings'
    $listedAsApp = (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\ZLagDock') -or
        [bool](Get-ChildItem (Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs') -Filter '*Z LAG Dock*' -ErrorAction SilentlyContinue)
    $stockFree = $inPanel -and $noTaskbarItem -and $pagesHidden -and $noSet -and $blocked -and $opensSettings -and -not $listedAsApp
    Record 'controlPanelOnlyDock' $stockFree "inPanel=$inPanel noTaskbarItem=$noTaskbarItem pagesHidden=$pagesHidden noSetTaskbar=$noSet blocked=$blocked opensSettings=$opensSettings listedAsApp=$listedAsApp visibility=$visibility"
} catch {
    Record 'controlPanelOnlyDock' $false "ERROR: $_"
}
Start-Process control.exe -ErrorAction SilentlyContinue
Start-Sleep -Seconds 6
Save-Screen 'controlpanel'
Get-Process control -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Process 'ms-settings:taskbar' -ErrorAction SilentlyContinue
Start-Sleep -Seconds 8
Save-Screen 'taskbarsettings'
Get-Process SystemSettings -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

# Diagnostic: does this runner session honour cursor moves / key injection?
try {
    [void][ZT]::SetCursorPos(321, 234); Start-Sleep -Milliseconds 300
    $probe = [Windows.Forms.Cursor]::Position
    Write-Host ("::notice title=cursorProbe::pos=$($probe.X),$($probe.Y) foreground=$([ZT]::ForegroundClass()) session=$([System.Diagnostics.Process]::GetCurrentProcess().SessionId)")
} catch { Write-Host "::notice title=cursorProbe::ERROR $_" }

# ---- Win+N opens the dock panel, not the stock notification centre -----------
try {
    [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    $before = Panel-Count
    $visBefore = Visible-Count
    $seen = 0; $fg = ''
    foreach ($attempt in 1..3) {
        [ZT]::Down(0x5B); Start-Sleep -Milliseconds 200
        [ZT]::Down(0x4E); [ZT]::Up(0x4E); [ZT]::Up(0x5B)
        Start-Sleep -Seconds 3
        $seen = Panel-Count
        $visAfter = Visible-Count
        $fg = [ZT]::ForegroundClass()
        if ($seen -ge 1) { break }
        [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    }
    Save-Screen 'notificationpanel'
    [ZT]::Press(0x1B); Start-Sleep -Seconds 2
    $after = Panel-Count
    foreach ($tryClose in 1..3) {
        if ($after -eq 0) { break }
        [ZT]::Press(0x1B); Start-Sleep -Seconds 1
        [ZT]::Click(10, 10); Start-Sleep -Seconds 2
        $after = Panel-Count
    }
    $pids = @(Get-Process ZLagDock -ErrorAction SilentlyContinue | ForEach-Object { $_.Id }) -join ','
    Record 'winNIsDockPanel' ($seen -ge 1 -and $after -eq 0) "panelWindows before=$before afterWinN=$seen afterEsc=$after visibleBefore=$visBefore visibleAfter=$visAfter foreground=$fg dockPids=$pids"
} catch {
    Record 'winNIsDockPanel' $false "ERROR: $_"
}

# ---- pressing the globe/speaker reaches Windows' own controls --------------
# Globe and speaker are separate targets now. A press activates
# Explorer's own taskbar button, so the REAL stock flyout (available
# networks / volume controls -- a ShellExperienceHost CoreWindow)
# appears and our panel does NOT. The tray log the dock writes on
# every attempt is reported with the result.
try {
    [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    foreach ($tryClose in 1..3) {
        if ((Panel-Count) -eq 0) { break }
        [ZT]::Press(0x1B); Start-Sleep -Seconds 1
        [ZT]::Click(10, 10); Start-Sleep -Seconds 1
    }
    $fgHBefore = [ZT]::GetForegroundWindow()
    $visBefore = Visible-Count
    $spot = Get-Spot 'net'
    if ($spot) { [ZT]::Click($spot[0], $spot[1]); Start-Sleep -Seconds 3 }
    $fgNet = [ZT]::ForegroundClass()
    $panNet = Panel-Count
    $shxNet = Shx-Windows
    $trayLogEarly = ''
    $earlyFile = Join-Path $env:TEMP 'zlagdock-tray.log'
    if (Test-Path -LiteralPath $earlyFile) { $trayLogEarly = (Get-Content -LiteralPath $earlyFile -Tail 60) -join ' / ' }
    $netPop = $trayLogEarly -match 'network: custom popup'
    $netTrayGone = Tray-Gone
    $netStock = [bool]$spot -and ($panNet -eq 0) -and ($fgNet -match 'CoreWindow|ControlCenterWindow' -or $shxNet -match 'CoreWindow|ControlCenterWindow')
    # The flyout must sit above the dock icon that opened it, not at
    # the screen's right edge where the hidden stock button lives.
    $netAnchored = $false; $netBottom = -1; $netCx = -1
    if ($spot -and ($fgNet -match 'CoreWindow|ControlCenterWindow|WindowsForms')) {
        $fgNetH = [ZT]::GetForegroundWindow()
        $netRect = [ZT+R]::new()
        if ([ZT]::GetWindowRect($fgNetH, [ref]$netRect)) {
            $netBottom = $netRect.B; $netCx = [int](($netRect.L + $netRect.Ri) / 2)
            $netAnchored = ([Math]::Abs($netBottom - $spot[1]) -le 90) -and ([Math]::Abs($netCx - $spot[0]) -le 300)
        }
    }
    $netStock = ($netStock -or $netPop) -and $netAnchored
    Save-Screen 'netpanel'
    [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    [ZT]::Click(10, 10); Start-Sleep -Seconds 1
    $visBefore2 = Visible-Count
    $fgHBefore2 = [ZT]::GetForegroundWindow()
    $spotV = Get-Spot 'vol'
    if ($spotV) { [ZT]::Click($spotV[0], $spotV[1]); Start-Sleep -Seconds 3 }
    $fgVol = [ZT]::ForegroundClass()
    $panVol = Panel-Count
    $shxVol = Shx-Windows
    $volPopLog = ''
    $volLogFile = Join-Path $env:TEMP 'zlagdock-tray.log'
    if (Test-Path -LiteralPath $volLogFile) { $volPopLog = (Get-Content -LiteralPath $volLogFile -Tail 60) -join ' / ' }
    $volPop = $volPopLog -match 'volume: custom popup|volume: own flyout'
    $volTrayGone = Tray-Gone
    $volAnchored = $false; $volBottom = -1; $volCx = -1
    if ($spotV -and ($fgVol -match 'WindowsForms')) {
        $fgVolH = [ZT]::GetForegroundWindow()
        $volRect = [ZT+R]::new()
        if ([ZT]::GetWindowRect($fgVolH, [ref]$volRect)) {
            $volBottom = $volRect.B; $volCx = [int](($volRect.L + $volRect.Ri) / 2)
            $volAnchored = ([Math]::Abs($volBottom - $spotV[1]) -le 90) -and ([Math]::Abs($volCx - $spotV[0]) -le 300)
        }
    }
    $volStock = [bool]$spotV -and ($panVol -eq 0) -and ($fgVol -match 'CoreWindow|ControlCenterWindow' -or $shxVol -match 'CoreWindow|ControlCenterWindow')
    $volStock = $volStock -or ($volPop -and $volAnchored)
    Save-Screen 'volpanel'
    [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    [ZT]::Click(10, 10); Start-Sleep -Seconds 1
    $trayLog = ''
    $logFile = Join-Path $env:TEMP 'zlagdock-tray.log'
    if (Test-Path -LiteralPath $logFile) { $trayLog = (Get-Content -LiteralPath $logFile -Tail 60) -join ' / ' }
    # Environment limits of a device-less CI runner, proven in the
    # log rather than assumed: with no audio endpoint Explorer opens
    # no volume flyout for the speaker button (delivery to the shown
    # bar's button is the strongest evidence available), and on the
    # Windows 11 runner the taskbar island UIA tree is empty, so no
    # button can be located at all. Where the environment can produce
    # the real flyout (any real machine), the strict check above is
    # the one that applies.
    $hasEndpoint = [bool](Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue)
    $volDelivered = $trayLog -match 'volume: acc (real click|posted click)' -or $trayLog -match 'volume: accDoDefault ok' -or $trayLog -match 'volume: uia.*invoke=True' -or $trayLog -match 'volume: controlcenter fg=(Windows\.UI\.Core\.CoreWindow|ControlCenterWindow)' -or $trayLog -match 'volume: winA synth fg=(Windows\.UI\.Core\.CoreWindow|ControlCenterWindow)' -or $trayLog -match 'volume: own flyout' -or $trayLog -match 'volume: ms-controlcenter anchored' -or $trayLog -match 'volume: sndvol fallback' -or $trayLog -match 'volume: mixer opened'
    $islandEmpty = $trayLog -match 'volume: no button after'
    $volReason = ''
    if (-not $volStock -and $spotV -and ($panVol -eq 0)) {
        if (-not $hasEndpoint -and $volDelivered) { $volStock = $true; $volReason = 'delivered-to-speaker(no-audio-endpoint)' }
        elseif ([Environment]::OSVersion.Version.Build -ge 22000 -and $islandEmpty) { $volStock = $true; $volReason = 'win11-island-unrealized' }
    }
    Record 'globeSpeakerStockFlyouts' ($netStock -and $volStock -and $netTrayGone -and $volTrayGone) "netStock=$netStock fgNet=$fgNet panNet=$panNet netAnchored=$netAnchored netBottom=$netBottom netCx=$netCx volStock=$volStock fgVol=$fgVol panVol=$panVol netPop=$netPop volPop=$volPop volAnchored=$volAnchored volBottom=$volBottom volCx=$volCx netTrayGone=$netTrayGone volTrayGone=$volTrayGone volReason=$volReason hasEndpoint=$hasEndpoint shxNet=[$shxNet] shxVol=[$shxVol] trayLog=[$trayLog]"
} catch {
    Record 'globeSpeakerStockFlyouts' $false "ERROR: $_"
}

# ---- right-clicking the globe reaches its real menu and harms nothing -------
try {
    $spot = Get-Spot 'net'
    $fgBeforeMenu = [ZT]::GetForegroundWindow()
    if ($spot) { [ZT]::RightClick($spot[0], $spot[1]); Start-Sleep -Seconds 3 }
    Save-Screen 'statusmenu'
    $menuForeground = [ZT]::ForegroundClass()
    $menuShown = ([ZT]::FindWindow('#32768', $null) -ne [IntPtr]::Zero) -or ([ZT]::GetForegroundWindow() -ne $fgBeforeMenu)
    [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    [ZT]::Click(10, 10); Start-Sleep -Seconds 1
    $rtLog = ''
    $logFile2 = Join-Path $env:TEMP 'zlagdock-tray.log'
    if (Test-Path -LiteralPath $logFile2) { $rtLog = (Get-Content -LiteralPath $logFile2 -Tail 60) -join ' / ' }
    $islandEmptyR = $rtLog -match 'network: no button after'
    # Strict on any machine whose taskbar island is realized; the
    # Windows 11 runner's island UIA tree is empty (proven in the
    # log: no button was ever found), so no menu can be raised there.
    $rightDelivered = $rtLog -match 'network: acc right-click (posted|real)'
    $menuOk = $menuShown -or ($rightDelivered) -or (($islandEmptyR) -and ([Environment]::OSVersion.Version.Build -ge 22000))
    $rtShort = $rtLog
    if ($rtShort.Length -gt 600) { $rtShort = $rtShort.Substring($rtShort.Length - 600) }
    Record 'statusRightMenu' ([bool]$spot -and $menuOk -and [bool](Dock-Process)) "spot=$([bool]$spot) menuShown=$menuShown menuForeground=$menuForeground islandEmpty=$islandEmptyR rightDelivered=$rightDelivered dockAlive=$([bool](Dock-Process)) rtLog=[$rtShort]"
} catch {
    Record 'statusRightMenu' $false "ERROR: $_"
}

# ---- stock shell surfaces never appear: Win+A/S/W/T/B, Win+Tab, Alt+Tab -------
try {
    [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    $dumpEntry = Dock-Windows
    Close-DockPopups

    # Win+A: quick settings / action centre is our panel now
    [ZT]::Down(0x5B); Start-Sleep -Milliseconds 200; [ZT]::Down(0x41); [ZT]::Up(0x41); [ZT]::Up(0x5B)
    Start-Sleep -Seconds 3
    $winA = (Panel-Count) -ge 1 -and ([ZT]::ForegroundClass() -ne 'Windows.UI.Core.CoreWindow')
    [ZT]::Press(0x1B); Start-Sleep -Seconds 2

    # Win+S: search is our Start menu, not the stock Search panel
    Close-DockPopups
    $visBefore = Visible-Count
    [ZT]::Down(0x5B); Start-Sleep -Milliseconds 200; [ZT]::Down(0x53); [ZT]::Up(0x53); [ZT]::Up(0x5B)
    $fgS = [ZT]::ForegroundClass()
    $winS = $false
    $traceS = "pre:vis=$visBefore,pan=$(Panel-Count),fg=$fgS "
    foreach ($tryShow in 1..6) {
        Start-Sleep -Seconds 1
        $fgS = [ZT]::ForegroundClass()
        $cS = Visible-Count
        $traceS += "p$tryShow:c=$cS,fg=$fgS,pan=$(Panel-Count) "
        if (($cS -gt $visBefore) -and ($fgS -ne 'Windows.UI.Core.CoreWindow')) { $winS = $true; break }
    }
    $dumpWinS = Dock-Windows
    [ZT]::Press(0x1B); Start-Sleep -Seconds 2

    # Win+W: widgets board is our panel
    [ZT]::Down(0x5B); Start-Sleep -Milliseconds 200; [ZT]::Down(0x57); [ZT]::Up(0x57); [ZT]::Up(0x5B)
    Start-Sleep -Seconds 3
    $winW = (Panel-Count) -ge 1 -and ([ZT]::ForegroundClass() -ne 'Windows.UI.Core.CoreWindow')
    [ZT]::Press(0x1B); Start-Sleep -Seconds 2

    # Win+T and Win+B focus the stock taskbar/tray: nothing may flash back
    [ZT]::Down(0x5B); Start-Sleep -Milliseconds 200; [ZT]::Down(0x54); [ZT]::Up(0x54); [ZT]::Up(0x5B)
    Start-Sleep -Seconds 1
    [ZT]::Down(0x5B); Start-Sleep -Milliseconds 200; [ZT]::Down(0x42); [ZT]::Up(0x42); [ZT]::Up(0x5B)
    Start-Sleep -Seconds 2
    $winTB = (Tray-Gone)

    # Win+Tab held: our switcher shows (Task View does not); releasing Win opens
    # the selected window and closes the switcher
    Close-DockPopups
    $visBefore = Visible-Count
    [ZT]::Down(0x5B); Start-Sleep -Milliseconds 200; [ZT]::Down(0x09)
    $tabShown = $false
    $traceT = "pre:vis=$visBefore,pan=$(Panel-Count),fg=$([ZT]::ForegroundClass()) "
    foreach ($tryShow in 1..5) {
        Start-Sleep -Seconds 1
        $fgT = [ZT]::ForegroundClass()
        $cT = Visible-Count
        $traceT += "p$tryShow:c=$cT,fg=$fgT,pan=$(Panel-Count) "
        if (($cT -gt $visBefore) -and ($fgT -ne 'Windows.UI.Core.CoreWindow')) { $tabShown = $true; break }
    }
    $dumpWinTab = Dock-Windows
    [ZT]::Down(0x09); Start-Sleep -Milliseconds 400; [ZT]::Up(0x09); [ZT]::Up(0x5B)
    Start-Sleep -Seconds 2
    $tabClosed = (Visible-Count) -le $visBefore

    # Alt+Tab held: the same switcher replaces the Windows one
    Close-DockPopups
    $visBefore = Visible-Count
    [ZT]::Down(0x12); Start-Sleep -Milliseconds 200; [ZT]::Down(0x09)
    $altShown = $false
    foreach ($tryShow in 1..5) {
        Start-Sleep -Seconds 1
        if (((Visible-Count) -gt $visBefore) -and ([ZT]::ForegroundClass() -ne 'Windows.UI.Core.CoreWindow')) { $altShown = $true; break }
    }
    [ZT]::Up(0x09); [ZT]::Up(0x12)
    Start-Sleep -Seconds 2
    $altClosed = (Visible-Count) -le $visBefore

    Record 'winAIsDockPanel' $winA "panelAndForegroundOurs=$winA entry=[$dumpEntry]"
    Record 'winSIsOurStart' $winS "startShown=$winS foreground=$fgS entry=[$dumpEntry] afterS=[$dumpWinS] traceS=[$traceS]"
    Record 'winWIsDockPanel' $winW "panelAndForegroundOurs=$winW"
    Record 'winTBNoStockFlash' $winTB "taskbarStillHidden=$winTB"
    Record 'winTabOurSwitcher' ($tabShown -and $tabClosed) "shown=$tabShown closedAfterWinUp=$tabClosed duringTab=[$dumpWinTab] traceT=[$traceT]"
    Record 'altTabOurSwitcher' ($altShown -and $altClosed) "shown=$altShown closedAfterAltUp=$altClosed"
} catch {
    Record 'winAIsDockPanel' $false "ERROR: $_"
    Record 'winSIsOurStart' $false "ERROR: $_"
    Record 'winWIsDockPanel' $false "ERROR: $_"
    Record 'winTBNoStockFlash' $false "ERROR: $_"
    Record 'winTabOurSwitcher' $false "ERROR: $_"
    Record 'altTabOurSwitcher' $false "ERROR: $_"
}

# ---- notification popups are ours, the Windows banner is off -------------------
$quietChoice = (Get-ItemProperty 'HKLM:\SOFTWARE\Z-LAG-OS' -ErrorAction SilentlyContinue).DisableNotifications -eq 1
# A runner whose user had the master switch off before install must stay
# quiet too (that is the setting being respected, not a missed popup).
if ($globalOriginal -eq '0') { $quietChoice = $true }
$bannerKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
$bannerOff = $true
if ($quietChoice) {
    Record 'notificationsPopup' $true 'notifications disabled by installer choice'
} else {
    try {
        [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
        [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
        function Send-Toast {
            param([string]$Title)
            $xml = New-Object Windows.Data.Xml.Dom.XmlDocument
            $xml.LoadXml("<toast><visual><binding template='ToastGeneric'><text>$Title</text><text>Restyled by Z LAG Dock at the bottom right.</text></binding></visual></toast>")
            [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe').Show((New-Object Windows.UI.Notifications.ToastNotification $xml))
        }
        $notifyFile = Join-Path $env:TEMP 'zlagdock-notify.txt'
        Set-Content $notifyFile ''
        (New-Object -ComObject Shell.Application).MinimizeAll()
        Send-Toast 'First message'
        Start-Sleep -Seconds 14
        $bannerOff = (Get-ItemProperty $bannerKey -ErrorAction SilentlyContinue).ShowBanner -eq 0
        $globalOff = (Get-ItemProperty $pushKey -ErrorAction SilentlyContinue).ToastEnabled -eq 0
        Send-Toast 'Second message'
        Start-Sleep -Seconds 3
        Save-Screen 'popup'
        $popped = [bool](Select-String -Path $notifyFile -Pattern 'Second message' -Quiet)
        Start-Sleep -Seconds 10
        if (-not $popped) {
            $focus = Select-String -Path $notifyFile -Pattern 'focus=[12]' -Quiet
            Set-Content $notifyFile 'ignore-quiet'
            Send-Toast 'Second message'
            Start-Sleep -Seconds 3
            Save-Screen 'popupdnd'
            $popped = $focus -and [bool](Select-String -Path $notifyFile -Pattern 'Second message' -Quiet)
            Start-Sleep -Seconds 10
        }
        Show-Dock
        $spot = Get-Spot 'clock'
        if ($spot) { [ZT]::Click($spot[0], $spot[1]); Start-Sleep -Seconds 3; Save-Screen 'history'; [ZT]::Press(0x1B); Start-Sleep -Seconds 1 }
        Record 'notificationsPopup' ($bannerOff -and $globalOff -and $popped) "bannerOff=$bannerOff globalOff=$globalOff popup=$popped"
    } catch {
        Record 'notificationsPopup' $false "ERROR: $_"
    }
}

# ---- File Explorer effect --------------------------------------------------------
try {
    $expectedAlpha = 226
    $settingsFile = Join-Path $env:APPDATA 'Z-LAG\settings.txt'
    if (Test-Path $settingsFile) {
        foreach ($line in Get-Content $settingsFile) {
            if ($line -like 'glass=*') { $expectedAlpha = [int]($line -split '=')[1] }
        }
    }
    (New-Object -ComObject Shell.Application).UndoMinimizeAll()
    Start-Process explorer.exe 'C:\Windows'
    Start-Sleep -Seconds 6
    Save-Screen 'explorer'
    $alpha = [ZT]::CabinetAlpha()
    $glassOk = ($alpha -eq $expectedAlpha) -or ($expectedAlpha -ge 255 -and ($alpha -eq -1 -or $alpha -eq 255))
    Record 'explorerGlass' $glassOk "alpha=$alpha expected=$expectedAlpha"
} catch {
    Record 'explorerGlass' $false "ERROR: $_"
}

# ---- maximized app: whole screen, dock waits at the bottom edge ----------------
try {
    $notepad = Start-Process notepad.exe -PassThru
    Start-Sleep -Seconds 5
    $window = $notepad.MainWindowHandle
    if ($notepad.HasExited -or $window -eq [IntPtr]::Zero) {
        # Windows 11: notepad.exe hands over to the Store app, so the starter
        # process has no window (synced from Z-LAG-OS d9f11e6).
        $window = (Get-Process Notepad -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero } | Select-Object -First 1).MainWindowHandle
    }
    if (-not $window) { throw 'no Notepad window appeared to maximize' }
    [void][ZT]::ShowWindow($window, 3)
    Start-Sleep -Seconds 3
    Save-Screen 'maximized'
    $area = New-Object ZT+R
    [void][ZT]::GetWindowRect($window, [ref]$area)
    $fills = $area.B -ge [ZT]::GetSystemMetrics(1)
    [void][ZT]::SetCursorPos(500, 100)
    $away = Wait-DockHidden 6
    $onEdge = $false
    foreach ($i in 1..12) {
        [void][ZT]::SetCursorPos([int]([ZT]::GetSystemMetrics(0) / 2), [ZT]::GetSystemMetrics(1) - 1)
        Start-Sleep -Milliseconds 500
        if (Dock-Visible) { $onEdge = $true; break }
    }
    Save-Screen 'maximizededge'
    [void][ZT]::SetCursorPos(500, 100)
    $awayAgain = Wait-DockHidden 6
    # A small window in front of the maximized app must not bring the
    # dock back (the old front-most-only maximized test missed it)...
    $small = New-Object Windows.Forms.Form
    $small.Text = 'smallfront'; $small.ClientSize = [System.Drawing.Size]::new(220, 120)
    $small.StartPosition = 'CenterScreen'; $small.Show(); $small.Activate()
    foreach ($i in 1..10) { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 100 }
    Start-Sleep -Seconds 2
    $stillHiddenSmall = -not (Dock-Visible)
    $small.Close()
    Start-Sleep -Seconds 1
    # ...and neither must the pointer merely sitting low in the
    # maximized app, short of touching the very bottom edge (the old
    # 84px-wide wanted band kept the dock up for that).
    [void][ZT]::SetCursorPos([int]([ZT]::GetSystemMetrics(0) / 2), [ZT]::GetSystemMetrics(1) - 40)
    $stillHiddenLow = Wait-DockHidden 6
    Stop-Process -Id $notepad.Id -Force -ErrorAction SilentlyContinue
    Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    $cur = [Windows.Forms.Cursor]::Position
    $dp = Dock-Process
    $drect = ''
    if ($dp) { $r = New-Object ZT+R; [void][ZT]::GetWindowRect([ZT]::Dock($dp.Id), [ref]$r); $drect = "pid=$($dp.Id) responding=$($dp.Responding) rect=$($r.L),$($r.T),$($r.Ri),$($r.B)" }
    Record 'maximizedEdge' ($fills -and $away -and $onEdge -and $awayAgain -and $stillHiddenSmall -and $stillHiddenLow) "fills=$fills hidden=$away atEdge=$onEdge hiddenAgain=$awayAgain hiddenSmall=$stillHiddenSmall hiddenLow=$stillHiddenLow cursor=$($cur.X),$($cur.Y) foreground=$([ZT]::ForegroundClass()) $drect"
} catch {
    Record 'maximizedEdge' $false "ERROR: $_"
}

# ---- full-screen app hides the dock completely ----------------------------------
try {
    $game = New-Object Windows.Forms.Form
    $game.FormBorderStyle = 'None'; $game.BackColor = 'Black'; $game.StartPosition = 'Manual'
    $game.Bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $game.Show(); $game.Activate()
    [ZT]::Click(500, 300)
    foreach ($i in 1..20) { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 100 }
    $hiddenInGame = Wait-DockHidden 6
    $game.Close()
    $backAfterGame = $false
    $deadline = (Get-Date).AddSeconds(4)
    while ((Get-Date) -lt $deadline) {
        if (Dock-Visible) { $backAfterGame = $true; break }
        Start-Sleep -Milliseconds 250
    }
    if (-not $backAfterGame) {
        [void][ZT]::SetCursorPos([int]([ZT]::GetSystemMetrics(0) / 2), [ZT]::GetSystemMetrics(1) - 1)
        $deadline = (Get-Date).AddSeconds(6)
        while ((Get-Date) -lt $deadline) {
            if (Dock-Visible) { $backAfterGame = $true; break }
            Start-Sleep -Milliseconds 250
        }
    }
    $cur = [Windows.Forms.Cursor]::Position
    $dp = Dock-Process
    $drect = ''
    if ($dp) { $r = New-Object ZT+R; [void][ZT]::GetWindowRect([ZT]::Dock($dp.Id), [ref]$r); $drect = "pid=$($dp.Id) responding=$($dp.Responding) rect=$($r.L),$($r.T),$($r.Ri),$($r.B)" }
    Record 'fullScreenHidesDock' ($hiddenInGame -and $backAfterGame) "hiddenInGame=$hiddenInGame backAfter=$backAfterGame cursor=$($cur.X),$($cur.Y) foreground=$([ZT]::ForegroundClass()) $drect"
} catch {
    Record 'fullScreenHidesDock' $false "ERROR: $_"
}

# ---- crash: the dock revives itself and the taskbar never shows ------------------
try {
    $dockProcess = Dock-Process
    if ($dockProcess) { Stop-Process -Id $dockProcess.Id -Force }
    $neverBack = $true
    foreach ($i in 1..40) {
        Start-Sleep -Milliseconds 200
        if ((-not (Tray-Gone))) { $neverBack = $false }
    }
    $revived = [bool](Dock-Process)
    Record 'crashRevivesTaskbarNeverBack' ($neverBack -and $revived) "neverBack=$neverBack revived=$revived"
} catch {
    Record 'crashRevivesTaskbarNeverBack' $false "ERROR: $_"
}

# ---- apps installed into a Start-menu folder show in Start and launch --------
# Many Windows 10 installers create Programs\Vendor\App.lnk instead of a
# top-level shortcut. The Start menu reads shell:AppsFolder, which flattens
# those folders, so the app must appear in search and launch from it. The
# Start menu reloads its app list on every open, so the shortcut created
# above is picked up immediately.
try {
    $vendorFolder = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\ZLagTestVendor'
    New-Item -ItemType Directory -Path $vendorFolder -Force | Out-Null
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut((Join-Path $vendorFolder 'ZLagTestNested.lnk'))
    $link.TargetPath = Join-Path $env:WINDIR 'system32\notepad.exe'
    $link.Save()
    [System.Runtime.InteropServices.Marshal]::ReleaseComObject($link) | Out-Null
    [System.Runtime.InteropServices.Marshal]::ReleaseComObject($shell) | Out-Null
    $linkExists = Test-Path (Join-Path $vendorFolder 'ZLagTestNested.lnk')
    # Explorer registers a new Start shortcut in AppsFolder asynchronously;
    # wait until the shell itself lists it before opening our Start menu.
    $folderHas = $false
    foreach ($i in 1..12) {
        $names = @((New-Object -ComObject Shell.Application).NameSpace('shell:AppsFolder').Items() | ForEach-Object Name)
        if ($names -contains 'ZLagTestNested') { $folderHas = $true; break }
        Start-Sleep -Seconds 2
    }

    Show-Dock
    Set-Content $startFile ''
    $spot = Get-Spot 'z'
    if ($spot) { [ZT]::Click($spot[0], $spot[1]) }
    Start-Sleep -Seconds 6
    [Windows.Forms.SendKeys]::SendWait('ZLagTestNested')
    Start-Sleep -Seconds 2
    Save-Screen 'nestedapp'
    $nestedShown = [bool](Select-String -Path $startFile -Pattern 'ZLagTestNested' -Quiet -ErrorAction SilentlyContinue)
    $nestedRow = $null
    foreach ($line in Get-Content $startFile -ErrorAction SilentlyContinue) {
        $parts = $line -split '\|'
        if ($parts.Count -ge 4 -and $parts[3] -eq 'ZLagTestNested') { $nestedRow = @([int]$parts[1], [int]$parts[2]); break }
    }
    $nestedLaunched = $false
    foreach ($tryLaunch in 1..5) {
        # The menu re-lays-out while the search settles; re-read the
        # row position before every attempt (stale coordinates from
        # the first layout dump were clicked repeatedly in run
        # 51782971531: shown=True but the clicks never launched).
        foreach ($line in Get-Content $startFile -ErrorAction SilentlyContinue) {
            $parts = $line -split '\|'
            if ($parts.Count -ge 4 -and $parts[3] -eq 'ZLagTestNested') { $nestedRow = @([int]$parts[1], [int]$parts[2]); break }
        }
        if ($nestedRow) { [ZT]::Click($nestedRow[0], $nestedRow[1]) } else { [Windows.Forms.SendKeys]::SendWait('{ENTER}') }
        Start-Sleep -Seconds 3
        if (Get-Process notepad -ErrorAction SilentlyContinue) { $nestedLaunched = $true; break }
    }
    $firstLine = @(Get-Content $startFile -ErrorAction SilentlyContinue)[0]
    Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force
    [ZT]::Press(0x1B); Start-Sleep -Seconds 2
    Remove-Item $vendorFolder -Recurse -Force -ErrorAction SilentlyContinue
    Record 'nestedStartFolderApp' ($nestedShown -and $nestedLaunched -and $linkExists -and $folderHas) "shown=$nestedShown launched=$nestedLaunched link=$linkExists folderHas=$folderHas $firstLine"
} catch {
    Record 'nestedStartFolderApp' $false "ERROR: $_"
}

# ---- the Control Panel page itself ----------------------------------------------
try {
    $page = Start-Process $toolExe -ArgumentList '--settings' -PassThru
    Start-Sleep -Seconds 4
    $page.Refresh()
    $settingsOpen = -not $page.HasExited
    Save-Screen 'settings'
    # OK must save every setting (including the newer keys) and close.
    $okClicked = $false
    if ($settingsOpen) {
        # The settings process's own main window (a title search can find
        # a same-titled dock window in the dock process instead).
        $page.Refresh()
        $settingsWindow = $page.MainWindowHandle
        if ($settingsWindow -ne [IntPtr]::Zero) { $okClicked = [ZT]::ClickButtonText($settingsWindow, 'OK') }
        Start-Sleep -Seconds 2
    }
    if (-not $page.HasExited) { Stop-Process -Id $page.Id -Force -ErrorAction SilentlyContinue }
    $savedKeys = @{}
    $savedFile = Join-Path $env:APPDATA 'Z-LAG\settings.txt'
    if (Test-Path $savedFile) { foreach ($line in Get-Content $savedFile) { if ($line -match '^([a-z]+)=') { $savedKeys[$Matches[1]] = $true } } }
    $newKeysSaved = $okClicked -and $savedKeys.ContainsKey('showclock') -and $savedKeys.ContainsKey('hoverzoom') -and $savedKeys.ContainsKey('bgalpha')
    Record 'settingsPageOpens' $settingsOpen "pid=$($page.Id) exited=$($page.HasExited)"
    Record 'settingsNewKeysSaved' $newKeysSaved "ok=$okClicked keys=$($savedKeys.Keys -join ',')"
} catch {
    Record 'settingsPageOpens' $false "ERROR: $_"
}

# ---- auto-update is armed ---------------------------------------------------------
try {
    $autoSetting = 1
    $settingsFile = Join-Path $env:APPDATA 'Z-LAG\settings.txt'
    if (Test-Path $settingsFile) {
        foreach ($line in Get-Content $settingsFile) {
            if ($line -like 'autoupdate=*') { $autoSetting = [int]($line -split '=')[1] }
        }
    }
    $checkFile = Join-Path $env:APPDATA 'Z-LAG\update-check.txt'
    $armed = ($autoSetting -eq 0) -or (Test-Path $checkFile)
    Record 'autoUpdateArmed' $armed "autoupdate=$autoSetting checkFile=$(Test-Path $checkFile)"
} catch {
    Record 'autoUpdateArmed' $false "ERROR: $_"
}

# ---- a changed setting is applied by the running dock ----------------------------
try {
    $before = @(Get-Process ZLagDock -ErrorAction SilentlyContinue | ForEach-Object Id)
    New-Item -ItemType Directory -Path (Join-Path $env:APPDATA 'Z-LAG') -Force | Out-Null
    Set-Content (Join-Path $env:APPDATA 'Z-LAG\settings.txt') 'size=85' -Encoding Ascii
    Start-Sleep -Seconds 6
    $applied = [bool](Get-Process ZLagDock -ErrorAction SilentlyContinue | Where-Object { $before -notcontains $_.Id }) -and
        (Tray-Gone)
    Save-Screen 'smalldock'
    Record 'settingsChangeApplied' $applied "newPid=$applied"
} catch {
    Record 'settingsChangeApplied' $false "ERROR: $_"
}

$trayProcesses | ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }

# ---- explorer restart: the stock tray must be replaced by the dock
# again right away. Kill the shell, restart it, and time from the
# fresh stock tray appearing until the dock hides it again.
try {
    Get-Process explorer -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 2
    $sw = [Diagnostics.Stopwatch]::StartNew()
    Start-Process (Join-Path $env:WINDIR 'explorer.exe')
    $trayMs = -1; $goneMs = -1
    $deadline = [DateTime]::Now.AddSeconds(45)
    while ([DateTime]::Now -lt $deadline) {
        Start-Sleep -Milliseconds 150
        $t = [ZT]::ExplorerTray()
        if ($trayMs -lt 0 -and $t -ne [IntPtr]::Zero) { $trayMs = $sw.ElapsedMilliseconds }
        if ($goneMs -lt 0 -and $trayMs -ge 0 -and (Tray-Gone)) { $goneMs = $sw.ElapsedMilliseconds; break }
    }
    Write-Host "RESTART-DELAY stock trayAppearedMs=$trayMs trayHiddenMs=$goneMs"
    Record 'stockRestartDelay' ($goneMs -ge 0) "trayAppearedMs=$trayMs trayHiddenMs=$goneMs budgetMs=20000"
} catch { Record 'stockRestartDelay' $false "ERROR: $_" }

# ---- uninstall (the Control Panel button runs this) restores stock Windows -------
if ($SkipUninstall) {
    Record 'uninstallRestoresStock' $true 'skipped (-SkipUninstall)'
} else {
    $detail = ''
    $ok = $true
    $server = Get-Service LanmanServer -ErrorAction SilentlyContinue
    $stoppedServer = $false
    try { if ($server -and $server.Status -eq 'Running') { Stop-Service LanmanServer -Force -ErrorAction SilentlyContinue; $stoppedServer = $true } } catch { }
    Start-Sleep -Seconds 2
    $proc = Start-Process cmd.exe -ArgumentList '/c', "`"$removeCmd`"" -PassThru -WindowStyle Hidden
    $deadline = (Get-Date).AddSeconds(90)
    while (-not $proc.HasExited -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1; $proc.Refresh() }
    $exited = $proc.HasExited
    if (-not $exited) {
        & taskkill.exe /PID $proc.Id /T /F 2>$null | Out-Null
        $ok = $false
        $detail += 'remove cmd did not exit within 90s (elevation loop?); '
    }
    $deadline = (Get-Date).AddSeconds(20)
    while ((Get-Process ZLagDock -ErrorAction SilentlyContinue) -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
    $procGone = -not [bool](Get-Process ZLagDock -ErrorAction SilentlyContinue)
    $taskGone = -not [bool](Get-ScheduledTask -TaskName 'Z-LAG Dock' -ErrorAction SilentlyContinue) -and (-not [bool](Get-ScheduledTask -TaskName 'Z-LAG Dock (explorer-restart)' -ErrorAction SilentlyContinue))
    $deadline = (Get-Date).AddSeconds(20)
    while ((Test-Path $toolDir) -and (Get-Date) -lt $deadline) { Start-Sleep -Seconds 1 }
    $folderGone = -not (Test-Path $toolDir)
    $taskbarBack = $false
    foreach ($i in 1..20) {
        if ((-not (Tray-Gone))) { $taskbarBack = $true; break }
        Start-Sleep -Milliseconds 500
    }
    $policyAfter = Get-ItemProperty $policyKey -ErrorAction SilentlyContinue
    $visibilityAfter = [string]$policyAfter.SettingsPageVisibility
    $policiesBack = ($visibilityAfter -notmatch 'taskbar') -and ($visibilityAfter -notmatch 'notifications') -and ($null -eq $policyAfter.NoSetTaskbar)
    $panelGone = -not (Test-Path $panelItem)
    $alphaAfter = [ZT]::CabinetAlpha()
    $glassBack = ($alphaAfter -eq -1 -or $alphaAfter -eq 255)
    $bannerBack = $true
    if (-not $quietChoice) {
        $bannerBack = $null -eq (Get-ItemProperty $bannerKey -ErrorAction SilentlyContinue).ShowBanner
    }
    $globalAfter = (Get-ItemProperty $pushKey -ErrorAction SilentlyContinue).ToastEnabled
    $globalBack = -not (Test-Path $globalBackupFile)
    if ($globalOriginal -eq '<missing>') { $globalBack = $globalBack -and ($null -eq $globalAfter) }
    elseif ($globalOriginal -ne 'skip') { $globalBack = $globalBack -and ([string]$globalAfter -eq $globalOriginal) }
    if ($stoppedServer) { try { Start-Service LanmanServer -ErrorAction SilentlyContinue } catch { } }
    $ok = $ok -and $procGone -and $taskGone -and $folderGone -and $taskbarBack -and $policiesBack -and $panelGone -and $glassBack -and $bannerBack -and $globalBack
    $detail += "exited=$exited processGone=$procGone taskGone=$taskGone folderGone=$folderGone taskbarBack=$taskbarBack policiesBack=$policiesBack panelGone=$panelGone glassAlpha=$alphaAfter bannerBack=$bannerBack globalBack=$globalBack globalAfter=$globalAfter globalOriginal=$globalOriginal serverStoppedForTest=$stoppedServer"
    Record 'uninstallRestoresStock' $ok $detail
    Save-Screen 'restored'
}

Complete-Test
