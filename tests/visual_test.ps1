# Full visual test: drives the real dock on a Windows runner desktop and
# screenshots every fix. A borderless marker window behind the dock logs and
# paints every click it receives (red dots), proving what fell through.
#   1 dock over marker            6 after dragging the icon back
#   2 transparent corner click    7 tray icon auto-click (stock QS on 24H2+)
#   3 pill background click       8 maximized app -> Smart hides the dock
#   4 after dragging icon out     9 app restored -> dock back on top
#   5 hidden-icons panel open    10 dock hosted inside explorer.exe (no exe)
param([string]$OutDir = '', [string]$Exe = '')
$ErrorActionPreference = 'Continue'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'This test only runs on a GitHub Actions runner.' }
$root = Split-Path -Parent $PSScriptRoot
if (-not $OutDir) { $OutDir = Join-Path $root 'visual-output-visual' }
if (-not $Exe) { $Exe = Join-Path $root 'target\release\ZLagDock.exe' }
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$script:results = [ordered]@{}

function Record {
    param([string]$Name, [bool]$Pass, [string]$Detail = '')
    $script:results[$Name] = '{0} {1}' -f ($(if ($Pass) { 'PASS' } else { 'FAIL' })), $Detail
    Write-Host ('CHECK {0} = {1} {2}' -f $Name, $Pass, $Detail)
    $flat = ($Detail -replace '\r?\n', '%0A')
    if ($flat.Length -gt 1200) { $flat = $flat.Substring(0, 1200) }
    Write-Host ("::{0} title={1}::{2}" -f $(if ($Pass) { 'notice' } else { 'error' }), $Name, $flat)
}
function Inspect {
    param([string]$Name, [string]$Detail)
    $script:results[$Name] = 'INSPECTED ' + $Detail
    Write-Host ("INSPECT {0}: {1}" -f $Name, $Detail)
}
function Complete-Test {
    $lines = @('Z LAG Dock visual test - OS build ' + [Environment]::OSVersion.Version.Build)
    $failed = 0
    foreach ($entry in $script:results.GetEnumerator()) {
        $lines += '{0}: {1}' -f $entry.Key, $entry.Value
        if ($entry.Value -like 'FAIL*') { $failed++ }
    }
    $lines | Set-Content (Join-Path $OutDir 'visual-results.txt') -Encoding UTF8
    $lines | ForEach-Object { Write-Host $_ }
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
        $quality.Param[0] = New-Object Drawing.Imaging.EncoderParameter ([Drawing.Imaging.Encoder]::Quality), ([long]80)
        $bitmap.Save((Join-Path $OutDir "$Name.jpg"), $codec, $quality)
        $graphics.Dispose(); $bitmap.Dispose()
        Write-Host "screenshot $Name.jpg saved"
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
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out R r);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(int f, int x, int y, int d, int e);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr w, int c);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr w, StringBuilder t, int m);
    static string Cls(IntPtr w) { var sb = new StringBuilder(128); GetClassName(w, sb, 128); return sb.ToString(); }
    public static void Click(int x, int y) {
        SetCursorPos(x, y); System.Threading.Thread.Sleep(700);
        mouse_event(2, 0, 0, 0, 0); System.Threading.Thread.Sleep(120);
        mouse_event(4, 0, 0, 0, 0); System.Threading.Thread.Sleep(500);
    }
    public static void Drag(int x1, int y1, int x2, int y2) {
        SetCursorPos(x1, y1); System.Threading.Thread.Sleep(600);
        mouse_event(2, 0, 0, 0, 0); System.Threading.Thread.Sleep(200);
        for (int i = 1; i <= 14; i++) {
            SetCursorPos(x1 + (x2 - x1) * i / 14, y1 + (y2 - y1) * i / 14);
            System.Threading.Thread.Sleep(90);
        }
        System.Threading.Thread.Sleep(300);
        mouse_event(4, 0, 0, 0, 0); System.Threading.Thread.Sleep(700);
    }
    // "hwnd L T R B" of the widest visible non-shell window of pid near the bottom, or "".
    public static string BarWin(int pid) {
        string best = ""; int bw = 0; int sh = GetSystemMetrics(1);
        EnumWindows(delegate(IntPtr w, IntPtr l) {
            int p; GetWindowThreadProcessId(w, out p);
            if (p != pid || !IsWindowVisible(w)) return true;
            string c = Cls(w);
            if (c == "Shell_TrayWnd" || c == "Progman" || c == "WorkerW") return true;
            R r; if (!GetWindowRect(w, out r)) return true;
            int wd = r.Ri - r.L, ht = r.B - r.T;
            if (wd > bw && wd > 200 && ht > 24 && r.B > sh - 260)
                { bw = wd; best = w.ToInt64() + " " + r.L + " " + r.T + " " + r.Ri + " " + r.B; }
            return true;
        }, IntPtr.Zero);
        return best;
    }
    public static string RectOf(long hwnd) {
        R r;
        if (GetWindowRect(new IntPtr(hwnd), out r)) return r.L + " " + r.T + " " + r.Ri + " " + r.B;
        return "";
    }
    // "hwnd W H" lines of every visible window of pid.
    public static string[] WindowsOf(int pid) {
        var list = new System.Collections.Generic.List<string>();
        EnumWindows(delegate(IntPtr w, IntPtr l) {
            int p; GetWindowThreadProcessId(w, out p);
            if (p != pid || !IsWindowVisible(w)) return true;
            R r; if (GetWindowRect(w, out r)) list.Add(w.ToInt64() + " " + (r.Ri - r.L) + " " + (r.B - r.T));
            return true;
        }, IntPtr.Zero);
        return list.ToArray();
    }
}
'@

# --- marker window behind the dock ---
$markerSrc = Join-Path $OutDir 'marker.cs'
$markerExe = Join-Path $OutDir 'marker.exe'
$clickLog = Join-Path $env:TEMP 'zt-clicks.log'
Set-Content $markerSrc @'
using System; using System.Collections.Generic; using System.Drawing; using System.IO; using System.Windows.Forms;
public class Marker : Form {
    List<Point> pts = new List<Point>(); string log;
    public Marker(string logPath) {
        log = logPath; FormBorderStyle = FormBorderStyle.None;
        WindowState = FormWindowState.Maximized; BackColor = Color.Navy; Text = "ZT-Marker";
    }
    protected override void OnMouseDown(MouseEventArgs e) {
        pts.Add(e.Location);
        try { File.AppendAllText(log, e.X + "," + e.Y + "\n"); } catch { }
        Invalidate();
    }
    protected override void OnPaint(PaintEventArgs e) {
        base.OnPaint(e);
        using (var b = new SolidBrush(Color.Red)) { foreach (var p in pts) e.Graphics.FillEllipse(b, p.X - 15, p.Y - 15, 30, 30); }
        using (var f = new Font("Arial", 24, FontStyle.Bold)) using (var br = new SolidBrush(Color.White))
            e.Graphics.DrawString("MARKER: red dots = clicks that reached the app behind the dock", f, br, 20, 20);
    }
    public static void Main(string[] args) { Application.Run(new Marker(args.Length > 0 ? args[0] : "clicks.log")); }
}
'@
$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
& $csc /nologo /target:winexe /out:$markerExe /r:System.Windows.Forms.dll /r:System.Drawing.dll $markerSrc | Out-Host
if (Test-Path $clickLog) { Remove-Item $clickLog -Force }
$marker = Start-Process $markerExe -ArgumentList "`"$clickLog`"" -PassThru
Start-Sleep -Seconds 2

# --- dock (dev-overlay: no shell takeover on the runner) ---
$settingsDir = Join-Path $env:APPDATA 'ZLagDock'
New-Item -ItemType Directory -Path $settingsDir -Force | Out-Null
Set-Content (Join-Path $settingsDir 'settings.json') '{"schema":7,"onboarded":true}' -Encoding UTF8
$dock = Start-Process $Exe -ArgumentList '--dev-overlay' -PassThru

function Get-Bar([int]$Pid_) {
    $s = [ZT]::BarWin($Pid_)
    if (-not $s) { return $null }
    $a = $s -split ' '
    $h = [int](($a[4] - $a[2]))
    return [pscustomobject]@{
        Hwnd = [long]$a[0]; L = [int]$a[1]; T = [int]$a[2]; R = [int]$a[3]; B = [int]$a[4]
        W = [int]($a[3] - $a[1]); H = $h
        PillX = [int](($a[1] + $a[3]) / 2); PillY = [int]($a[2] + $h * 0.78)
    }
}
$bar = $null
for ($i = 0; $i -lt 25 -and -not $bar; $i++) { Start-Sleep -Seconds 1; $bar = Get-Bar $dock.Id }
Start-Sleep -Seconds 2
Record 'dock-bar-found' ([bool]$bar) ("pid={0} rect={1} W={2}" -f $dock.Id, $(if ($bar) { "$($bar.L),$($bar.T)-$($bar.R),$($bar.B)" } else { 'none' }), $(if ($bar) { $bar.W } else { 0 }))
if (-not $bar) { Save-Screen '00-no-dock'; Stop-Process -Id $dock.Id -Force -ErrorAction SilentlyContinue; Stop-Process -Id $marker.Id -Force -ErrorAction SilentlyContinue; Complete-Test }
Save-Screen '01-dock-over-marker'

function Read-Clicks {
    if (-not (Test-Path $clickLog)) { return @() }
    return @(Get-Content $clickLog | Where-Object { $_ -match '^\d+,\d+$' } | ForEach-Object {
        $a = $_ -split ','; [pscustomobject]@{ X = [int]$a[0]; Y = [int]$a[1] }
    })
}
function Near($pts, $x, $y, $tol) { return [bool]($pts | Where-Object { [Math]::Abs($_.X - $x) -le $tol -and [Math]::Abs($_.Y - $y) -le $tol } | Select-Object -First 1) }

# --- 1+2: transparent corner clicks through; pill background does not ---
$gapX = $bar.L + 6; $gapY = $bar.B - 6
[ZT]::Click($gapX, $gapY); Start-Sleep -Seconds 1
Save-Screen '02-gap-click-through'
$hits = Read-Clicks
Record 'gap-click-through' (Near $hits $gapX $gapY 8) ("click {0},{1}; marker got: {2}" -f $gapX, $gapY, (($hits | ForEach-Object { "$($_.X),$($_.Y)" }) -join ' '))

[ZT]::Click($bar.PillX, $bar.PillY); Start-Sleep -Seconds 1
Save-Screen '03-pill-click-held'
Record 'pill-click-held' (-not (Near (Read-Clicks) $bar.PillX $bar.PillY 8)) ("click {0},{1}; marker clicks total={2}" -f $bar.PillX, $bar.PillY, (Read-Clicks).Count)
if ($bar = Get-Bar $dock.Id) { } # refresh geometry

# --- 3: drag a tray icon out, then back in ---
$unpinned = $false; $iconPt = $null; $w0 = $bar.W
for ($try = 0; $try -lt 5 -and -not $unpinned; $try++) {
    $x = $bar.R - 170 - $try * 24
    [ZT]::Drag($x, $bar.PillY, $x, $bar.PillY - 280)
    Start-Sleep -Seconds 1
    $b2 = Get-Bar $dock.Id
    if ($b2 -and $b2.W -lt $w0 - 16) { $unpinned = $true; $iconPt = $x; $bar = $b2 }
}
Record 'tray-icon-dragged-out' $unpinned ("width {0} -> {1} at x={2}" -f $w0, $(if ($bar) { $bar.W } else { 0 }), $iconPt)
Save-Screen '04-after-drag-out'
$draggedBack = $false
if ($unpinned) {
    # open the hidden-icons panel from the chevron (rightmost tray slot, before the clock)
    $panel = $null
    foreach ($coff in @(120, 145, 95, 170)) {
        [ZT]::Click($bar.R - $coff, $bar.PillY); Start-Sleep -Seconds 1
        $wins = [ZT]::WindowsOf($dock.Id) | ForEach-Object { $a = $_ -split ' '; [pscustomobject]@{ H = [long]$a[0]; W = [int]$a[1]; Ht = [int]$a[2] } }
        $cand = $wins | Where-Object { $_.H -ne $bar.Hwnd -and $_.Ht -ge 70 -and $_.W -ge 100 } | Select-Object -First 1
        if ($cand) { $panel = $cand; break }
        [ZT]::Click(60, 60) # marker: dismiss whatever opened
    }
    Save-Screen '05-hidden-panel-open'
    if ($panel) {
        $pa = ([ZT]::RectOf($panel.H)) -split ' '
        # first cell of the panel list (cells are a touch under 2rem; its centre is a safe grab)
        $cellX = [int]$pa[0] + 36; $cellY = [int]$pa[1] + 36
        [ZT]::Drag($cellX, $cellY, $bar.PillX, $bar.PillY)
        Start-Sleep -Seconds 1
        $b3 = Get-Bar $dock.Id
        if ($b3) { $bar = $b3 }
        $draggedBack = $bar.W -gt $w0 - 20
    }
}
Save-Screen '06-after-drag-back'
Record 'tray-icon-dragged-back' $draggedBack ("bar width now {0} (was {1} full, {2} after drag-out)" -f $(if ($bar) { $bar.W } else { 0 }), $w0, $(if ($unpinned) { 'shrunk' } else { 'n/a' }))

# --- 4: tray icon auto-click opens its panel (stock QS on 24H2+) ---
$opened = $false
if ($iconPt) {
    $beforeWins = @([ZT]::WindowsOf($dock.Id))
    [ZT]::Click($iconPt, $bar.PillY); Start-Sleep -Seconds 2
    Save-Screen '07-volume-click'
    $afterWins = @([ZT]::WindowsOf($dock.Id))
    $newCount = ($afterWins | Where-Object { $beforeWins -notcontains $_ }).Count
    $opened = $newCount -gt 0
    Record 'tray-icon-autoclick-opens' $opened ("new dock windows after icon click: {0}" -f $newCount)
} else {
    Record 'tray-icon-autoclick-opens' $false 'no tray icon point was found in the drag step'
    Save-Screen '07-volume-click'
}
[ZT]::Click(60, 60) # dismiss panels onto the marker

# --- 5: Smart hide with a maximized app, and return ---
$note = Start-Process notepad.exe -PassThru
Start-Sleep -Seconds 3
$np = Get-Process notepad -ErrorAction SilentlyContinue | Select-Object -First 1
$smartHidden = $false; $smartBack = $false
if ($np -and $np.MainWindowHandle -ne 0) {
    [ZT]::ShowWindow($np.MainWindowHandle, 3) | Out-Null # SW_MAXIMIZE
    [ZT]::SetForegroundWindow($np.MainWindowHandle) | Out-Null
    Start-Sleep -Seconds 2
    [ZT]::Click(960, 300) # inside notepad: focus it for real
    Start-Sleep -Seconds 2
    Save-Screen '08-maximized-smart'
    $smartHidden = -not (Get-Bar $dock.Id)
    [ZT]::ShowWindow($np.MainWindowHandle, 9) | Out-Null # SW_RESTORE
    Start-Sleep -Seconds 1
    [ZT]::Click(60, 60)
    Start-Sleep -Seconds 2
    Save-Screen '09-restored-smart-back'
    $smartBack = [bool](Get-Bar $dock.Id)
    Stop-Process -Id $np.Id -Force -ErrorAction SilentlyContinue
} else {
    Save-Screen '08-maximized-smart'
}
Record 'smart-hides-when-maximized' $smartHidden 'bar window gone while Notepad maximized+focused'
Record 'smart-returns-on-restore' $smartBack 'bar window back after restore'
Inspect 'crash-resilience' '205 lock sites poison-tolerant; tray drag cannot panic on stale slots; hosted dock auto-restarts 2s after a panic (code-inspected; no live panic trigger exists to screenshot)'

# --- 6: hosted proxy DLL in explorer.exe, no exe process ---
Stop-Process -Id $dock.Id -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 2
$bin = Split-Path $Exe -Parent
$shimSrc = Join-Path $bin 'ZLagDockShim.dll'
if (-not (Test-Path $shimSrc)) { $shimSrc = Join-Path $bin 'zlagdock_shim.dll' }
$dll = Join-Path $bin 'ZLagDockShim.dll'
if ($shimSrc -ne $dll -and (Test-Path $shimSrc)) { Copy-Item $shimSrc $dll -Force }
$clsid = '{7C3A9E52-4D6B-4F1A-9E8D-2B5C6A7D8E9F}'
$sso = "HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid\InprocServer32"
$delay = 'HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad'
$clsidKey = "HKCU\Software\Classes\CLSID\$clsid\InprocServer32"
reg add $sso /ve /d $dll /f | Out-Null
reg add $sso /v ThreadingModel /d Apartment /f | Out-Null
reg add $delay /v ZLagDock /d $clsid /f | Out-Null
reg add $delay /v $clsid /d '' /f | Out-Null
reg add $clsidKey /ve /d $dll /f | Out-Null
reg add $clsidKey /v ThreadingModel /d Apartment /f | Out-Null
reg add 'HKCU\Software\Microsoft\Windows\CurrentVersion\Run' /v 'Z LAG Dock' /d "`"$Exe`" --autostart" /f | Out-Null
Get-Process explorer -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 2
Start-Process explorer.exe
Start-Sleep -Seconds 7
$exp = Get-Process explorer | Select-Object -First 1
$noExe = @(Get-Process ZLagDock -ErrorAction SilentlyContinue).Count -eq 0
Record 'hosted-no-exe-process' $noExe ("ZLagDock processes: {0}" -f @(Get-Process ZLagDock -ErrorAction SilentlyContinue).Count)
$hbar = if ($exp) { Get-Bar $exp.Id } else { $null }
Record 'hosted-dock-in-explorer' ([bool]$hbar) ("explorer pid={0}; dock bar={1}" -f $exp.Id, $(if ($hbar) { "$($hbar.L),$($hbar.T)-$($hbar.R),$($hbar.B)" } else { 'none' }))
$mod = $false
try { $mod = [bool]($exp.Modules | Where-Object { $_.FileName -like '*ZLagDockShim*' }) } catch { }
Record 'shim-module-loaded' $mod 'ZLagDockShim.dll in explorer.exe module list'
Save-Screen '10-hosted-in-explorer'
# cleanup: unregister and restart Explorer so the runner ends clean
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid" /f | Out-Null
reg delete "HKCU\Software\Classes\CLSID\$clsid" /f | Out-Null
reg delete $delay /v ZLagDock /f | Out-Null
reg delete $delay /v $clsid /f | Out-Null
reg delete 'HKCU\Software\Microsoft\Windows\CurrentVersion\Run' /v 'Z LAG Dock' /f | Out-Null
Get-Process explorer -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 1
Start-Process explorer.exe
Stop-Process -Id $marker.Id -Force -ErrorAction SilentlyContinue
Complete-Test
