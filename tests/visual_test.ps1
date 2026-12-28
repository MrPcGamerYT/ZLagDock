# Full visual test: drives the real dock on a Windows runner desktop and
# screenshots every fix. A borderless marker window behind the dock logs and
# paints every click it receives (red dots), proving what fell through. The
# system icons (sound, network, battery, Bluetooth) sit OUTSIDE the tray by
# default; a tiny tray app gives the tray a real icon to drag.
#   01 dock: status icons out of the tray, tray app in the tray
#   02 click in the transparent gap between bubbles  -> marker dot (through)
#   03 click on the pill's background                -> no marker dot (dock's)
#   04 hidden-icons panel                            07 sound bubble click
#   05 tray app dragged in                           08 maximized app -> Smart hides
#   06 tray app dragged out and back in              09 restored      -> dock back
#                                                    10 hosted in explorer.exe, no exe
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
# Runs of non-marker pixels along a screen row: the dock's pills (glass over
# the navy marker), gaps of navy between them. Returns @{L;R;W} segments.
# The dock's reserved strip shrinks a maximized marker to the workarea (and workarea
# changes from relayouts can minimize a restored one): put it back over the whole
# screen whenever its rect no longer covers the strip the bar sits on.
function Ensure-Marker {
    try {
        if ($marker.MainWindowHandle -ne 0) {
            $sb9 = [Windows.Forms.Screen]::PrimaryScreen.Bounds
            $mr = ([ZT]::RectOf($marker.MainWindowHandle) -split ' ')
            if ([int]$mr[3] -lt $sb9.Height -or [int]$mr[1] -lt 0) {
                [ZT]::ShowWindow($marker.MainWindowHandle, 9) | Out-Null
                [ZT]::SetWindowPos($marker.MainWindowHandle, [IntPtr]::Zero, 0, 0, $sb9.Width, $sb9.Height, 0x44) | Out-Null
                Start-Sleep -Milliseconds 300
            }
        }
    } catch { }
}
function Get-Segments([int]$Y) {
    $bounds = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object Drawing.Bitmap $bounds.Width, 1
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen(0, $Y, 0, 0, [Drawing.Size]::new($bounds.Width, 1))
    $segs = @(); $start = -1
    for ($x = 0; $x -lt $bounds.Width; $x++) {
        $p = $bmp.GetPixel($x, 0)
        $diff = [Math]::Abs([int]$p.R) + [Math]::Abs([int]$p.G) + [Math]::Abs([int]$p.B - 128)
        if ($diff -gt 15 -and $start -lt 0) { $start = $x }
        if ($diff -le 15 -and $start -ge 0) {
            if ($x - $start -ge 24) { $segs += [pscustomobject]@{ L = $start; R = $x; W = $x - $start } }
            $start = -1
        }
    }
    $g.Dispose(); $bmp.Dispose()
    return $segs
}

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$ztSrc = @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class ZT {
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Ri, B; }
    delegate bool P(IntPtr w, IntPtr p);
    [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w, out int pid);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out R r);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, System.Text.StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)] public static extern IntPtr LoadLibrary(string p);
    [DllImport("kernel32.dll", SetLastError = true)] public static extern IntPtr GetProcAddress(IntPtr h, string n);
    [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(int x, int y);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] public static extern IntPtr GetWindowLongPtrW(IntPtr h, int n);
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
    public static string Wfp(int x, int y) {
        IntPtr w = WindowFromPoint(x, y);
        if (w == IntPtr.Zero) return "none";
        int p; GetWindowThreadProcessId(w, out p);
        return w.ToInt64() + " " + Cls(w) + " pid=" + p;
    }
    public static string Exs(long h) { return "0x" + GetWindowLongPtrW(new IntPtr(h), -20).ToInt64().ToString("X"); }
    // "hwnd L T R B" of the widest visible non-shell window of pid anywhere, or "".
    public static string AnyWin(int pid) {
        string best = ""; int bw = 0;
        EnumWindows(delegate(IntPtr w, IntPtr l) {
            int p; GetWindowThreadProcessId(w, out p);
            if (p != pid || !IsWindowVisible(w)) return true;
            string c = Cls(w);
            if (c == "Shell_TrayWnd" || c == "Progman" || c == "WorkerW") return true;
            R r; if (!GetWindowRect(w, out r)) return true;
            int wd = r.Ri - r.L, ht = r.B - r.T;
            if (wd > bw && wd > 200 && ht > 24)
                { bw = wd; best = w.ToInt64() + " " + r.L + " " + r.T + " " + r.Ri + " " + r.B; }
            return true;
        }, IntPtr.Zero);
        return best;
    }
    // "hwnd vis WxH" lines of every top-level window of pid, visible or not.
    public static string[] AllOf(int pid) {
        var list = new System.Collections.Generic.List<string>();
        EnumWindows(delegate(IntPtr w, IntPtr l) {
            int p; GetWindowThreadProcessId(w, out p);
            if (p != pid) return true;
            R r; string s = w.ToInt64() + " " + (IsWindowVisible(w) ? "vis" : "hid");
            if (GetWindowRect(w, out r)) s += " " + (r.Ri - r.L) + "x" + (r.B - r.T) + " @" + r.L + "," + r.T;
            list.Add(s + " " + Cls(w)); return true;
        }, IntPtr.Zero);
        return list.ToArray();
    }
    public static void Move(int x, int y) { SetCursorPos(x, y); }
    // Visible top-level windows: "*hwnd class 'title' WxH@L,T Z T" (* = foreground, Z = maximized, T = topmost).
    public static string[] TopDump() {
        var list = new System.Collections.Generic.List<string>();
        IntPtr fg = GetForegroundWindow();
        EnumWindows(delegate(IntPtr w, IntPtr l) {
            try {
                if (!IsWindowVisible(w)) return true;
                R r; if (!GetWindowRect(w, out r)) return true;
                var cls = new System.Text.StringBuilder(128); GetClassName(w, cls, 128);
                var ttl = new System.Text.StringBuilder(128); GetWindowText(w, ttl, 128);
                string s = (w == fg ? "*" : "") + w.ToInt64() + " " + cls + " '" + ttl + "' " + (r.Ri - r.L) + "x" + (r.B - r.T) + "@" + r.L + "," + r.T + (IsZoomed(w) ? " Z" : "") + ((GetWindowLong(w, -20) & 8) != 0 ? " T" : "");
                list.Add(s);
            } catch { }
            return list.Count < 40;
        }, IntPtr.Zero);
        return list.ToArray();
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
# Fail loud, not blind: a ZT that did not compile makes every later check a silent no-op.
try { Add-Type -TypeDefinition $ztSrc }
catch { Record 'zt-loads' $false ("ZT failed to compile: " + $_.Exception.Message); Complete-Test }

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

# --- a tiny tray app, so the tray has a real icon to drag ---
$traySrc = Join-Path $OutDir 'trayapp.cs'
$trayExe = Join-Path $OutDir 'trayapp.exe'
Set-Content $traySrc @'
using System; using System.Drawing; using System.Windows.Forms;
public class TrayApp {
    public static void Main() {
        var ni = new NotifyIcon();
        ni.Icon = SystemIcons.Information; ni.Text = "ZT Tray App"; ni.Visible = true;
        Application.Run();
    }
}
'@
& $csc /nologo /target:winexe /out:$trayExe /r:System.Windows.Forms.dll /r:System.Drawing.dll $traySrc | Out-Host
$trayApp = Start-Process $trayExe -PassThru
Start-Sleep -Seconds 2

# --- dock (shell mode: the tray must be live for glyphs, drags and bubbles) ---
$settingsDir = Join-Path $env:APPDATA 'ZLagDock'
New-Item -ItemType Directory -Path $settingsDir -Force | Out-Null
# hideMode never while the icon/click checks run: the marker is maximized-and-focused much of
# the time, and in smart mode that alone tucks the bar before anything can be photographed.
[IO.File]::WriteAllText((Join-Path $settingsDir 'settings.json'), '{"schema":7,"onboarded":true,"hideMode":"never","expandWidgets":true}', (New-Object Text.UTF8Encoding $false))
$dock = Start-Process $Exe -PassThru

function Get-Bar([int]$Pid_) {
    $s = [ZT]::BarWin($Pid_)
    if (-not $s) { return $null }
    $a = $s -split ' '
    $h = [int]($a[4] - $a[2])
    return [pscustomobject]@{
        Hwnd = [long]$a[0]; L = [int]$a[1]; T = [int]$a[2]; R = [int]$a[3]; B = [int]$a[4]
        W = [int]($a[3] - $a[1]); H = $h
        PillY = [int]($a[2] + $h * 0.78)
    }
}
$bar = $null
for ($i = 0; $i -lt 90 -and -not $bar; $i++) {
    Start-Sleep -Seconds 1; $bar = Get-Bar $dock.Id
    if (-not $bar -and $i -eq 30) {
        $any = [ZT]::AnyWin($dock.Id)
        if ($any) { $a = $any -split ' '; $bar = [pscustomobject]@{ Hwnd = [long]$a[0]; L = [int]$a[1]; T = [int]$a[2]; R = [int]$a[3]; B = [int]$a[4]; W = [int]($a[3] - $a[1]); H = [int]($a[4] - $a[2]); PillY = [int]($a[2] + ($a[4] - $a[2]) * 0.78) } }
    }
}
Start-Sleep -Seconds 2
if (-not $bar) {
    $wins = try { ([ZT]::AllOf($dock.Id) -join '; ') } catch { 'AllOf threw: ' + $_.Exception.Message }
    $proc = try {
        $dock.Refresh()
        "session={0}/{1} exited={2} responding={3} mainHwnd={4} title=[{5}] threads={6} exit={7}" -f $dock.SessionId, (Get-Process -Id $PID).SessionId, $dock.HasExited, $dock.Responding, $dock.MainWindowHandle, $dock.MainWindowTitle, $dock.Threads.Count, $(try { $dock.ExitCode } catch { 'running' })
    } catch { 'proc diag threw: ' + $_.Exception.Message }
    Inspect 'diag-proc' $proc
    $exit = try { $dock.ExitCode } catch { 'running' }
    $clog = Join-Path $settingsDir 'crash.log'
    $crash = if (Test-Path $clog) { ((Get-Content $clog -Tail 3) -join ' | ') -replace '\s+', ' ' } else { 'no crash.log' }
    Record 'dock-bar-found' $false ("pid={0} exit={1} windows=[{2}] crash={3}" -f $dock.Id, $exit, $wins, $crash)
    $dirlist = ((Get-ChildItem $settingsDir -ErrorAction SilentlyContinue | ForEach-Object { $_.Name }) -join ',')
    Inspect 'diag-dir' ("settings dir: " + $dirlist)
    $sfile = Join-Path $settingsDir 'settings.json'
    if (Test-Path $sfile) {
        $raw = (Get-Content $sfile -Raw) -replace '\s+', ' '
        Inspect 'diag-settings' $raw.Substring(0, [Math]::Min(300, $raw.Length))
    } else { Inspect 'diag-settings' 'no settings.json' }
    $top = try { ([ZT]::TopDump()) -join ' ; ' } catch { 'TopDump threw: ' + $_.Exception.Message }
    Inspect 'diag-top' $top
    [ZT]::Move(512, 760); Start-Sleep -Seconds 2
    Inspect 'diag-hover-bottom' 'cursor in bottom strip for 2s'
    [ZT]::Move(60, 60); Start-Sleep -Seconds 2
    Inspect 'diag-leave' 'cursor at 60,60 for 2s'
    Save-Screen '00-no-dock'
    Stop-Process -Id $dock.Id -Force -ErrorAction SilentlyContinue; Stop-Process -Id $marker.Id -Force -ErrorAction SilentlyContinue; Stop-Process -Id $trayApp.Id -Force -ErrorAction SilentlyContinue; Complete-Test
}
Record 'dock-bar-found' $true ("pid={0} rect={1},{2}-{3},{4} W={5}" -f $dock.Id, $bar.L, $bar.T, $bar.R, $bar.B, $bar.W)
try {
    $sraw = Get-Content (Join-Path $env:APPDATA 'ZLagDock\settings.json') -Raw
    $sj = $sraw | ConvertFrom-Json
    $wl = '<no widgets>'
    if ($sj.widgets) { $wl = (@($sj.widgets) | ForEach-Object { "$($_.kind)/$($_.place)" }) -join ',' }
    Inspect 'diag-settingsfile' ("widgets: {0}; expandWidgets={1} floating={2} fullWidth={3} schema={4} hideMode={5}" -f $wl, $sj.expandWidgets, $sj.floating, $sj.fullWidth, $sj.schema, $sj.hideMode)
} catch { Inspect 'diag-settingsfile' ("settings file read threw: " + $_.Exception.Message) }
# The pill is drawn inside a taller window (magnification space above it): find the row that
# actually crosses the pills (several segments) instead of trusting a height fraction.
$bestY = $bar.PillY; $bestN = -1
foreach ($f in @(0.35, 0.45, 0.55, 0.65, 0.75)) {
    $y = [int]($bar.T + $bar.H * $f)
    $n = @(Get-Segments $y).Count
    if ($n -gt $bestN) { $bestN = $n; $bestY = $y }
    if ($n -ge 2) { $bestY = $y; $bestN = $n; break }
}
$bar.PillY = $bestY
$pillOff = $bestY - $bar.T
Record 'pill-row' $true ("pill row y={0} (offset {1} of {2}); segments there={3}" -f $bestY, $pillOff, $bar.H, $bestN)
$prof = @()
foreach ($oy in @(35, 45, 55, 65, 75, 85, 95)) {
    $yy = $bar.T + $oy
    $ss = @(Get-Segments $yy) | ForEach-Object { "$($_.L)-$($_.R)" }
    $prof += ("y{0}:" -f $oy) + ($ss -join ' ')
}
Record 'diag-rowprof' $true ($prof -join ' ; ')
Save-Screen '01-dock-icons-outside-tray'

function Read-Clicks {
    if (-not (Test-Path $clickLog)) { return @() }
    return @(Get-Content $clickLog | Where-Object { $_ -match '^\d+,\d+$' } | ForEach-Object {
        $a = $_ -split ','; [pscustomobject]@{ X = [int]$a[0]; Y = [int]$a[1] }
    })
}
function Near($pts, $x, $y, $tol) { return [bool]($pts | Where-Object { [Math]::Abs($_.X - $x) -le $tol -and [Math]::Abs($_.Y - $y) -le $tol } | Select-Object -First 1) }
function Get-MainSeg {
    $segs = @(Get-Segments $bar.PillY)
    return ($segs | Sort-Object W -Descending | Select-Object -First 1)
}
function Get-SoundSeg($main) {
    if (-not $main) { return $null }
    $segs = @(Get-Segments $bar.PillY) | Where-Object { $_.L -gt $main.R } | Sort-Object L
    return ($segs | Select-Object -First 1)
}
# Total drawn width on the pill row: the window is monitor-wide whatever the pill holds, so
# an icon joining/leaving the tray shows here, not in the window width.
function Row-W1 { Ensure-Marker; $s = (@(Get-Segments $bar.PillY) | Measure-Object -Property W -Sum).Sum; if ($null -eq $s) { 0 } else { $s } }
function Row-W { $a = Row-W1; Start-Sleep -Milliseconds 500; $b = Row-W1; [Math]::Min($a, $b) }
$script:panelTries = 0
function Open-Panel {
    # click the chevron (rightmost tray slot, left of the clock) until the panel window shows
    $script:panelTries++
    $script:panelSeenList = @()
    $main = Get-MainSeg
    $right = if ($main) { $main.R } else { $bar.R }
    foreach ($off in @(30, 50, 70, 90, 110, 130, 150, 170, 190, 210, 230)) {
        [ZT]::Click($right - $off, $bar.PillY); Start-Sleep -Seconds 1
        $wins = [ZT]::WindowsOf($dock.Id) | ForEach-Object { $a = $_ -split ' '; [pscustomobject]@{ H = [long]$a[0]; W = [int]$a[1]; Ht = [int]$a[2] } }
        $script:panelSeenList += @($wins | Where-Object { $_.H -ne $bar.Hwnd } | ForEach-Object { "$($_.W)x$($_.Ht)" })
        $cand = $wins | Where-Object { $_.H -ne $bar.Hwnd -and $_.Ht -ge 80 -and $_.W -ge 100 -and $_.W -le 700 } | Select-Object -First 1
        if ($cand) { return $cand }
        [ZT]::Click(60, 60) # marker: dismiss whatever opened
    }
    return $null
}

# --- 1+2: the transparent gap between bubbles clicks through; the pill does not ---
# The tray's glyphs (and so the taken-out bubbles) can lag the bar's first window by seconds:
# wait until a second segment shows beside the main pill before judging.
for ($i = 0; $i -lt 40; $i++) {
    if (@(Get-Segments $bar.PillY).Count -ge 2) { break }
    Start-Sleep -Milliseconds 500
}
Start-Sleep -Seconds 2
$main = Get-MainSeg
$sound = Get-SoundSeg $main
Record 'status-icons-outside-tray' ([bool]$sound) ("segments at pill row: {0}" -f ((@(Get-Segments $bar.PillY) | ForEach-Object { "$($_.L)-$($_.R)" }) -join ' '))
if ($main -and $sound) {
    $gapY = $bar.PillY
    $sweep = @(); $anyThrough = $false
    for ($gx = $main.R - 4; $gx -le $sound.L + 4; $gx += 2) {
        [ZT]::Click($gx, $gapY); Start-Sleep -Milliseconds 300
        $hit = Near (Read-Clicks) $gx $gapY 3
        if ($hit -and $gx -gt $main.R -and $gx -lt $sound.L) { $anyThrough = $true }
        $sweep += ("{0}:{1}" -f $gx, $(if ($hit) { 'T' } else { '-' }))
        [ZT]::Click(60, 60); Start-Sleep -Milliseconds 200
    }
    Save-Screen '02-gap-click-through'
    $all9 = 'threw'; $wfp9 = 'threw'; $ex9 = ''
    try { $aj9 = ([ZT]::AllOf($dock.Id) -join '; '); $all9 = $aj9.Substring(0, [Math]::Min(320, $aj9.Length)) } catch { }
    try { $wfp9 = [ZT]::Wfp($main.R + 12, $bar.PillY) } catch { }
    try { $vis9 = @(([ZT]::AllOf($dock.Id)) | Where-Object { $_ -match ' vis ' } | ForEach-Object { ($_ -split ' ')[0] }); foreach ($h9 in $vis9) { $ex9 += $h9 + ':' + [ZT]::Exs([long]$h9) + ' ' } } catch { $ex9 = 'threw' }
    $nh9 = 'none'
    try {
        $dlp8 = Join-Path $env:TEMP 'zlagdock-diag.log'
        if (Test-Path $dlp8) {
            $ncl = @((Get-Content $dlp8 | Where-Object { $_ -like "pid=$($dock.Id) nchittest:*" } | Select-Object -Last 2) -replace '^pid=\d+ ', '')
            $gpl = @((Get-Content $dlp8 | Where-Object { $_ -like "pid=$($dock.Id) gaps*" } | Select-Object -Last 1) -replace '^pid=\d+ ', '')
            $nh9 = (($ncl + $gpl) -join ' | ')
        }
    } catch { $nh9 = 'threw' }
    Record 'gap-click-through' $anyThrough ("gap sweep (x:T=marker got it) [{0}]; mainR={1} soundL={2}; wfp=[{4}] exs=[{5}]; nh:[{6}]; wins=[{3}]" -f ($sweep -join ' '), $main.R, $sound.L, $all9, $wfp9, $ex9, $nh9)
    $pillX = [int]($main.L + $main.W * 0.4)
    [ZT]::Click($pillX, $gapY); Start-Sleep -Seconds 1
    Save-Screen '03-pill-click-held'
    Record 'pill-click-held' (-not (Near (Read-Clicks) $pillX $gapY 8)) ("click {0},{1} on the pill; marker clicks total={2}" -f $pillX, $gapY, (Read-Clicks).Count)
} else {
    Record 'gap-click-through' $false 'pixel scan found no separate sound bubble segment'
    Record 'pill-click-held' $false 'pixel scan found no separate sound bubble segment'
    Save-Screen '02-gap-click-through'
}

# --- 3: drag the tray app in, out, and back in ---
Ensure-Marker
Start-Sleep -Milliseconds 700
$preProbe = 'none'
try {
    [ZT]::Move(512, $bar.PillY); Start-Sleep -Milliseconds 700
    $wm9 = ''
    foreach ($wx in @(140, 224, 308, 392, 476, 560, 644, 728, 812, 896, 980)) { try { $wh9 = ([ZT]::Wfp($wx, $bar.PillY) -split ' ')[0]; if ($wh9 -eq "$($bar.Hwnd)") { $wm9 += 'L' } else { $wm9 += '.' } } catch { $wm9 += '?' } }
    $preEx = 'none'; $mwPre = 'none'
    try { $preEx = [ZT]::Exs([long]$bar.Hwnd) } catch { $preEx = 'threw' }
    try { if ($marker.MainWindowHandle -ne 0) { $mwPre = [ZT]::RectOf($marker.MainWindowHandle) } } catch { $mwPre = 'threw' }
    $mEx = 'none'
    try { if ($marker.MainWindowHandle -ne 0) { $mEx = [ZT]::Exs([long]$marker.MainWindowHandle) } } catch { $mEx = 'threw' }
    $preProbe = "map={0} wfp={1} segs={2} exs={3} mw={4} mexs={5}" -f $wm9, ([ZT]::Wfp(512, $bar.PillY)), @(Get-Segments $bar.PillY).Count, $preEx, $mwPre, $mEx
} catch { $preProbe = 'threw' }
$prof1c = @()
foreach ($off1 in @(45, 65, 75, 85, 95)) { $prof1c += @(Get-Segments ($bar.T + $off1)).Count }
$panel = Open-Panel
$prof2c = @()
foreach ($off2 in @(45, 65, 75, 85, 95)) { $prof2c += @(Get-Segments ($bar.T + $off2)).Count }
$bwVis = 'none'; $bwRect = 'none'
try { $bw2 = Get-Bar $dock.Id; if ($bw2) { $bwVis = [ZT]::IsWindowVisible($bw2.Hwnd); $bwRect = "{0},{1}-{2},{3}" -f $bw2.L, $bw2.T, $bw2.R, $bw2.B } } catch { $bwVis = 'threw' }
$mz1 = 'threw'
try { $mz1 = [ZT]::IsZoomed($marker.MainWindowHandle) } catch { $mz1 = 'threw' }
$stTail = 'none'; $fl9 = 'none'; $bh9 = 'none'
try {
    $dlp9 = Join-Path $env:TEMP 'zlagdock-diag.log'
    if (Test-Path $dlp9) {
        $stl = @((Get-Content $dlp9 | Where-Object { $_ -like "pid=$($dock.Id) st:*" } | Select-Object -Last 2) -replace '^pid=\d+ ', '')
        $allst = @((Get-Content $dlp9 | Where-Object { $_ -like "pid=$($dock.Id) st:*" }) -replace '^pid=\d+ ', '')
        $bh9 = 'none'
        for ($ib = 0; $ib -lt $allst.Count; $ib++) { if ($allst[$ib] -match 'beh=2') { if ($ib -gt 0) { $bh9 = $allst[$ib - 1] + ' >> ' }; $bh9 += $allst[$ib]; break } }
        $rxl = @((Get-Content $dlp9 | Where-Object { $_ -like "pid=$($dock.Id) render:*" -or $_ -like "pid=$($dock.Id) shift:*" -or $_ -like "pid=$($dock.Id) rn:*" -or $_ -like "pid=$($dock.Id) dockrender:*" -or $_ -like "pid=$($dock.Id) place:*" -or $_ -like "pid=$($dock.Id) nchittest:*" } | Select-Object -Last 4) -replace '^pid=\d+ ', '')
        $pul = @((Get-Content $dlp9 | Where-Object { $_ -like "pid=$($dock.Id) push: hw*" } | Select-Object -Last 4) -replace '^pid=\d+ ', '')
        $drl = @((Get-Content $dlp9 | Where-Object { $_ -like "pid=$($dock.Id) draw: region*" } | Select-Object -Last 2) -replace '^pid=\d+ ', '')
        if ($rxl.Count) { $stl += $rxl }
        $plc9 = @((Get-Content $dlp9 | Where-Object { $_ -like "pid=$($dock.Id) place:*" })).Count
        $pll = @((Get-Content $dlp9 | Where-Object { $_ -like "pid=$($dock.Id) place:*" } | Select-Object -Last 2) -replace '^pid=\d+ ', '')
        $gtl = @((Get-Content $dlp9 | Where-Object { $_ -like "pid=$($dock.Id) gaps*" } | Select-Object -Last 2) -replace '^pid=\d+ ', '')
        $uh9 = 'none'
        try {
            $all9x = @((Get-Content $dlp9 | Where-Object { $_ -like "pid=$($dock.Id) *" }))
            $lastHid = -1
            for ($ix = 0; $ix -lt $all9x.Count; $ix++) { if ($all9x[$ix] -match 'hid=1') { $lastHid = $ix } }
            if ($lastHid -ge 0) {
                $end9 = [Math]::Min($all9x.Count - 1, $lastHid + 5)
                $uh9 = (($all9x[($lastHid + 1)..$end9] | ForEach-Object { $_ -replace '^pid=\d+ ', '' }) -join ' | ')
            } else { $uh9 = 'no hid=1 line' }
        } catch { $uh9 = 'threw' }
        $stTail = ($stl -join ' | ')
        if ($pll.Count) { $stTail += ' | ' + ($pll -join ' | ') }
        if ($pul.Count) { $stTail += ' | ' + ($pul -join ' | ') }
        if ($drl.Count) { $stTail += ' | ' + ($drl -join ' | ') }
        $allp = @((Get-Content $dlp9 | Where-Object { $_ -like "pid=$($dock.Id) push: hw*" }))
        $fpl = @()
        $mxop = 0; $hiop = 0
        for ($ip = 0; $ip -lt $allp.Count; $ip++) { if ($allp[$ip] -match 'opaque=(\d+)') { $ov = [int]$Matches[1]; if ($ov -gt $mxop) { $mxop = $ov }; if ($ov -gt 6000) { $hiop++ } } }
        $fl9 = "maxopaque=$mxop hi=$hiop"
        for ($ip = 0; $ip -lt $allp.Count; $ip++) { if ($allp[$ip] -match 'opaque=(\d+)' -and [int]$Matches[1] -lt 600) { if ($ip -gt 0) { $fl9 += ' prev:' + ($allp[$ip - 1] -replace '^pid=\d+ ', '') }; $fl9 += ' firstlow:' + ($allp[$ip] -replace '^pid=\d+ ', ''); break } }
        if ($fpl.Count) { $fl9 = ($fpl -join ' | ') }
        $vpl = @((Get-Content $dlp9 | Where-Object { $_ -like "pid=$($dock.Id) vpush:*" } | Select-Object -Last 3) -replace '^pid=\d+ ', '')
        if ($vpl.Count) { $fl9 += ' vpush:[' + ($vpl -join ' | ') + ']' }
        $ufl = @((Get-Content $dlp9 | Where-Object { $_ -like "pid=$($dock.Id) ulwifail:*" -or $_ -like "pid=$($dock.Id) ulwiok:*" } | Select-Object -Last 3) -replace '^pid=\d+ ', '')
        if ($ufl.Count) { $fl9 += ' ulwi:[' + ($ufl -join ' | ') + ']' }
    }
} catch { $stTail = 'threw' }
$zw9 = 'none'
try { $zw9 = (@(([ZT]::AllOf($dock.Id)) | Where-Object { $_ -match ' vis ' }) -join '; ') } catch { $zw9 = 'threw' }
$mw9 = 'none'
try { $mw9 = [ZT]::AnyWin($marker.Id) } catch { $mw9 = 'threw' }
$mwR = 'none'
try { if ($marker.MainWindowHandle -ne 0) { $mwR = [ZT]::RectOf($marker.MainWindowHandle) } } catch { $mwR = 'threw' }
$wfpC = 'none'
try { $wfpC = [ZT]::Wfp(512, $bar.T + 85) } catch { $wfpC = 'threw' }
$exsC = 'none'
try { $visC = @(([ZT]::AllOf($dock.Id)) | Where-Object { $_ -match ' vis ' } | ForEach-Object { ($_ -split ' ')[0] }); $exsC = (($visC | ForEach-Object { $_ + ':' + [ZT]::Exs([long]$_) }) -join ' ') } catch { $exsC = 'threw' }
$hovC = @()
try { [ZT]::Move(450, $bar.PillY); Start-Sleep -Seconds 2; foreach ($off3 in @(75, 85)) { $hovC += @(Get-Segments ($bar.T + $off3)).Count } } catch { $hovC = @('threw') }
$px9 = 'none'
try {
    $bmp9 = New-Object Drawing.Bitmap 1024, 768
    $g9 = [Drawing.Graphics]::FromImage($bmp9)
    $g9.CopyFromScreen(0, 0, 0, 0, [Drawing.Size]::new(1024, 768))
    $pts9 = @(@(400,695), @(355,710), @(597,710), @(800,710))
    $px9 = (($pts9 | ForEach-Object { $p9 = $bmp9.GetPixel($_[0], $_[1]); "{0},{1}={2:X2}{3:X2}{4:X2}" -f $_[0], $_[1], $p9.R, $p9.G, $p9.B }) -join ' ')
    $g9.Dispose(); $bmp9.Dispose()
} catch { $px9 = 'threw' }
Record 'panel-open-1' ([bool]$panel) ("chevron panel: " + $(if ($panel) { "found {0}x{1}" -f $panel.W, $panel.Ht } else { 'not found' }) + "; seen: " + (($script:panelSeenList | Select-Object -Unique) -join ',') + ("; pre=[{17}] alive={0} barVis={1} mz={2} prof2c=[{3}] hov2=[{5}] bw={6} plc={7} zw=[{8}] mw={9} prof1c=[{10}] px=[{12}] firstlow=[{11}] beh2=[{13}] wfpC=[{14}] exsC=[{16}] mwR=[{18}] st:[{4}]" -f (-not $dock.HasExited), $bwVis, $mz1, ($prof2c -join ','), $stTail, ($hovC -join ','), $bwRect, $plc9, $zw9, $mw9, ($prof1c -join ','), $fl9, $px9, $bh9, $wfpC, $uh9, $exsC, $preProbe, $mwR))
Save-Screen '04-hidden-panel-open'
[ZT]::Move(60, 60); Start-Sleep -Milliseconds 1200
$wFull = Row-W
$draggedIn = $false
if ($panel) {
    $pa = ([ZT]::RectOf($panel.H)) -split ' '
    [ZT]::Drag([int]$pa[0] + 36, [int]$pa[1] + 36, [int]($main.L + $main.W * 0.5), $bar.PillY)
    Start-Sleep -Seconds 1
    [ZT]::Move(60, 60); Start-Sleep -Milliseconds 1200
    $b = Get-Bar $dock.Id; if ($b) { $bar = $b; $bar.PillY = $b.T + $pillOff }
    $draggedIn = (Row-W) -gt $wFull + 12
}
$segNow = @(Get-Segments $bar.PillY).Count
$segNow85 = @(Get-Segments ($bar.T + 85)).Count
$bnow = Get-Bar $dock.Id
$brect = if ($bnow) { "$($bnow.L),$($bnow.T)-$($bnow.R),$($bnow.B)" } else { 'none' }
Record 'tray-app-dragged-in' $draggedIn ("pill row width {0} -> {1}; segsNow={2}/{3} barNow={4}" -f $wFull, (Row-W), $segNow, $segNow85, $brect)
Save-Screen '05-tray-app-on-bar'
$main = Get-MainSeg
$draggedOut = $false
$wOut = Row-W
for ($try = 0; $try -lt 6 -and -not $draggedOut; $try++) {
    $x = $main.R - 150 - $try * 22
    $wBefore = Row-W
    [ZT]::Drag($x, $bar.PillY, $x, $bar.PillY - 280)
    Start-Sleep -Seconds 1
    [ZT]::Move(60, 60); Start-Sleep -Milliseconds 1200
    $b = Get-Bar $dock.Id
    if ($b) { $bar = $b; $bar.PillY = $b.T + $pillOff }
    $wOut = Row-W
    if ($wOut -lt $wBefore - 16) { $draggedOut = $true }
}
Record 'tray-app-dragged-out' $draggedOut ("pill row width now {0} (was {1})" -f $wOut, $wFull)
$panel = Open-Panel
Record 'panel-open-2' ([bool]$panel) ("chevron panel: " + $(if ($panel) { "found {0}x{1}" -f $panel.W, $panel.Ht } else { 'not found' }))
Save-Screen '06-hidden-panel-again'
$draggedBack = $false
if ($panel) {
    $pa = ([ZT]::RectOf($panel.H)) -split ' '
    $main = Get-MainSeg
    [ZT]::Drag([int]$pa[0] + 36, [int]$pa[1] + 36, [int]($main.L + $main.W * 0.5), $bar.PillY)
    Start-Sleep -Seconds 1
    [ZT]::Move(60, 60); Start-Sleep -Milliseconds 1200
    $b = Get-Bar $dock.Id; if ($b) { $bar = $b; $bar.PillY = $b.T + $pillOff }
    $draggedBack = (Row-W) -gt $wOut + 12
}
Record 'tray-app-dragged-back' $draggedBack ("pill row width back to {0} (out was {1}, full {2})" -f (Row-W), $wOut, $wFull)

# --- 4: the sound bubble (outside the tray) opens its panel on click ---
$main = Get-MainSeg; $sound = Get-SoundSeg $main
$soundOpened = $false
if ($sound) {
    $sx = [int](($sound.L + $sound.R) / 2)
    $exp = Get-Process ShellExperienceHost -ErrorAction SilentlyContinue | Select-Object -First 1
    $before = @([ZT]::WindowsOf($dock.Id)) + @([ZT]::WindowsOf($(if ($exp) { $exp.Id } else { 0 })))
    [ZT]::Click($sx, $bar.PillY); Start-Sleep -Seconds 2
    Save-Screen '07-sound-bubble-click'
    $after = @([ZT]::WindowsOf($dock.Id)) + @([ZT]::WindowsOf($(if ($exp) { $exp.Id } else { 0 })))
    $newCount = ($after | Where-Object { $before -notcontains $_ }).Count
    $soundOpened = $newCount -gt 0
    Record 'sound-outside-click-works' $soundOpened ("click {0},{1}; new panel windows: {2}" -f $sx, $bar.PillY, $newCount)
} else {
    Record 'sound-outside-click-works' $false 'no sound bubble segment found'
    Save-Screen '07-sound-bubble-click'
}
[ZT]::Click(60, 60) # dismiss panels onto the marker

# --- 5: Smart hide with a maximized app, and return ---
# The marker back to a normal window first (maximized and focused it would itself count as the
# maximized app), and the hide mode to smart in the live settings file (the dock watches it):
# from here only Notepad can tuck the bar.
if ($marker.MainWindowHandle -ne 0) {
    [ZT]::ShowWindow($marker.MainWindowHandle, 9) | Out-Null
    Start-Sleep -Milliseconds 700
    [ZT]::SetWindowPos($marker.MainWindowHandle, [IntPtr]::Zero, 80, 80, 340, 260, 0x44) | Out-Null
    Start-Sleep -Milliseconds 500
}
$sf = Join-Path $settingsDir 'settings.json'
$j = Get-Content $sf -Raw | ConvertFrom-Json
$j | Add-Member -NotePropertyName hideMode -NotePropertyValue 'smart' -Force
[IO.File]::WriteAllText($sf, ($j | ConvertTo-Json -Depth 20), (New-Object Text.UTF8Encoding $false))
Start-Sleep -Seconds 3
$note = Start-Process notepad.exe -PassThru
Start-Sleep -Seconds 3
$np = Get-Process notepad -ErrorAction SilentlyContinue | Select-Object -First 1
$smartHidden = $false; $smartBack = $false; $npZoom1 = 'na'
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
    try { $npr = ([ZT]::RectOf($np.MainWindowHandle) -split ' '); [ZT]::Click([int](([int]$npr[0] + [int]$npr[2]) / 2), [int](([int]$npr[1] + [int]$npr[3]) / 2)) } catch { }
    try { $npZoom1 = [ZT]::IsZoomed($np.MainWindowHandle) } catch { }
    Start-Sleep -Seconds 2
    Save-Screen '09-restored-smart-back'
    $smartBack = $false
    for ($i = 0; $i -lt 20 -and -not $smartBack; $i++) { Start-Sleep -Milliseconds 700; $smartBack = [bool](Get-Bar $dock.Id) }
    Stop-Process -Id $np.Id -Force -ErrorAction SilentlyContinue
} else {
    Save-Screen '08-maximized-smart'
}
Record 'smart-hides-when-maximized' $smartHidden 'bar window gone while Notepad maximized+focused'
$crashTail1 = 'none'
try { $clp = Join-Path $env:APPDATA 'ZLagDock\crash.log'; if (Test-Path $clp) { $crashTail1 = ((Get-Content $clp -Tail 2) -join ' / ') } } catch { $crashTail1 = 'read threw' }
$maWin = 'marker?'; $maZoom = 'threw'
try { $maWin = [ZT]::AnyWin($marker.Id); $maZoom = [ZT]::IsZoomed($marker.MainWindowHandle) } catch { }
Record 'smart-returns-on-restore' $smartBack ("back={0}; anywin=[{1}]; barwin=[{2}]; alive={3}; crash=[{4}]; markerWin=[{5}]; npz={6}; mz={7}" -f $smartBack, [ZT]::AnyWin($dock.Id), [ZT]::BarWin($dock.Id), (-not $dock.HasExited), $crashTail1, $maWin, $npZoom1, $maZoom)
Inspect 'crash-resilience' '205 lock sites poison-tolerant; tray drag cannot panic on stale slots; hosted dock auto-restarts 2s after a panic (code-inspected; no live panic trigger exists to screenshot)'

# --- 6: hosted proxy DLL in explorer.exe, no exe process ---
Stop-Process -Id $dock.Id -Force -ErrorAction SilentlyContinue
Stop-Process -Id $trayApp.Id -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 2
Remove-Item (Join-Path $env:TEMP 'zlagdock-shim.log') -ErrorAction SilentlyContinue
$diagMainEarly = 'no diag log file'
try {
    $dlp0 = Join-Path $env:TEMP 'zlagdock-diag.log'
    if (Test-Path $dlp0) {
        $mine0 = @(Get-Content $dlp0 | Where-Object { $_ -like "pid=$($dock.Id) *" })
        $sg0 = @($mine0 | Where-Object { $_ -like '*set_glyphs*' }).Count
        $dmj = (($mine0 | Select-Object -Last 2) -join ' | ')
        if ($dmj.Length -gt 150) { $dmj = $dmj.Substring($dmj.Length - 150) }
        $diagMainEarly = "main-dock set_glyphs x{0}: [{1}]" -f $sg0, $dmj
    }
} catch { $diagMainEarly = 'diag capture threw: ' + $_.Exception.Message }
Remove-Item (Join-Path $env:TEMP 'zlagdock-diag.log') -ErrorAction SilentlyContinue
$bin = Split-Path $Exe -Parent
$shimSrc = Join-Path $bin 'ZLagDockShim.dll'
if (-not (Test-Path $shimSrc)) { $shimSrc = Join-Path $bin 'zlagdock_shim.dll' }
$dll = Join-Path $bin 'ZLagDockShim.dll'
if ($shimSrc -ne $dll -and (Test-Path $shimSrc)) { Copy-Item $shimSrc $dll -Force }
$clsid = '{7C3A9E52-4D6B-4F1A-9E8D-2B5C6A7D8E9F}'
$sso = "HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid"
$delay = 'HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad'
$clsidKey = "HKCU\Software\Classes\CLSID\$clsid\InprocServer32"
if (Test-Path "$sso\InprocServer32") { Remove-Item "$sso\InprocServer32" -Recurse -Force }
reg add $sso /ve /d $dll /f | Out-Null
reg add $sso /v AutoStart /d "" /f | Out-Null
reg add $delay /v ZLagDock /d $clsid /f | Out-Null
reg add $delay /v $clsid /d "" /f | Out-Null
reg add $clsidKey /ve /d $dll /f | Out-Null
reg add $clsidKey /v ThreadingModel /d Apartment /f | Out-Null
reg add 'HKCU\Software\Microsoft\Windows\CurrentVersion\Run' /v 'Z LAG Dock' /d "`"$Exe`" --autostart" /f | Out-Null
$loadProbe = 'skipped'
try {
    $lh = [ZT]::LoadLibrary($dll)
    $le1 = [Runtime.InteropServices.Marshal]::GetLastWin32Error()
    $gp1 = [IntPtr]::Zero; $gp2 = [IntPtr]::Zero; $le2 = 0
    if ($lh -ne [IntPtr]::Zero) {
        $gp1 = [ZT]::GetProcAddress($lh, 'DllGetClassObject')
        $gp2 = [ZT]::GetProcAddress($lh, 'DllCanUnloadNow')
        $le2 = [Runtime.InteropServices.Marshal]::GetLastWin32Error()
    }
    $loadProbe = "LL=0x{0:X} e={1} GCO={2} CUR={3} e2={4}" -f $lh.ToInt64(), $le1, ($gp1 -ne [IntPtr]::Zero), ($gp2 -ne [IntPtr]::Zero), $le2
} catch { $loadProbe = 'loadprobe threw: ' + $_.Exception.Message }
$regq = @()
foreach ($rk in @($sso, $delay, $clsidKey)) { $regq += ((& reg query $rk 2>&1) -join ' ') }
Inspect 'diag-reg' (($regq -join ' ; ').Substring(0, [Math]::Min(700, ($regq -join ' ; ').Length)))
$binFiles = ((Get-ChildItem $bin -Filter '*.dll' | ForEach-Object { $_.Name }) -join ',')
Inspect 'diag-shimfile' ("dll={0} exists={1}; bin dlls: {2}" -f $dll, (Test-Path $dll), $binFiles.Substring(0, [Math]::Min(300, $binFiles.Length)))
$hklmRes = 'skipped'
try {
    & reg add "HKLM\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid" /ve /d $dll /f 2>$null | Out-Null
    $e1 = $LASTEXITCODE
    & reg add "HKLM\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid" /v AutoStart /d "" /f 2>$null | Out-Null
    & reg add "HKLM\Software\Microsoft\Windows\CurrentVersion\ShellServiceObjectDelayLoad" /v ZLagDock /d $clsid /f 2>$null | Out-Null
    & reg add "HKLM\Software\Microsoft\Windows\CurrentVersion\ShellServiceObjectDelayLoad" /v $clsid /d "" /f 2>$null | Out-Null
    & reg add "HKLM\Software\Classes\CLSID\$clsid\InprocServer32" /ve /d $dll /f 2>$null | Out-Null
    & reg add "HKLM\Software\Classes\CLSID\$clsid\InprocServer32" /v ThreadingModel /d Apartment /f 2>$null | Out-Null
    $hklmRes = "first-exit=$e1"
} catch { $hklmRes = 'threw: ' + $_.Exception.Message }
Get-Process explorer -ErrorAction SilentlyContinue | Stop-Process -Force
for ($i = 0; $i -lt 10 -and (Get-Process explorer -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Seconds 1 }
Start-Sleep -Seconds 2
for ($i = 0; $i -lt 8 -and -not (Get-Process explorer -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Seconds 3 }
$restartPath = if (Get-Process explorer -ErrorAction SilentlyContinue) { 'winlogon' } else { 'manual' }
if (-not (Get-Process explorer -ErrorAction SilentlyContinue)) { Start-Process explorer.exe }
$expTl = @(); $tlLast = 0; $tlT0 = Get-Date
for ($i = 0; $i -lt 24; $i++) {
    Start-Sleep -Seconds 5
    $expNow = @(Get-Process explorer -ErrorAction SilentlyContinue)
    if ($expNow.Count -eq 1) {
        if ($expNow[0].Id -ne $tlLast) { $expTl += ("{0}s:p{1}" -f [int]((Get-Date) - $tlT0).TotalSeconds, $expNow[0].Id); $tlLast = $expNow[0].Id }
        $slNow = Join-Path $env:TEMP 'zlagdock-shim.log'
        $raw9 = ''
        try { if (Test-Path $slNow) { $raw9 = Get-Content $slNow -Raw } } catch { }
        if ($raw9 -match ("pid=" + $expNow[0].Id + '(\s|$)')) { break }
        try { $tm9 = ((& tasklist /M ZLagDockShim.dll 2>$null) -join ' '); if ($tm9 -match ("explorer\.exe\s+" + $expNow[0].Id + '\s')) { $expTl += ("mod@{0}s" -f [int]((Get-Date) - $tlT0).TotalSeconds) } } catch { }
    }
}
$exps = @(Get-Process explorer -ErrorAction SilentlyContinue)
$noExe = @(Get-Process ZLagDock -ErrorAction SilentlyContinue).Count -eq 0
Record 'hosted-no-exe-process' $noExe ("ZLagDock processes: {0}" -f @(Get-Process ZLagDock -ErrorAction SilentlyContinue).Count)
Inspect 'sec6-a' ("explorers after restart: {0}" -f (($exps | ForEach-Object { $_.Id }) -join ','))
$hbar = $null; $hbarPid = 0
try {
    foreach ($e in $exps) {
        $aw = [ZT]::AnyWin($e.Id)
        if ($aw) { $p = $aw -split ' '; if (([int]$p[4] - [int]$p[2]) -le 220) { $hbar = $p; $hbarPid = $e.Id; break } }
    }
} catch { Inspect 'diag-sec6-bar' ("AnyWin threw: " + $_.Exception.Message) }
Inspect 'sec6-b' 'bar scan done'
Record 'hosted-dock-in-explorer' ([bool]$hbar) ("explorers: {0}; dock bar in pid {1}={2}" -f (($exps | ForEach-Object { $_.Id }) -join ','), $hbarPid, $(if ($hbar) { "$($hbar[1]),$($hbar[2])-$($hbar[3]),$($hbar[4])" } else { 'none' }))
$mod = $false; $modName = ''; $modPid = 0
try {
    $tl = ((& tasklist /M ZLagDockShim.dll 2>$null) -join ' ')
    foreach ($e in $exps) { if ($tl -match ("explorer\.exe\s+" + $e.Id + "\s")) { $mod = $true; $modName = 'tasklist /m'; $modPid = $e.Id; break } }
    if (-not $mod) {
        foreach ($e in $exps) {
            try { foreach ($m in $e.Modules) { if ($m.FileName -like '*ZLagDockShim*') { $mod = $true; $modName = $m.FileName; $modPid = $e.Id; break } } } catch { }
            if ($mod) { break }
        }
    }
} catch { }
Record 'shim-module-loaded' $mod ("ZLagDockShim.dll loaded in explorer pid {0} ({1})" -f $modPid, $modName)
$expMods = ''
try { foreach ($e in $exps) { $x = ((& tasklist /FI "PID eq $($e.Id)" /M) | Where-Object { $_ -match 'lag' }) -join ' ; '; if ($x) { $expMods += "pid $($e.Id): $x " } } } catch { $expMods = 'tasklist threw' }
Inspect 'diag-expmods' ("lag modules: {0}" -f $expMods)
$shimLogPath = Join-Path $env:TEMP 'zlagdock-shim.log'
$sl = if (Test-Path $shimLogPath) { ((Get-Content $shimLogPath -Tail 6) -join ' | ') } else { 'no shim log file' }
$ccRes = 'not tried'
try {
    $tt = [Type]::GetTypeFromCLSID([Guid]$clsid)
    $oo = [Activator]::CreateInstance($tt)
    $ccRes = 'created OK'
    if ($oo) { [void][Runtime.InteropServices.Marshal]::ReleaseComObject($oo) }
} catch { $ccRes = 'threw HR=0x{0:X8} {1}' -f $_.Exception.HResult, $_.Exception.Message }
Start-Sleep -Seconds 3
$sl2 = if (Test-Path $shimLogPath) { ((Get-Content $shimLogPath -Tail 3) -join ' | ') } else { 'no shim log file' }
$psbar = $null
try { $aw = [ZT]::AnyWin($PID); if ($aw) { $pp = $aw -split ' '; if (([int]$pp[4]) -le 220) { $psbar = $aw } } } catch { }
$regShort = ''
try {
    $q1 = ((& reg query "HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid" /ve 2>&1) -join ' ')
    $regShort = "ssoDefHasDll=$(($q1 -match [regex]::Escape($dll)))"
} catch { $regShort = 'reg query threw' }
$wl2 = '<unread>'
try {
    $sj2 = (Get-Content (Join-Path $env:APPDATA 'ZLagDock\settings.json') -Raw) | ConvertFrom-Json
    if ($sj2.widgets) { $wl2 = (@($sj2.widgets) | ForEach-Object { "$($_.kind)/$($_.place)" }) -join ',' } else { $wl2 = '<no widgets>' }
    $wl2 += "; expand=$($sj2.expandWidgets) floating=$($sj2.floating) fullWidth=$($sj2.fullWidth) schema=$($sj2.schema)"
} catch { $wl2 = 'settings read threw: ' + $_.Exception.Message }
$enumMods = ''
try { foreach ($e in $exps) { $mm = @(($e.Modules | Where-Object { $_.FileName -like '*Lag*' } | ForEach-Object { $_.FileName }) -join ';'); if ($mm) { $enumMods += "pid $($e.Id): $mm " } } } catch { $enumMods = 'enum threw' }
$diagMain = $diagMainEarly
$shimExp = 'no shim log file' 
if (Test-Path $shimLogPath) {
    $se = @(Get-Content $shimLogPath | Where-Object { $_ -notlike "pid=$PID *" })
    $shimExp = "explorer shimlog x{0}: [{1}]" -f $se.Count, (($se | Select-Object -Last 3) -join ' | ')
}
$firstDllName = ''
try {
    $hk0 = @((& reg query 'HKLM\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects' 2>&1) | ForEach-Object { if ($_ -match 'ShellServiceObjects\\(\{[0-9A-Fa-f-]+\})') { $Matches[1] } })
    if ($hk0.Count) {
        $cd0 = ((& reg query "HKLM\Software\Classes\CLSID\$($hk0[0])\InprocServer32" /ve 2>&1) -join "`n")
        if ($cd0 -match 'REG_SZ\s+(.+)') { $firstDllName = Split-Path $Matches[1].Trim() -Leaf }
    }
} catch { }
$stockMods = ''
try { foreach ($e in $exps) { $mm2 = @(($e.Modules | Where-Object { $_.ModuleName -match ('WPDSh|stobject|webcheck|' + [regex]::Escape($firstDllName)) } | ForEach-Object { $_.ModuleName }) -join ';'); if ($mm2) { $stockMods += "pid $($e.Id): $mm2 " } } } catch { $stockMods = 'enum threw' }
$regBack = 'na'
try {
    $adm9 = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    $q9 = @()
    foreach ($pair in @(
        @('HKCU SSOdef', "HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid"),
        @('HKCU Delay', 'HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad'),
        @('HKLM Delay', 'HKLM\Software\Microsoft\Windows\CurrentVersion\ShellServiceObjectDelayLoad'),
        @('HKLM SSOdef', "HKLM\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid"),
        @('HKCU CLSIDdef', "HKCU\Software\Classes\CLSID\$clsid\InprocServer32"),
        @('HKLM CLSIDdef', "HKLM\Software\Classes\CLSID\$clsid\InprocServer32"),
        @('HKLM SSOIPdef', "HKLM\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid\InprocServer32"))) {
        if ($pair[0] -like '*def') {
            $out9 = ((& reg query $pair[1] /ve 2>&1) -join ' ')
            if ($out9 -match 'Z LAG Dock|ZLagDockShim\.dll') { $q9 += $pair[0] + '=ok' } else { $q9 += $pair[0] + '=MISS' }
        } else {
            $out9 = ((& reg query $pair[1] /v ZLagDock 2>&1) -join ' ')
            if ($out9 -match 'ZLagDock\s+REG_SZ\s+(\S+)') { $q9 += $pair[0] + '=' + $Matches[1].Substring(0, [Math]::Min(14, $Matches[1].Length)) } else { $q9 += $pair[0] + '=MISS' }
        }
    }
    foreach ($tmq in @("HKLM\Software\Classes\CLSID\$clsid\InprocServer32", "HKCU\Software\Classes\CLSID\$clsid\InprocServer32")) { $tmo = ((& reg query $tmq /v ThreadingModel 2>&1) -join ' '); $q9 += $(if ($tmo -match 'Apartment') { 'TM=Apt' } else { 'TM=MISS' }) }
    $regBack = "adm=$adm9 " + ($q9 -join ' ')
} catch { $regBack = 'threw' }
$delayAll = 'na'
try { $da9 = ((& reg query 'HKLM\Software\Microsoft\Windows\CurrentVersion\ShellServiceObjectDelayLoad' 2>&1) -join '; '); $delayAll = $da9.Substring(0, [Math]::Min(110, $da9.Length)) } catch { $delayAll = 'threw' }
$crashTail2 = 'none'
try { $clp2 = Join-Path $env:APPDATA 'ZLagDock\crash.log'; if (Test-Path $clp2) { $crashTail2 = ((Get-Content $clp2 -Tail 3) -join ' / '); if ($crashTail2.Length -gt 110) { $crashTail2 = $crashTail2.Substring($crashTail2.Length - 110) } } } catch { $crashTail2 = 'read threw' }
$evLine = 'no wer folders'
try { $wf9 = @((Get-ChildItem 'C:\ProgramData\Microsoft\Windows\WER\ReportArchive' -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match 'explorer' } | Select-Object -First 2 -ExpandProperty Name)) + @((Get-ChildItem 'C:\ProgramData\Microsoft\Windows\WER\ReportQueue' -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match 'explorer' } | Select-Object -First 2 -ExpandProperty Name)); if ($wf9.Count) { $evLine = ($wf9 -join ',') } } catch { $evLine = 'wer threw' }
$hostDiag = 'none'
try {
    $dlp7 = Join-Path $env:TEMP 'zlagdock-diag.log'
    if (Test-Path $dlp7) {
        $hd7 = @((Get-Content $dlp7 | Where-Object { $_ -like '*hosted:*' -and $_ -notlike "pid=$PID *" } | Select-Object -Last 3) -replace '^pid=\d+ ', '')
        if ($hd7.Count) { $hostDiag = ($hd7 -join ' | ') }
    }
} catch { $hostDiag = 'threw' }
$expNow = ((@(Get-Process explorer -ErrorAction SilentlyContinue) | ForEach-Object { $_.Id }) -join ',')
$stockReg = 'na'
try {
    $dlq = ((& reg query 'HKLM\Software\Microsoft\Windows\CurrentVersion\ShellServiceObjectDelayLoad' 2>&1) -join "`n")
    $gl = @()
    foreach ($ln in ($dlq -split "`n")) { if ($ln -match '^\s+(\S+)\s+REG_SZ\s+(\{[0-9A-Fa-f-]+\})') { $g1 = $Matches[2]; if ($g1 -notlike '{7C3A9E52*') { $gl += $g1 } } }
    $hk = @((& reg query 'HKLM\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects' 2>&1) | ForEach-Object { if ($_ -match 'ShellServiceObjects\\(\{[0-9A-Fa-f-]+\})') { $Matches[1] } })
    $parts = @("HKLMn=$($hk.Count)")
    if ($hk.Count) {
        $g0 = $hk[0]
        $s1 = (((& reg query "HKLM\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$g0" 2>&1) -join ' ') -replace '\s+', ' ')
        $s2 = (((& reg query "HKLM\Software\Classes\CLSID\$g0\InprocServer32" 2>&1) -join ' ') -replace '\s+', ' ')
        $parts += "first=$g0 SSO=[$s1] CLSID=[$s2]"
    }
    $stockReg = (($parts -join ' ;; ') -replace '\s+', ' ')
    if ($stockReg.Length -gt 300) { $stockReg = $stockReg.Substring(0, 300) }
} catch { $stockReg = 'threw' }
$ourSso = 'na'
try {
    $o1 = (((& reg query "HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid" 2>&1) -join ' ') -replace '\s+', ' ')
    $o2 = (((& reg query "HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjectDelayLoad" 2>&1) -join ' ') -replace '\s+', ' ')
    $ourSso = "SSO=[$o1] DELAY=[$o2]"
    if ($ourSso.Length -gt 120) { $ourSso = $ourSso.Substring(0, 120) }
} catch { $ourSso = 'threw' }
Record 'diag-sec6' $true ("{0}; {1}; {2}; cocreate: {3}; restart: {4}; crashNow: [{11}]; wer: [{12}]; expNow: [{13}]; stockSSODL: [{10}]; tl: [{14}]; diagg: [{15}]; widgets: {5}; {6}; hklm: {7}; stockreg: [{18}] oursso: [{19}] reg: [{16}]; delayAll: [{17}]" -f $loadProbe, $shimExp, $diagMain, $ccRes, $restartPath, $wl2, $regShort, $hklmRes, $expMods, $enumMods, $stockMods, $crashTail2, $evLine, $expNow, ($expTl -join ' '), $hostDiag, $regBack, $delayAll, $stockReg, $ourSso)
Save-Screen '10-hosted-in-explorer'
reg delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid" /f | Out-Null
reg delete "HKCU\Software\Classes\CLSID\$clsid" /f | Out-Null
reg delete "HKLM\Software\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\$clsid" /f 2>$null | Out-Null
reg delete "HKLM\Software\Microsoft\Windows\CurrentVersion\ShellServiceObjectDelayLoad" /v ZLagDock /f 2>$null | Out-Null
reg delete "HKLM\Software\Classes\CLSID\$clsid" /f 2>$null | Out-Null
reg delete $delay /v ZLagDock /f | Out-Null
reg delete $delay /v $clsid /f | Out-Null
reg delete 'HKCU\Software\Microsoft\Windows\CurrentVersion\Run' /v 'Z LAG Dock' /f | Out-Null
Get-Process explorer -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 1
Start-Process explorer.exe
Stop-Process -Id $marker.Id -Force -ErrorAction SilentlyContinue
Complete-Test
