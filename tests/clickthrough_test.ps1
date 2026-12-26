# Click-through visual test: the dock's drawn pill takes its press, transparent
# dock space (gaps/margins between bubbles) lets the click through to the app
# behind. A borderless marker window covers the screen behind the dock and
# logs (and paints) every click it actually receives; the dock is driven with
# real mouse clicks at a transparent corner and at the pill's background, and
# screenshots are saved at each step (visual-output-clickthrough/).
param([string]$OutDir = '', [string]$Exe = '')
$ErrorActionPreference = 'Continue'
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'This test only runs on a GitHub Actions runner.' }
$root = Split-Path -Parent $PSScriptRoot
if (-not $OutDir) { $OutDir = Join-Path $root 'visual-output-clickthrough' }
if (-not $Exe) { $Exe = Join-Path $root 'target\release\ZLagDock.exe' }
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$script:results = [ordered]@{}

function Record {
    param([string]$Name, [bool]$Pass, [string]$Detail = '')
    $script:results[$Name] = '{0} {1}' -f ($(if ($Pass) { 'PASS' } else { 'FAIL' })), $Detail
    Write-Host ('CHECK {0} = {1} {2}' -f $Name, $Pass, $Detail)
    $flat = ($Detail -replace '\r?\n', '%0A')
    if ($flat.Length -gt 1200) { $flat = $flat.Substring(0, 1200) }
    $level = if ($Pass) { 'notice' } else { 'error' }
    Write-Host ("::{0} title={1}::{2}" -f $level, $Name, $flat)
}

function Complete-Test {
    $lines = @('Z LAG Dock click-through visual test - OS build ' + [Environment]::OSVersion.Version.Build)
    $failed = 0
    foreach ($entry in $script:results.GetEnumerator()) {
        $lines += '{0}: {1}' -f $entry.Key, $entry.Value
        if ($entry.Value -like 'FAIL*') { $failed++ }
    }
    $lines | Set-Content (Join-Path $OutDir 'clickthrough-results.txt') -Encoding UTF8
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
    public static void Click(int x, int y) {
        SetCursorPos(x, y);
        System.Threading.Thread.Sleep(700);
        mouse_event(0x0002, 0, 0, 0, 0); System.Threading.Thread.Sleep(120);
        mouse_event(0x0004, 0, 0, 0, 0);
        System.Threading.Thread.Sleep(500);
    }
    // The widest visible window of `pid` near the bottom of the screen: the dock bar.
    public static bool BarRect(int pid, out R rect) {
        rect = new R(); bool found = false; int best = 0;
        EnumWindows(delegate(IntPtr w, IntPtr l) {
            int p; GetWindowThreadProcessId(w, out p);
            if (p != pid || !IsWindowVisible(w)) return true;
            R r; if (!GetWindowRect(w, out r)) return true;
            int wd = r.Ri - r.L, ht = r.B - r.T;
            int sh = GetSystemMetrics(1);
            if (wd > best && wd > 200 && ht > 24 && r.B > sh - 220) { best = wd; rect = r; found = true; }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
}
'@

# --- the marker window behind the dock: logs + paints every click it receives ---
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
if (-not (Test-Path $markerExe)) { Record 'marker-built' $false 'csc produced no marker.exe'; Complete-Test }
Record 'marker-built' $true $markerExe
if (Test-Path $clickLog) { Remove-Item $clickLog -Force }
$marker = Start-Process $markerExe -ArgumentList "`"$clickLog`"" -PassThru
Start-Sleep -Seconds 2

# --- seed settings (welcomed, defaults) and start the dock without touching the shell ---
$settingsDir = Join-Path $env:APPDATA 'ZLagDock'
New-Item -ItemType Directory -Path $settingsDir -Force | Out-Null
Set-Content (Join-Path $settingsDir 'settings.json') '{"schema":7,"onboarded":true}' -Encoding UTF8
$dock = Start-Process $Exe -ArgumentList '--dev-overlay' -PassThru
$bar = New-Object ZT+R
$found = $false
for ($i = 0; $i -lt 24 -and -not $found; $i++) {
    Start-Sleep -Seconds 1
    $found = [ZT]::BarRect($dock.Id, [ref]$bar)
}
Start-Sleep -Seconds 2
Record 'dock-bar-found' $found ("pid={0} rect={1},{2}-{3},{4}" -f $dock.Id, $bar.L, $bar.T, $bar.Ri, $bar.B)
if (-not $found) { Save-Screen '00-no-dock'; Stop-Process -Id $dock.Id -Force -ErrorAction SilentlyContinue; Stop-Process -Id $marker.Id -Force -ErrorAction SilentlyContinue; Complete-Test }

Save-Screen '01-dock-over-marker'

function Read-Clicks {
    if (-not (Test-Path $clickLog)) { return @() }
    return @(Get-Content $clickLog | Where-Object { $_ -match '^\d+,\d+$' } | ForEach-Object {
        $a = $_ -split ','; [pscustomobject]@{ X = [int]$a[0]; Y = [int]$a[1] }
    })
}
function Near($pts, $x, $y, $tol) {
    return [bool]($pts | Where-Object { [Math]::Abs($_.X - $x) -le $tol -and [Math]::Abs($_.Y - $y) -le $tol } | Select-Object -First 1)
}

# 1) Transparent corner of the bar window (outside the pill): the click must
#    fall through to the marker behind.
$gapX = $bar.L + 6; $gapY = $bar.B - 6
[ZT]::Click($gapX, $gapY)
Start-Sleep -Seconds 1
Save-Screen '02-gap-click-through'
$hits = Read-Clicks
Record 'gap-click-through' (Near $hits $gapX $gapY 8) ("click at {0},{1}; marker log: {2}" -f $gapX, $gapY, (($hits | ForEach-Object { "$($_.X),$($_.Y)" }) -join ' '))

# 2) The pill's own background (window centre): the dock must keep this press.
$pillX = [int](($bar.L + $bar.Ri) / 2); $pillY = [int](($bar.T + $bar.B) / 2)
$before = (Read-Clicks).Count
[ZT]::Click($pillX, $pillY)
Start-Sleep -Seconds 1
Save-Screen '03-pill-click-held'
$hits2 = Read-Clicks
Record 'pill-click-held' (-not (Near $hits2 $pillX $pillY 8)) ("click at {0},{1}; marker clicks attached before={2} after={3}" -f $pillX, $pillY, $before, $hits2.Count)

Save-Screen '04-final'
Stop-Process -Id $dock.Id -Force -ErrorAction SilentlyContinue
Stop-Process -Id $marker.Id -Force -ErrorAction SilentlyContinue
Complete-Test
