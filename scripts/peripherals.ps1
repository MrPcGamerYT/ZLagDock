# What each USB or Bluetooth HID peripheral of this PC offers to read its battery from: its ids, and
# its collections' usage and report lengths, to find out why one shows no battery in Z LAG Dock.
# It only reads descriptors: nothing is sent to a device. No serial numbers in what it prints.
#   pwsh scripts/peripherals.ps1                           list them
#   pwsh scripts/peripherals.ps1 -Listen 3654:1332         and what that one says by itself for 30 s
param([string]$Listen, [int]$Seconds = 30)

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Microsoft.Win32.SafeHandles;

public static class Z LAG DockHid {
    [StructLayout(LayoutKind.Sequential)] struct Attr { public int Size; public ushort Vid, Pid, Ver; }
    [StructLayout(LayoutKind.Sequential)] struct Caps {
        public ushort Usage, Page, In, Out, Feat;
        [MarshalAs(UnmanagedType.ByValArray, SizeConst = 27)] public ushort[] Rest;
    }
    [DllImport("hid.dll")] static extern void HidD_GetHidGuid(out Guid g);
    [DllImport("hid.dll")] static extern bool HidD_GetAttributes(SafeFileHandle h, ref Attr a);
    [DllImport("hid.dll")] static extern bool HidD_GetPreparsedData(SafeFileHandle h, out IntPtr p);
    [DllImport("hid.dll")] static extern bool HidD_FreePreparsedData(IntPtr p);
    [DllImport("hid.dll")] static extern int HidP_GetCaps(IntPtr p, out Caps c);
    [DllImport("hid.dll", CharSet = CharSet.Unicode)] static extern bool HidD_GetProductString(SafeFileHandle h, StringBuilder s, int bytes);
    [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode)] static extern int CM_Get_Device_Interface_List_SizeW(out int n, ref Guid g, string id, int flags);
    [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode)] static extern int CM_Get_Device_Interface_ListW(ref Guid g, string id, char[] b, int n, int flags);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern SafeFileHandle CreateFileW(string p, uint access, int share, IntPtr sa, int how, uint flags, IntPtr t);

    [DllImport("kernel32.dll")] static extern bool CancelIoEx(SafeFileHandle h, IntPtr ov);

    public class Coll { public string Path, Id, Bus, Name, If; public int Page, Usage, In, Out, Feat; }

    public static List<Coll> All() {
        var r = new List<Coll>();
        Guid g; HidD_GetHidGuid(out g);
        int n;
        if (CM_Get_Device_Interface_List_SizeW(out n, ref g, null, 0) != 0) return r;
        var b = new char[n];
        if (CM_Get_Device_Interface_ListW(ref g, null, b, n, 0) != 0) return r;
        foreach (var p in new string(b).Split(new[] { '\0' }, StringSplitOptions.RemoveEmptyEntries)) {
            using (var h = CreateFileW(p, 0, 3, IntPtr.Zero, 3, 0, IntPtr.Zero)) {
                if (h.IsInvalid) continue;
                var a = new Attr(); a.Size = Marshal.SizeOf(typeof(Attr));
                IntPtr pp;
                if (!HidD_GetAttributes(h, ref a) || !HidD_GetPreparsedData(h, out pp)) continue;
                Caps c; HidP_GetCaps(pp, out c); HidD_FreePreparsedData(pp);
                var s = new StringBuilder(127); HidD_GetProductString(h, s, 254);
                var low = p.ToLowerInvariant();
                int i = low.IndexOf("&mi_");
                r.Add(new Coll { Path = p, Id = a.Vid.ToString("X4") + ":" + a.Pid.ToString("X4"), Name = s.ToString(),
                    Bus = low.Contains("{00001124") || low.Contains("{00001812") ? "Bluetooth" : low.Contains("vid_") ? "USB" : "other",
                    If = i < 0 ? "-" : low.Substring(i + 4, 2), Page = c.Page, Usage = c.Usage, In = c.In, Out = c.Out, Feat = c.Feat });
            }
        }
        return r;
    }

    // The input reports of `path` as they come, for `ms`; Windows keeps mice and keyboards to itself.
    public static void Hear(Coll c, int ms, List<string> log) {
        var h = CreateFileW(c.Path, 0x80000000, 3, IntPtr.Zero, 3, 0x40000000, IntPtr.Zero);
        if (h.IsInvalid) return;
        try {
            using (var f = new FileStream(h, FileAccess.Read, c.In, true))
            using (var stop = new CancellationTokenSource(ms))
            // Windows PowerShell's .NET doesn't cancel a read already waiting.
            using (stop.Token.Register(() => CancelIoEx(h, IntPtr.Zero))) {
                var b = new byte[c.In];
                var t = System.Diagnostics.Stopwatch.StartNew();
                while (!stop.IsCancellationRequested) {
                    int n = f.ReadAsync(b, 0, b.Length, stop.Token).GetAwaiter().GetResult();
                    lock (log) if (log.Count < 400) log.Add(string.Format("{0,6} ms  {1:X4}/{2:X4}  {3}", t.ElapsedMilliseconds, c.Page, c.Usage, BitConverter.ToString(b, 0, n).Replace('-', ' ')));
                }
            }
        } catch (OperationCanceledException) { } catch (IOException) { }
    }

    public static List<string> HearAll(List<Coll> cs, int ms) {
        var log = new List<string>();
        var ts = new List<Thread>();
        foreach (var c in cs) { var k = c; var t = new Thread(() => Hear(k, ms, log)); t.Start(); ts.Add(t); }
        foreach (var t in ts) t.Join();
        return log;
    }
}
'@

$all = [Z LAG DockHid]::All() | Where-Object Bus -ne 'other'
if (-not $all) { 'No USB or Bluetooth HID peripheral here.' }
foreach ($d in $all | Group-Object Bus, Id) {
    $c = $d.Group[0]
    # The device's own name (its receiver's); the Bluetooth ones, as Windows has them.
    "{0} {1}  {2}" -f $c.Bus, $c.Id, $c.Name
    $d.Group | Sort-Object If, Page, Usage | ForEach-Object { "    if {0}  {1:X4}/{2:X4}  in {3}  out {4}  feat {5}" -f $_.If, $_.Page, $_.Usage, $_.In, $_.Out, $_.Feat }
}
if ($Listen) {
    $mine = [Collections.Generic.List[Z LAG DockHid+Coll]]@($all | Where-Object { $_.Id -eq $Listen -and $_.In -gt 0 })
    if (-not $mine.Count) { "`n$Listen isn't plugged in, or says nothing."; return }
    "`nListening to $Listen for $Seconds s: turn it off and on, plug its charger in and out..."
    [Z LAG DockHid]::HearAll($mine, $Seconds * 1000)
}
