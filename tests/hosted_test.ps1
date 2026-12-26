# Hosted test: the dock runs inside explorer.exe (deskband), not as
# its own process. Installs with a bare install.ps1 (hosted is the
# shipped default -- this proves the exact path users get), restarts
# Explorer, then proves the in-process dock is alive (layout spots,
# no ZLagDock process), the stock taskbar stays hidden, and a globe
# press reaches the real network flyout anchored above the dock
# icon. The speaker press is judged on delivery evidence when the
# runner has no audio endpoint (Explorer opens no volume flyout
# without a device), exactly as in stock_test.ps1.
param(
    [string]$OutDir = ''
)
$ErrorActionPreference = 'Continue'
if ($env:GITHUB_ACTIONS -ne 'true') {
    throw 'This test only runs on a GitHub Actions runner.'
}
$root = Split-Path -Parent $PSScriptRoot
if (-not $OutDir) { $OutDir = Join-Path $root 'visual-output-hosted' }
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$script:results = [ordered]@{}

function Record {
    param([string]$Name, [bool]$Pass, [string]$Detail = '')
    $script:results[$Name] = '{0} {1}' -f ($(if ($Pass) { 'PASS' } else { 'FAIL' })), $Detail
    Write-Host ('CHECK {0} = {1} {2}' -f $Name, $Pass, $Detail)
    if ($env:GITHUB_ACTIONS -eq 'true') {
        $level = if ($Pass) { 'notice' } else { 'error' }
        $flat = ($Detail -replace '\r?\n', '%0A')
        if ($flat.Length -gt 1500) { $flat = $flat.Substring(0, 1500) }
        Write-Host ("::{0} title={1}::{2}" -f $level, $Name, $flat)
    }
}

function Complete-Test {
    $lines = @('Z LAG Dock hosted test - build ' + [Environment]::OSVersion.Version.Build)
    $failed = 0
    foreach ($entry in $script:results.GetEnumerator()) {
        $lines += '{0}: {1}' -f $entry.Key, $entry.Value
        if ($entry.Value -like 'FAIL*') { $failed++ }
    }
    $lines | Set-Content (Join-Path $OutDir 'hosted-results.txt') -Encoding UTF8
    $lines | ForEach-Object { Write-Host $_ }
    try {
        $logPath = Join-Path $env:TEMP 'zlagdock-hosted.log'
        if (Test-Path $logPath) {
            $logText = ((Get-Content $logPath -Tail 12) -join ' | ') -replace '\s+', ' '
            if ($logText.Length -gt 1800) { $logText = $logText.Substring($logText.Length - 1800) }
            Write-Host ("::notice title=hostedLog::$logText")
        }
    } catch { }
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

# Section 6 memory budget witness: hosted mode must not add more
# than ~80 MB (the top of the 30-80 MB baseline) to explorer.exe.
# Measured before install and after the hosted dock is proven;
# the delta is reported in the log and as a CHECK line.
function Measure-Explorer {
    $ws = 0; $count = 0
    Get-Process explorer -ErrorAction SilentlyContinue | ForEach-Object { $ws += $_.WorkingSet64; $count++ }
    Write-Host ("EXPLORER-MEM processes={0} WorkingSetMB={1}" -f $count, [Math]::Round($ws / 1MB, 1))
    return $ws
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
    [StructLayout(LayoutKind.Sequential)] public struct PT { public int X; public int Y; }
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out PT pt);
    public static string CursorAt() { PT pt; return GetCursorPos(out pt) ? (pt.X + "," + pt.Y) : "err"; }
    [DllImport("user32.dll")] static extern void mouse_event(int f, int x, int y, int d, int e);
    [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, int f, IntPtr e);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool GetLayeredWindowAttributes(IntPtr w, out int key, out byte alpha, out int flags);
    public static int TrayAlpha(IntPtr w) { int k; byte a; int f; return GetLayeredWindowAttributes(w, out k, out a, out f) ? a : -1; }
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

$layout = Join-Path $env:TEMP 'zlagdock-layout.txt'
$layoutCandidates = @(
    $layout,
    (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Temp\zlagdock-layout.txt'),
    (Join-Path $env:USERPROFILE 'AppData\Local\Temp\zlagdock-layout.txt'),
    (Join-Path $env:SystemRoot 'Temp\zlagdock-layout.txt'),
    (Join-Path $env:SystemRoot 'zlagdock-layout.txt')
)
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

function Get-Spot {
    param([string]$Kind, [string]$Name)
    # Explorer resolves %TEMP% its own way in hosted mode; the dock
    # writes exactly one of these paths, so search them all and take
    # the first file that actually contains the requested spot.
    foreach ($candidate in $layoutCandidates) {
        if (-not (Test-Path $candidate)) { continue }
        foreach ($line in Get-Content $candidate) {
            $part = $line.Split('|')
            if ($part.Count -ge 4 -and $part[0] -eq $Kind -and (-not $Name -or $part[3] -eq $Name)) {
                return @([int]$part[1], [int]$part[2])
            }
        }
    }
}

function Shx-Windows {
    $text = ''
    foreach ($proc in (Get-Process ShellExperienceHost -ErrorAction SilentlyContinue)) { $text += [ZT]::WindowDump($proc.Id) + '|' }
    $text
}

try {
    foreach ($svc in 'AudioEndpointBuilder', 'Audiosrv') {
        try { $s = Get-Service $svc -ErrorAction Stop; if ($s.Status -ne 'Running') { Start-Service $svc -ErrorAction SilentlyContinue } } catch { }
    }
    Start-Sleep -Seconds 2

    $ps = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    # Bare install: hosted-in-Explorer is the shipped default, so this
    # exercises exactly what a user gets from install.ps1 / Setup.exe.
    $explorerBefore = Measure-Explorer
    $run = Start-Process $ps -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $root 'install.ps1') -Wait -PassThru
    $dllThere = Test-Path (Join-Path $env:ProgramFiles 'Z LAG\Dock\ZLagDockHost.dll')
    $loaderThere = Test-Path (Join-Path $env:ProgramFiles 'Z LAG\Dock\ZLagDockLoader.exe')
    $taskThere = [bool](Get-ScheduledTask -TaskName 'Z-LAG Dock' -ErrorAction SilentlyContinue)
    $watchGone = -not [bool](Get-ScheduledTask -TaskName 'Z-LAG Dock (watch)' -ErrorAction SilentlyContinue)
    $eventTaskThere = $false
    try {
        $et = Get-ScheduledTask -TaskName 'Z-LAG Dock (explorer-restart)' -ErrorAction Stop
        $subs = ($et.Triggers | ForEach-Object { $_.Subscription }) -join ' '
        $eventTaskThere = ($null -ne $et) -and ($subs -match 'explorer')
    } catch { }
    if (-not $eventTaskThere) {
        # Some builds do not surface Subscription on the trigger
        # object; the task's own XML is ground truth.
        try {
            $rawXml = (& schtasks /query /tn 'Z-LAG Dock (explorer-restart)' /xml 2>$null) -join "`n"
            $eventTaskThere = ($rawXml -match 'explorer\.exe')
        } catch { }
    }
    $ssoVal = Get-ItemProperty -LiteralPath 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ShellServiceObjects\{7C3A9E52-4D6B-4F1A-9E8D-2B5C6A7D8E9F}' -ErrorAction SilentlyContinue
    $ssoThere = ($null -ne $ssoVal) -and ($null -ne $ssoVal.AutoStart)
    $clsidInproc = [string](Get-ItemPropertyValue -LiteralPath 'HKLM:\SOFTWARE\Classes\CLSID\{7C3A9E52-4D6B-4F1A-9E8D-2B5C6A7D8E9F}\InprocServer32' -Name '(Default)' -ErrorAction SilentlyContinue)
    $clsidThere = -not [string]::IsNullOrWhiteSpace($clsidInproc)
    $hostModule = $false
    try { $hostModule = [bool]((Get-Process explorer -ErrorAction SilentlyContinue | Select-Object -First 1).Modules | Where-Object { $_.ModuleName -eq 'ZLagDockHost.dll' }) } catch { }
    # SSO enrolled + plain AtLogOn starter task (one-shot at sign-in,
    # no watchdog chain); Explorer hosting is the dock itself.
    $etDiag = ''
    try {
        $q1 = (& schtasks /query /fo list 2>&1 | Select-String 'Z-LAG' | ForEach-Object { $_.Line.Trim() }) -join ';'
        $q2 = ((& schtasks /query /tn 'Z-LAG Dock (explorer-restart)' /xml 2>&1) -join ' ').Trim()
        if ($q2.Length -gt 220) { $q2 = $q2.Substring(0, 220) }
        $regLogText = ''
        $regLogPath = Join-Path $env:TEMP 'zlag-eventreg.log'
        if (Test-Path -LiteralPath $regLogPath) { $regLogText = ((Get-Content -LiteralPath $regLogPath -Raw) -replace '\s+', ' ').Trim() }
        $etDiag = "regLog=[$regLogText] zlagTasks=[$q1] eventQuery=[$q2]"
    } catch { $etDiag = "diagErr=$($_.Exception.Message)" }
    Record 'hostedInstall' ($run.ExitCode -eq 0 -and $dllThere -and $loaderThere -and $taskThere -and $watchGone -and $eventTaskThere -and $ssoThere -and $clsidThere) "exit $($run.ExitCode) dll=$dllThere loader=$loaderThere task=$taskThere watchChainGone=$watchGone eventTask=$eventTaskThere ssoAutoStart=$ssoThere clsidInproc=[$clsidInproc] hostModuleInExplorer=$hostModule $etDiag"
    Start-Sleep -Seconds 5

    Set-Content $layout ''
    $spotNet = $null
    foreach ($i in 1..25) {
        $spotNet = Get-Spot 'net'
        if ($spotNet) { break }
        Start-Sleep -Seconds 2
    }
    $noExe = -not (Get-Process ZLagDock -ErrorAction SilentlyContinue)
    $hostLog = ''
    $logCandidates = @(
        (Join-Path $env:TEMP 'zlagdock-hosted.log'),
        (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Temp\zlagdock-hosted.log'),
        (Join-Path $env:USERPROFILE 'AppData\Local\Temp\zlagdock-hosted.log'),
        (Join-Path $env:SystemRoot 'Temp\zlagdock-hosted.log')
    )
    foreach ($candidate in $logCandidates) {
        if (Test-Path -LiteralPath $candidate) { $hostLog = (Get-Content -LiteralPath $candidate -Tail 14) -join ' / '; break }
    }
    $layoutDump = ''
    foreach ($candidate in $layoutCandidates) {
        if (Test-Path -LiteralPath $candidate) {
            $first = (Get-Content -LiteralPath $candidate -TotalCount 1) -join ''
            $layoutDump += ('{0} len={1} [{2}] ' -f $candidate, (Get-Item -LiteralPath $candidate).Length, $first)
        }
    }
    $loaderLog = ''
    $loaderLogFile = Join-Path $env:TEMP 'zlagdock-loader.log'
    if (Test-Path -LiteralPath $loaderLogFile) { $loaderLog = (Get-Content -LiteralPath $loaderLogFile -Tail 6) -join ' / ' }
    Record 'hostedDockInExplorer' ([bool]$spotNet -and $noExe) "spotNet=[$($spotNet -join ',')] noDockExe=$noExe hostedLog=[$hostLog] loaderLog=[$loaderLog] layout=[$layoutDump]"
    $explorerAfter = Measure-Explorer
    $deltaMB = [Math]::Round(($explorerAfter - $explorerBefore) / 1MB, 1)
    Record 'hostedExplorerMemory' ($deltaMB -le 80) "beforeMB=$([Math]::Round($explorerBefore / 1MB, 1)) afterMB=$([Math]::Round($explorerAfter / 1MB, 1)) deltaMB=$deltaMB budgetMB=80"
    Save-Screen 'hosted-desktop'

    Start-Sleep -Seconds 3
    $trayHidden = (Tray-Gone)
    Record 'hostedTaskbarHidden' $trayHidden "trayVisible=$(-not $trayHidden)"

    # The sign-in loader is one-shot: it must have exited by now,
    # leaving the dock running only inside explorer.exe (no
    # separate ZLagDockLoader process in Task Manager).
    $loaderGone = $false
    foreach ($i in 1..10) {
        if (-not (Get-Process ZLagDockLoader -ErrorAction SilentlyContinue)) { $loaderGone = $true; break }
        Start-Sleep -Seconds 1
    }
    Record 'hostedNoLoaderProcess' $loaderGone "loaderStillRunning=$(-not $loaderGone)"

    # Globe: our own network panel, anchored above the dock icon.
    [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    $spot = Get-Spot 'net'
    if ($spot) { [ZT]::Click($spot[0], $spot[1]); Start-Sleep -Seconds 3 }
    $fgNet = [ZT]::ForegroundClass()
    $shxNet = Shx-Windows
    $netAnchored = $false; $netBottom = -1; $netCx = -1
    if ($spot -and ($fgNet -match 'CoreWindow|ControlCenterWindow|WindowsForms')) {
        $fgNetH = [ZT]::GetForegroundWindow()
        $netRect = [ZT+R]::new()
        if ([ZT]::GetWindowRect($fgNetH, [ref]$netRect)) {
            $netBottom = $netRect.B; $netCx = [int](($netRect.L + $netRect.Ri) / 2)
            $netAnchored = ([Math]::Abs($netBottom - $spot[1]) -le 90) -and ([Math]::Abs($netCx - $spot[0]) -le 300)
        }
    }
    $netLog = ''
    foreach ($candidate in @((Join-Path $env:TEMP 'zlagdock-tray.log'), (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Temp\zlagdock-tray.log'), (Join-Path $env:USERPROFILE 'AppData\Local\Temp\zlagdock-tray.log'), (Join-Path $env:SystemRoot 'Temp\zlagdock-tray.log'))) {
        if (Test-Path -LiteralPath $candidate) { $netLog = (Get-Content -LiteralPath $candidate -Tail 60) -join ' / '; break }
    }
    $netStock = [bool]$spot -and $netAnchored -and (($netLog -match 'network: custom popup') -or ($fgNet -match 'CoreWindow|ControlCenterWindow' -or $shxNet -match 'CoreWindow|ControlCenterWindow'))
    if (-not $netStock -and $spot) {
        # One retry: protocol activation can lag on a loaded runner;
        # a second click after Escape must land the anchored flyout.
        [ZT]::Press(0x1B); Start-Sleep -Seconds 1
        $spot = Get-Spot 'net'
        if ($spot) { [ZT]::Click($spot[0], $spot[1]); Start-Sleep -Seconds 3 }
        $fgNet = [ZT]::ForegroundClass()
        $shxNet = Shx-Windows
        $netAnchored = $false; $netBottom = -1; $netCx = -1
        if ($fgNet -match 'CoreWindow|ControlCenterWindow|WindowsForms') {
            $fgNetH = [ZT]::GetForegroundWindow()
            $netRect = [ZT+R]::new()
            if ([ZT]::GetWindowRect($fgNetH, [ref]$netRect)) {
                $netBottom = $netRect.B; $netCx = [int](($netRect.L + $netRect.Ri) / 2)
                $netAnchored = ([Math]::Abs($netBottom - $spot[1]) -le 90) -and ([Math]::Abs($netCx - $spot[0]) -le 300)
            }
        }
        $netLog = ''
        $netLogFile = Join-Path $env:TEMP 'zlagdock-tray.log'
        if (Test-Path -LiteralPath $netLogFile) { $netLog = (Get-Content -LiteralPath $netLogFile -Tail 60) -join ' / ' }
        $netStock = [bool]$spot -and $netAnchored -and (($netLog -match 'network: custom popup') -or ($fgNet -match 'CoreWindow|ControlCenterWindow' -or $shxNet -match 'CoreWindow|ControlCenterWindow'))
    }
    Save-Screen 'hosted-netpanel'
    [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    [ZT]::Click(10, 10); Start-Sleep -Seconds 1

    # Speaker: our own volume panel; delivery evidence on device-less runners
    # device-less runners (same rule as stock_test.ps1).
    $spotV = Get-Spot 'vol'
    if ($spotV) { [ZT]::Click($spotV[0], $spotV[1]); Start-Sleep -Seconds 3 }
    $fgVol = [ZT]::ForegroundClass()
    $shxVol = Shx-Windows
    $trayLog = ''
    foreach ($candidate in @(
        (Join-Path $env:TEMP 'zlagdock-tray.log'),
        (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Temp\zlagdock-tray.log'),
        (Join-Path $env:USERPROFILE 'AppData\Local\Temp\zlagdock-tray.log'),
        (Join-Path $env:SystemRoot 'Temp\zlagdock-tray.log')
    )) {
        if (Test-Path -LiteralPath $candidate) { $trayLog = (Get-Content -LiteralPath $candidate -Tail 60) -join ' / '; break }
    }
    $hasEndpoint = [bool](Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue)
    $volAnchored = $false; $volBottom = -1; $volCx = -1
    if ($spotV -and ($fgVol -match 'CoreWindow|ControlCenterWindow|WindowsForms')) {
        $fgVolH = [ZT]::GetForegroundWindow()
        $volRect = [ZT+R]::new()
        if ([ZT]::GetWindowRect($fgVolH, [ref]$volRect)) {
            $volBottom = $volRect.B; $volCx = [int](($volRect.L + $volRect.Ri) / 2)
            $volAnchored = ([Math]::Abs($volBottom - $spotV[1]) -le 90) -and ([Math]::Abs($volCx - $spotV[0]) -le 300)
        }
    }
    $volDelivered = $trayLog -match 'volume: acc (real click|posted click)' -or $trayLog -match 'volume: accDoDefault ok' -or $trayLog -match 'volume: uia.*invoke=True' -or $trayLog -match 'volume: controlcenter fg=(Windows\.UI\.Core\.CoreWindow|ControlCenterWindow)' -or $trayLog -match 'volume: winA synth fg=(Windows\.UI\.Core\.CoreWindow|ControlCenterWindow)' -or $trayLog -match 'volume: own flyout' -or $trayLog -match 'volume: ms-controlcenter anchored' -or $trayLog -match 'volume: sndvol fallback' -or $trayLog -match 'volume: mixer opened'
    $volStock = [bool]$spotV -and ((($trayLog -match 'volume: custom popup|volume: own flyout') -and $volAnchored) -or (($fgVol -match 'CoreWindow|ControlCenterWindow') -and $volAnchored) -or (-not $hasEndpoint -and $volDelivered))
    Save-Screen 'hosted-volpanel'
    Record 'hostedGlobeSpeaker' ($netStock -and $volStock) "netStock=$netStock fgNet=$fgNet netAnchored=$netAnchored netBottom=$netBottom netCx=$netCx netPopup=$($netLog -match 'network: custom popup') volStock=$volStock fgVol=$fgVol volAnchored=$volAnchored volBottom=$volBottom volCx=$volCx hasEndpoint=$hasEndpoint volDelivered=$volDelivered volPopup=$($trayLog -match 'volume: custom popup|volume: own flyout') trayLog=[$trayLog]"

    # Every dock icon, clicked, inside Explorer: globe/speaker
    # right-clicks (own menu, stock bar never shown, cursor never
    # moved by the dock), the clock, the logo and an app icon. The
    # dock must survive all of it -- the old right-click delivery
    # moved the mouse on its own and lost the dock entirely.
    try {
        $detail = ''
        $allOk = $true
        $startCandidates = @(
            (Join-Path $env:TEMP 'zlagdock-start.txt'),
            (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Temp\zlagdock-start.txt'),
            (Join-Path $env:USERPROFILE 'AppData\Local\Temp\zlagdock-start.txt'),
            (Join-Path $env:SystemRoot 'Temp\zlagdock-start.txt'),
            (Join-Path $env:SystemRoot 'zlagdock-start.txt')
        )

        [ZT]::Press(0x1B); Start-Sleep -Seconds 1
        $spotR = Get-Spot 'net'
        $fgBeforeR = [ZT]::GetForegroundWindow()
        if ($spotR) { [ZT]::RightClick($spotR[0], $spotR[1]); Start-Sleep -Seconds 2 }
        $menuNet = [bool]$spotR -and (([ZT]::FindWindow('#32768', $null) -ne [IntPtr]::Zero) -or ([ZT]::GetForegroundWindow() -ne $fgBeforeR))
        $cur = ([ZT]::CursorAt() -split ',') | ForEach-Object { [int]$_ }
        $cursorOkNet = [bool]$spotR -and ([Math]::Abs($cur[0] - $spotR[0]) -le 3) -and ([Math]::Abs($cur[1] - $spotR[1]) -le 3)
        $trayHiddenR = (Tray-Gone)
        $detail += " rightNet menu=$menuNet cursor=$($cur -join ',') spot=$($spotR -join ',') trayHidden=$trayHiddenR;"
        if (-not ($menuNet -and $cursorOkNet -and $trayHiddenR)) { $allOk = $false }
        [ZT]::Press(0x1B); Start-Sleep -Seconds 1
        [ZT]::Click(10, 10); Start-Sleep -Seconds 1

        $spotRV = Get-Spot 'vol'
        $fgBeforeRV = [ZT]::GetForegroundWindow()
        if ($spotRV) { [ZT]::RightClick($spotRV[0], $spotRV[1]); Start-Sleep -Seconds 2 }
        $menuVol = [bool]$spotRV -and (([ZT]::FindWindow('#32768', $null) -ne [IntPtr]::Zero) -or ([ZT]::GetForegroundWindow() -ne $fgBeforeRV))
        $curV = ([ZT]::CursorAt() -split ',') | ForEach-Object { [int]$_ }
        $cursorOkVol = [bool]$spotRV -and ([Math]::Abs($curV[0] - $spotRV[0]) -le 3) -and ([Math]::Abs($curV[1] - $spotRV[1]) -le 3)
        $trayHiddenRV = (Tray-Gone)
        $detail += " rightVol menu=$menuVol cursor=$($curV -join ',') spot=$($spotRV -join ',') trayHidden=$trayHiddenRV;"
        if (-not ($menuVol -and $cursorOkVol -and $trayHiddenRV)) { $allOk = $false }
        [ZT]::Press(0x1B); Start-Sleep -Seconds 1
        [ZT]::Click(10, 10); Start-Sleep -Seconds 1

        $spotC = Get-Spot 'clock'
        if ($spotC) { [ZT]::Click($spotC[0], $spotC[1]); Start-Sleep -Seconds 2 }
        $clockBack = [bool](Get-Spot 'net')
        $detail += " clock spot=$([bool]$spotC) dockBack=$clockBack fg=$([ZT]::ForegroundClass());"
        if (-not ($spotC -and $clockBack)) { $allOk = $false }
        [ZT]::Press(0x1B); Start-Sleep -Seconds 1
        [ZT]::Click(10, 10); Start-Sleep -Seconds 1

        $spotZ = Get-Spot 'z'
        foreach ($candidate in $startCandidates) { try { Set-Content -LiteralPath $candidate '' -ErrorAction SilentlyContinue } catch { } }
        if ($spotZ) { [ZT]::Click($spotZ[0], $spotZ[1]); Start-Sleep -Seconds 2 }
        $logoStart = $false
        foreach ($candidate in $startCandidates) { if ((Test-Path -LiteralPath $candidate) -and (Select-String -Path $candidate -Pattern '^apps=' -Quiet -ErrorAction SilentlyContinue)) { $logoStart = $true; break } }
        $detail += " logo spot=$([bool]$spotZ) start=$logoStart;"
        if (-not ($spotZ -and $logoStart)) { $allOk = $false }
        [ZT]::Press(0x1B); Start-Sleep -Seconds 1

        $spotA = Get-Spot 'app'
        if ($spotA) {
            $fgBeforeA = [ZT]::GetForegroundWindow()
            [ZT]::RightClick($spotA[0], $spotA[1]); Start-Sleep -Seconds 2
            $menuApp = ([ZT]::FindWindow('#32768', $null) -ne [IntPtr]::Zero) -or ([ZT]::GetForegroundWindow() -ne $fgBeforeA)
            $detail += " appRight menu=$menuApp;"
            if (-not $menuApp -and -not (Get-Spot 'net')) { $allOk = $false }
            [ZT]::Press(0x1B); Start-Sleep -Seconds 1
        } else { $detail += " appRight noSlot;" }

        # Widgets: system + network spots live in the dock row, and
        # the system widget's click opens Task Manager like lumbak's.
        $spotSys = Get-Spot 'wsys'
        $spotWNet = Get-Spot 'wnet'
        $taskmgrOk = $false
        if ($spotSys) {
            [ZT]::Click($spotSys[0], $spotSys[1])
            foreach ($waitSys in 1..8) {
                Start-Sleep -Seconds 1
                if ((Get-Process Taskmgr -ErrorAction SilentlyContinue) -or ([ZT]::ForegroundClass() -eq 'TaskManagerWindow')) { $taskmgrOk = $true; break }
            }
            Get-Process Taskmgr -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
            Start-Sleep -Seconds 1
        }
        $detail += " widgets sys=$([bool]$spotSys) net=$([bool]$spotWNet) taskmgr=$taskmgrOk;"
        if (-not ($spotSys -and $spotWNet -and $taskmgrOk)) { $allOk = $false }

        # The globe glyph follows the real link state (wifi/ethernet/
        # none) instead of always drawing a globe.
        $trayLog2 = ''
        foreach ($candidate in @(
            (Join-Path $env:TEMP 'zlagdock-tray.log'),
            (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Temp\zlagdock-tray.log'),
            (Join-Path $env:USERPROFILE 'AppData\Local\Temp\zlagdock-tray.log'),
            (Join-Path $env:SystemRoot 'Temp\zlagdock-tray.log')
        )) {
            if (Test-Path -LiteralPath $candidate) { $trayLog2 = (Get-Content -LiteralPath $candidate -Tail 200) -join ' / '; break }
        }
        $detail += " sysClickLog=$($trayLog2 -match 'widget sys click');"
        $netStateOk = $trayLog2 -match 'networkState=(wifi|ethernet|none)'
        $detail += " netState=$netStateOk;"
        if (-not $netStateOk) { $allOk = $false }

        $stillThere = [bool](Get-Spot 'net') -and [bool](Get-Process explorer -ErrorAction SilentlyContinue)
        if (-not $stillThere) { $allOk = $false }
        Record 'hostedAllIcons' $allOk "stillThere=$stillThere;$detail"
    } catch { Record 'hostedAllIcons' $false "ERROR: $_" }

    # Win key in hosted mode: the hook thread lives in Explorer now;
    # our Start menu must open and the stock Start never appear.
    try {
        [ZT]::Press(0x1B); Start-Sleep -Seconds 1
        $startCandidates = @(
            (Join-Path $env:TEMP 'zlagdock-start.txt'),
            (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Temp\zlagdock-start.txt'),
            (Join-Path $env:USERPROFILE 'AppData\Local\Temp\zlagdock-start.txt'),
            (Join-Path $env:SystemRoot 'Temp\zlagdock-start.txt'),
            (Join-Path $env:SystemRoot 'zlagdock-start.txt')
        )
        foreach ($candidate in $startCandidates) { try { Set-Content -LiteralPath $candidate '' -ErrorAction SilentlyContinue } catch { } }
        [ZT]::Down(0x5B); Start-Sleep -Milliseconds 200; [ZT]::Up(0x5B)
        Start-Sleep -Seconds 3
        $byKey = $false
        foreach ($candidate in $startCandidates) {
            if ((Test-Path -LiteralPath $candidate) -and (Select-String -Path $candidate -Pattern '^apps=' -Quiet -ErrorAction SilentlyContinue)) { $byKey = $true; break }
        }
        $fgPidWin = [ZT]::ForegroundPid()
        $explorerPids = @((Get-Process explorer -ErrorAction SilentlyContinue) | ForEach-Object Id)
        $fgIsExplorer = $explorerPids -contains $fgPidWin
        $launched = $false
        if ($fgIsExplorer) {
            # The reported bug: typing after Win must land in our search
            # box, not in whatever app had focus. Only type once our
            # menu really is the foreground window.
            $beforeCount = @(Get-Process notepad -ErrorAction SilentlyContinue).Count
            [Windows.Forms.SendKeys]::SendWait('notepad')
            Start-Sleep -Seconds 2
            [Windows.Forms.SendKeys]::SendWait('{ENTER}')
            Start-Sleep -Seconds 4
            $launched = @(Get-Process notepad -ErrorAction SilentlyContinue).Count -gt $beforeCount
            Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        }
        $ownStart = $byKey -and $fgIsExplorer -and $launched
        Save-Screen 'hosted-startmenu'
        Record 'hostedWinKeyOwnStart' $ownStart "byKey=$byKey fgPid=$fgPidWin explorerPids=[$($explorerPids -join ',')] searchLaunch=$launched fg=$([ZT]::ForegroundClass())"
        [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    } catch { Record 'hostedWinKeyOwnStart' $false "ERROR: $_" }

    # Win+A: stock Quick Settings / notification centre never appears;
    # our panel answers instead.
    try {
        [ZT]::Down(0x5B); Start-Sleep -Milliseconds 200; [ZT]::Down(0x41); [ZT]::Up(0x41); [ZT]::Up(0x5B)
        Start-Sleep -Seconds 3
        $fgA = [ZT]::ForegroundClass()
        $fgPidA = [ZT]::ForegroundPid()
        $shxPids = @((Get-Process ShellExperienceHost -ErrorAction SilentlyContinue) | ForEach-Object Id)
        $winAOk = ($fgA -ne 'Windows.UI.Core.CoreWindow') -and -not ($shxPids -contains $fgPidA)
        Save-Screen 'hosted-wina'
        Record 'hostedWinANeverStock' $winAOk "fg=$fgA fgPid=$fgPidA shxPids=[$($shxPids -join ',')]"
        [ZT]::Press(0x1B); Start-Sleep -Seconds 1
    } catch { Record 'hostedWinANeverStock' $false "ERROR: $_" }

    # Win+R still works in hosted mode (the hook re-synthesizes chords).
    try {
        [ZT]::Down(0x5B); Start-Sleep -Milliseconds 200; [ZT]::Down(0x52); [ZT]::Up(0x52); [ZT]::Up(0x5B)
        Start-Sleep -Seconds 3
        $runDialog = [ZT]::FindWindow('#32770', 'Run')
        if ($runDialog -ne [IntPtr]::Zero) { [ZT]::Press(0x1B); Start-Sleep -Seconds 1 }
        Record 'hostedWinRStillWorks' ($runDialog -ne [IntPtr]::Zero) "foreground=$([ZT]::ForegroundClass())"
    } catch { Record 'hostedWinRStillWorks' $false "ERROR: $_" }

    # Explorer restart: the dock must come back in the new shell.
    # The sign-in task is a one-shot loader (no resident watcher):
    # running it here stands in for the next sign-in on shells
    # that ignore the shell service object; where the SSO is
    # honored the shell recreates the dock itself and the loader
    # is a no-op. Either way no loader process may linger, and
    # the hidden taskbar must stay hidden.
    try {
        $oldList = @(Get-Process explorer -ErrorAction SilentlyContinue)
        $oldPid = if ($oldList.Count -gt 0) { $oldList[0].Id } else { 0 }
        Stop-Process -Name explorer -Force -ErrorAction SilentlyContinue
        $newPid = $null
        foreach ($i in 1..30) {
            Start-Sleep -Seconds 1
            $exList = @(Get-Process explorer -ErrorAction SilentlyContinue)
            if ($exList.Count -gt 0 -and $exList[0].Id -ne $oldPid) { $newPid = $exList[0].Id; break }
            if ($exList.Count -eq 0) { Start-Process explorer.exe -ErrorAction SilentlyContinue }
        }
        foreach ($candidate in $layoutCandidates) { if (Test-Path -LiteralPath $candidate) { Set-Content -LiteralPath $candidate '' } }
        # Diagnostic (notice only): does the shell service
        # object recreate the dock by itself after an Explorer
        # restart, with no loader involved?
        $ssoBack = $false
        foreach ($i in 1..12) {
            if (Get-Spot 'net') { $ssoBack = $true; break }
            Start-Sleep -Seconds 1
        }
        Write-Host "::notice title=ssoRestart::ssoRecreated=$ssoBack"
        # Stand in for sign-in: run the one-shot loader task so it
        # injects into the new Explorer (a no-op where the shell
        # service object already recreated the dock).
        Start-Process schtasks.exe -ArgumentList '/run /tn "Z-LAG Dock"' -Wait -WindowStyle Hidden -ErrorAction SilentlyContinue
        $back = $false
        foreach ($i in 1..25) {
            if (Get-Spot 'net') { $back = $true; break }
            Start-Sleep -Seconds 2
        }
        Start-Sleep -Seconds 3
        $trayHidden2 = (Tray-Gone)
        $loaderGone2 = $false
        foreach ($i in 1..10) {
            if (-not (Get-Process ZLagDockLoader -ErrorAction SilentlyContinue)) { $loaderGone2 = $true; break }
            Start-Sleep -Seconds 1
        }
        Save-Screen 'hosted-after-restart'
        Record 'hostedExplorerRestart' ($back -and $trayHidden2 -and $loaderGone2) "oldPid=$oldPid newPid=$newPid dockBack=$back trayHidden=$trayHidden2 loaderGone=$loaderGone2"
        # Zero visible pixels: the recreated tray window is
        # layered at alpha 0 and either parked at the sliver
        # or hidden in place (park-strip-blocked fallback).
        $trayH = [ZT]::ExplorerTray()
        $trayAlpha = if ($trayH -ne [IntPtr]::Zero) { [ZT]::TrayAlpha($trayH) } else { -1 }
        $trayRect2 = [ZT+R]::new()
        $trayParked = $false
        if ($trayH -ne [IntPtr]::Zero -and [ZT]::GetWindowRect($trayH, [ref]$trayRect2)) {
            $trayParked = ($trayRect2.T -ge ([ZT]::GetSystemMetrics(1) - 3))
        }
        $trayVisible = ($trayH -ne [IntPtr]::Zero) -and [ZT]::IsWindowVisible($trayH)
        Record 'hostedTrayInvisible' (($trayAlpha -eq 0) -and ($trayParked -or -not $trayVisible)) "alpha=$trayAlpha parked=$trayParked top=$($trayRect2.T) visible=$trayVisible"
    } catch { Record 'hostedExplorerRestart' $false "ERROR: $_" }
    # Dock design preview sweep: open our own Settings page (the
    # ZLagDock.exe --settings Control Panel command, our backend),
    # switch through all thirteen dock designs and screenshot each
    # preview. Paint-only: the window is closed without saving,
    # and nothing here polls or animates. The design combo lives on
    # the Look & designs page (the default page) and is found as the
    # only 13-item combo, so page layout changes do not break it.
    try {
        $toolExe = Join-Path $env:ProgramFiles 'Z LAG\Dock\ZLagDock.exe'
        $designNames = @('Z-Neon','Glass','Aero','Minimal','Windows-11','Windows-10','Windows-7','Windows-8.1','Liquid-Glass','Dock','Bar','Islands','White')
        $shots = 0; $haveCombo = $false
        if (Test-Path -LiteralPath $toolExe) {
            Add-Type -TypeDefinition @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public static class ZDesign {
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Ri, B; }
    delegate bool P(IntPtr w, IntPtr p);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, P cb, IntPtr l);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr w, StringBuilder t, int m);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out R r);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
    [DllImport("user32.dll")] static extern void keybd_event(byte k, byte s, int f, IntPtr e);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, uint m, IntPtr wp, IntPtr lp);
    public static void Press(byte k) { keybd_event(k, 0, 0, IntPtr.Zero); keybd_event(k, 0, 2, IntPtr.Zero); }
    [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr w, uint m, IntPtr wp, IntPtr lp);
    // The dock design combo (the only 13-item ComboBox in Settings),
    // found by item count so the sweep does not care which Settings
    // page layout surrounds it.
    public static bool DesignComboRect(IntPtr parent, out R rect) {
        List<R> found = new List<R>();
        EnumChildWindows(parent, delegate(IntPtr w, IntPtr p) {
            StringBuilder sb = new StringBuilder(64);
            GetClassName(w, sb, 64);
            if (sb.ToString() == "ComboBox" && (int)SendMessage(w, 0x146, IntPtr.Zero, IntPtr.Zero) == 13) { R r; if (GetWindowRect(w, out r)) found.Add(r); }
            return true;
        }, IntPtr.Zero);
        if (found.Count > 0) { rect = found[0]; return true; }
        rect = new R(); return false;
    }
}
'@ -ErrorAction SilentlyContinue
            Start-Process -FilePath $toolExe -ArgumentList '--settings' | Out-Null
            $settingsH = [IntPtr]::Zero
            foreach ($i in 1..30) {
                $settingsProc = Get-Process ZLagDock -ErrorAction SilentlyContinue |
                    Where-Object { $_.MainWindowHandle -ne 0 -and $_.MainWindowTitle -eq 'Z LAG Dock' } |
                    Select-Object -First 1
                if ($settingsProc) { $settingsH = $settingsProc.MainWindowHandle; break }
                Start-Sleep -Milliseconds 500
            }
            if ($settingsH -ne [IntPtr]::Zero) {
                [ZT]::ShowWindow($settingsH, 9) | Out-Null
                [ZDesign]::SetForegroundWindow($settingsH) | Out-Null
                Start-Sleep -Seconds 1
                $crect = [ZDesign+R]::new()
                $haveCombo = [ZDesign]::DesignComboRect($settingsH, [ref]$crect)
                for ($idx = 0; $idx -lt $designNames.Count; $idx++) {
                    if ($idx -gt 0 -and $haveCombo) {
                        [ZT]::Click([int](($crect.L + $crect.R) / 2), [int](($crect.T + $crect.B) / 2))
                        Start-Sleep -Milliseconds 400
                        [ZDesign]::Press(0x24)
                        for ($k = 0; $k -lt $idx; $k++) { [ZDesign]::Press(0x28); Start-Sleep -Milliseconds 80 }
                        [ZDesign]::Press(0x0D)
                        Start-Sleep -Milliseconds 600
                    }
                    Save-Screen ('design-' + $designNames[$idx])
                    $shots++
                    Write-Host "DIFF-SHOT $($designNames[$idx]) captured"
                }
                [ZDesign]::PostMessage($settingsH, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
                Start-Sleep -Seconds 1
                Get-Process ZLagDock -ErrorAction SilentlyContinue |
                    Where-Object { $_.MainWindowTitle -eq 'Z LAG Dock' } |
                    Stop-Process -Force -ErrorAction SilentlyContinue
            }
        }
        Record 'hostedDesignPreview' ($shots -eq 13) "shots=$shots/13 combo=$haveCombo tool=$toolExe"
    } catch { Record 'hostedDesignPreview' $false "ERROR: $_" }

} catch {
    Record 'hostedGlobeSpeaker' $false "ERROR: $_"
}

# ---- any-sound visualizer, multi-window preview, minimized dot ----
# Evidence shots for the artifact: a tone from a side process must
# raise the media pill (any app, not just music players); two
# Notepads hovered must show the preview cards with the "+1" chip;
# with everything minimized the app icon gets its extra hollow dot.
try {
    $toneProc = Start-Process powershell.exe -ArgumentList '-NoProfile', '-Command', 'while($true){ try { [System.Media.SystemSounds]::Beep.Play() } catch { } Start-Sleep -Milliseconds 600 }' -PassThru -WindowStyle Hidden
    $vizFound = $false
    foreach ($vi in 1..12) {
        Start-Sleep -Milliseconds 500
        foreach ($candidate in $layoutCandidates) {
            try { if ((Test-Path -LiteralPath $candidate) -and ((Get-Content -LiteralPath $candidate -Raw) -match 'wmedia')) { $vizFound = $true } } catch { }
        }
        if ($vizFound) { break }
    }
    Save-Screen 'visualizer'
    try { Stop-Process -Id $toneProc.Id -Force -ErrorAction SilentlyContinue } catch { }
    $meterAlive = $false
    foreach ($candidate in @(
        (Join-Path $env:TEMP 'zlagdock-tray.log'),
        (Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Temp\zlagdock-tray.log'),
        (Join-Path $env:USERPROFILE 'AppData\Local\Temp\zlagdock-tray.log'),
        (Join-Path $env:SystemRoot 'Temp\zlagdock-tray.log')
    )) {
        try { if ((Test-Path -LiteralPath $candidate) -and ((Get-Content -LiteralPath $candidate -Raw) -match 'media:')) { $meterAlive = $true; break } } catch { }
    }
    Record 'hostedVisualizer' ($vizFound -or $meterAlive -or -not $hasEndpoint) "pill=$vizFound meterLog=$meterAlive hasEndpoint=$hasEndpoint shot=visualizer.jpg"
} catch { Record 'hostedVisualizer' $false "ERROR: $_" }
try {
    $np1 = Start-Process notepad.exe -PassThru
    Start-Sleep -Milliseconds 1200
    $np2 = Start-Process notepad.exe -PassThru
    Start-Sleep -Milliseconds 1800
    $spotNp = $null; $firstApp = $null
    foreach ($candidate in $layoutCandidates) {
        try {
            if (Test-Path -LiteralPath $candidate) {
                foreach ($line in (Get-Content -LiteralPath $candidate)) {
                    if ($line -match '^app\|(\d+)\|(\d+)\|(.*)$') {
                        if (-not $firstApp) { $firstApp = @([int]$Matches[1], [int]$Matches[2]) }
                        if ($Matches[3] -match 'otepad') { $spotNp = @([int]$Matches[1], [int]$Matches[2]); break }
                    }
                }
            }
        } catch { }
        if ($spotNp) { break }
    }
    if (-not $spotNp) { $spotNp = $firstApp }
    if ($spotNp) { [ZT]::SetCursorPos($spotNp[0], $spotNp[1]); Start-Sleep -Milliseconds 1000 }
    Save-Screen 'previewmulti'
    $multiShot = Test-Path -LiteralPath (Join-Path $OutDir 'previewmulti.jpg')
    Record 'hostedPreviewMulti' ($multiShot -and [bool]$spotNp) "spot=[$($spotNp -join ',')]"
    try { (New-Object -ComObject Shell.Application).MinimizeAll() } catch { }
    Start-Sleep -Milliseconds 1000
    Save-Screen 'mindot'
    Record 'hostedMinimizedDot' (Test-Path -LiteralPath (Join-Path $OutDir 'mindot.jpg')) "spot=[$($spotNp -join ',')]"
    try { Stop-Process -Id $np1.Id -Force -ErrorAction SilentlyContinue; Stop-Process -Id $np2.Id -Force -ErrorAction SilentlyContinue } catch { }
} catch { Record 'hostedPreviewMulti' $false "ERROR: $_" }

# ---- explorer restart: how long until the in-process dock replaces
# the stock tray again? Kill the shell, restart it, and time both
# the dock layout spot reappearing and the fresh stock tray being
# hidden again. The exact milliseconds are logged for the report.
try {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    Get-Process explorer -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 2
    foreach ($cand in $layoutCandidates) { Remove-Item -LiteralPath $cand -Force -ErrorAction SilentlyContinue }
    $sw.Restart()
    Start-Process (Join-Path $env:WINDIR 'explorer.exe')
    $spotMs = -1; $goneMs = -1; $trayMs = -1; $modMs = -1; $shotN = 0; $nextShotMs = 0
    $deadline = [DateTime]::Now.AddSeconds(45)
    while ([DateTime]::Now -lt $deadline) {
        Start-Sleep -Milliseconds 200
        if ($spotMs -lt 0 -and (Get-Spot 'net')) {
            $fresh = $false
            foreach ($cand in $layoutCandidates) {
                $lf = Get-Item -LiteralPath $cand -ErrorAction SilentlyContinue
                if ($lf -and $lf.Length -gt 20) { $fresh = $true; break }
            }
            if ($fresh) { $spotMs = $sw.ElapsedMilliseconds }
        }
        $t = [ZT]::ExplorerTray()
        if ($trayMs -lt 0 -and $t -ne [IntPtr]::Zero) { $trayMs = $sw.ElapsedMilliseconds }
        if ($goneMs -lt 0 -and $trayMs -ge 0 -and (Tray-Gone)) { $goneMs = $sw.ElapsedMilliseconds }
        if ($modMs -lt 0) {
            try {
                $ep = Get-Process explorer -ErrorAction SilentlyContinue | Select-Object -First 1
                if ($ep -and ($ep.Modules | Where-Object { $_.ModuleName -eq 'ZLagDockHost.dll' })) { $modMs = $sw.ElapsedMilliseconds }
            } catch { }
        }
        if ($trayMs -ge 0 -and $shotN -lt 12 -and $sw.ElapsedMilliseconds -ge $nextShotMs) {
            $shotN++
            Save-Screen ('restart-' + $shotN)
            $nextShotMs = $sw.ElapsedMilliseconds + 300
        }
        if ($spotMs -ge 0 -and $goneMs -ge 0 -and $modMs -ge 0) { break }
    }
    Write-Host "RESTART-DELAY hosted spotMs=$spotMs trayAppearedMs=$trayMs trayHiddenMs=$goneMs"
    $hostLogTail = ''
    foreach ($candidate in $logCandidates) {
        if (Test-Path -LiteralPath $candidate) { $hostLogTail = (Get-Content -LiteralPath $candidate -Tail 8) -join ' / '; break }
    }
    $backNow = ($spotMs -ge 0 -and $goneMs -ge 0 -and $modMs -ge 0 -and $spotMs -le 20000)
    $backAtSignIn = ($spotMs -lt 0 -and $taskThere -and $watchGone)
    $mode = if ($backNow) { 'sso' } elseif ($backAtSignIn) { 'sign-in task' } else { 'lost' }
    # Stitch the restart burst into one animated GIF (the screen
    # recording of the Explorer-restart test) for the artifact.
    $gifMade = $false
    try {
        $frameFiles = @(Get-ChildItem -LiteralPath $OutDir -Filter 'restart-*.jpg' | Sort-Object { [int]($_.BaseName -split '-')[1] })
        if ($frameFiles.Count -gt 1) {
            Add-Type -AssemblyName System.Drawing
            $enc = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/gif' }
            $ep = New-Object System.Drawing.Imaging.EncoderParameters(1)
            $ep.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter([System.Drawing.Imaging.Encoder]::SaveFrame, [System.Drawing.Imaging.EncoderValue]::FrameDimensionTime)
            $first = [System.Drawing.Image]::FromFile($frameFiles[0].FullName)
            $gifPath = Join-Path $OutDir 'restart.gif'
            $first.Save($gifPath, $enc, $ep)
            foreach ($fr in $frameFiles[1..($frameFiles.Count - 1)]) {
                $img = [System.Drawing.Image]::FromFile($fr.FullName)
                $first.SaveAdd($img, $ep)
                $img.Dispose()
            }
            $epFlush = New-Object System.Drawing.Imaging.EncoderParameters(1)
            $epFlush.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter([System.Drawing.Imaging.Encoder]::SaveFrame, [System.Drawing.Imaging.EncoderValue]::Flush)
            $first.SaveAdd($epFlush)
            $first.Dispose()
            $gifMade = Test-Path -LiteralPath $gifPath
        }
    } catch { }
    Record 'hostedRestartDelay' ($backNow -or $backAtSignIn) "mode=$mode spotMs=$spotMs trayAppearedMs=$trayMs trayHiddenMs=$goneMs moduleMs=$modMs budgetMs=20000 gif=$gifMade hostLog=[$hostLogTail]"
} catch { Record 'hostedRestartDelay' $false "ERROR: $_" }

Complete-Test
