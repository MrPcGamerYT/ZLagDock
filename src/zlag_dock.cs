// Z LAG Dock: our own taskbar replacement for Windows 10 and 11.
//   --dock    floating neon dock with the Z start button; hides the Windows taskbar
//   --glass   see-through File Explorer windows (violet title bar on Windows 11)
//   --settings the Control Panel page
//   --stop     used by uninstall: exit and put everything back
//   --restore  used by uninstall: show the Windows taskbar again
// The Windows taskbar stays hidden until uninstall; after a crash the dock restarts. Tray icons are in zlag_tray.cs, notification
// popups and history in zlag_notify.cs, the Start menu (the same on Windows 10 and 11) in zlag_start.cs, and the version plus
// auto-update check in zlag_update.cs.
// Nothing is injected into other programs. Built by build.ps1
// with the .NET Framework that ships with Windows, so it must stay C# 5.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.IO;
using System.Management;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

// Assembly title/product/version live in zlag_version.cs (the default) and in
// the file build.ps1 generates from -Version, so there is exactly one place
// that stamps the version the release workflow was given.

namespace ZLag
{
    internal static class Native
    {
        [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
        [StructLayout(LayoutKind.Sequential)] public struct Pt { public int X, Y; public Pt(int x, int y) { X = x; Y = y; } }
        [StructLayout(LayoutKind.Sequential)] public struct Sz { public int W, H; public Sz(int w, int h) { W = w; H = h; } }
        [StructLayout(LayoutKind.Sequential, Pack = 1)] public struct Blend { public byte Op, Flags, Alpha, Format; }
        [StructLayout(LayoutKind.Sequential)] public struct AppBarData
        {
            public int Size; public IntPtr Window; public int Message; public int Edge; public Rect Area; public IntPtr Param;
        }
        public delegate bool EnumProc(IntPtr window, IntPtr param);

        [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc proc, IntPtr param);
        [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr w);
        [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr w);
        [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr w);
        [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr w);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr w, StringBuilder text, int max);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr w, StringBuilder text, int max);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string cls, string title);

        public delegate void WinEventDelegate(IntPtr hWinEventHook, uint eventType, IntPtr hwnd, int idObject, int idChild, uint dwEventThreadId, uint dwmsEventTime);
        [DllImport("user32.dll")] public static extern IntPtr SetWinEventHook(uint eventMin, uint eventMax, IntPtr hmod, WinEventDelegate lpfn, uint idProcess, uint idThread, uint dwFlags);

        [StructLayout(LayoutKind.Sequential)] public struct MemoryStatus { public uint Length; public uint MemoryLoad; public ulong TotalPhys; public ulong AvailPhys; public ulong TotalPageFile; public ulong AvailPageFile; public ulong TotalVirtual; public ulong AvailVirtual; public ulong AvailExtendedVirtual; }
        [DllImport("kernel32.dll")] public static extern bool GlobalMemoryStatusEx(ref MemoryStatus s);
        [DllImport("user32.dll", EntryPoint = "GetWindowLongW")] public static extern int GetWindowLong(IntPtr w, int index);
        [DllImport("user32.dll", EntryPoint = "SetWindowLongW")] public static extern int SetWindowLong(IntPtr w, int index, int value);
        [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr w, int command);
        [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
        [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr w);
        [DllImport("user32.dll")] public static extern IntPtr SetActiveWindow(IntPtr w);
        [DllImport("user32.dll")] public static extern IntPtr SetFocus(IntPtr w);
        [DllImport("user32.dll")] public static extern void SwitchToThisWindow(IntPtr w, bool altTab);
        [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr w, int command);
        [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr w, IntPtr after, int x, int y, int cx, int cy, uint flags);
        [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out Rect r);
        [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr w, out uint pid);
        [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool attach);
        [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
        [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, int message, IntPtr wp, IntPtr lp);
        [DllImport("user32.dll")] public static extern IntPtr SendMessageTimeout(IntPtr w, int message, IntPtr wp, IntPtr lp, int flags, int timeout, out IntPtr result);
        [DllImport("user32.dll", EntryPoint = "GetClassLongPtrW")] public static extern IntPtr GetClassLongPtr(IntPtr w, int index);
        [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, int flags, IntPtr extra);
        [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
        [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);

        // Per-monitor V2 awareness, set before any window exists: the dock then
        // gets the monitor's real pixel resolution and DPI, so it draws at
        // display resolution instead of being stretched (blurry) by Windows'
        // 96-DPI virtualization on scaled displays.
        public static void DpiAware()
        {
            try { if (SetProcessDpiAwarenessContext(new IntPtr(-4))) { return; } }
            catch (EntryPointNotFoundException) { }
            catch (DllNotFoundException) { }
            SetProcessDPIAware();
        }
        [DllImport("user32.dll")] public static extern bool SetLayeredWindowAttributes(IntPtr w, int key, byte alpha, int flags);
        [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] public static extern IntPtr GetWindowLongPtr(IntPtr w, int index);
        [DllImport("user32.dll")] public static extern bool GetLayeredWindowAttributes(IntPtr w, out int key, out byte alpha, out int flags);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int RegisterWindowMessage(string name);
        [DllImport("user32.dll")] public static extern bool UpdateLayeredWindow(IntPtr w, IntPtr screen, ref Pt position, ref Sz size, IntPtr source, ref Pt sourcePosition, int key, ref Blend blend, int flags);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int PrivateExtractIcons(string file, int index, int cx, int cy, IntPtr[] icons, int[] ids, int count, int flags);
        [DllImport("user32.dll")] public static extern bool DestroyIcon(IntPtr icon);
        [DllImport("user32.dll")] public static extern IntPtr GetDC(IntPtr w);
        [DllImport("user32.dll")] public static extern int ReleaseDC(IntPtr w, IntPtr dc);
        [DllImport("gdi32.dll")] public static extern IntPtr CreateCompatibleDC(IntPtr dc);
        [DllImport("gdi32.dll")] public static extern bool DeleteDC(IntPtr dc);
        [DllImport("gdi32.dll")] public static extern IntPtr SelectObject(IntPtr dc, IntPtr obj);
        [DllImport("gdi32.dll")] public static extern bool DeleteObject(IntPtr obj);
        [DllImport("kernel32.dll")] public static extern IntPtr OpenProcess(int access, bool inherit, uint pid);
        [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr handle);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] public static extern bool QueryFullProcessImageName(IntPtr process, int flags, StringBuilder name, ref int size);
        [DllImport("shell32.dll")] public static extern IntPtr SHAppBarMessage(int message, ref AppBarData data);
        // Real OS build via RtlGetVersion: Environment.OSVersion lies
        // (reports 6.2.9200) in any process without a supportedOS
        // manifest -- including this exe -- which silently disabled
        // every Win11 branch (>= 22000) in standalone mode.
        public static int OsBuild()
        {
            try
            {
                OsVersionInfo info = new OsVersionInfo();
                info.Size = (uint)Marshal.SizeOf(typeof(OsVersionInfo));
                if (RtlGetVersion(ref info) == 0) { return (int)info.BuildNumber; }
            }
            catch (Exception) { }
            return Environment.OSVersion.Version.Build;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct OsVersionInfo
        {
            public uint Size;
            public uint Major;
            public uint Minor;
            public uint BuildNumber;
            public uint PlatformId;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Type;
        }

        [DllImport("ntdll.dll")] private static extern int RtlGetVersion(ref OsVersionInfo version);
        [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr w, int attribute, out int value, int size);
        [DllImport("dwmapi.dll")] public static extern int DwmSetWindowAttribute(IntPtr w, int attribute, ref int value, int size);
        [DllImport("user32.dll", EntryPoint = "SetWindowLongPtrW")] public static extern IntPtr SetWindowLongPtr(IntPtr w, int index, IntPtr value);
        [DllImport("user32.dll")] public static extern IntPtr CallWindowProc(IntPtr proc, IntPtr w, uint message, IntPtr wParam, IntPtr lParam);
        [DllImport("user32.dll")] public static extern IntPtr DefWindowProc(IntPtr w, uint message, IntPtr wParam, IntPtr lParam);
        [DllImport("user32.dll")] public static extern bool UnhookWinEvent(IntPtr hook);
        [DllImport("user32.dll")] public static extern short GetAsyncKeyState(int vKey);
        [DllImport("user32.dll", SetLastError = true)] public static extern bool UpdateLayeredWindow(IntPtr hwnd, IntPtr hdcDst, ref Point pptDst, ref Sz psize, IntPtr hdcSrc, ref Sz pptSrc, int crKey, ref Blend pblend, int dwFlags);

        [StructLayout(LayoutKind.Sequential)]
        public struct WindowPlacement
        {
            public int length;
            public uint flags;
            public uint showCmd;
            public Point ptMinPosition;
            public Point ptMaxPosition;
            public Rectangle rcNormalPosition;
        }

        [DllImport("user32.dll")] public static extern bool GetWindowPlacement(IntPtr w, ref WindowPlacement wp);

        // Where the installed files live. Application.StartupPath is
        // useless hosted (it is Explorer's own directory), so the
        // executing assembly's directory comes first -- the same
        // resolution TrayHost.ToolExe uses.
        private static string[] InstallDirCandidates()
        {
            List<string> dirs = new List<string>();
            try
            {
                string loc = typeof(Native).Assembly.Location;
                if (!string.IsNullOrEmpty(loc)) { dirs.Add(System.IO.Path.GetDirectoryName(loc)); }
            }
            catch (Exception) { }
            try { dirs.Add(Application.StartupPath); } catch (Exception) { }
            try { dirs.Add(System.IO.Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles), "Z LAG\\Dock")); } catch (Exception) { }
            try { dirs.Add(System.IO.Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86), "Z LAG\\Dock")); } catch (Exception) { }
            return dirs.ToArray();
        }

        public static string InstallDir
        {
            get
            {
                foreach (string d in InstallDirCandidates())
                {
                    try { if (!string.IsNullOrEmpty(d) && System.IO.Directory.Exists(d)) { return d; } } catch (Exception) { }
                }
                return Application.StartupPath;
            }
        }

        public static string LogoPath()
        {
            foreach (string d in InstallDirCandidates())
            {
                try
                {
                    string p = System.IO.Path.Combine(d, "zlogo.png");
                    if (System.IO.File.Exists(p)) { return p; }
                }
                catch (Exception) { }
            }
            return null;
        }

        // Live DWM thumbnails for hover previews (zlag_preview.cs).
        [DllImport("dwmapi.dll")] public static extern int DwmRegisterThumbnail(IntPtr dest, IntPtr source, out IntPtr thumb);
        [DllImport("dwmapi.dll")] public static extern int DwmUnregisterThumbnail(IntPtr thumb);
        [DllImport("dwmapi.dll")] public static extern int DwmQueryThumbnailSourceSize(IntPtr thumb, out Sz size);
        [DllImport("dwmapi.dll")] public static extern int DwmUpdateThumbnailProperties(IntPtr thumb, ref DwmThumbProps props);

        [StructLayout(LayoutKind.Sequential)]
        public struct DwmThumbProps
        {
            public uint Flags;
            public Rectangle Dest;
            public Rectangle Src;
            public byte Opacity;
            public bool FVisible;
            public bool FSourceWindow;
        }

        public static string TitleOf(IntPtr w)
        {
            try
            {
                System.Text.StringBuilder sb = new System.Text.StringBuilder(512);
                if (GetWindowText(w, sb, sb.Capacity) > 0) { return sb.ToString(); }
            }
            catch (Exception) { }
            return "";
        }

        public static string ClassOf(IntPtr w)
        {
            StringBuilder text = new StringBuilder(256);
            GetClassName(w, text, text.Capacity);
            return text.ToString();
        }
    }

    internal static class Taskbar
    {
        // Hosted mode runs inside explorer.exe: SHAppBarMessage is a
        // SendMessage to Shell_TrayWnd, and same-process that runs
        // Explorer's wndproc directly on the caller's thread -- our
        // watcher/tick threads deadlock in it once the enumeration
        // hold expires. ShowWindow alone hides the bar reliably
        // in-process, so skip the appbar state change there.
        private static readonly bool inExplorer =
            string.Equals(Process.GetCurrentProcess().ProcessName, "explorer", StringComparison.OrdinalIgnoreCase);

        internal static bool InExplorer { get { return inExplorer; } }

        // Explorer's taskbar, never a dock's tray window of the same name: only the
        // real one has a notification area inside it. This also holds for a
        // separate --stop or --restore process.
        public static IntPtr Window
        {
            get
            {
                // Prefer the bar with a notification area inside it:
                // in stock mode that child-check is the only reliable
                // discriminator from our own fake Shell_TrayWnd host.
                // Hosted mode only: during shell startup the child can
                // lag the bar itself by seconds, so fall back to the
                // first explorer-owned bar (never our fake host window).
                IntPtr w = IntPtr.Zero;
                IntPtr explorerOwned = IntPtr.Zero;
                while ((w = Native.FindWindowEx(IntPtr.Zero, w, "Shell_TrayWnd", null)) != IntPtr.Zero)
                {
                    if (Native.FindWindowEx(w, IntPtr.Zero, "TrayNotifyWnd", null) != IntPtr.Zero) { return w; }
                    if (inExplorer && explorerOwned == IntPtr.Zero && w != TrayHost.FakeHandle && OwnedByExplorer(w)) { explorerOwned = w; }
                }
                return explorerOwned;
            }
        }

        private static int cachedExplorerPid;

        private static bool OwnedByExplorer(IntPtr hWnd)
        {
            uint pid;
            Native.GetWindowThreadProcessId(hWnd, out pid);
            if (pid == 0) { return false; }
            if ((int)pid == cachedExplorerPid) { return true; }
            try
            {
                string name = Process.GetProcessById((int)pid).ProcessName;
                if (string.Equals(name, "explorer", StringComparison.OrdinalIgnoreCase)) { cachedExplorerPid = (int)pid; return true; }
            }
            catch (Exception) { }
            return false;
        }

        private static void SetAutoHide(bool autoHide)
        {
            if (inExplorer) { return; }
            Native.AppBarData data = new Native.AppBarData();
            data.Size = Marshal.SizeOf(typeof(Native.AppBarData));
            data.Window = Window;
            data.Param = new IntPtr(autoHide ? 1 : 2);  // ABS_AUTOHIDE : ABS_ALWAYSONTOP
            Native.SHAppBarMessage(10, ref data);        // ABM_SETSTATE
        }

        // Move a taskbar window fully below the primary screen. Shown
        // but parked there, Explorer realizes its tray buttons for
        // delivery while the bar never appears on the user's screen --
        // not even for a frame on an icon press. StartAllBack-class
        // tools suppress Shell_TrayWnd from inside Explorer; the dock
        // already lives in-process in hosted mode, and parking makes
        // the same guarantee in standalone mode.
        // Move a taskbar window fully below the primary screen. Shown
        // but parked there, Explorer realizes its tray buttons for
        // delivery while the bar never appears on the user's screen --
        // not even for a frame on an icon press. With hideWindow the
        // move+hide is one atomic SetWindowPos (the "tuck" the
        // open-source lumbak taskbar uses: parked, a show has nothing
        // to show). Returns false when another monitor occupies the
        // strip below the primary screen (parking there would put
        // the bar on that monitor); callers then hide in place.
        // Zero visible pixels: a parked bar keeps its window
        // shown for Explorer's tray realization, but layered
        // at alpha 0 it paints nothing -- not even the 2px
        // park sliver. IsWindowVisible still returns true
        // in the shown state, so shell-state checks pass.
        private const int GwlExStyle = -20;
        private const int WsExLayered = 0x00080000;

        internal static void MakeInvisible(IntPtr w)
        {
            try
            {
                if (w == IntPtr.Zero) { return; }
                IntPtr ex = Native.GetWindowLongPtr(w, GwlExStyle);
                if ((ex.ToInt64() & WsExLayered) == 0)
                {
                    Native.SetWindowLongPtr(w, GwlExStyle, new IntPtr(ex.ToInt64() | WsExLayered));
                }
                Native.SetLayeredWindowAttributes(w, 0, 0, 2);   // LWA_ALPHA
            }
            catch (Exception) { }
        }

        internal static void MakeVisible(IntPtr w)
        {
            try
            {
                if (w == IntPtr.Zero) { return; }
                IntPtr ex = Native.GetWindowLongPtr(w, GwlExStyle);
                if ((ex.ToInt64() & WsExLayered) != 0)
                {
                    Native.SetWindowLongPtr(w, GwlExStyle, new IntPtr(ex.ToInt64() & ~WsExLayered));
                }
            }
            catch (Exception) { }
        }

        internal static bool ParkBelow(IntPtr w, bool hideWindow)
        {
            try
            {
                var bounds = System.Windows.Forms.Screen.PrimaryScreen.Bounds;
                Native.Rect r;
                if (!Native.GetWindowRect(w, out r)) { return false; }
                int h = r.Bottom - r.Top; if (h <= 0) { h = 48; }
                // Park at the auto-hide sliver position (2px on the
                // edge) like lumbak's tuck: fully off-screen made
                // Explorer unload its tray UI (enumeration died in
                // CI), while the sliver is a state Explorer itself
                // keeps realized. Hidden, it is invisible; shown for
                // delivery it is a 2px hairline at the very edge.
                int parkY = bounds.Bottom - 2;
                if (r.Top < parkY)
                {
                    var parkRect = new Rectangle(r.Left, parkY, r.Right - r.Left, h);
                    foreach (System.Windows.Forms.Screen s in System.Windows.Forms.Screen.AllScreens)
                    {
                        if (!s.Primary && s.Bounds.IntersectsWith(parkRect)) { return false; }
                    }
                    Native.SetWindowPos(w, new IntPtr(-1), r.Left, parkY, 0, 0, hideWindow ? 0x91u : 0x11u);   // TOPMOST, NOSIZE|NOACTIVATE[|HIDEWINDOW]
                }
                else if (hideWindow && Native.IsWindowVisible(w)) { Native.ShowWindow(w, 0); }
                MakeInvisible(w);
                return true;
            }
            catch (Exception) { return false; }
        }

        // Taskbars on the other monitors: parked below the primary
        // screen like the main bar (shown or hidden to match).
        private static void Others(bool show)
        {
            IntPtr w = IntPtr.Zero;
            while ((w = Native.FindWindowEx(IntPtr.Zero, w, "Shell_SecondaryTrayWnd", null)) != IntPtr.Zero)
            {
                bool parked = ParkBelow(w, !show);
                if (show && !parked) { continue; }   // never show an unparked bar full-size
                if (Native.IsWindowVisible(w) != show) { Native.ShowWindow(w, show ? 5 : 0); }
            }
        }

        // A hold keeps every Hide() caller (the 25 ms watcher thread,
        // the edge tick, the main tick) from putting the bar away
        // while a stock flyout/menu attempt is in flight -- the
        // watcher thread otherwise re-hides it within a frame of any
        // Show(), emptying the taskbar's UIA/MSAA trees. The deadline
        // guarantees the bar goes away again even if a release is
        // missed.
        private static volatile bool held;
        private static DateTime heldUntil;

        public static void HoldFor(TimeSpan span)
        {
            heldUntil = DateTime.Now + span;
            held = true;
        }

        public static void ReleaseHold()
        {
            held = false;
            heldUntil = DateTime.MinValue;
        }

        public static bool HeldActive
        {
            get { return held && DateTime.Now < heldUntil; }
        }

        // Light show for the watcher thread during a hold: Explorer's
        // own auto-hide timer keeps putting the bar away (2px sliver
        // or hidden) whenever the appbar state change does not stick,
        // so during an attempt the watcher re-shows instead of
        // hiding -- at 25 ms it wins the race against Explorer's
        // much slower timer, and no tree query ever sees a bare bar.
        public static void ShowLight()
        {
            IntPtr w = Window;
            if (w == IntPtr.Zero) { return; }
            // Only ever show a successfully parked bar: showing an
            // unparked one puts the full stock taskbar on screen
            // for the whole attempt (the flash users reported).
            if (!ParkBelow(w, false)) { return; }
            if (!Native.IsWindowVisible(w)) { Native.ShowWindow(w, 5); }   // SW_SHOW (already parked)
        }

        // True while the real bar is painted anywhere on the
        // primary screen (visible and not parked below it).
        public static bool PrimaryOnScreen()
        {
            IntPtr w = Window;
            if (w == IntPtr.Zero || !Native.IsWindowVisible(w)) { return false; }
            Native.Rect r;
            if (!Native.GetWindowRect(w, out r) || r.Bottom <= r.Top) { return false; }
            Rectangle b = System.Windows.Forms.Screen.PrimaryScreen.Bounds;
            return r.Bottom > b.Top && r.Top < b.Bottom - 2 && r.Right > b.Left && r.Left < b.Right;
        }

        public static void Hide()
        {
            if (held && DateTime.Now < heldUntil) { return; }
            Others(false);
            IntPtr w = Window;
            if (w != IntPtr.Zero)
            {
                SetAutoHide(true);
                if (!ParkBelow(w, true) && Native.IsWindowVisible(w)) { Native.ShowWindow(w, 0); }
            }
        }

        // Delivery show: parked below the screen, never on it. The
        // bar realizes its buttons for searches/invokes while staying
        // invisible; flyouts it raises open off-screen and are moved
        // onto the dock icon before they are ever seen.
        public static void Show()
        {
            Others(true);
            IntPtr w = Window;
            if (w != IntPtr.Zero && ParkBelow(w, false))
            {
                Native.ShowWindow(w, 5);   // SW_SHOW (already parked)
            }
        }

        // The genuine restore (--restore / uninstall): every bar back
        // on-screen at the bottom edge, appbar state cleared.
        public static void RestoreOnScreen()
        {
            try
            {
                var bounds = System.Windows.Forms.Screen.PrimaryScreen.Bounds;
                TraySubclass.Reset();
                ReleaseHold();
                SetAutoHide(false);
                IntPtr w = Window;
                if (w != IntPtr.Zero)
                {
                    Native.Rect r;
                    int h = 48, left = bounds.Left;
                    if (Native.GetWindowRect(w, out r) && r.Bottom > r.Top) { h = r.Bottom - r.Top; left = r.Left; }
                    MakeVisible(w);
                    Native.SetWindowPos(w, new IntPtr(-1), left, bounds.Bottom - h, 0, 0, 0x11);   // TOPMOST, NOSIZE|NOACTIVATE
                    Native.ShowWindow(w, 5);
                }
                IntPtr s = IntPtr.Zero;
                while ((s = Native.FindWindowEx(IntPtr.Zero, s, "Shell_SecondaryTrayWnd", null)) != IntPtr.Zero)
                {
                    Native.Rect r2;
                    int h2 = 48, left2 = bounds.Left;
                    if (Native.GetWindowRect(s, out r2) && r2.Bottom > r2.Top) { h2 = r2.Bottom - r2.Top; left2 = r2.Left; }
                    MakeVisible(s);
                    Native.SetWindowPos(s, new IntPtr(-1), left2, bounds.Bottom - h2, 0, 0, 0x11);
                    Native.ShowWindow(s, 5);
                }
            }
            catch (Exception) { }
        }
    }

    // In-process taskbar suppression (hosted mode): subclass the
    // real Shell_TrayWnd / Shell_SecondaryTrayWnd windows and clamp
    // every WM_WINDOWPOSCHANGING rect to the park sliver inside
    // Explorer's own message handling. The stock bar can therefore
    // never reach the screen -- no polling watcher, no re-park race,
    // no flash frame -- while the parked rect (the same 2px sliver
    // Taskbar.ParkBelow uses) keeps Explorer's work-area accounting
    // and tray-button realization exactly as before. Standalone
    // mode cannot subclass another process's window and keeps the
    // park + watcher + WinEventHook machinery; any failure here
    // falls back to that machinery untouched.
    internal static class TraySubclass
    {
        [UnmanagedFunctionPointer(CallingConvention.StdCall)]
        private delegate IntPtr WndProcDelegate(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

        private sealed class Entry
        {
            public IntPtr Hwnd;
            public IntPtr Original;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct WindowPos
        {
            public IntPtr Hwnd;
            public IntPtr InsertAfter;
            public int X, Y, Cx, Cy;
            public uint Flags;
        }

        private const int GwlpWndProc = -4;
        private const uint WmWindowPosChanging = 0x0046;
        private const uint WmWindowPosChanged = 0x0047;
        private const uint SwpNoSize = 0x0001;
        private const uint SwpNoMove = 0x0002;
        private const uint SwpHideWindow = 0x0080;

        private static readonly object gate = new object();
        private static readonly List<Entry> entries = new List<Entry>();
        private static WndProcDelegate proc;    // rooted while installed
        private static Rectangle[] otherBounds = new Rectangle[0];
        private static bool primaryActive;      // primary bar subclassed (last Ensure)
        private static bool retired;            // genuine restore done: never re-subclass
        private static EventWaitHandle restoreHandle;

        // True while the primary taskbar is subclassed: the watcher
        // thread's show/hide race is unnecessary then.
        internal static bool Active
        {
            get { lock (gate) { return primaryActive; } }
        }

        // True after a genuine restore: the subclass stays off
        // for this process's lifetime (a recreated dock must not
        // re-clamp a taskbar the user asked to see again).
        internal static bool Retired
        {
            get { lock (gate) { return retired; } }
        }

        // In-process restore escape: --restore/--stop run in a
        // separate process where this static state is empty, so
        // their RestoreOnScreen would fight the clamp still
        // running inside Explorer. They signal this named event
        // (only when it already exists, i.e. a hosted dock is
        // listening -- no stale signal for the next sign-in) and
        // the hosted dock un-subclasses + restores from inside.
        internal static EventWaitHandle RestoreHandle
        {
            get
            {
                if (restoreHandle == null)
                {
                    try { restoreHandle = new EventWaitHandle(false, EventResetMode.AutoReset, "Global\\ZLagDock.Restore"); }
                    catch (Exception)
                    {
                        try { restoreHandle = new EventWaitHandle(false, EventResetMode.AutoReset, "ZLagDock.Restore"); } catch (Exception) { }
                    }
                }
                return restoreHandle;
            }
        }

        internal static void SignalRestore()
        {
            try { using (EventWaitHandle h = EventWaitHandle.OpenExisting("Global\\ZLagDock.Restore")) { h.Set(); } return; } catch (Exception) { }
            try { using (EventWaitHandle h = EventWaitHandle.OpenExisting("ZLagDock.Restore")) { h.Set(); } } catch (Exception) { }
        }

        private static bool ParkStripBlocked(Rectangle parkRect)
        {
            foreach (Rectangle b in otherBounds)
            {
                if (b.IntersectsWith(parkRect)) { return true; }
            }
            return false;
        }

        private static void RefreshBounds()
        {
            try
            {
                List<Rectangle> others = new List<Rectangle>();
                foreach (System.Windows.Forms.Screen s in System.Windows.Forms.Screen.AllScreens)
                {
                    if (!s.Primary) { others.Add(s.Bounds); }
                }
                lock (gate) { otherBounds = others.ToArray(); }
            }
            catch (Exception) { }
        }

        private static IntPtr SetProc(IntPtr hWnd)
        {
            IntPtr p = Marshal.GetFunctionPointerForDelegate(proc);
            if (IntPtr.Size == 8) { return Native.SetWindowLongPtr(hWnd, GwlpWndProc, p); }
            return new IntPtr(Native.SetWindowLong(hWnd, GwlpWndProc, unchecked((int)p.ToInt64())));
        }

        private static bool HasEntry(IntPtr hWnd)
        {
            foreach (Entry e in entries) { if (e.Hwnd == hWnd) { return true; } }
            return false;
        }

        // Subclass every real taskbar window not already subclassed.
        // Idempotent; the hosted 500 ms timer calls it so a bar
        // recreated by Explorer (shell restart, display change) is
        // picked up within half a second. True when the primary
        // bar is subclassed.
        internal static bool Ensure()
        {
            try
            {
                if (!Taskbar.InExplorer) { return false; }
                if (Retired) { return false; }
                EventWaitHandle rh = RestoreHandle;   // create the signal channel up front
                RefreshBounds();
                IntPtr primary = Taskbar.Window;
                List<IntPtr> bars = new List<IntPtr>();
                if (primary != IntPtr.Zero) { bars.Add(primary); }
                IntPtr s = IntPtr.Zero;
                while ((s = Native.FindWindowEx(IntPtr.Zero, s, "Shell_SecondaryTrayWnd", null)) != IntPtr.Zero)
                {
                    Native.Rect r;
                    if (Native.GetWindowRect(s, out r) && r.Right > r.Left && r.Bottom > r.Top) { bars.Add(s); }
                }
                bool ok = false;
                lock (gate)
                {
                    if (proc == null) { proc = Proc; }
                    for (int i = entries.Count - 1; i >= 0; i--)
                    {
                        if (!Native.IsWindow(entries[i].Hwnd)) { entries.RemoveAt(i); }
                    }
                    foreach (IntPtr h in bars)
                    {
                        if (!HasEntry(h))
                        {
                            IntPtr orig = SetProc(h);
                            if (orig != IntPtr.Zero) { entries.Add(new Entry { Hwnd = h, Original = orig }); Taskbar.MakeInvisible(h); }
                        }
                    }
                    ok = primary != IntPtr.Zero && HasEntry(primary);
                    primaryActive = ok;
                }
                return ok;
            }
            catch (Exception) { return false; }
        }

        // Put Explorer's original window procedures back. Called
        // at the top of the genuine restore, before the bars are
        // put back on screen, so the clamp can never fight it.
        internal static void Reset()
        {
            lock (gate)
            {
                foreach (Entry e in entries)
                {
                    try
                    {
                        if (Native.IsWindow(e.Hwnd))
                        {
                            if (IntPtr.Size == 8) { Native.SetWindowLongPtr(e.Hwnd, GwlpWndProc, e.Original); }
                            else { Native.SetWindowLong(e.Hwnd, GwlpWndProc, unchecked((int)e.Original.ToInt64())); }
                        }
                    }
                    catch (Exception) { }
                }
                entries.Clear();
                retired = true;
                primaryActive = false;
                proc = null;
            }
        }

        private static IntPtr OriginalFor(IntPtr hWnd)
        {
            lock (gate)
            {
                foreach (Entry e in entries) { if (e.Hwnd == hWnd) { return e.Original; } }
            }
            return IntPtr.Zero;
        }

        private static IntPtr Proc(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam)
        {
            IntPtr orig = OriginalFor(hWnd);
            try
            {
                if (msg == WmWindowPosChanging) { ClampChanging(hWnd, lParam); }
                else if (msg == WmWindowPosChanged) { ParkIfOnScreen(hWnd); }
            }
            catch (Exception) { }
            if (orig == IntPtr.Zero) { return Native.DefWindowProc(hWnd, msg, wParam, lParam); }
            return Native.CallWindowProc(orig, hWnd, msg, wParam, lParam);
        }

        private static void ParkIfOnScreen(IntPtr hWnd)
        {
            Native.Rect r;
            if (!Native.GetWindowRect(hWnd, out r)) { return; }
            int parkY = System.Windows.Forms.Screen.PrimaryScreen.Bounds.Bottom - 2;
            if (r.Top < parkY)
            {
                Native.SetWindowPos(hWnd, new IntPtr(-1), r.Left, parkY, 0, 0, 0x11u);
                Taskbar.MakeInvisible(hWnd);
            }
        }

        private static void ClampChanging(IntPtr hWnd, IntPtr lParam)
        {
            if (lParam == IntPtr.Zero) { return; }
            WindowPos wp = (WindowPos)Marshal.PtrToStructure(lParam, typeof(WindowPos));
            if ((wp.Flags & SwpNoMove) != 0) { return; }
            int parkY = System.Windows.Forms.Screen.PrimaryScreen.Bounds.Bottom - 2;
            if (wp.Y >= parkY) { return; }
            int h = wp.Cy;
            if ((wp.Flags & SwpNoSize) != 0 || h <= 0)
            {
                Native.Rect r;
                h = Native.GetWindowRect(hWnd, out r) && r.Bottom > r.Top ? r.Bottom - r.Top : 48;
            }
            Rectangle parkRect = new Rectangle(wp.X, parkY, wp.Cx > 0 ? wp.Cx : 1, h);
            if (ParkStripBlocked(parkRect))
            {
                // Another monitor owns the park strip (ParkBelow
                // refuses too): hide in place instead of moving.
                wp.Flags |= SwpHideWindow;
                Marshal.StructureToPtr(wp, lParam, false);
                return;
            }
            wp.Y = parkY;
            Marshal.StructureToPtr(wp, lParam, false);
        }
    }

    // Ours instead of Task View and the Alt+Tab switcher: a centred list of
    // the open windows. Tab cycles while Win (or Alt) is held; releasing it
    // opens the selected window, Esc cancels, clicking a row opens it too.
    internal sealed class SwitcherForm : Form
    {
        private readonly float scale;
        private readonly List<Dock.SwitchItem> items;
        private readonly Dock owner;
        private int selected;
        private int offset;

        public SwitcherForm(float scale, List<Dock.SwitchItem> items, Dock owner)
        {
            this.scale = scale;
            this.items = items;
            this.owner = owner;
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            StartPosition = FormStartPosition.Manual;
            DoubleBuffered = true;
            BackColor = Color.FromArgb(12, 8, 32);
            Rectangle area = Look.AboveDock(scale);
            int rows = Math.Min(items.Count, MaxRows(area));
            Size = new Size(Math.Min(S(520), Math.Max(S(200), area.Width - S(24))), S(20) + rows * RowHeight);
            Location = new Point(area.Left + (area.Width - Width) / 2, area.Top + (area.Height - Height) / 2);
            using (GraphicsPath path = Look.Round(new RectangleF(0, 0, Width, Height), 14 * scale)) { Region = new Region(path); }
        }

        private int S(int value) { return (int)Math.Round(value * scale); }
        private int RowHeight { get { return S(36); } }
        private int MaxRows(Rectangle area) { return Math.Max(1, (area.Height - S(64)) / RowHeight); }

        public int Selected { get { return items.Count == 0 ? -1 : selected; } }

        public void Select(int index)
        {
            if (items.Count == 0) { return; }
            selected = ((index % items.Count) + items.Count) % items.Count;
            AdjustOffset();
            Invalidate();
        }

        public void Step(int direction)
        {
            if (items.Count == 0) { return; }
            Select(selected + direction);
        }

        private void AdjustOffset()
        {
            int visible = Math.Max(1, (Height - S(20)) / RowHeight);
            if (selected < offset) { offset = selected; }
            if (selected >= offset + visible) { offset = selected - visible + 1; }
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
            using (GraphicsPath path = Look.Round(new RectangleF(1, 1, Width - 3, Height - 3), 14 * scale))
            using (Pen pen = new Pen(Color.FromArgb(120, 90, 255), S(2)))
            using (Font font = new Font("Segoe UI", 10f))
            using (StringFormat line = new StringFormat(StringFormatFlags.NoWrap))
            {
                g.DrawPath(pen, path);
                line.Trimming = StringTrimming.EllipsisCharacter;
                line.LineAlignment = StringAlignment.Center;
                int visible = Math.Max(1, (Height - S(20)) / RowHeight);
                for (int i = offset; i < items.Count && i < offset + visible; i++)
                {
                    int y = S(10) + (i - offset) * RowHeight;
                    Rectangle row = new Rectangle(S(8), y, Width - S(16), RowHeight - S(4));
                    if (i == selected)
                    {
                        using (GraphicsPath chip = Look.Round(row, 8 * scale))
                        using (LinearGradientBrush fill = new LinearGradientBrush(row, Color.FromArgb(70, 40, 160), Color.FromArgb(30, 90, 200), 0f))
                        {
                            g.FillPath(fill, chip);
                        }
                    }
                    Dock.SwitchItem item = items[i];
                    if (item.Icon != null)
                    {
                        int iconSize = S(24);
                        g.DrawImage(item.Icon, new Rectangle(row.X + S(8), row.Y + (row.Height - iconSize) / 2, iconSize, iconSize));
                    }
                    g.DrawString(item.Title, font, Brushes.White, new RectangleF(row.X + S(42), row.Y, row.Width - S(50), row.Height), line);
                }
            }
        }

        private int IndexAt(Point point)
        {
            int i = offset + (point.Y - S(10)) / RowHeight;
            if (i < offset || i >= items.Count) { return -1; }
            Rectangle row = new Rectangle(S(8), S(10) + (i - offset) * RowHeight, Width - S(16), RowHeight - S(4));
            return row.Contains(point) ? i : -1;
        }

        protected override void OnMouseUp(MouseEventArgs e)
        {
            int index = IndexAt(e.Location);
            if (index >= 0) { owner.ActivateSwitchItem(index); }
        }

        protected override void OnKeyDown(KeyEventArgs e) { if (e.KeyCode == Keys.Escape) { owner.SwitchCancel(); } }

        protected override void OnDeactivate(EventArgs e) { base.OnDeactivate(e); owner.SwitchCancel(); }

        protected override void Dispose(bool disposing)
        {
            if (disposing)
            {
                foreach (Dock.SwitchItem item in items)
                {
                    if (item.Icon != null) { item.Icon.Dispose(); }
                }
            }
            base.Dispose(disposing);
        }
    }

    internal sealed class Glass
    {
        // Window handle -> extended style before we touched it, so Restore can
        // put back exactly the layered-ness we changed and nothing else.
        private readonly Dictionary<IntPtr, int> changed = new Dictionary<IntPtr, int>();
        private readonly HashSet<IntPtr> coloured = new HashSet<IntPtr>();

        private readonly byte alpha = (byte)Settings.Get("glass", 226);

        public void Apply()
        {
            // "Off" in Settings means no effects at all, violet title included.
            if (alpha >= 255) { Restore(); return; }
            Native.EnumWindows(delegate(IntPtr w, IntPtr p)
            {
                if (!Native.IsWindowVisible(w) || Native.ClassOf(w) != "CabinetWClass") { return true; }
                int style = Native.GetWindowLong(w, -20);
                if (!changed.ContainsKey(w)) { changed[w] = style; }
                int wanted = changed[w] | 0x80000;   // WS_EX_LAYERED
                if (style != wanted) { Native.SetWindowLong(w, -20, wanted); }
                int key, flags;
                byte current;
                if (!Native.GetLayeredWindowAttributes(w, out key, out current, out flags) || current != alpha)
                {
                    Native.SetLayeredWindowAttributes(w, 0, alpha, 2);
                }
                if (Native.OsBuild() >= 22000 && !coloured.Contains(w))
                {
                    int caption = 0x0048101E, border = 0x00FF50A0;   // 0x00BBGGRR
                    Native.DwmSetWindowAttribute(w, 35, ref caption, 4);
                    Native.DwmSetWindowAttribute(w, 34, ref border, 4);
                    coloured.Add(w);
                }
                return true;
            }, IntPtr.Zero);
            // Forget closed Explorer windows so Restore never recolours an
            // unrelated window that later reused the handle. A merely hidden
            // or minimized window is still a window, so it stays tracked.
            List<IntPtr> stale = new List<IntPtr>();
            foreach (IntPtr w in changed.Keys) { if (!Native.IsWindow(w)) { stale.Add(w); } }
            foreach (IntPtr w in stale) { changed.Remove(w); coloured.Remove(w); }
        }

        public void Restore()
        {
            foreach (KeyValuePair<IntPtr, int> entry in changed)
            {
                IntPtr w = entry.Key;
                if (!Native.IsWindow(w)) { continue; }
                Native.SetLayeredWindowAttributes(w, 0, 255, 2);
                int now = Native.GetWindowLong(w, -20);
                int restored = (now & ~0x80000) | (entry.Value & 0x80000);
                if (now != restored) { Native.SetWindowLong(w, -20, restored); }
                int standard = -1;   // DWMWA_COLOR_DEFAULT
                Native.DwmSetWindowAttribute(w, 35, ref standard, 4);
                Native.DwmSetWindowAttribute(w, 34, ref standard, 4);
            }
            changed.Clear();
            coloured.Clear();
        }
    }

    internal sealed class App
    {
        public string Key, Path, Title;
        public bool Pinned, Active;
        public List<IntPtr> Windows = new List<IntPtr>();
        public List<App> Members;        // folder only: apps inside, as shown
        public List<string> MemberKeys;  // folder only: every member key
        public string FolderSig;         // folder only: icon cache signature
    }

    internal sealed class Item
    {
        public Rectangle Area;
        public string Kind;        // z, app, tray, status, arrow, clock
        public App App;
        public TrayIcon Icon;
        public Rectangle DrawArea;   // magnified draw rect (hover hit-test)
    }

    // Laptop battery state for the status segment and the battery
    // widget. PowerStatus alone reports "no battery" on some
    // laptops, so WMI Win32_Battery is the fallback. Polled on a
    // background thread (WMI can take ~100 ms); the UI only reads
    // the volatile snapshot.
    internal static class BatteryState
    {
        public static volatile bool Known;
        public static volatile int Pct;
        public static volatile bool Plugged;

        private static bool started;

        public static void EnsureStarted()
        {
            if (started) { return; }
            started = true;
            try { RefreshFromPowerStatus(); } catch (Exception) { }
            try
            {
                Thread t = new Thread(delegate()
                {
                    while (true)
                    {
                        try { Refresh(); } catch (Exception) { }
                        Thread.Sleep(15000);
                    }
                });
                t.IsBackground = true;
                t.Name = "ZLagBattery";
                t.Start();
            }
            catch (Exception) { }
        }

        public static string Text()
        {
            if (!Known) { return "-"; }
            return Pct + "%" + (Plugged ? " +" : "");
        }

        private static void RefreshFromPowerStatus()
        {
            PowerStatus p = SystemInformation.PowerStatus;
            int pct = (int)Math.Round(p.BatteryLifePercent * 100);
            bool noBatt = (p.BatteryChargeStatus & BatteryChargeStatus.NoSystemBattery) != 0;
            if (!noBatt && pct >= 0 && pct <= 100)
            {
                Known = true;
                Pct = pct;
                Plugged = p.PowerLineStatus == PowerLineStatus.Online;
            }
        }

        private static void Refresh()
        {
            bool wasKnown = Known;
            try { RefreshFromPowerStatus(); } catch (Exception) { }
            if (Known) { return; }
            try
            {
                ManagementObjectSearcher searcher = new ManagementObjectSearcher("SELECT EstimatedChargeRemaining, BatteryStatus FROM Win32_Battery");
                foreach (ManagementBaseObject row in searcher.Get())
                {
                    try
                    {
                        int est = Convert.ToInt32(row["EstimatedChargeRemaining"]);
                        int status = Convert.ToInt32(row["BatteryStatus"]);
                        if (est >= 0 && est <= 100)
                        {
                            Known = true;
                            Pct = est;
                            // 1 = discharging; everything else is on AC
                            // (2), charging (6) or full (7+).
                            Plugged = status != 1;
                        }
                    }
                    catch (Exception) { }
                    finally { try { row.Dispose(); } catch (Exception) { } }
                    break;
                }
            }
            catch (Exception) { }
            if (Known && !wasKnown) { try { TrayHost.LogTray("battery: " + Pct + "% plugged=" + Plugged); } catch (Exception) { } }
        }
    }

    // Live WASAPI audio-session meter: finds the app that is
    // actually producing sound right now and publishes its
    // process name, icon and per-channel peak levels for the
    // media widget visualizer. Runs on its own MTA worker
    // thread; every failure path just leaves the widget hidden.
    // Media visualizer feed, ported from lumbak's media/levels.rs:
    // WASAPI loopback capture of the default output, mono mixdown
    // into a 2048-sample ring, Hann window + radix-2 FFT, then
    // log-spaced bands (50 Hz..14 kHz, +3 dB/octave tilt). The
    // capture thread retries every second forever (lumbak run()),
    // so a not-yet-ready audio stack at sign-in can never kill the
    // visualizer for the whole session -- the reason the old
    // session-meter thread (exit on first COM failure) left the
    // pill permanently missing. App name/icon still come from
    // session enumeration, best effort only; levels never depend
    // on it, so ANY sounding app lights the visualizer.
    internal static class MediaMeter
    {
        [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
        private class EnumCom { }

        [DllImport("ole32.dll")]
        private static extern int CoInitializeEx(IntPtr reserved, uint coinit);

        [DllImport("ole32.dll")]
        private static extern void CoTaskMemFree(IntPtr pv);

        [DllImport("user32.dll")]
        private static extern bool SetForegroundWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        private static extern bool ShowWindow(IntPtr hWnd, int cmd);

        [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IMMDeviceEnumerator
        {
            int EnumAudioEndpoints(int dataFlow, int stateMask, IntPtr devices);
            int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice device);
        }

        [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807383F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IMMDevice
        {
            int Activate(ref Guid iid, uint clsCtx, IntPtr activationParams, [MarshalAs(UnmanagedType.IUnknown)] out object iface);
            int OpenPropertyStore(int access, IntPtr store);
            int GetId([MarshalAs(UnmanagedType.LPWStr)] out string id);
            int GetState(out uint state);
        }

        [ComImport, Guid("1CB9AD4C-DBFA-4C32-B178-C2F5A91A3841"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IAudioClient
        {
            int Initialize(int shareMode, uint streamFlags, ulong bufferDuration, ulong periodicity, IntPtr format, IntPtr audioSessionGuid);
            int GetBufferSize(out uint frames);
            int GetStreamLatency(out ulong latency);
            int GetCurrentPadding(out uint padding);
            int IsFormatSupported(int shareMode, IntPtr format, out IntPtr closestMatch);
            int GetMixFormat(out IntPtr deviceFormat);
            int GetDevicePeriod(out ulong defaultPeriod, out ulong minimumPeriod);
            int Start();
            int Stop();
            int Reset();
            int SetEventHandle(IntPtr eventHandle);
            int GetService(ref Guid iid, [MarshalAs(UnmanagedType.IUnknown)] out object iface);
        }

        [ComImport, Guid("C8ADBD64-8583-4C1B-B1F6-38579D9F1BCE"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IAudioCaptureClient
        {
            int GetBuffer(out IntPtr data, out uint frames, out uint flags, out ulong devicePosition, out ulong qpcPosition);
            int ReleaseBuffer(uint frames);
            int GetNextPacketSize(out uint packetFrames);
        }

        [ComImport, Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IAudioSessionManager2
        {
            int GetAudioSessionControl(IntPtr sessionGuid, uint streamFlags, out IntPtr control);
            int GetSimpleAudioVolume(int pid, uint streamFlags, out IntPtr volume);
            int GetSessionEnumeration(out IAudioSessionEnumerator sessions);
            int CancelSessionsThatCantDuck();
        }

        [ComImport, Guid("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IAudioSessionEnumerator
        {
            int GetCount(out uint count);
            int GetSession(int index, out IAudioSessionControl control);
        }

        [ComImport, Guid("F4B1A599-7266-4319-A8CA-E70ACB11E8CD"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IAudioSessionControl
        {
            int GetState(out int state);
        }

        [ComImport, Guid("BFB7FF88-7239-4FC9-8FA2-07C950BE9C6D"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IAudioSessionControl2
        {
            // Flat vtable: IAudioSessionControl slots 3-11 first
            // (only GetState is used), then the Control2 slots.
            int GetState(out int state);
            int Unused4();
            int Unused5();
            int Unused6();
            int Unused7();
            int Unused8();
            int Unused9();
            int Unused10();
            int Unused11();
            int GetSessionIdentifier([MarshalAs(UnmanagedType.LPWStr)] out string retString);
            int GetSessionInstanceIdentifier([MarshalAs(UnmanagedType.LPWStr)] out string retString);
            int GetProcessId(out uint pid);
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct WaveFormatEx
        {
            public ushort wFormatTag;
            public ushort nChannels;
            public uint nSamplesPerSec;
            public uint nAvgBytesPerSec;
            public ushort nBlockAlign;
            public ushort wBitsPerSample;
            public ushort cbSize;
        }

        public static volatile bool Active;
        public static volatile string AppName;
        public static volatile string AppPath;
        public static volatile int AppPid;
        public static volatile float[] Levels;
        public static volatile float[] Bands;
        public static volatile Icon AppIcon;

        private static bool started;
        private const int N = 2048;
        private const int BandCount = 32;
        private static readonly float[] ring = new float[N];
        private static int ringPos;
        private static uint sampleRate = 48000;
        private static float[] hann;
        private static float[] smoothBands;

        public static void EnsureStarted()
        {
            if (started) { return; }
            started = true;
            try
            {
                Thread t = new Thread(delegate() { RunLoop(); });
                t.IsBackground = true;
                t.Name = "ZLagMediaMeter";
                t.Start();
            }
            catch (Exception) { }
        }

        public static void Activate()
        {
            try
            {
                Process p = Process.GetProcessById(AppPid);
                IntPtr h = p.MainWindowHandle;
                if (h != IntPtr.Zero) { ShowWindow(h, 9); SetForegroundWindow(h); }
            }
            catch (Exception) { }
        }

        private static void Log(string text)
        {
            try { TrayHost.LogTray(text); } catch (Exception) { }
        }

        // Radix-2 FFT, in place (lumbak levels.rs fft()).
        private static void Fft(float[] re, float[] im)
        {
            int n = re.Length;
            int j = 0;
            for (int i = 1; i < n; i++)
            {
                int bit = n >> 1;
                while ((j & bit) != 0) { j ^= bit; bit >>= 1; }
                j |= bit;
                if (i < j)
                {
                    float tr = re[i]; re[i] = re[j]; re[j] = tr;
                    float ti = im[i]; im[i] = im[j]; im[j] = ti;
                }
            }
            for (int len = 2; len <= n; len <<= 1)
            {
                double ang = -2.0 * Math.PI / len;
                float wr = (float)Math.Cos(ang);
                float wi = (float)Math.Sin(ang);
                for (int s0 = 0; s0 < n; s0 += len)
                {
                    float cwr = 1f, cwi = 0f;
                    for (int k = 0; k < len / 2; k++)
                    {
                        int a = s0 + k;
                        int b = a + len / 2;
                        float xr = re[b] * cwr - im[b] * cwi;
                        float xi = re[b] * cwi + im[b] * cwr;
                        re[b] = re[a] - xr;
                        im[b] = im[a] - xi;
                        re[a] += xr;
                        im[a] += xi;
                        float nwr = cwr * wr - cwi * wi;
                        float nwi = cwr * wi + cwi * wr;
                        cwr = nwr;
                        cwi = nwi;
                    }
                }
            }
        }

        // Log-spaced band levels 0..1 from FFT magnitudes
        // (lumbak levels(): 50 Hz..14 kHz, +3 dB/octave tilt).
        private static float[] ComputeBands(float[] mags, uint rate)
        {
            float bin = rate / (float)N;
            float lo = 50f;
            float hi = Math.Min(14000f, rate / 2f);
            float[] outp = new float[BandCount];
            for (int b = 0; b < BandCount; b++)
            {
                float e0 = lo * (float)Math.Pow(hi / lo, (double)b / BandCount);
                float e1 = lo * (float)Math.Pow(hi / lo, (double)(b + 1) / BandCount);
                int i0 = (int)(e0 / bin);
                int i1 = (int)(e1 / bin);
                if (i1 < i0 + 1) { i1 = i0 + 1; }
                if (i1 > mags.Length) { i1 = mags.Length; }
                if (i0 > mags.Length) { i0 = mags.Length; }
                float m = 0f;
                for (int i = i0; i < i1; i++) { if (mags[i] > m) { m = mags[i]; } }
                double db = 20.0 * Math.Log10(m * 4.0 / N + 1e-9) + 3.0 * Math.Log(e0 / 1000.0, 2.0);
                float v = (float)((db + 55.0) / 50.0);
                if (v < 0f) { v = 0f; } else if (v > 1f) { v = 1f; }
                outp[b] = v;
            }
            return outp;
        }

        private static float[] BandLevels()
        {
            float[] re = new float[N];
            float[] im = new float[N];
            for (int i = 0; i < N; i++) { re[i] = ring[(ringPos + i) % N] * hann[i]; }
            Fft(re, im);
            float[] mags = new float[N / 2];
            for (int i = 0; i < N / 2; i++) { mags[i] = (float)Math.Sqrt(re[i] * re[i] + im[i] * im[i]); }
            return ComputeBands(mags, sampleRate);
        }

        // Best-effort app identification from the session list
        // (name/icon only; the levels never depend on this).
        private static void RefreshSession(IAudioSessionManager2 manager)
        {
            if (manager == null) { return; }
            try
            {
                IAudioSessionEnumerator sessions = null;
                if (manager.GetSessionEnumeration(out sessions) != 0 || sessions == null) { return; }
                bool found = false;
                try
                {
                    uint count;
                    if (sessions.GetCount(out count) != 0) { return; }
                    for (uint si = 0; si < count && si < 64 && !found; si++)
                    {
                        IAudioSessionControl ctl;
                        if (sessions.GetSession((int)si, out ctl) != 0 || ctl == null) { continue; }
                        try
                        {
                            int state;
                            if (ctl.GetState(out state) != 0 || state != 1) { continue; }
                            uint pid = 0;
                            IAudioSessionControl2 ctl2 = ctl as IAudioSessionControl2;
                            if (ctl2 != null) { ctl2.GetProcessId(out pid); }
                            if (pid == 0) { continue; }
                            found = true;
                            int ipid = (int)pid;
                            if (ipid != AppPid)
                            {
                                string nm = "Audio";
                                string pth = "";
                                Icon ic = null;
                                try
                                {
                                    Process pr = Process.GetProcessById(ipid);
                                    nm = pr.ProcessName;
                                    pth = pr.MainModule.FileName;
                                }
                                catch (Exception) { }
                                if (pth != null && pth.Length > 0)
                                {
                                    try { ic = Icon.ExtractAssociatedIcon(pth); } catch (Exception) { }
                                }
                                AppPid = ipid;
                                AppName = nm;
                                AppPath = pth;
                                AppIcon = ic;
                                Log("media: app=" + nm + " pid=" + ipid);
                            }
                        }
                        catch (Exception) { }
                        finally { try { Marshal.ReleaseComObject(ctl); } catch (Exception) { } }
                    }
                }
                finally { try { Marshal.ReleaseComObject(sessions); } catch (Exception) { } }
                if (!found && AppPid != 0) { AppPid = 0; if (Active) { AppName = "Playing"; AppIcon = null; } }
            }
            catch (Exception) { }
        }

        // One loopback capture session on the current default
        // output; returns when capture breaks or the default
        // device changes, and RunLoop reopens (lumbak capture()).
        private static void CaptureLoop()
        {
            object enObj = Activator.CreateInstance(typeof(EnumCom));
            IMMDeviceEnumerator enumerator = enObj as IMMDeviceEnumerator;
            if (enumerator == null) { throw new InvalidOperationException("media: enumerator cast failed"); }
            IMMDevice device = null;
            int hr = enumerator.GetDefaultAudioEndpoint(0, 0, out device);
            if (hr != 0 || device == null) { throw new InvalidOperationException("media: no default endpoint hr=" + hr); }
            string deviceId = "";
            try { string id; if (device.GetId(out id) == 0 && id != null) { deviceId = id; } } catch (Exception) { }

            Guid clientIid = new Guid("1CB9AD4C-DBFA-4C32-B178-C2F5A91A3841");
            object clientObj;
            hr = device.Activate(ref clientIid, 23, IntPtr.Zero, out clientObj);
            if (hr != 0 || clientObj == null) { throw new InvalidOperationException("media: activate client hr=" + hr); }
            IAudioClient client = clientObj as IAudioClient;
            if (client == null) { throw new InvalidOperationException("media: client cast failed"); }

            IntPtr fmtPtr;
            hr = client.GetMixFormat(out fmtPtr);
            if (hr != 0 || fmtPtr == IntPtr.Zero) { throw new InvalidOperationException("media: mix format hr=" + hr); }
            WaveFormatEx fmt = (WaveFormatEx)Marshal.PtrToStructure(fmtPtr, typeof(WaveFormatEx));
            int channels = Math.Max(1, (int)fmt.nChannels);
            uint rate = fmt.nSamplesPerSec;
            bool float32 = fmt.wBitsPerSample == 32;
            sampleRate = rate > 0 ? rate : 48000;

            // Shared mode, loopback, 200 ms buffer (lumbak: 2_000_000).
            hr = client.Initialize(0, 0x00020000, 2000000, 0, fmtPtr, IntPtr.Zero);
            CoTaskMemFree(fmtPtr);
            if (hr != 0) { throw new InvalidOperationException("media: initialize hr=" + hr); }

            Guid capIid = new Guid("C8ADBD64-8583-4C1B-B1F6-38579D9F1BCE");
            object capObj;
            hr = client.GetService(ref capIid, out capObj);
            if (hr != 0 || capObj == null) { throw new InvalidOperationException("media: get capture hr=" + hr); }
            IAudioCaptureClient cap = capObj as IAudioCaptureClient;
            if (cap == null) { throw new InvalidOperationException("media: capture cast failed"); }

            IAudioSessionManager2 manager = null;
            try
            {
                Guid mgrIid = new Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F");
                object mgrObj;
                if (device.Activate(ref mgrIid, 23, IntPtr.Zero, out mgrObj) == 0) { manager = mgrObj as IAudioSessionManager2; }
            }
            catch (Exception) { }

            hr = client.Start();
            if (hr != 0) { throw new InvalidOperationException("media: start hr=" + hr); }
            Log("media: loopback started ch=" + channels + " rate=" + rate + " float32=" + float32);
            try
            {
                long lastBands = 0, lastSess = 0, lastDevCheck = 0, lastEnergyTick = 0;
                while (true)
                {
                    uint packet = 0;
                    hr = cap.GetNextPacketSize(out packet);
                    if (hr != 0) { break; }
                    float packetPeak = 0f;
                    while (packet > 0)
                    {
                        IntPtr data;
                        uint frames, flags;
                        ulong devPos, qpc;
                        hr = cap.GetBuffer(out data, out frames, out flags, out devPos, out qpc);
                        if (hr != 0) { packet = 0; break; }
                        bool silent = (flags & 0x1) != 0;
                        if (!silent && float32 && data != IntPtr.Zero && frames > 0)
                        {
                            int total = (int)frames * channels;
                            float[] tmp = new float[total];
                            Marshal.Copy(data, tmp, 0, total);
                            for (uint f = 0; f < frames; f++)
                            {
                                float v = 0f;
                                for (int c = 0; c < channels; c++) { v += tmp[f * channels + c]; }
                                v /= channels;
                                ring[ringPos] = v;
                                ringPos = (ringPos + 1) % N;
                                float av = v < 0 ? -v : v;
                                if (av > packetPeak) { packetPeak = av; }
                            }
                        }
                        else
                        {
                            for (uint f = 0; f < frames; f++) { ring[ringPos] = 0f; ringPos = (ringPos + 1) % N; }
                        }
                        if (cap.ReleaseBuffer(frames) != 0) { packet = 0; break; }
                        hr = cap.GetNextPacketSize(out packet);
                        if (hr != 0) { packet = 0; break; }
                    }
                    long now = Environment.TickCount;
                    if (packetPeak > 0.01f) { lastEnergyTick = now; }
                    bool audible = lastEnergyTick != 0 && now - lastEnergyTick < 800;
                    if (now - lastBands >= 30)
                    {
                        lastBands = now;
                        float[] raw = BandLevels();
                        if (smoothBands == null || smoothBands.Length != raw.Length) { smoothBands = new float[raw.Length]; }
                        for (int i = 0; i < raw.Length; i++)
                        {
                            float decayed = smoothBands[i] * 0.82f;
                            smoothBands[i] = raw[i] > decayed ? raw[i] : decayed;
                        }
                        Bands = smoothBands;
                        Levels = smoothBands;
                        Active = audible;
                        if (audible && AppPid == 0 && AppName != "Playing") { AppName = "Playing"; AppIcon = null; }
                    }
                    if (now - lastSess >= 1000)
                    {
                        lastSess = now;
                        RefreshSession(manager);
                    }
                    if (deviceId.Length > 0 && now - lastDevCheck >= 2000)
                    {
                        lastDevCheck = now;
                        try
                        {
                            IMMDevice cur;
                            if (enumerator.GetDefaultAudioEndpoint(0, 0, out cur) == 0 && cur != null)
                            {
                                string curId;
                                if (cur.GetId(out curId) == 0 && curId != null && curId != deviceId) { break; }
                            }
                        }
                        catch (Exception) { }
                    }
                    if (packet == 0) { Thread.Sleep(5); }
                }
            }
            finally
            {
                try { client.Stop(); } catch (Exception) { }
                try { Marshal.ReleaseComObject(cap); } catch (Exception) { }
                try { Marshal.ReleaseComObject(client); } catch (Exception) { }
                try { if (manager != null) { Marshal.ReleaseComObject(manager); } } catch (Exception) { }
            }
        }

        private static void RunLoop()
        {
            try { CoInitializeEx(IntPtr.Zero, 0); } catch (Exception) { }
            hann = new float[N];
            for (int i = 0; i < N; i++) { hann[i] = (float)(0.5 - 0.5 * Math.Cos(2.0 * Math.PI * i / (N - 1))); }
            bool loggedFail = false;
            while (true)
            {
                try
                {
                    CaptureLoop();
                    loggedFail = false;
                }
                catch (Exception e)
                {
                    if (!loggedFail) { Log("media: capture failed " + e.Message); loggedFail = true; }
                    Active = false;
                }
                Thread.Sleep(1000);
            }
        }
    }

    internal sealed class Dock : Form
    {
        private float scale;   // follows the monitor DPI while running (see Tick)
        private readonly Dictionary<string, Bitmap> icons = new Dictionary<string, Bitmap>();
        private readonly List<string> pins = new List<string>();
        private readonly List<string> order = new List<string>();
        private readonly List<App> apps = new List<App>();
        private readonly List<Item> slots = new List<Item>();
        private readonly ToolTip tip = new ToolTip();
        private TrayHost host;
        private DateTime holdTaskbarUntil;   // keep the stock taskbar up while its flyout/menu is open
        private DateTime holdTaskbarSince;
        private bool holdSawFlyout;
        private int dockScreenLeft, dockScreenTop;   // where the dock was last drawn
        private int flyoutAnchorX, flyoutAnchorY;    // top-center of the last pressed status icon
        private bool flyoutAnchored;
        private DateTime anchorUntil = DateTime.MinValue;   // flyout anchoring window (independent of any bar hold)
        private IntPtr flyoutHwnd = IntPtr.Zero;          // flyout window being glued to our icon

        // The stock taskbar must never be seen, not even for the
        // frames Explorer shows it on hover/appbar changes. This
        // hook (the tray window belongs to Explorer; in hosted mode
        // we ARE Explorer, in exe mode the watcher thread races it
        // at 25 ms) re-parks it the instant Explorer shows it:
        // parked-visible during a delivery hold, parked+hidden
        // otherwise.
        private static Native.WinEventDelegate trayShowHookProc;
        private static IntPtr trayShowHook;

        private static IntPtr trayLocHook;
        private void InstallTrayShowHook()
        {
            if (trayShowHook != IntPtr.Zero) { return; }
            trayShowHookProc = delegate(IntPtr h, uint ev, IntPtr hwnd, int idObject, int idChild, uint tid, uint ms)
            {
                try
                {
                    if (idObject != 0 || hwnd == IntPtr.Zero) { return; }
                    if (TraySubclass.Retired) { return; }
                    string cls = Native.ClassOf(hwnd);
                    if (cls != "Shell_TrayWnd" && cls != "Shell_SecondaryTrayWnd") { return; }
                    if (ev == 0x8000 || ev == 0x8002)
                    {
                        // Tray window (re)created or shown: re-clamp
                        // this instant. Ensure() prunes dead
                        // handles and subclasses the new HWND
                        // (hosted); the park below covers
                        // standalone and the gap before Ensure.
                        if (TraySubclass.Ensure() && ev == 0x8000)
                        {
                            try { TrayHost.LogTray("tray recreation detected; re-clamped"); } catch (Exception) { }
                        }
                    }
                    if (Taskbar.HeldActive)
                    {
                        // Parked show only; never leave Explorer's
                        // own full-size show standing on screen.
                        if (!Taskbar.ParkBelow(hwnd, false) && Native.IsWindowVisible(hwnd)) { Native.ShowWindow(hwnd, 0); }
                    }
                    else { Taskbar.Hide(); }
                }
                catch (Exception) { }
            };
            // EVENT_OBJECT_CREATE..EVENT_OBJECT_SHOW
            // (0x8000..0x8002): recreation handling runs at ALL
            // times, subclass or not; the hosted timer no
            // longer removes this hook (it removes only the
            // location-change one below, whose re-park the
            // subclass clamp makes redundant).
            trayShowHook = Native.SetWinEventHook(0x8000, 0x8002, IntPtr.Zero, trayShowHookProc, 0, 0, 2);
            // EVENT_OBJECT_LOCATIONCHANGE: moving the bar counts
            // too -- Explorer repositions it to full size to
            // host a flyout, and that must re-park in the same
            // instant instead of flashing on screen.
            trayLocHook = Native.SetWinEventHook(0x800B, 0x800B, IntPtr.Zero, trayShowHookProc, 0, 0, 2);
        }
        // Location-change re-park only: redundant once the
        // subclass clamps every move (hosted timer).
        internal static void RemoveTrayLocHook()
        {
            try { if (trayLocHook != IntPtr.Zero) { Native.UnhookWinEvent(trayLocHook); trayLocHook = IntPtr.Zero; } } catch (Exception) { }
        }
        // Both hooks: genuine restore paths.
        internal static void RemoveTrayShowHook()
        {
            try { if (trayShowHook != IntPtr.Zero) { Native.UnhookWinEvent(trayShowHook); trayShowHook = IntPtr.Zero; } } catch (Exception) { }
            RemoveTrayLocHook();
        }

        private Notifications notifications;
        private StartMenu start;         // Windows 10 only
        private WinKeyHook winKey;
        private SwitcherForm switcher;
        private List<SwitchItem> switchItems;
        private int switcherStart = -1;
        private readonly string layoutFile = System.IO.Path.Combine(System.IO.Path.GetTempPath(), "zlagdock-layout.txt");
        private string lastLayoutText = "";
        private readonly string pinFile = System.IO.Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Z-LAG\\dock-pins.txt");
        private readonly int taskbarCreated = Native.RegisterWindowMessage("TaskbarCreated");
        private Bitmap logo;
        private string signature = "";
        private int hover = -1, dockWidth;
        // Icon drag-to-rearrange: press an app tile, drag sideways,
        // release to drop. The order persists in dock-order.txt.
        private string dragKey;
        private string extDragKey;      // folder member being torn out
        private string extDragFolder;
        private App extDragApp;
        private Point extDragPoint;     // client coords while tearing out
        private string dragFolderKey;   // tile under the drag pointer (drop = folder), else null
        private int dragStartX, dragCurX, dragTarget = -1;
        private bool dragMoved;
        private readonly string orderFile = System.IO.Path.Combine(Settings.Folder, "dock-order.txt");
        private readonly Dictionary<string, List<string>> folders = new Dictionary<string, List<string>>();
        private readonly string foldersFile = System.IO.Path.Combine(Settings.Folder, "dock-folders.txt");
        private bool hasSavedOrder;
        private bool hidden, covered, menuOpen;
        private bool restored;   // in-process restore escape consumed: this dock is done
        private readonly bool alwaysHide = Settings.Get("alwayshide", 0) == 1;
        private readonly bool showTray = Settings.Get("showtray", 1) == 1, showStatus = Settings.Get("showstatus", 1) == 1,
                              showClock = Settings.Get("showclock", 1) == 1;
        private readonly bool showWidgetSys = Settings.Get("widgetsys", 1) == 1, showWidgetNet = Settings.Get("widgetnet", 1) == 1,
                              showWidgetBat = Settings.Get("widgetbat", 1) == 1, showWidgetWx = Settings.Get("widgetwx", 1) == 1, showWidgetMedia = Settings.Get("widgetmedia", 1) == 1;
        private readonly bool animateZoom = Settings.Get("hoverzoom", 1) == 1;
        private readonly float maxScale = Math.Max(1f, Math.Min(2f, Settings.Get("zoomscale", 160) / 100f));
        private readonly int dockTemplate = Math.Max(0, Math.Min(12, Settings.Get("docktemplate", 9)));
        // Dark ink for the White template's milky pill (styles.jpg);
        // every other template keeps the light brushes.
        private static readonly Brush DarkInk = new SolidBrush(Color.FromArgb(28, 28, 34));
        private static readonly Brush DarkDim = new SolidBrush(Color.FromArgb(96, 102, 116));
        private readonly int bgAlpha = Math.Max(60, Math.Min(255, Settings.Get("bgalpha", 165)));
        private readonly System.Windows.Forms.Timer edge = new System.Windows.Forms.Timer();
        private readonly System.Windows.Forms.Timer mediaTimer = new System.Windows.Forms.Timer();
        private readonly System.Windows.Forms.Timer extDragTimer = new System.Windows.Forms.Timer();
        private readonly System.Windows.Forms.Timer zoomTimer = new System.Windows.Forms.Timer();
        // Portions derived from lumbak (https://github.com/Joansitoh/lumbak),
        // MIT License, Copyright (c) Joansitoh.
        // Magnifier (lumbak-style): amount animates in time (150 ms in,
        // 200 ms out, smoothstepped) while scales follow the pointer
        // directly each frame -- no lag, however fast it moves.
        private float magT;
        private int magLastX = -1;              // screen x of pointer while magnifying (-1: none)
        private int rowEndX = -1;                // screen x past the row end (widgets incl.), -1: unset
        private int zoomLastTick;               // TickCount of the last magnifier frame
        private bool zoomAnimating;             // true while the magnifier is not at rest
        private int magRowLeft, magRowRight;    // screen px: rest tile row bounds (last draw)
        private int[] lastMagOffsets;             // last drawn frame's magnifier offsets
        private float[] lastMagScales;            // last drawn frame's magnifier scales
        private int magReachL, magReachR;       // px of bubble room reserved around the row
        private int magShiftAfter;              // px the content after the tiles is pushed now
        private int magActiveGrow;              // px the tallest tile grows upward now
        private PreviewController previews;

        public Dock()
        {
            using (Graphics g = Graphics.FromHwnd(IntPtr.Zero)) { scale = g.DpiX / 96f * Settings.Get("size", 100) / 100f; }
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            StartPosition = FormStartPosition.Manual;
            string logoPath = Native.LogoPath();
            if (logoPath != null) { try { logo = new Bitmap(logoPath); } catch (Exception) { } }
            LoadPins();
            // Hosted mode subclasses the real taskbar in-process
            // and clamps every move synchronously -- no re-park
            // race left. The WinEventHook re-park stays for
            // standalone mode (and as fallback if subclassing
            // ever failed).
            TraySubclass.Ensure();
            if (!TraySubclass.Retired) { InstallTrayShowHook(); }
            zoomTimer.Interval = 16;
            zoomTimer.Tick += ZoomTick;
            previews = new PreviewController(this);
        }

        protected override CreateParams CreateParams
        {
            get
            {
                CreateParams p = base.CreateParams;
                p.ExStyle |= 0x80000 | 0x80 | 0x08000000;   // layered, tool window, never activated
                return p;
            }
        }

        protected override bool ShowWithoutActivation { get { return true; } }

        private int S(int value) { return (int)Math.Round(value * scale); }

        // ---- pins ------------------------------------------------------------
        private void LoadPins()
        {
        LoadFolders();
            if (File.Exists(pinFile)) { pins.AddRange(File.ReadAllLines(pinFile)); }
            else { pins.Add(System.IO.Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows), "explorer.exe")); }
            // A saved icon drag order seeds the running order and from
            // then on is the final word on tile positions.
            try
            {
                if (File.Exists(orderFile))
                {
                    foreach (string line in File.ReadAllLines(orderFile))
                    {
                        string key = line.Trim();
                        if (key.Length > 0 && !order.Contains(key)) { order.Add(key); }
                    }
                    hasSavedOrder = order.Count > 0;
                }
            }
            catch (Exception) { }
        }

        private void LoadFolders()
        {
            folders.Clear();
            try
            {
                if (!File.Exists(foldersFile)) { return; }
                foreach (string line in File.ReadAllLines(foldersFile))
                {
                    string[] cells = line.Split('\t');
                    if (cells.Length < 3) { continue; }
                    string key = cells[0].Trim();
                    if (!key.StartsWith("folder:")) { continue; }
                    List<string> members = new List<string>();
                    for (int i = 1; i < cells.Length; i++)
                    {
                        string m = cells[i].Trim();
                        if (m.Length > 0 && !members.Contains(m)) { members.Add(m); }
                    }
                    if (members.Count >= 2 && !folders.ContainsKey(key)) { folders[key] = members; }
                }
            }
            catch (Exception) { }
        }
        
        private void SaveFolders()
        {
            try
            {
                Directory.CreateDirectory(System.IO.Path.GetDirectoryName(foldersFile));
                List<string> lines = new List<string>();
                foreach (KeyValuePair<string, List<string>> kv in folders)
                {
                    if (kv.Value.Count < 2) { continue; }
                    lines.Add(kv.Key + "\t" + string.Join("\t", kv.Value.ToArray()));
                }
                File.WriteAllLines(foldersFile, lines.ToArray());
            }
            catch (Exception) { }
        }
        
        private void SavePins()
        {
            Directory.CreateDirectory(System.IO.Path.GetDirectoryName(pinFile));
            File.WriteAllLines(pinFile, pins.ToArray());
        }

        private void SaveOrder()
        {
            try
            {
                Directory.CreateDirectory(System.IO.Path.GetDirectoryName(orderFile));
                File.WriteAllLines(orderFile, order.ToArray());
            }
            catch (Exception) { }
        }

        // ---- windows ---------------------------------------------------------
        // Internal so the tray host can tell Explorer's own system icons
        // (network, volume, power) from a real app's tray icon.
        internal static string PathOf(IntPtr w)
        {
            uint pid;
            Native.GetWindowThreadProcessId(w, out pid);
            IntPtr process = Native.OpenProcess(0x1000, false, pid);
            if (process == IntPtr.Zero) { return ""; }
            StringBuilder name = new StringBuilder(1024);
            int size = name.Capacity;
            bool ok = Native.QueryFullProcessImageName(process, 0, name, ref size);
            Native.CloseHandle(process);
            return ok ? name.ToString() : "";
        }

        private static readonly int OwnPid = Process.GetCurrentProcess().Id;

        // Windows of our own process that must never appear as
        // apps. In hosted mode our process IS explorer.exe, so a
        // bare PID check also excluded every File Explorer window;
        // only our own WinForms windows (dock, panels, settings)
        // are excluded -- by class, which no shell window wears.
        private static bool IsOwnForm(IntPtr w, uint pid)
        {
            return pid == OwnPid && Native.ClassOf(w).StartsWith("WindowsForms");
        }

        private static bool BelongsOnDock(IntPtr w)
        {
            if (!Native.IsWindowVisible(w)) { return false; }
            int style = Native.GetWindowLong(w, -20);
            bool appWindow = (style & 0x40000) != 0;
            if (!appWindow && ((style & 0x80) != 0 || Native.GetWindow(w, 4) != IntPtr.Zero)) { return false; }
            int cloaked;
            if (Native.DwmGetWindowAttribute(w, 14, out cloaked, 4) == 0 && cloaked != 0) { return false; }
            string cls = Native.ClassOf(w);
            return cls != "Progman" && cls != "WorkerW" && cls != "Shell_TrayWnd";
        }

        private void ReadWindows()
        {
            apps.Clear();
            Dictionary<string, App> byKey = new Dictionary<string, App>();
            foreach (string pin in pins)
            {
                App app = new App();
                app.Key = pin.ToLowerInvariant();
                app.Path = pin;
                app.Title = System.IO.Path.GetFileNameWithoutExtension(pin);
                app.Pinned = true;
                if (!byKey.ContainsKey(app.Key)) { byKey.Add(app.Key, app); apps.Add(app); }
            }
            IntPtr foreground = Native.GetForegroundWindow();
            int own = Process.GetCurrentProcess().Id;
            List<App> running = new List<App>();
            Native.EnumWindows(delegate(IntPtr w, IntPtr p)
            {
                uint pid;
                Native.GetWindowThreadProcessId(w, out pid);
                if (IsOwnForm(w, pid) || !BelongsOnDock(w)) { return true; }
                StringBuilder title = new StringBuilder(256);
                if (Native.GetWindowText(w, title, title.Capacity) == 0) { return true; }
                string path = PathOf(w);
                string key = path.ToLowerInvariant();
                // Store apps all live in one host process, so keep them apart by title.
                if (key.Length == 0 || key.EndsWith("applicationframehost.exe")) { key = "title:" + title; }
                App app;
                if (!byKey.TryGetValue(key, out app))
                {
                    app = new App();
                    app.Key = key;
                    app.Path = path;
                    app.Title = title.ToString();
                    byKey.Add(key, app);
                    running.Add(app);
                }
                app.Windows.Add(w);
                if (w == foreground) { app.Active = true; }
                return true;
            }, IntPtr.Zero);
            // Keep running apps in the order they first appeared.
            foreach (App app in running) { if (!order.Contains(app.Key)) { order.Add(app.Key); } }
            order.RemoveAll(delegate(string key) { return !byKey.ContainsKey(key) && !folders.ContainsKey(key); });
            running.Sort(delegate(App a, App b) { return order.IndexOf(a.Key).CompareTo(order.IndexOf(b.Key)); });
            apps.AddRange(running);
            CollapseFolders(apps, byKey);
            // After a drag, the saved order rules across the
            // pinned/running boundary too (stable for unsaved apps).
            if (hasSavedOrder && order.Count > 0)
            {
                App[] before = apps.ToArray();
                apps.Sort(delegate(App a, App b)
                {
                    int ia = order.IndexOf(a.Key), ib = order.IndexOf(b.Key);
                    if (ia < 0) { ia = int.MaxValue; }
                    if (ib < 0) { ib = int.MaxValue; }
                    if (ia != ib) { return ia.CompareTo(ib); }
                    return Array.IndexOf(before, a).CompareTo(Array.IndexOf(before, b));
                });
            }
        }

        // Folders: member apps collapse into one folder tile at the
        // first member's place. A folder with no member present is not
        // shown (its order key survives via the prune exception above).
        private void CollapseFolders(List<App> list, Dictionary<string, App> byKey)
        {
            if (folders.Count == 0) { return; }
            Dictionary<string, App> pseudo = new Dictionary<string, App>();
            HashSet<string> claimed = new HashSet<string>();
            foreach (KeyValuePair<string, List<string>> kv in folders)
            {
                List<App> present = new List<App>();
                foreach (string mk in kv.Value)
                {
                    App member;
                    if (byKey.TryGetValue(mk, out member) && !claimed.Contains(mk)) { present.Add(member); }
                }
                if (present.Count == 0) { continue; }
                foreach (App m in present) { claimed.Add(m.Key); }
                App folder = new App();
                folder.Key = kv.Key;
                folder.Path = "";
                folder.Title = "Folder (" + present.Count + (present.Count == 1 ? " app)" : " apps)");
                folder.Members = present;
                folder.MemberKeys = new List<string>(kv.Value);
                folder.FolderSig = string.Join(",", present.ConvertAll(delegate(App a) { return a.Key; }).ToArray());
                pseudo[kv.Key] = folder;
            }
            if (pseudo.Count == 0) { return; }
            Dictionary<string, string> memberToFolder = new Dictionary<string, string>();
            foreach (KeyValuePair<string, App> kv in pseudo)
            {
                foreach (App m in kv.Value.Members) { memberToFolder[m.Key] = kv.Key; }
            }
            List<App> rebuilt = new List<App>();
            HashSet<string> placed = new HashSet<string>();
            foreach (App a in list)
            {
                string fk;
                if (memberToFolder.TryGetValue(a.Key, out fk))
                {
                    if (placed.Add(fk)) { rebuilt.Add(pseudo[fk]); }
                    continue;
                }
                rebuilt.Add(a);
            }
            list.Clear();
            list.AddRange(rebuilt);
        }
        
        // A folder's tile: its first apps' icons in a centred 2-wide
        // grid on a soft glass rounded square (cached by membership).
        private Bitmap FolderIconFor(App app)
        {
            string cacheKey = app.Key + "|" + (app.FolderSig ?? "");
            Bitmap cached;
            if (icons.TryGetValue(cacheKey, out cached)) { return cached; }
            Bitmap bmp = new Bitmap(128, 128, PixelFormat.Format32bppArgb);
            using (Graphics g = Graphics.FromImage(bmp))
            {
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                using (GraphicsPath bg = Rounded(new RectangleF(4, 4, 120, 120), 26f))
                using (SolidBrush fill = new SolidBrush(Color.FromArgb(56, 230, 238, 255)))
                using (Pen edge = new Pen(Color.FromArgb(120, 255, 255, 255), 2f))
                {
                    g.FillPath(fill, bg);
                    g.DrawPath(edge, bg);
                }
                int n = Math.Min(4, app.Members.Count);
                int cell = 52, gap8 = 8;
                int cols = Math.Min(2, n), rows = (n + 1) / 2;
                int totalW = cols * cell + (cols - 1) * gap8;
                int totalH = rows * cell + (rows - 1) * gap8;
                int x0 = (128 - totalW) / 2, y0 = (128 - totalH) / 2;
                for (int i = 0; i < n; i++)
                {
                    Rectangle dst = new Rectangle(x0 + (i % cols) * (cell + gap8), y0 + (i / cols) * (cell + gap8), cell, cell);
                    try { g.DrawImage(IconFor(app.Members[i]), dst); } catch (Exception) { }
                }
            }
            icons[cacheKey] = bmp;
            return bmp;
        }
        
        private Bitmap IconFor(App app)
        {
            Bitmap image;
            if (icons.TryGetValue(app.Key, out image)) { return image; }
            if (app.Members != null) { return FolderIconFor(app); }
            IntPtr handle = IntPtr.Zero;
            bool owned = false;
            if (app.Path.Length > 0 && !app.Key.StartsWith("title:"))
            {
                IntPtr[] found = new IntPtr[1];
                if (Native.PrivateExtractIcons(app.Path, 0, 96, 96, found, new int[1], 1, 0) == 1) { handle = found[0]; owned = true; }
            }
            if (handle == IntPtr.Zero && app.Windows.Count > 0)
            {
                IntPtr result;
                Native.SendMessageTimeout(app.Windows[0], 0x7F, new IntPtr(1), IntPtr.Zero, 2, 100, out result);
                handle = result != IntPtr.Zero ? result : Native.GetClassLongPtr(app.Windows[0], -14);
            }
            try
            {
                using (Icon icon = handle != IntPtr.Zero ? Icon.FromHandle(handle) : (Icon)SystemIcons.Application.Clone())
                {
                    image = icon.ToBitmap();
                }
            }
            catch (ArgumentException) { image = SystemIcons.Application.ToBitmap(); }
            if (owned) { Native.DestroyIcon(handle); }
            icons[app.Key] = image;
            return image;
        }

        // ---- drawing ---------------------------------------------------------
        private static GraphicsPath Rounded(RectangleF r, float radius)
        {
            float d = radius * 2;
            GraphicsPath path = new GraphicsPath();
            path.AddArc(r.X, r.Y, d, d, 180, 90);
            path.AddArc(r.Right - d, r.Y, d, d, 270, 90);
            path.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
            path.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
            path.CloseFigure();
            return path;
        }

        // Dock bubble templates (Settings > Dock design): 0 "Z Neon"
        // (the brand), 1 "Glass", 2 "Aero", 3 "Minimal", plus the
        // lumbak design looks ported as paint (MIT, NOTICE.md):
        // 4 "Windows 11" (its midnight glass), 5 "Windows 10"
        // (black), 6 "Windows 7" (Aero frosted), 7 "Windows 8.1"
        // (clear purple), 8 "Liquid Glass", 9 "Dock" (lumbak's
        // own default: clear white glass pill), 10 "Bar",
        // 11 "Islands" (frosted), 12 "White" (milky light pill;
        // its text flips dark). Fresh installs default to 9.
        // Paints follow lumbak's README previews (styles.jpg /
        // templates.jpg): full-pill radii for the floating glass
        // templates, a soft rim glow under their edge, gradient
        // fills lit from the top.
        // Paint only; geometry, layout file and hit areas are
        // identical for every template.
        private Brush DockFillBrush(RectangleF body)
        {
            if (dockTemplate == 1) { return new LinearGradientBrush(body, Color.FromArgb(150, 58, 62, 78), Color.FromArgb(175, 24, 26, 36), LinearGradientMode.Vertical); }
            if (dockTemplate == 2) { return new LinearGradientBrush(body, Color.FromArgb(205, 96, 150, 205), Color.FromArgb(215, 38, 78, 130), LinearGradientMode.Vertical); }
            if (dockTemplate == 3) { return new LinearGradientBrush(body, Color.FromArgb(150, 34, 40, 58), Color.FromArgb(168, 18, 22, 34), LinearGradientMode.Vertical); }
            if (dockTemplate == 4) { return new LinearGradientBrush(body, Color.FromArgb(bgAlpha, 46, 60, 96), Color.FromArgb(bgAlpha, 8, 13, 31), LinearGradientMode.Vertical); }
            if (dockTemplate == 5) { return new SolidBrush(Color.FromArgb(bgAlpha, 10, 10, 10)); }
            if (dockTemplate == 6) { return new LinearGradientBrush(body, Color.FromArgb(185, 130, 170, 205), Color.FromArgb(200, 66, 104, 150), LinearGradientMode.Vertical); }
            if (dockTemplate == 7) { return new SolidBrush(Color.FromArgb(235, 70, 23, 180)); }
            if (dockTemplate == 8) { return new LinearGradientBrush(body, Color.FromArgb(56, 210, 225, 245), Color.FromArgb(38, 160, 190, 225), LinearGradientMode.Vertical); }
            if (dockTemplate == 9) { return new LinearGradientBrush(body, Color.FromArgb(56, 255, 255, 255), Color.FromArgb(30, 255, 255, 255), LinearGradientMode.Vertical); }
            if (dockTemplate == 10) { return new LinearGradientBrush(body, Color.FromArgb(96, 240, 244, 252), Color.FromArgb(52, 205, 215, 235), LinearGradientMode.Vertical); }
            if (dockTemplate == 11) { return new LinearGradientBrush(body, Color.FromArgb(76, 217, 224, 242), Color.FromArgb(58, 185, 195, 220), LinearGradientMode.Vertical); }
            if (dockTemplate == 12) { return new LinearGradientBrush(body, Color.FromArgb(190, 248, 248, 251), Color.FromArgb(168, 228, 231, 240), LinearGradientMode.Vertical); }
            return new SolidBrush(Color.FromArgb(bgAlpha, 22, 10, 58));
        }

        private Pen DockEdgePen()
        {
            if (dockTemplate == 1) { return new Pen(Color.FromArgb(110, 255, 255, 255), 1.2f * scale); }
            if (dockTemplate == 2) { return new Pen(Color.FromArgb(140, 190, 220, 255), 1.2f * scale); }
            if (dockTemplate == 4) { return new Pen(Color.FromArgb(70, 255, 255, 255), 1f * scale); }
            if (dockTemplate == 5) { return new Pen(Color.FromArgb(45, 255, 255, 255), 1f * scale); }
            if (dockTemplate == 6) { return new Pen(Color.FromArgb(190, 220, 240, 255), 1.2f * scale); }
            if (dockTemplate == 7) { return new Pen(Color.FromArgb(40, 255, 255, 255), 1f * scale); }
            if (dockTemplate == 8) { return new Pen(Color.FromArgb(200, 255, 255, 255), 1.5f * scale); }
            if (dockTemplate == 3) { return new Pen(Color.FromArgb(80, 255, 255, 255), 1.1f * scale); }
            if (dockTemplate == 9) { return new Pen(Color.FromArgb(110, 255, 255, 255), 1.2f * scale); }
            if (dockTemplate == 10) { return new Pen(Color.FromArgb(70, 255, 255, 255), 1f * scale); }
            if (dockTemplate == 11) { return new Pen(Color.FromArgb(130, 255, 255, 255), 1.5f * scale); }
            if (dockTemplate == 12) { return new Pen(Color.FromArgb(115, 140, 146, 162), 1.2f * scale); }
            return new Pen(Color.FromArgb(35, 255, 255, 255), 1f * scale);
        }

        private void DrawBubble(Graphics g, RectangleF body)
        {
            // Floating glass templates are true pills (radius = half
            // the bubble height), as in lumbak's previews.
            int corner = dockTemplate == 3 || dockTemplate == 8 || dockTemplate == 9 || dockTemplate == 11 || dockTemplate == 12
                ? (int)(body.Height / 2)
                : dockTemplate == 7 ? 0 : dockTemplate == 5 ? S(2) : dockTemplate == 10 ? S(4) : dockTemplate == 4 ? S(8) : dockTemplate == 2 ? S(10) : dockTemplate == 6 ? S(12) : dockTemplate == 1 ? S(22) : S(20);
            using (GraphicsPath path = Rounded(body, corner))
            {
                // Glass rim glow (the bright pill edge in lumbak's
                // previews): a wide soft stroke under the fill whose
                // outer half shows as a halo around the bubble.
                if (dockTemplate == 8 || dockTemplate == 9 || dockTemplate == 11)
                {
                    using (Pen glow = new Pen(Color.FromArgb(dockTemplate == 8 ? 46 : 30, 255, 255, 255), 3.5f * scale)) { g.DrawPath(glow, path); }
                }
                using (Brush fill = DockFillBrush(body)) { g.FillPath(fill, path); }
                if (dockTemplate == 1 || dockTemplate == 2 || dockTemplate == 3 || dockTemplate == 4 || dockTemplate == 5 || dockTemplate == 6 || dockTemplate == 8 || dockTemplate == 9 || dockTemplate == 11)
                {
                    int ga = dockTemplate == 6 ? 110 : dockTemplate == 8 ? 70 : dockTemplate == 2 ? 64 : dockTemplate == 11 ? 44 : dockTemplate == 9 ? 36 : dockTemplate == 4 ? 30 : dockTemplate == 3 ? 20 : dockTemplate == 5 ? 14 : 28;
                    using (GraphicsPath clip = (GraphicsPath)path.Clone())
                    {
                        g.SetClip(clip);
                        try
                        {
                            using (LinearGradientBrush gloss = new LinearGradientBrush(new RectangleF(body.X, body.Y, body.Width, body.Height / 2), Color.FromArgb(ga, 255, 255, 255), Color.FromArgb(0, 255, 255, 255), LinearGradientMode.Vertical))
                            { g.FillRectangle(gloss, body.X, body.Y, body.Width, body.Height / 2); }
                        }
                        finally { g.ResetClip(); }
                    }
                }
                if (dockTemplate == 0)
                {
                    using (LinearGradientBrush neon = new LinearGradientBrush(body, Color.FromArgb(0, 183, 255), Color.FromArgb(160, 80, 255), 0f))
                    using (Pen edge = new Pen(neon, 1.6f * scale)) { g.DrawPath(edge, path); }
                }
                else
                {
                    using (Pen edge = DockEdgePen()) { g.DrawPath(edge, path); }
                }
            }
        }

        private void Draw()
        {
            int icon = S(40), gap = S(12), pad = S(12), height = S(62), lift = S(14), clockWidth = showClock ? S(78) : 0;
            int padIn = pad, pillGap = S(10), grpGap = S(10);   // every bubble: same inset both sides, same gap between bubbles/groups
            float magUnit = animateZoom ? maxScale - 1f : 0f;
            if (magUnit > 0f)
            {
                int growMax = (int)Math.Round(icon * magUnit);
                lift = Math.Max(lift, growMax - S(9) + S(4));
            }
            magActiveGrow = 0;   // animated with the zoom amount below (lumbak magnify rise)
            // Reserved bubble room around the tile row while magnifying
            // (lumbak magnify::reach, per unit of magnification): the
            // dock is sized for the fully magnified row up front, so it
            // never resizes while the pointer moves along the icons.
            float[] tileCentersRel = new float[apps.Count + 1];
            {
                float cxRel = 0f;
                for (int i = 0; i <= apps.Count; i++)
                {
                    tileCentersRel[i] = cxRel + icon / 2f;
                    cxRel += icon + gap;
                    if (i == 0) { cxRel += S(14); }
                }
            }
            int reachL = 0, reachR = 0;
            if (magUnit > 0f)
            {
                float rl, rr;
                MagnifyReach(tileCentersRel, icon + gap, out rl, out rr);
                reachL = (int)Math.Round(rl * magUnit);
                reachR = (int)Math.Round(rr * magUnit);
            }
            if (reachR < reachL) { reachR = reachL; } else { reachL = reachR; }   // symmetric rest padding
            magReachL = reachL;
            magReachR = reachR;
            // All tray icons show at once in one small row (no overflow
            // arrow, no custom menus); network and volume are separate
            // press targets that reach Windows' own flyouts/menus.
            int small = S(24), smallGap = S(8), statusWidth = showStatus ? S(76) + (HasBatteryGlyph() ? S(66) : 0) : 0;
            List<TrayIcon> trayIcons = host != null && showTray ? host.Visible() : new List<TrayIcon>();
            int trayArea = trayIcons.Count * (small + smallGap);
            Rectangle screen = Screen.PrimaryScreen.Bounds;
            int widgetSysW = showWidgetSys ? MeasureTextWidth(SysLoadText(), "CPU \u00B7 RAM") : 0, widgetNetW = showWidgetNet ? MeasureTextWidth(NetSpeedText(), "DOWN \u00B7 UP") : 0;
            int widgetBatW = showWidgetBat && HasBatteryGlyph() ? MeasureTextWidth(BatteryText(), "BATTERY") : 0;
            int widgetWxW = showWidgetWx && WeatherText() != null ? MeasureTextWidth(WeatherText(), "WEATHER") : 0;
            if (showClock)
            {
                // Width from the actual strings: clock text never
                // spills past the bubble edge.
                using (Bitmap probe = new Bitmap(1, 1))
                using (Graphics pg = Graphics.FromImage(probe))
                using (Font tf = new Font("Segoe UI Semibold", 11f * scale))
                using (Font df = new Font("Segoe UI", 8f * scale))
                {
                    float need = Math.Max(pg.MeasureString(DateTime.Now.ToShortTimeString(), tf).Width, pg.MeasureString(DateTime.Now.ToShortDateString(), df).Width);
                    int measured = (int)Math.Ceiling(need) + S(8);
                    if (measured > clockWidth) { clockWidth = measured; }
                }
            }
            int widgetMediaW = showWidgetMedia && MediaMeter.Active ? S(172) : 0;
            // Fit the screen: on narrow displays drop widgets from the
            // right (weather, battery, network, system) rather than
            // pushing the dock's left edge (the Z logo) off-screen.
            int wc = 0, sysContentW = 0, sepWidgets = 0, mainContentRight = 0, firstWidgetX = 0;
            while (true)
            {
                int sysPresent = (widgetSysW > 0 ? 1 : 0) + (widgetNetW > 0 ? 1 : 0) + (widgetBatW > 0 ? 1 : 0);
                wc = sysPresent + (widgetMediaW > 0 ? 1 : 0) + (widgetWxW > 0 ? 1 : 0);
                int gCount = (widgetMediaW > 0 ? 1 : 0) + (sysPresent > 0 ? 1 : 0) + (widgetWxW > 0 ? 1 : 0);
                sysContentW = widgetSysW + widgetNetW + widgetBatW + (sysPresent > 1 ? S(10) * (sysPresent - 1) : 0);
                int widgetsSpan = widgetMediaW + widgetSysW + widgetNetW + widgetBatW + widgetWxW
                    + (sysPresent > 1 ? S(10) * (sysPresent - 1) : 0)
                    + (2 * padIn + pillGap) * Math.Max(0, gCount - 1);
                // Mirrors the slot progression below exactly: every
                // main-bubble group ends with one grpGap trailing,
                // stripped at the end so the right inset equals the
                // left (padIn + symmetric magnification reserve).
                int tilesSpan = (apps.Count + 1) * (icon + gap) + S(14) - gap + grpGap;
                int traySpan = trayIcons.Count > 0 ? trayArea + grpGap - smallGap : 0;
                int mainSpan = tilesSpan + traySpan + (showStatus ? statusWidth + grpGap : 0) + (showClock ? clockWidth + grpGap : 0);
                mainContentRight = S(10) + pad + reachL + mainSpan - grpGap;
                sepWidgets = wc > 0 ? 2 * padIn + pillGap : 0;
                firstWidgetX = mainContentRight + sepWidgets;
                int rightEdge = mainContentRight + (wc > 0 ? sepWidgets + widgetsSpan + padIn + reachR : padIn + reachR);
                dockWidth = rightEdge - S(10);
                if (dockWidth + S(20) <= screen.Width) { break; }
                if (widgetWxW > 0) { widgetWxW = 0; continue; }
                if (widgetBatW > 0) { widgetBatW = 0; continue; }
                if (widgetNetW > 0) { widgetNetW = 0; continue; }
                if (widgetSysW > 0) { widgetSysW = 0; continue; }
                if (widgetMediaW > 0) { widgetMediaW = 0; continue; }
                break;
            }
            int width = dockWidth + S(20), fullHeight = height + lift;
            int left = screen.Left + (screen.Width - width) / 2, windowTop = screen.Bottom - fullHeight - S(6);
            // Magnifier state for this frame: per-tile scale and slide
            // offset (screen px), from the pointer position the
            // stepping timer last saw. At rest everything is 1/0 and
            // the layout below stays the rest layout the tests read.
            float magAmount = (dragMoved || extDragKey != null) ? 0f : MagnifyAmount(magT);   // at rest while dragging
            magActiveGrow = (int)Math.Round(icon * magUnit * magAmount);   // rise grows with the zoom (lumbak grow)
            float[] magScales = new float[apps.Count + 1];
            int[] magOffsets = new int[apps.Count + 1];
            for (int i = 0; i < magScales.Length; i++) { magScales[i] = 1f; }
            magShiftAfter = 0;
            magRowLeft = left + S(10) + pad + reachL;
            magRowRight = magRowLeft + (int)tileCentersRel[tileCentersRel.Length - 1] + icon / 2;
            if (magUnit > 0f && magT > 0f && magLastX >= 0)
            {
                float pitch = icon + gap;
                float[] growth = new float[apps.Count + 1];
                float beforePtr = 0f;
                for (int i = 0; i <= apps.Count; i++)
                {
                    float center = magRowLeft + tileCentersRel[i];
                    float s = 1f + magUnit * magAmount * MagnifyFalloff(magLastX - center, pitch);
                    magScales[i] = s;
                    growth[i] = pitch * (s - 1f);
                    float frac = (magLastX - (center - pitch / 2f)) / pitch;
                    if (frac < 0f) { frac = 0f; }
                    if (frac > 1f) { frac = 1f; }
                    beforePtr += growth[i] * frac;
                }
                float acc = 0f;
                for (int i = 0; i <= apps.Count; i++)
                {
                    magOffsets[i] = (int)Math.Round(acc + growth[i] / 2f - beforePtr);
                    acc += growth[i];
                }
                int lastTile = apps.Count;
                magShiftAfter = magOffsets[lastTile] + (int)Math.Round(icon * (magScales[lastTile] - 1f) / 2f);
            }
            lastMagOffsets = magOffsets;
            lastMagScales = magScales;

            using (Bitmap canvas = new Bitmap(width, fullHeight, PixelFormat.Format32bppArgb))
            {
                using (Graphics g = Graphics.FromImage(canvas))
                {
                    g.SmoothingMode = SmoothingMode.AntiAlias;
                    g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                    g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
                    // Widgets sit in their own pill beside the main one
                    // (the hero preview's separate bubbles), same glass
                    // paint, small gap between. Slot math is unchanged;
                    // only the background splits in two.
                    // Separate glass pills per widget category
                    // (media / system / weather), like the reference
                    // strips: each group gets its own bubble with a
                    // gap from its neighbours. Slot math (and thus
                    // every hit area) is unchanged; only the
                    // background painting splits.
                    int mediaGroupW = widgetMediaW;
                    int sysGroupW = sysContentW;
                    int wxGroupW = widgetWxW;
                    int groupCount = (mediaGroupW > 0 ? 1 : 0) + (sysGroupW > 0 ? 1 : 0) + (wxGroupW > 0 ? 1 : 0);
                    // The main bubble grows into its reserved reach as
                    // the zoom comes in (lumbak grow = reach * amount)
                    // instead of carrying the empty reach padding at rest.
                    int bubbleLeft = S(10) + reachL - (int)Math.Round(reachL * magAmount);
                    if (groupCount > 0)
                    {
                        // Every bubble: content inset padIn on both
                        // sides, pillGap between bubbles -- the same
                        // particular gap at every start and end.
                        int mainBubbleRight = mainContentRight + magShiftAfter + padIn;   // bubbles follow the magnified slots
                        DrawBubble(g, new RectangleF(bubbleLeft, lift, mainBubbleRight - bubbleLeft, height - S(2)));
                        int gx = firstWidgetX + magShiftAfter;
                        if (mediaGroupW > 0) { DrawBubble(g, new RectangleF(gx - padIn, lift, mediaGroupW + 2 * padIn, height - S(2))); gx += mediaGroupW + 2 * padIn + pillGap; }
                        if (sysGroupW > 0) { DrawBubble(g, new RectangleF(gx - padIn, lift, sysGroupW + 2 * padIn, height - S(2))); gx += sysGroupW + 2 * padIn + pillGap; }
                        if (wxGroupW > 0) { DrawBubble(g, new RectangleF(gx - padIn, lift, wxGroupW + 2 * padIn, height - S(2))); }
                    }
                    else
                    {
                        DrawBubble(g, new RectangleF(bubbleLeft, lift, S(10) + dockWidth - bubbleLeft, height - S(2)));
                    }

                    Item[] prevSlots = (dragMoved || extDragKey != null) ? slots.ToArray() : null;
                    slots.Clear();
                    int x = S(10) + pad + reachL, top = lift + S(9);
                    if (prevSlots != null && dragFolderKey == null)
                    {
                        // Drop-position bar between the other tiles.
                        List<Rectangle> tileAreas = new List<Rectangle>();
                        foreach (Item pi in prevSlots) { if (pi.Kind == "app" && (pi.App == null || pi.App.Key != dragKey)) { tileAreas.Add(pi.Area); } }
                        if (tileAreas.Count > 0)
                        {
                            int bx;
                            if (dragTarget <= 0) { bx = tileAreas[0].X - S(6); }
                            else if (dragTarget >= tileAreas.Count) { bx = tileAreas[tileAreas.Count - 1].Right + S(6); }
                            else { bx = (tileAreas[dragTarget - 1].Right + tileAreas[dragTarget].X) / 2; }
                            using (Pen bar = new Pen(Color.FromArgb(0, 200, 255), Math.Max(2f, 2.5f * scale))) { g.DrawLine(bar, bx, top + S(2), bx, top + icon - S(2)); }
                        }
                    }
                    for (int i = 0; i <= apps.Count; i++)
                    {
                        Item item = AddSlot(i == 0 ? "z" : "app", new Rectangle(x, top, icon, icon));
                        // Magnified draw rect: scaled around the tile's
                        // bottom-centre (icons grow upward out of the bar)
                        // and slid by the magnifier offset, so the icon
                        // under the pointer stays put. At rest this is
                        // exactly the old draw rect; slot/hit areas and
                        // the layout file never move.
                        Rectangle draw = i == 0 ? Rectangle.Inflate(item.Area, S(4), S(4)) : Rectangle.Inflate(item.Area, -S(2), -S(2));
                        float tileScale = i < magScales.Length ? magScales[i] : 1f;
                        int tileOffset = i < magOffsets.Length ? magOffsets[i] : 0;
                        if (tileScale > 1f)
                        {
                            int nw = (int)Math.Round(draw.Width * tileScale);
                            int nh = (int)Math.Round(draw.Height * tileScale);
                            draw = new Rectangle(draw.X + (draw.Width - nw) / 2 + tileOffset, draw.Bottom - nh, nw, nh);
                        }
                        else if (tileOffset != 0) { draw.Offset(tileOffset, 0); }
                        item.DrawArea = draw;
                        if (dragMoved && i > 0 && apps[i - 1].Key == dragKey)
                        {
                            // The dragged tile follows the pointer, lifted.
                            draw = Rectangle.Inflate(draw, S(2), S(2));
                            draw.Offset(dragCurX - dragStartX, -S(5));
                        }
                        if (dockTemplate == 6)
                        {
                            // Windows 7 template (templates.jpg): every tile
                            // sits in a glossy Aero button.
                            Rectangle btn = Rectangle.Inflate(draw, S(5), S(5));
                            using (GraphicsPath bp = Rounded(btn, S(8)))
                            {
                                using (LinearGradientBrush bb = new LinearGradientBrush(btn, Color.FromArgb(130, 255, 255, 255), Color.FromArgb(36, 70, 120, 170), LinearGradientMode.Vertical)) { g.FillPath(bb, bp); }
                                using (Pen be = new Pen(Color.FromArgb(150, 225, 243, 255), scale)) { g.DrawPath(be, bp); }
                            }
                        }
                        if (i == 0)
                        {
                            if (logo != null) { g.DrawImage(logo, draw); }
                        }
                        else
                        {
                            App app = apps[i - 1];
                            item.App = app;
                            g.DrawImage(IconFor(app), draw);
                            if (dragMoved && dragFolderKey != null && app.Key == dragFolderKey)
                            {
                                Rectangle ring = Rectangle.Inflate(draw, S(4), S(4));
                                using (Pen pen = new Pen(Color.FromArgb(0, 200, 255), Math.Max(2f, 2.5f * scale)))
                                using (GraphicsPath rp = Rounded(ring, S(10)))
                                {
                                    g.DrawPath(pen, rp);
                                }
                            }
                            if (app.Windows.Count > 0)
                            {
                                // Floating glass templates (previews): a dot
                                // per running app, stretched to a pill under
                                // the active one. Others keep the dash. An
                                // app open only minimized gets an extra hollow
                                // dot under it, like stock Windows shows.
                                int mark = app.Active ? S(18) : S(5);
                                bool pillDot = dockTemplate == 3 || dockTemplate == 8 || dockTemplate == 9 || dockTemplate == 11 || dockTemplate == 12;
                                Color dotColor = app.Active
                                    ? (dockTemplate == 12 ? Color.FromArgb(0, 120, 200) : Color.FromArgb(0, 200, 255))
                                    : (dockTemplate == 12 ? Color.FromArgb(120, 124, 135) : Color.FromArgb(200, 185, 255));
                                using (SolidBrush dot = new SolidBrush(dotColor))
                                {
                                    if (pillDot) { g.FillEllipse(dot, draw.X + (draw.Width - mark) / 2, top + icon + S(1), mark, S(4)); }
                                    else { g.FillRectangle(dot, draw.X + (draw.Width - mark) / 2, top + icon + S(1), mark, S(3)); }
                                }
                                bool allMin = true;
                                foreach (IntPtr hw in app.Windows) { if (!Native.IsIconic(hw)) { allMin = false; break; } }
                                if (allMin)
                                {
                                    using (Pen hollow = new Pen(dotColor, Math.Max(1f, scale)))
                                    {
                                        g.DrawEllipse(hollow, draw.X + (draw.Width - S(4)) / 2, top + icon + (pillDot ? S(6) : S(5)), S(4), S(4));
                                    }
                                }
                            }
                        }
                        x += icon + gap;
                        if (i == 0)
                        {
                            int sepX = x + (magOffsets.Length > 0 ? magOffsets[0] : 0);
                            using (Pen line = new Pen(dockTemplate == 12 ? Color.FromArgb(120, 120, 128, 140) : Color.FromArgb(90, 150, 130, 255), scale)) { g.DrawLine(line, sepX, top + S(4), sepX, top + icon - S(4)); }
                            x += S(14);
                        }
                    }
                    x += magShiftAfter - gap + grpGap;   // uniform group gap after the tiles

                    // Notification-area icons of running apps, all shown
                    // at once in one small row. Their clicks and
                    // right-clicks are the apps' own, forwarded exactly
                    // like the stock tray (see host.Click) -- e.g.
                    // Discord's real Exit menu.
                    foreach (TrayIcon trayIcon in trayIcons)
                    {
                        Item item = AddSlot("tray", new Rectangle(x, top + (icon - small) / 2, small, small));
                        item.Icon = trayIcon;
                        g.DrawImage(trayIcon.Image, item.Area);
                        x += small + smallGap;
                    }
                    if (trayIcons.Count > 0) { x += grpGap - smallGap; }

                    // Network and volume are separate press targets: the
                    // globe reaches Windows' network flyout, the speaker
                    // its volume flyout (see SystemTrayClick); the wheel
                    // anywhere still changes volume. Battery rides along
                    // with the speaker.
                    if (showStatus)
                    {
                        int netWidth = S(38), volWidth = S(38);
                        int batSlotW = HasBatteryGlyph() ? S(66) : 0;
                        using (StringFormat middle = new StringFormat())
                        {
                            middle.Alignment = StringAlignment.Center;
                            middle.LineAlignment = StringAlignment.Center;
                            Item net = AddSlot("net", new Rectangle(x, top, netWidth, icon));
                            float netF = StatusHoverFactor(x + netWidth / 2, left, magUnit, magAmount, icon + gap);
                            using (Font glyphs = new Font("Segoe MDL2 Assets", 19f * scale * netF))
                            {
                                RectangleF na = net.Area;
                                na.Y -= (netF - 1f) * S(12);
                                na.Height += (netF - 1f) * S(12);
                                g.DrawString(NetGlyph(), glyphs, dockTemplate == 12 ? (Brush)DarkInk : Brushes.Gainsboro, na, middle);
                            }
                            x += netWidth;
                            Item vol = AddSlot("vol", new Rectangle(x, top, volWidth, icon));
                            float volF = StatusHoverFactor(x + volWidth / 2, left, magUnit, magAmount, icon + gap);
                            using (Font glyphs = new Font("Segoe MDL2 Assets", 19f * scale * volF))
                            {
                                RectangleF va = vol.Area;
                                va.Y -= (volF - 1f) * S(12);
                                va.Height += (volF - 1f) * S(12);
                                g.DrawString(VolGlyphs(), glyphs, dockTemplate == 12 ? (Brush)DarkInk : Brushes.Gainsboro, va, middle);
                            }
                            x += volWidth;
                            if (batSlotW > 0)
                            {
                                AddSlot("batst", new Rectangle(x, top, batSlotW, icon));
                                DrawBatteryStatus(g, x, top, batSlotW, icon);
                                x += batSlotW;
                            }
                            x += grpGap;
                        }
                    }
                    if (showClock)
                    {
                        AddSlot("clock", new Rectangle(x, top, clockWidth, icon));
                        using (Font time = new Font("Segoe UI Semibold", 11f * scale))
                        using (Font date = new Font("Segoe UI", 8f * scale))
                        using (StringFormat center = new StringFormat())
                        {
                            center.Alignment = StringAlignment.Center;
                            string timeText = DateTime.Now.ToShortTimeString();
                            g.DrawString(timeText, time, dockTemplate == 12 ? (Brush)DarkInk : Brushes.White, new RectangleF(x, top, clockWidth, S(22)), center);
                            g.DrawString(DateTime.Now.ToShortDateString(), date, dockTemplate == 12 ? (Brush)DarkDim : Brushes.Silver, new RectangleF(x, top + S(22), clockWidth, S(18)), center);
                            if (notifications != null && notifications.Unread > 0)
                            {
                                using (SolidBrush dot = new SolidBrush(Color.FromArgb(0, 200, 255)))
                                {
                                    // Dot rides right after the time text, not the clock's far edge.
                                    float tw = g.MeasureString(timeText, time).Width;
                                    float dotX = x + Math.Max(0f, (clockWidth - tw) / 2f) + tw + S(3);
                                    g.FillEllipse(dot, Math.Min(dotX, x + clockWidth - S(7)), top + S(3), S(7), S(7));
                                }
                            }
                        }
                        x += clockWidth + grpGap;
                    }

                    // Widgets in the dock row (the live-info strip the
                    // lumbak dock popularized): system load, network
                    // throughput, battery and weather -- each its own
                    // press target opening its own surface.
                    int grpSep = 2 * padIn + pillGap;   // content-to-content across a bubble boundary
                    // Widget slots must start where the bubble pass
                    // put the first widget bubble (fit-loop position
                    // plus magnification shift), not where the main
                    // progression happens to end: the two origins
                    // differed by 2*padIn+pillGap-grpGap, shifting every
                    // widget text left inside its pill (the weather
                    // value spilled over the pill rim in screenshots).
                    if (wc > 0) { x = firstWidgetX + magShiftAfter; }
                    if (widgetMediaW > 0) { DrawMediaWidget(g, x, top, widgetMediaW, 1f); x += widgetMediaW + grpSep; }
                    if (widgetSysW > 0) { DrawWidget(g, "wsys", x, top, widgetSysW, "CPU \u00B7 RAM", SysLoadText(), 1f); x += widgetSysW + (widgetNetW > 0 || widgetBatW > 0 ? S(10) : grpSep); }
                    if (widgetNetW > 0) { DrawWidget(g, "wnet", x, top, widgetNetW, "DOWN \u00B7 UP", NetSpeedText(), 1f); x += widgetNetW + (widgetBatW > 0 ? S(10) : grpSep); }
                    if (widgetBatW > 0) { DrawWidget(g, "wbat", x, top, widgetBatW, "BATTERY", BatteryText(), 1f); x += widgetBatW + grpSep; }
                    if (widgetWxW > 0) { DrawWidget(g, "wwx", x, top, widgetWxW, "WEATHER", WeatherText(), 1f); x += widgetWxW + pillGap; }
                    if (extDragKey != null && extDragApp != null)
                    {
                        int target = DragTargetIndex(extDragPoint.X);
                        int seen = 0, barX = -1, lastRight = -1;
                        foreach (Item it in slots)
                        {
                            if (it.Kind != "app" || it.App == null) { continue; }
                            if (seen == target) { barX = it.Area.X - S(6); }
                            lastRight = it.Area.X + it.Area.Width;
                            seen++;
                        }
                        if (barX < 0 && lastRight >= 0) { barX = lastRight + S(6); }
                        if (barX >= 0 && extDragPoint.X >= 0 && extDragPoint.X < Width)
                        {
                            using (SolidBrush bar = new SolidBrush(Color.FromArgb(0, 200, 255))) { g.FillRectangle(bar, barX, lift + S(8), Math.Max(2, S(3)), height - S(18)); }
                        }
                        try { g.DrawImage(IconFor(extDragApp), new Rectangle(extDragPoint.X - icon / 2, extDragPoint.Y - icon / 2, icon, icon)); } catch (Exception) { }
                    }
                    rowEndX = left + x;   // screenspace row end (PointerOverRow)
                }
                // While the magnifier is active only the pixels move: skipping
                // the layout write and the topmost re-assert per frame
                // keeps the frames on schedule (they run again on the
                // final frame, when zoomAnimating goes false).
                if (!zoomAnimating && !dragMoved) { WriteLayout(left, windowTop); }
                Push(canvas, left, windowTop);
                if (!zoomAnimating) { RaiseDock(); }
            }
        }

        // Per-widget hover magnification factor (1 = rest), from the
        // same falloff the tiles use. Pointer x is screen-space, the
        // widget center canvas-space; canvasLeft bridges the two.
        // Small hover lift for the status glyphs: the app tiles'
        // magnification falloff scaled down (widgets get none).
        private float StatusHoverFactor(int centerCanvasX, int canvasLeft, float magUnit, float magAmount, float pitch)
        {
            float f = WidgetFactor(centerCanvasX, canvasLeft, magUnit, magAmount, pitch);
            float small = 1f + (f - 1f) * 0.45f;
            return small > 1.22f ? 1.22f : small;
        }

        private float WidgetFactor(int centerCanvasX, int canvasLeft, float magUnit, float magAmount, float pitch)
        {
            if (magUnit <= 0f || magAmount <= 0f || magLastX < 0 || pitch <= 0f) { return 1f; }
            float d = (magLastX - canvasLeft) - centerCanvasX;
            float f = 1f + magUnit * magAmount * MagnifyFalloff(d, pitch);
            return f > 1.45f ? 1.45f : f;
        }
        
        // Now-playing media pill: the app icon of whatever is
        // producing sound, its name, and a live peak visualizer
        // fed by the WASAPI session meter (MediaMeter).
        private void DrawMediaWidget(Graphics g, int x, int top, int w, float f)
        {
            AddSlot("wmedia", new Rectangle(x, top, w, S(40)));
            float cx = x + w * 0.5f;
            float bx = cx - w * f / 2f;
            float by = top + S(40) - S(40) * f;
            int iconSize = Math.Max(8, (int)(S(27) * f));
            Icon appIcon = MediaMeter.AppIcon;
            if (appIcon != null)
            {
                g.DrawIcon(appIcon, new Rectangle((int)(bx + S(7) * f), (int)(by + S(6) * f), iconSize, iconSize));
            }
            else
            {
                using (Font note = new Font("Segoe UI", 16f * scale * f))
                using (StringFormat mid = new StringFormat())
                {
                    mid.Alignment = StringAlignment.Center;
                    mid.LineAlignment = StringAlignment.Center;
                    g.DrawString("♪", note, dockTemplate == 12 ? (Brush)DarkInk : Brushes.White, new RectangleF(bx, by, S(38) * f, S(40) * f), mid);
                }
            }
            string name = MediaMeter.AppName ?? "Audio";
            using (Font title = new Font("Segoe UI Semibold", 10.5f * scale * f))
            using (StringFormat leftFmt = new StringFormat())
            {
                leftFmt.Alignment = StringAlignment.Near;
                leftFmt.LineAlignment = StringAlignment.Center;
                leftFmt.FormatFlags = StringFormatFlags.NoWrap;
                leftFmt.Trimming = StringTrimming.EllipsisCharacter;
                g.DrawString(name, title, dockTemplate == 12 ? (Brush)DarkInk : Brushes.White, new RectangleF(bx + S(38) * f, by, Math.Max(S(10), (int)(w * f - S(38) * f - S(58) * f)), S(40) * f), leftFmt);
            }
            // Live spectrum: 32 log bands (50 Hz..14 kHz) from the
            // lumbak loopback meter, aggregated to chunky bars.
            float[] lv = MediaMeter.Bands ?? MediaMeter.Levels;
            float zoneW = S(60) * f;
            float zoneX = bx + w * f - zoneW - S(7) * f;
            int bars = 14;
            float gapF = S(2) * f;
            float barW = Math.Max(2f, (zoneW - gapF * (bars - 1)) / bars);
            float maxH = S(30) * f;
            float baseY = by + S(40) * f - S(5) * f;
            for (int b = 0; b < bars; b++)
            {
                float v = 0f;
                if (lv != null && lv.Length > 0)
                {
                    int i0 = b * lv.Length / bars;
                    int i1 = Math.Max(i0 + 1, (b + 1) * lv.Length / bars);
                    for (int i = i0; i < i1 && i < lv.Length; i++) { if (lv[i] > v) { v = lv[i]; } }
                }
                float h = Math.Max(S(2) * f, Math.Min(maxH, v * maxH));
                using (Brush bb = new SolidBrush(dockTemplate == 12 ? Color.FromArgb(140, 40, 90, 180) : Color.FromArgb(215, 140, 210, 255)))
                {
                    g.FillRectangle(bb, zoneX + b * (barW + gapF), baseY - h, barW, h);
                }
            }
        }

        // Laptop battery status segment: outline + charge fill,
        // a lightning bolt while plugged in / charging, and the
        // percentage as text. Hidden entirely on desktops.
        private void DrawBatteryStatus(Graphics g, int x, int top, int w, int slotH)
        {
            int pct = BatteryState.Known ? BatteryState.Pct : 0;
            bool charging = BatteryState.Plugged;
            bool dark = dockTemplate == 12;
            int bw = S(26), bh = S(13);
            int bx = x + S(1), by = top + (slotH - bh) / 2;
            using (Pen pen = new Pen(dark ? (Brush)DarkInk : Brushes.White, 1.4f))
            using (GraphicsPath shell = Rounded(new RectangleF(bx, by, bw, bh), S(3)))
            {
                g.DrawPath(pen, shell);
            }
            using (SolidBrush nub = new SolidBrush(dark ? Color.FromArgb(28, 28, 34) : Color.FromArgb(235, 235, 235)))
            {
                g.FillRectangle(nub, bx + bw, by + bh / 2 - S(2), S(2), S(4));
            }
            int fillW = (int)((bw - S(4)) * pct / 100.0);
            if (fillW > 0)
            {
                using (SolidBrush fb = new SolidBrush(charging ? Color.FromArgb(90, 205, 120) : (dark ? Color.FromArgb(28, 28, 34) : Color.FromArgb(235, 235, 235))))
                {
                    g.FillRectangle(fb, bx + S(2), by + S(2), fillW, bh - S(4));
                }
            }
            if (charging)
            {
                float ccx = bx + bw / 2f, ccy = by + bh / 2f;
                float hw = S(4), hh = S(6);
                using (GraphicsPath bolt = new GraphicsPath())
                using (SolidBrush bb = new SolidBrush(Color.FromArgb(255, 196, 38)))
                {
                    bolt.AddPolygon(new PointF[]
                    {
                        new PointF(ccx + hw * 0.3f, ccy - hh),
                        new PointF(ccx - hw * 0.5f, ccy + hh * 0.1f),
                        new PointF(ccx + hw * 0.05f, ccy + hh * 0.1f),
                        new PointF(ccx - hw * 0.3f, ccy + hh),
                        new PointF(ccx + hw * 0.5f, ccy - hh * 0.1f),
                        new PointF(ccx - hw * 0.05f, ccy - hh * 0.1f),
                    });
                    g.FillPath(bb, bolt);
                }
            }
            using (Font f = new Font("Segoe UI Semibold", 9.5f * scale))
            using (StringFormat sf = new StringFormat())
            {
                sf.Alignment = StringAlignment.Near;
                sf.LineAlignment = StringAlignment.Center;
                g.DrawString(pct + "%", f, dark ? (Brush)DarkInk : Brushes.White, new RectangleF(bx + bw + S(5), top, Math.Max(4, w - bw - S(5)), slotH), sf);
            }
        }

        // Pill width from the widest drawn string (label or value),
        // so widget text always stays inside its bubble.
        private int MeasureTextWidth(string value, string label)
        {
            using (Bitmap probe = new Bitmap(1, 1))
            using (Graphics pg = Graphics.FromImage(probe))
            using (Font small = new Font("Segoe UI", 7.5f * scale))
            using (Font val = new Font("Segoe UI Semibold", 10.5f * scale))
            {
                float w = Math.Max(pg.MeasureString(label, small).Width, pg.MeasureString(value ?? "", val).Width);
                return Math.Max(S(56), (int)Math.Ceiling(w) + S(14));
            }
        }

        private void DrawWidget(Graphics g, string kind, int x, int top, int w, string label, string value, float f)
        {
            AddSlot(kind, new Rectangle(x, top, w, S(40)));
            // Hover magnification like the tiles: the contents grow
            // around the slot's bottom, anchored a little left of centre
            // so the last widget never spills past the pill's edge.
            float cx = x + w * 0.5f;
            float bx = cx - w * f / 2f;
            float by = top + S(40) - S(40) * f;
            using (StringFormat center = new StringFormat())
            {
                center.Alignment = StringAlignment.Center;
                center.Trimming = StringTrimming.EllipsisCharacter;
                center.FormatFlags = StringFormatFlags.NoWrap;
                using (Font small = new Font("Segoe UI", 7.5f * scale * f))
                {
                    g.DrawString(label, small, dockTemplate == 12 ? (Brush)DarkDim : Brushes.Silver, new RectangleF(bx, by, w * f, S(13) * f), center);
                }
                using (Font val = new Font("Segoe UI Semibold", 10.5f * scale * f))
                {
                    g.DrawString(value ?? "", val, dockTemplate == 12 ? (Brush)DarkInk : Brushes.White, new RectangleF(bx, by + S(15) * f, w * f, S(22) * f), center);
                }
            }
        }

        // ---- widget data -------------------------------------------------
        // Cached providers so painting never blocks on hardware counters
        // or the network. Weather refreshes on a background thread.

        private static PerformanceCounter cpuCounter;

        private static PerformanceCounter MakeCpuCounter()
        {
            try { PerformanceCounter c = new PerformanceCounter("Processor", "% Processor Time", "_Total"); c.NextValue(); return c; }
            catch (Exception) { return null; }
        }

        private static volatile string sysCache = "-", netCache = "0 B/s \u00B7 0 B/s", batCache = "-";
        private static volatile bool samplerStarted;

        // All sampling happens on this background thread: PerformanceCounter
        // cold-start and interface enumeration can take seconds and must
        // never block the paint/UI thread (they delayed clicks past the
        // user's -- and the tests' -- patience). Paint only reads caches.
        private static void StartSampler()
        {
            if (samplerStarted) { return; }
            samplerStarted = true;
            Thread t = new Thread(SampleLoop);
            t.IsBackground = true;
            t.Priority = ThreadPriority.Lowest;
            t.Name = "ZLagDockWidgets";
            t.Start();
        }

        private static void SampleLoop()
        {
            cpuCounter = MakeCpuCounter();
            long rx = 0, tx = 0;
            DateTime lastNet = DateTime.MinValue;
            while (true)
            {
                try { sysCache = SampleSys(); } catch (Exception) { }
                try
                {
                    string state = ComputeNetState();
                    if (state != netStateField)
                    {
                        netStateField = state;
                        try { TrayHost.LogTray("networkState=" + state); } catch (Exception) { }
                    }
                }
                catch (Exception) { }
                try
                {
                    long nrx = 0, ntx = 0;
                    foreach (System.Net.NetworkInformation.NetworkInterface ni in System.Net.NetworkInformation.NetworkInterface.GetAllNetworkInterfaces())
                    {
                        if (ni.OperationalStatus != System.Net.NetworkInformation.OperationalStatus.Up) { continue; }
                        if (ni.NetworkInterfaceType == System.Net.NetworkInformation.NetworkInterfaceType.Loopback) { continue; }
                        System.Net.NetworkInformation.IPv4InterfaceStatistics st = ni.GetIPv4Statistics();
                        nrx += st.BytesReceived;
                        ntx += st.BytesSent;
                    }
                    DateTime now = DateTime.Now;
                    if (lastNet != DateTime.MinValue && nrx >= rx && ntx >= tx)
                    {
                        double secs = Math.Max(0.2, (now - lastNet).TotalSeconds);
                        netCache = FmtRate((nrx - rx) / secs) + " \u00B7 " + FmtRate((ntx - tx) / secs);
                    }
                    rx = nrx; tx = ntx; lastNet = now;
                }
                catch (Exception) { }
                try { batCache = SampleBattery(); } catch (Exception) { }
                Thread.Sleep(2000);
            }
        }

        private static string SysLoadText()
        {
            StartSampler();
            return sysCache;
        }

        private static string SampleSys()
        {
            string cpu = "-", ram = "-";
            try { if (cpuCounter != null) { cpu = ((int)Math.Round(cpuCounter.NextValue())) + "%"; } } catch (Exception) { }
            try
            {
                Native.MemoryStatus ms = new Native.MemoryStatus();
                ms.Length = (uint)Marshal.SizeOf(typeof(Native.MemoryStatus));
                if (Native.GlobalMemoryStatusEx(ref ms)) { ram = ms.MemoryLoad + "%"; }
            }
            catch (Exception) { }
            return cpu + " \u00B7 " + ram;
        }

        private static string FmtRate(double bytesPerSec)
        {
            if (bytesPerSec >= 1048576) { return (bytesPerSec / 1048576).ToString("0.0") + " MB/s"; }
            if (bytesPerSec >= 1024) { return ((int)Math.Round(bytesPerSec / 1024)) + " KB/s"; }
            return ((long)bytesPerSec) + " B/s";
        }

        private static string NetSpeedText()
        {
            StartSampler();
            return netCache;
        }

        private static string BatteryText()
        {
            BatteryState.EnsureStarted();
            return BatteryState.Text();
        }

        private static string SampleBattery()
        {
            return BatteryState.Text();
        }

        private static volatile string weatherCache;
        private static volatile string weatherPlace;   // detected/confirmed place name
        private static volatile string weatherFull;
        private static volatile bool weatherStarted;

        // First "value":"..." string after marker inside a JSON slice
        // (wttr.in's nearest_area block), or null. IndexOf-only: no regex
        // surprises on the few hundred chars we slice out.
        private static string JsonSliceValue(string slice, string marker)
        {
            int m = slice.IndexOf(marker);
            if (m < 0) { return null; }
            int v = slice.IndexOf("\"value\"", m);
            if (v < 0) { return null; }
            int q1 = slice.IndexOf('"', v + 7);
            if (q1 < 0) { return null; }
            int q2 = slice.IndexOf('"', q1 + 1);
            if (q2 < 0) { return null; }
            return slice.Substring(q1 + 1, q2 - q1 - 1);
        }
        
        // The place name the weather widget shows: the searched-and-
        // confirmed name while a location is set, the name typed as the
        // location itself, or (blank location = automatic) wherever
        // wttr.in detected this machine to be.
        private static string ShortPlace(string p)
        {
            if (p == null) { return null; }
            p = p.Trim();
            if (p.Length > 20)
            {
                int comma = p.IndexOf(',');
                if (comma > 2) { p = p.Substring(0, comma).Trim(); }
            }
            p = p.TrimEnd(',', ' ');
            if (p.Length > 24) { p = p.Substring(0, 24).TrimEnd(',', ' '); }
            return p;
        }

        private static string WeatherPlaceDisplay()
        {
            string loc = Settings.GetText("weatherloc", "");
            if (loc.Length == 0) { return ShortPlace(weatherPlace); }
            string confirmed = Settings.GetText("weatherplace", "");
            if (confirmed.Length > 0) { return ShortPlace(confirmed); }
            return IsCoordText(loc) ? null : ShortPlace(loc);
        }
        
        private static bool IsCoordText(string s)
        {
            bool comma = false, digit = false;
            foreach (char c in s)
            {
                if (c == ',') { comma = true; }
                else if (char.IsDigit(c)) { digit = true; }
                else if (c != '.' && c != '-' && c != ' ' && c != '+') { return false; }
            }
            return comma && digit;
        }
        
        private static string WeatherTipText()
        {
            string place = WeatherPlaceDisplay();
            return place != null ? "Weather in " + place + " \u00B7 click for the forecast"
                                 : "Weather \u00B7 click for the forecast";
        }
        
        private static string WeatherText()
        {
            StartWeather();
            if (weatherCache == null) { return null; }
            string place = WeatherPlaceDisplay();
            if (place == null) { return weatherCache; }
            int deg = weatherCache.IndexOf('\u00B0');
            string temp = deg >= 0 ? weatherCache.Substring(0, deg + 1) : weatherCache;
            if (place.Length > 22) { place = place.Substring(0, 22); }
            return temp + " " + place;
        }

        private static string WeatherDetail()
        {
            return weatherFull;
        }

        private static void StartWeather()
        {
            if (weatherStarted) { return; }
            weatherStarted = true;
            Thread t = new Thread(delegate()
            {
                while (true)
                {
                    try { FetchWeather(); } catch (Exception) { }
                    Thread.Sleep(20 * 60 * 1000);
                }
            });
            t.IsBackground = true;
            t.Name = "ZLagDockWeather";
            t.Start();
        }

        private static void FetchWeather()
        {
            try { System.Net.ServicePointManager.SecurityProtocol = System.Net.SecurityProtocolType.Tls12; } catch (Exception) { }
            // Weather location: blank keeps wttr.in's automatic
            // position; otherwise the configured place (city name
            // or "latitude,longitude", Settings > Widgets).
            string wloc = Settings.GetText("weatherloc", "");
            string wurl = wloc.Length > 0 ? "https://wttr.in/" + Uri.EscapeDataString(wloc) + "?format=j1" : "https://wttr.in/?format=j1";
            System.Net.HttpWebRequest req = (System.Net.HttpWebRequest)System.Net.WebRequest.Create(wurl);
            req.Timeout = 8000;
            req.UserAgent = "ZLagDock";
            using (System.Net.HttpWebResponse resp = (System.Net.HttpWebResponse)req.GetResponse())
            using (StreamReader sr = new StreamReader(resp.GetResponseStream()))
            {
                string json = sr.ReadToEnd();
                System.Text.RegularExpressions.Match mt = System.Text.RegularExpressions.Regex.Match(json, "\"temp_C\"\\s*:\\s*\"(-?\\d+)\"");
                System.Text.RegularExpressions.Match md = System.Text.RegularExpressions.Regex.Match(json, "\"weatherDesc\"\\s*:\\s*\\[\\s*\\{\\s*\"value\"\\s*:\\s*\"([^\"]+)\"");
                if (mt.Success)
                {
                    string desc = md.Success ? md.Groups[1].Value : "";
                    if (desc.Length > 14) { desc = desc.Substring(0, 14); }
                    weatherCache = mt.Groups[1].Value + "\u00B0 " + desc;
                    weatherFull = weatherCache;
                    try
                    {
                        // Detected place (wttr.in's nearest area for the fetched
                        // location): shown in the widget so the temperature always
                        // says where it is. Settings can override with a searched,
                        // confirmed place (weatherplace).
                        int na = json.IndexOf("\"nearest_area\"");
                        if (na >= 0)
                        {
                            string slice = json.Substring(na, Math.Min(600, json.Length - na));
                            string area = JsonSliceValue(slice, "\"areaName\"");
                            string country = JsonSliceValue(slice, "\"country\"");
                            string place = area;
                            if (place != null && country != null && country.Length > 0 && country != place) { place = place + ", " + country; }
                            if (place != null) { weatherPlace = place; }
                        }
                    }
                    catch (Exception) { }
                }
            }
        }

        private Item AddSlot(string kind, Rectangle area)
        {
            Item item = new Item();
            item.Kind = kind;
            item.Area = area;
            slots.Add(item);
            return item;
        }

        // For the automated test only: written when the test has created the file.
        private void WriteLayout(int left, int top)
        {
            dockScreenLeft = left;
            dockScreenTop = top;
            if (!File.Exists(layoutFile)) { return; }
            StringBuilder lines = new StringBuilder();
            foreach (Item item in slots)
            {
                string name = item.Icon != null ? item.Icon.Tip + (item.Icon.Guid != Guid.Empty ? " guid=" + item.Icon.Guid : "")
                              : (item.App != null ? item.App.Title : "");
                lines.AppendLine(item.Kind + "|" + (left + item.Area.X + item.Area.Width / 2) + "|"
                                 + (top + item.Area.Y + item.Area.Height / 2) + "|" + name);
            }
            string text = lines.ToString();
            if (text == lastLayoutText)
            {
                // Unchanged since the last paint: skip six file writes.
                // (The intact check keeps the test contract: if the
                // file was truncated/deleted between polls, rewrite.)
                bool intact = true;
                try
                {
                    foreach (string dir in LayoutTempDirs())
                    {
                        FileInfo fi = new FileInfo(Path.Combine(dir, "zlagdock-layout.txt"));
                        if (!fi.Exists || fi.Length == 0) { intact = false; break; }
                    }
                }
                catch (Exception) { intact = false; }
                if (intact) { return; }
            }
            lastLayoutText = text;
            try { File.WriteAllText(layoutFile, text); }
            catch (IOException) { }
            foreach (string dir in LayoutTempDirs())
            {
                try { File.WriteAllText(Path.Combine(dir, "zlagdock-layout.txt"), text); }
                catch (Exception) { }
            }
        }

        // Every directory GetTempPath() could plausibly resolve to a
        // reader of the layout file (the hosted dock lives in
        // Explorer, whose environment may differ from any reader's).
        private static string[] LayoutTempDirs()
        {
            List<string> dirs = new List<string>();
            try { dirs.Add(Path.GetTempPath()); } catch (Exception) { }
            try { dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Temp")); } catch (Exception) { }
            try { dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "AppData", "Local", "Temp")); } catch (Exception) { }
            try { dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows), "Temp")); } catch (Exception) { }
            try { dirs.Add(Environment.GetFolderPath(Environment.SpecialFolder.Windows)); } catch (Exception) { }
            return dirs.ToArray();
        }

        private static bool HasBatteryGlyph()
        {
            return BatteryState.Known;
        }

        // (state sampled by the widget sampler thread)

        // Stock-like network state: ethernet when a wired link is up,
        // wifi when a wireless link is up (wired wins, like Windows),
        // otherwise no connection. Cached 2 s (paint calls per frame);
        // changes are logged for diagnosis/tests.
        private static volatile string netStateField = "none";

        private static string NetState()
        {
            StartSampler();
            return netStateField;
        }

        private static string ComputeNetState()
        {
            string state = "none";
            try
            {
                bool wifi = false, wired = false;
                foreach (System.Net.NetworkInformation.NetworkInterface ni in System.Net.NetworkInformation.NetworkInterface.GetAllNetworkInterfaces())
                {
                    if (ni.OperationalStatus != System.Net.NetworkInformation.OperationalStatus.Up) { continue; }
                    System.Net.NetworkInformation.NetworkInterfaceType t = ni.NetworkInterfaceType;
                    if (t == System.Net.NetworkInformation.NetworkInterfaceType.Loopback
                        || t == System.Net.NetworkInformation.NetworkInterfaceType.Tunnel) { continue; }
                    if (t == System.Net.NetworkInformation.NetworkInterfaceType.Wireless80211) { wifi = true; continue; }
                    if (t == System.Net.NetworkInformation.NetworkInterfaceType.Ethernet
                        || t == System.Net.NetworkInformation.NetworkInterfaceType.GigabitEthernet
                        || t == System.Net.NetworkInformation.NetworkInterfaceType.FastEthernetT
                        || t == System.Net.NetworkInformation.NetworkInterfaceType.Ethernet3Megabit) { wired = true; continue; }
                    string d = (ni.Description ?? "") + " " + (ni.Name ?? "");
                    if (d.IndexOf("wi-fi", StringComparison.OrdinalIgnoreCase) >= 0
                        || d.IndexOf("wireless", StringComparison.OrdinalIgnoreCase) >= 0
                        || d.IndexOf("wlan", StringComparison.OrdinalIgnoreCase) >= 0) { wifi = true; }
                    else { wired = true; }
                }
                state = wired ? "ethernet" : (wifi ? "wifi" : "none");
            }
            catch (Exception) { }
            return state;
        }

        private static string NetGlyph()
        {
            // Segoe MDL2, the same glyphs the stock tray draws:
            // Wifi U+E701, Ethernet U+E839, Globe U+E774.
            string state = NetState();
            if (state == "wifi") { return "\uE701"; }
            if (state == "ethernet") { return "\uE839"; }
            return "\uE774";
        }

        private static string VolGlyphs()
        {
            return "\uE767";
        }
        private static string StatusGlyphs() { return NetGlyph() + " " + VolGlyphs(); }

        private void Push(Bitmap canvas, int left, int top)
        {
            IntPtr screenDc = Native.GetDC(IntPtr.Zero);
            IntPtr memory = Native.CreateCompatibleDC(screenDc);
            IntPtr bitmap = canvas.GetHbitmap(Color.FromArgb(0));
            IntPtr old = Native.SelectObject(memory, bitmap);
            Native.Pt position = new Native.Pt(left, top), origin = new Native.Pt(0, 0);
            Native.Sz size = new Native.Sz(canvas.Width, canvas.Height);
            Native.Blend blend = new Native.Blend();
            blend.Alpha = 255;
            blend.Format = 1;
            Native.UpdateLayeredWindow(Handle, screenDc, ref position, ref size, memory, ref origin, 0, ref blend, 2);
            Native.SelectObject(memory, old);
            Native.DeleteObject(bitmap);
            Native.DeleteDC(memory);
            Native.ReleaseDC(IntPtr.Zero, screenDc);
        }

        // ---- closing ----------------------------------------------------------
        // Only uninstall (--stop) brings the Windows taskbar back.
        public void Release(bool uninstalling)
        {
            zoomTimer.Stop();
            if (previews != null) { previews.Dispose(); previews = null; }
            if (volumeFlyout != null) { try { volumeFlyout.Dispose(); } catch (Exception) { } volumeFlyout = null; }
            if (uninstalling) { RemoveTrayShowHook(); Taskbar.RestoreOnScreen(); }
            if (host != null) { host.Dispose(); host = null; }
            if (notifications != null) { notifications.Dispose(); notifications = null; }
            UseOwnStart(false);
        }

        // Hosted settings reload: this instance is being replaced by
        // a fresh Dock (which re-reads every setting). Stop its
        // timers, hide and dispose it; the caller opens the new one.
        internal void Retire()
        {
            try { edge.Stop(); } catch (Exception) { }
            try { zoomTimer.Stop(); } catch (Exception) { }
            if (previews != null) { previews.Dispose(); previews = null; }
            if (volumeFlyout != null) { try { volumeFlyout.Dispose(); } catch (Exception) { } volumeFlyout = null; }
            try { Hide(); } catch (Exception) { }
            try { tip.Dispose(); } catch (Exception) { }
            try { Dispose(); } catch (Exception) { }
        }

        protected override void OnFormClosing(FormClosingEventArgs e)
        {
            // Alt+F4 or a polite "end task" must not take the taskbar away.
            if (e.CloseReason == CloseReason.UserClosing || e.CloseReason == CloseReason.TaskManagerClosing) { e.Cancel = true; }
            else { Release(false); }   // sign-out, shutdown
            base.OnFormClosing(e);
        }

        // ---- timer -------------------------------------------------------------
        private static bool FullScreenApp()
        {
            IntPtr w = Native.GetForegroundWindow();
            if (w == IntPtr.Zero) { return false; }
            string cls = Native.ClassOf(w);
            if (cls == "Progman" || cls == "WorkerW" || cls == "Shell_TrayWnd" || cls == "Windows.UI.Core.CoreWindow") { return false; }
            Native.Rect r;
            Native.GetWindowRect(w, out r);
            // A maximized window with a title bar also covers the screen now.
            if (Native.IsZoomed(w) && (Native.GetWindowLong(w, -16) & 0xC00000) == 0xC00000) { return false; }
            Rectangle s = Screen.PrimaryScreen.Bounds;
            return r.Left <= s.Left && r.Top <= s.Top && r.Right >= s.Right && r.Bottom >= s.Bottom;
        }

        // Any app window on the main screen is maximized. (Not just
        // the front-most: a small floating window in front of a
        // maximized app must not keep the dock showing over it --
        // that read as the auto-hide feature missing entirely.)
        private static bool MaximizedApp()
        {
            bool maximized = false;
            int own = Process.GetCurrentProcess().Id;
            Native.EnumWindows(delegate(IntPtr w, IntPtr p)
            {
                uint pid;
                Native.GetWindowThreadProcessId(w, out pid);
                if (IsOwnForm(w, pid) || !BelongsOnDock(w) || Native.IsIconic(w) || !Screen.FromHandle(w).Primary) { return true; }
                if (Native.IsZoomed(w)) { maximized = true; return false; }
                return true;
            }, IntPtr.Zero);
            return maximized;
        }

        // Something of ours is open, or the dock was peeked at: the
        // pointer touched the bottom screen edge since. The latch
        // (not mere presence in the bottom band) is what makes the
        // covered states read as a real dock: reaching for it always
        // starts at the very edge, then it stays while the pointer
        // is in the band above the edge and leaves when the pointer
        // leaves the band or moves far from the dock horizontally.
        // Merely working low in a maximized window (the old 84px-wide
        // test) kept the dock up forever, so the auto-hide looked
        // missing. Rides the existing 500ms Tick + 25ms edge timer;
        // no new timers (section 6).
        private bool edgeLatch;

        private bool Wanted()
        {
            if (menuOpen || (start != null && start.Visible) || (notifications != null && notifications.PanelOpen) || (volumeFlyout != null && volumeFlyout.Visible)) { return true; }
            Rectangle screen = Screen.PrimaryScreen.Bounds;
            Point pointer = Cursor.Position;
            if (Math.Abs(pointer.X - (screen.Left + screen.Width / 2)) > dockWidth / 2 + S(60)) { edgeLatch = false; return false; }
            if (pointer.Y >= screen.Bottom - 2) { edgeLatch = true; }
            else if (pointer.Y < screen.Bottom - S(84)) { edgeLatch = false; }
            return edgeLatch;
        }

        private void SetHidden(bool value)
        {
            if (hidden == value) { return; }
            hidden = value;
            Native.ShowWindow(Handle, value ? 0 : 8);
            if (!value) { Native.SetWindowPos(Handle, new IntPtr(-1), 0, 0, 0, 0, 0x13); signature = ""; }
        }

        // Keep the dock in the topmost band. A plain TopMost window still
        // slides behind another topmost window that raises itself (a popup,
        // an always-on-top utility, a window dragged over the dock), which
        // reads as "the dock went behind my app". Re-asserting HWND_TOPMOST
        // without activating or moving anything puts the dock back on top
        // of every normal window. The two cases that must stay above the
        // dock -- a maximized or full-screen app owning the screen -- are
        // handled by Tick/SetHidden hiding the dock, and RaiseDock never
        // un-hides it (it does nothing while hidden).
        private void RaiseDock()
        {
            if (!IsHandleCreated || hidden) { return; }
            Native.SetWindowPos(Handle, new IntPtr(-1), 0, 0, 0, 0, 0x13);   // HWND_TOPMOST, NOMOVE|NOSIZE|NOACTIVATE
        }

        // In-process restore escape: --restore/--stop (separate
        // processes) signal TraySubclass's named event; the hosted
        // dock un-subclasses and restores from inside Explorer,
        // where the clamp state actually lives, then gets out of
        // the way for good (restored: Tick/edge/watcher all stop).
        private void RestoreFromSignal()
        {
            restored = true;
            try { edge.Stop(); } catch (Exception) { }
            try { Release(true); } catch (Exception) { }
            try { Hide(); } catch (Exception) { }
        }

        public void Tick()
        {
            if (restored) { return; }
            if (Taskbar.InExplorer)
            {
                try
                {
                    EventWaitHandle rh = TraySubclass.RestoreHandle;
                    if (rh != null && rh.WaitOne(0)) { RestoreFromSignal(); return; }
                }
                catch (Exception) { }
            }
            if (host != null) { host.Raise(); }
            if (showWidgetMedia) { MediaMeter.EnsureStarted(); }
            BatteryState.EnsureStarted();
            if (notifications != null) { notifications.Tick(); }
            if (winKey != null && notifications != null) { winKey.PanelShown = notifications.PanelOpen; }
            if (DateTime.Now >= holdTaskbarUntil) { Taskbar.Hide(); }
            covered = false;
            if (FullScreenApp()) { SetHidden(true); if (volumeFlyout != null && volumeFlyout.Visible) { volumeFlyout.CloseFlyout(); } return; }
            // No screen space is reserved: a maximized app gets the whole screen and
            // the dock waits below it until the pointer reaches the bottom edge.
            covered = (alwaysHide || MaximizedApp()) && !Wanted();
            SetHidden(covered);
            if (hidden && volumeFlyout != null && volumeFlyout.Visible) { volumeFlyout.CloseFlyout(); }
            if (covered) { return; }
            if (showWidgetMedia && MediaMeter.Active && !hidden) { if (!mediaTimer.Enabled) { mediaTimer.Start(); } }
            else if (mediaTimer.Enabled) { mediaTimer.Stop(); }
            if (dragKey != null) { return; }   // mid icon-drag: keep the frame being dragged
            RaiseDock();
            if (IsHandleCreated)
            {
                using (Graphics g = Graphics.FromHwnd(Handle))
                {
                    float now = g.DpiX / 96f * Settings.Get("size", 100) / 100f;
                    if (Math.Abs(now - scale) > 0.01f) { scale = now; signature = ""; }
                }
            }
            ReadWindows();
            StringBuilder state = new StringBuilder(DateTime.Now.ToString("g"));
            foreach (App app in apps) { state.Append('|').Append(app.Key).Append(app.Windows.Count).Append(app.Active); }
            state.Append(Screen.PrimaryScreen.Bounds).Append(StatusGlyphs()).Append(BatteryText()).Append(MediaMeter.Active ? 1 : 0).Append(MediaMeter.AppPid);
            if (host != null) { host.Visible(); state.Append(host.Changes); }
            if (notifications != null) { state.Append('n').Append(notifications.Changes); }
            if (state.ToString() != signature) { signature = state.ToString(); Draw(); }
        }

        // ---- window switcher: ours instead of Task View / Alt+Tab ------------

        internal sealed class SwitchItem
        {
            public IntPtr Window;
            public string Title;
            public Image Icon;
        }

        private static Image WindowIcon(IntPtr w)
        {
            IntPtr result;
            Native.SendMessageTimeout(w, 0x7F, new IntPtr(2), IntPtr.Zero, 2, 100, out result);   // WM_GETICON, ICON_BIG
            IntPtr handle = result != IntPtr.Zero ? result : Native.GetClassLongPtr(w, -14);        // GCL_HICONSM
            try
            {
                using (Icon icon = handle != IntPtr.Zero ? Icon.FromHandle(handle) : (Icon)SystemIcons.Application.Clone())
                {
                    return icon.ToBitmap();
                }
            }
            catch (ArgumentException) { return SystemIcons.Application.ToBitmap(); }
        }

        private List<SwitchItem> ReadSwitchItems()
        {
            List<SwitchItem> items = new List<SwitchItem>();
            int own = Process.GetCurrentProcess().Id;
            IntPtr foreground = Native.GetForegroundWindow();
            switcherStart = -1;
            Native.EnumWindows(delegate(IntPtr w, IntPtr p)
            {
                uint pid;
                Native.GetWindowThreadProcessId(w, out pid);
                if (IsOwnForm(w, pid) || !BelongsOnDock(w)) { return true; }
                StringBuilder title = new StringBuilder(256);
                if (Native.GetWindowText(w, title, title.Capacity) == 0) { return true; }
                if (w == foreground) { switcherStart = items.Count; }
                SwitchItem item = new SwitchItem();
                item.Window = w;
                item.Title = title.ToString();
                item.Icon = WindowIcon(w);
                items.Add(item);
                return true;
            }, IntPtr.Zero);
            return items;
        }

        private void SwitchTab()
        {
            if (switcher == null)
            {
                switchItems = ReadSwitchItems();
                if (switchItems.Count == 0) { return; }
                switcher = new SwitcherForm(scale, switchItems, this);
                switcher.Select(switcherStart >= 0 ? (switcherStart + 1) % switchItems.Count : 0);
                switcher.Show();
            }
            else
            {
                switcher.Step(1);
            }
        }

        private void SwitchStep(int direction)
        {
            if (switcher != null) { switcher.Step(direction); }
            else if (direction > 0) { SwitchTab(); }
        }

        private void SwitchDone()
        {
            SwitcherForm form = switcher;
            if (form != null) { ActivateSwitchItem(form.Selected); }
            else if (winKey != null) { winKey.EndSwitch(); }
        }

        internal void SwitchCancel()
        {
            SwitcherForm form = switcher;
            switcher = null;
            if (form != null) { form.Close(); form.Dispose(); }
            if (winKey != null) { winKey.EndSwitch(); }
        }

        internal void ActivateSwitchItem(int index)
        {
            SwitcherForm form = switcher;
            switcher = null;
            if (form != null) { form.Close(); form.Dispose(); }
            if (winKey != null) { winKey.EndSwitch(); }
            if (index >= 0 && switchItems != null && index < switchItems.Count)
            {
                IntPtr w = switchItems[index].Window;
                if (Native.IsIconic(w)) { Native.ShowWindow(w, 9); }   // SW_RESTORE
                Native.SetForegroundWindow(w);
            }
        }

        // ---- input -------------------------------------------------------------
        // Hover hit-test that follows the magnified tiles: while the
        // magnifier is up the pointer sits on grown draw rects, not the
        // rest slots, so hover previews/tooltips use these. Clicks and
        // drags keep using the rest slots (SlotAt) below.
        private int SlotAtDraw(Point point)
        {
            if (magT > 0.01f)
            {
                for (int i = 0; i < slots.Count; i++)
                {
                    Rectangle d = slots[i].DrawArea;
                    if (!d.IsEmpty && d.Contains(point)) { return i; }
                }
            }
            return SlotAt(point);
        }
        
        private int SlotAt(Point point)
        {
            for (int i = 0; i < slots.Count; i++)
            {
                if (Rectangle.Inflate(slots[i].Area, S(4), S(8)).Contains(point)) { return i; }
            }
            return -1;
        }

        // Lumbak-style magnifier (bar/magnify.rs): the amount animates
        // in time (150 ms in, 200 ms out, smoothstepped) while the
        // scales follow the pointer directly each frame -- no lag,
        // however fast it moves -- so the bubble always settles fully
        // in or out. Only the drawn tiles move; slot hit areas and
        // the layout file never change.
        private static float MagnifyAmount(float t) { return t * t * (3f - 2f * t); }

        // Cosine falloff over 2.6 tiles: how far a tile `d` px from
        // the pointer grows, 0..1 of the full magnification.
        private static float MagnifyFalloff(float d, float tile)
        {
            float x = Math.Min(Math.Abs(d) / (tile * 2.6f), 1f);
            return ((float)Math.Cos(Math.PI * x) + 1f) / 2f;
        }

        // How far the magnified row reaches past its rest ends (left,
        // right), at most, wherever the pointer is along it, per unit
        // of magnification: measured over every pointer position so
        // the reserved room never has to change while moving.
        private static void MagnifyReach(float[] centers, float tile, out float reachL, out float reachR)
        {
            reachL = 0f; reachR = 0f;
            if (centers.Length == 0) { return; }
            float lo = centers[0] - tile * 1.5f;
            float hi = centers[centers.Length - 1] + tile * 1.5f;
            int steps = Math.Max(1, (int)Math.Ceiling((hi - lo) / (tile / 32f)));
            for (int k = 0; k <= steps; k++)
            {
                float x = lo + (hi - lo) * k / steps;
                float before = 0f, total = 0f;
                foreach (float c in centers)
                {
                    float g = tile * MagnifyFalloff(x - c, tile);
                    total += g;
                    float frac = (x - (c - tile / 2f)) / tile;
                    if (frac < 0f) { frac = 0f; }
                    if (frac > 1f) { frac = 1f; }
                    before += g * frac;
                }
                if (before > reachL) { reachL = before; }
                if (total - before > reachR) { reachR = total - before; }
            }
        }

        // Pointer over the tile row itself (extended to the screen
        // edge below the dock, and by the reserved reach while
        // magnified), the only place magnification turns on.
        private bool PointerOverRow()
        {
            try
            {
                Point p = Cursor.Position;
                Rectangle screen = Screen.PrimaryScreen.Bounds;
                // Lumbak over_row: the magnifier turns on only over the
                // tile row itself -- not the widgets, the tray or the
                // main bubble's empty stretches. While magnified the
                // row counts as drawn: spread and rise grow with the
                // amount (grow = reach * amount).
                float magNow = MagnifyAmount(magT);
                int left = magRowLeft - (int)Math.Round(magReachL * magNow);
                int right = magRowRight + (int)Math.Round(magReachR * magNow);
                return p.X >= left && p.X < right && p.Y >= dockScreenTop - magActiveGrow - S(6) && p.Y <= screen.Bottom;
            }
            catch (Exception) { return false; }
        }

        private void ZoomTick(object sender, EventArgs e)
        {
            if (!animateZoom || maxScale <= 1f) { zoomTimer.Stop(); zoomAnimating = false; return; }
            // Advance by real elapsed time, not fixed steps: fixed
            // steps bunch into visible jumps whenever a frame lands late.
            int now = Environment.TickCount;
            int delta = zoomLastTick == 0 ? 16 : now - zoomLastTick;
            zoomLastTick = now;
            if (delta < 0) { delta = 0; }
            if (delta > 100) { delta = 100; }
            bool over = PointerOverRow();
            if (over)
            {
                magLastX = Cursor.Position.X;
                magT = Math.Min(1f, magT + delta / 150f);
            }
            else if (magT > 0f)
            {
                magT = Math.Max(0f, magT - delta / 200f);
            }
            zoomAnimating = over || magT > 0f;
            Draw();
            if (!zoomAnimating)
            {
                zoomTimer.Stop();
                zoomLastTick = 0;
                magLastX = -1;
            }
        }

        // Pressing an app tile arms a possible drag: sideways past a
        // few pixels it becomes one (the tile follows the pointer and
        // a drop bar shows the landing spot); releasing without moving
        // stays a plain click in OnMouseUp below.
        protected override void OnMouseDown(MouseEventArgs e)
        {
            if (e.Button != MouseButtons.Left) { return; }
            int slot = SlotAt(e.Location);
            if (slot < 0 || slots[slot].Kind != "app" || slots[slot].App == null) { return; }
            dragKey = slots[slot].App.Key;
            dragStartX = dragCurX = e.X;
            dragTarget = -1;
            dragMoved = false;
            Capture = true;
        }

        // Tear a member out of its folder by dragging it onto the
        // dock: the popup hands the drag to the polled extDragTimer
        // (the popup is gone by then, so no mouse capture crosses
        // forms). Drop on the dock = member becomes a normal tile
        // at that spot; Esc or dropping outside cancels.
        private void BeginFolderDrag(App member, string folderKey)
        {
            extDragKey = member.Key;
            extDragApp = member;
            extDragFolder = folderKey;
            extDragPoint = PointToClient(Cursor.Position);
            extDragTimer.Start();
            Draw();
        }

        private void CancelFolderDrag()
        {
            extDragKey = null; extDragApp = null; extDragFolder = null;
            extDragTimer.Stop();
            Draw();
        }

        private void FinishFolderDrag()
        {
            string fk = extDragFolder, mk = extDragKey;
            Point p = extDragPoint;
            extDragKey = null; extDragApp = null; extDragFolder = null;
            extDragTimer.Stop();
            bool inside = p.X >= 0 && p.Y >= 0 && p.X < Width && p.Y < Height;
            if (!inside || mk == null) { Draw(); return; }
            int target0 = DragTargetIndex(p.X);
            string beforeKey = target0 >= 0 && target0 < apps.Count ? apps[target0].Key : null;
            List<string> beforeMembers = null;
            if (beforeKey != null) { List<string> bm; if (folders.TryGetValue(beforeKey, out bm)) { beforeMembers = new List<string>(bm); } }
            RemoveFolderMember(fk, mk);
            int at = beforeKey != null ? order.IndexOf(beforeKey) : -1;
            if (at < 0 && beforeMembers != null)
            {
                foreach (string bm in beforeMembers) { at = order.IndexOf(bm); if (at >= 0) { break; } }
            }
            if (at < 0) { at = order.Count; }
            order.Remove(mk);
            if (at > order.Count) { at = order.Count; }
            order.Insert(at, mk);
            hasSavedOrder = true;
            SaveOrder();
            signature = "";
            Draw();
        }

        private void DragMove(Point p)
        {
            dragCurX = p.X;
            if (!dragMoved && Math.Abs(p.X - dragStartX) > S(6))
            {
                dragMoved = true;
                hover = -1;
                if (previews != null) { previews.LeftDock(); }
                tip.SetToolTip(this, "");
            }
            if (dragMoved)
            {
                // Over another tile = folder drop (ringed there); between
                // tiles = reorder (drop bar). See Draw.
                int slot = SlotAtDraw(p);
                dragFolderKey = null;
                if (slot >= 0 && slots[slot].Kind == "app" && slots[slot].App != null && slots[slot].App.Key != dragKey)
                {
                    dragFolderKey = slots[slot].App.Key;
                }
                if (dragFolderKey == null) { dragTarget = DragTargetIndex(p.X); }
                Draw();
            }
        }

        // Landing index for the pointer x: how many *other* app
        // tiles sit left of it (rest slot centers).
        private int DragTargetIndex(int x)
        {
            int target = 0;
            foreach (Item item in slots)
            {
                if (item.Kind != "app" || item.App == null || item.App.Key == dragKey) { continue; }
                if (x >= item.Area.X + item.Area.Width / 2) { target++; }
            }
            return target;
        }

        private List<string> MemberKeysOf(string key)
        {
            List<string> members;
            if (key != null && folders.TryGetValue(key, out members)) { return new List<string>(members); }
            return new List<string>(new string[] { key });
        }
        
        private string NextFolderKey()
        {
            int n = 1;
            while (folders.ContainsKey("folder:" + n)) { n++; }
            return "folder:" + n;
        }
        
        // Drop one tile onto another: both (or their folders' whole
        // contents) merge into a single folder tile where the target
        // stood. The order persists like a drag reorder does.
        private void CreateFolder(string draggedKey, string targetKey)
        {
            if (draggedKey == null || targetKey == null || draggedKey == targetKey) { return; }
            List<string> dm = MemberKeysOf(draggedKey);
            List<string> tm = MemberKeysOf(targetKey);
            string folderKey;
            List<string> members = new List<string>(tm);
            foreach (string m in dm) { if (!members.Contains(m)) { members.Add(m); } }
            if (folders.ContainsKey(targetKey)) { folderKey = targetKey; }
            else if (folders.ContainsKey(draggedKey)) { folderKey = draggedKey; }
            else { folderKey = NextFolderKey(); }
            if (folderKey != draggedKey && folders.ContainsKey(draggedKey)) { folders.Remove(draggedKey); }
            folders[folderKey] = members;
            SaveFolders();
            List<string> seq = new List<string>();
            bool placed = false;
            foreach (App a in apps)
            {
                if (a.Key == folderKey || members.Contains(a.Key) || a.Key == draggedKey || a.Key == targetKey)
                {
                    if (!placed) { seq.Add(folderKey); placed = true; }
                    continue;
                }
                seq.Add(a.Key);
            }
            if (!placed) { seq.Add(folderKey); }
            order.Clear();
            order.AddRange(seq);
            hasSavedOrder = true;
            SaveOrder();
            signature = "";
        }
        
        private void UngroupFolder(string folderKey)
        {
            List<string> members;
            if (folderKey == null || !folders.TryGetValue(folderKey, out members)) { return; }
            folders.Remove(folderKey);
            SaveFolders();
            int at = order.IndexOf(folderKey);
            order.Remove(folderKey);
            if (at < 0) { at = order.Count; }
            order.InsertRange(at, members);
            hasSavedOrder = true;
            SaveOrder();
            signature = "";
            Draw();
        }
        
        private void RemoveFolderMember(string folderKey, string memberKey)
        {
            List<string> members;
            if (folderKey == null || !folders.TryGetValue(folderKey, out members)) { return; }
            members.Remove(memberKey);
            if (members.Count >= 2)
            {
                folders[folderKey] = members;
                SaveFolders();
            }
            else
            {
                // Down to one: the folder dissolves and its last app
                // takes the folder's place on the dock.
                folders.Remove(folderKey);
                SaveFolders();
                int at = order.IndexOf(folderKey);
                order.Remove(folderKey);
                if (members.Count == 1) { if (at < 0) { at = order.Count; } order.Insert(at, members[0]); }
                hasSavedOrder = true;
                SaveOrder();
            }
            signature = "";
            Draw();
        }
        
        private void DropDraggedApp(string key, int target)
        {
            int from = -1;
            for (int i = 0; i < apps.Count; i++) { if (apps[i].Key == key) { from = i; break; } }
            if (from < 0) { return; }
            if (target < 0) { target = 0; }
            if (target > apps.Count - 1) { target = apps.Count - 1; }
            App dragged = apps[from];
            apps.RemoveAt(from);
            apps.Insert(target, dragged);
            order.Clear();
            foreach (App a in apps) { order.Add(a.Key); }
            hasSavedOrder = true;
            SaveOrder();
            signature = "";
        }

        protected override void OnMouseMove(MouseEventArgs e)
        {
            if (dragKey != null) { DragMove(e.Location); return; }
            int slot = SlotAtDraw(e.Location);
            if (slot != hover)
            {
                hover = slot;
                if (animateZoom && maxScale > 1f) { zoomLastTick = 0; zoomTimer.Start(); }
                if (previews != null) { previews.HoverChanged(); }
                string text = slot < 0 ? "" : (slots[slot].Icon != null ? slots[slot].Icon.Tip
                              : (slots[slot].App != null ? slots[slot].App.Title
                              : (slots[slot].Kind == "net" ? "Network \u00B7 click for available networks \u00B7 right-click for its menu"
                              : (slots[slot].Kind == "vol" ? "Volume \u00B7 click for the mixer \u00B7 right-click for its menu"
                              : (slots[slot].Kind == "wsys" ? "CPU and memory \u00B7 click for Task Manager"
                              : (slots[slot].Kind == "wnet" ? "Download \u00B7 upload \u00B7 click for available networks"
                              : (slots[slot].Kind == "wbat" ? "Battery \u00B7 click for power settings"
                              : (slots[slot].Kind == "wmedia" ? "Now playing \u00B7 " + (MediaMeter.AppName ?? "audio") + " \u00B7 click to bring to front"
                              : (slots[slot].Kind == "batst" ? "Battery " + BatteryText() + " \u00B7 click for power settings"
                              : (slots[slot].Kind == "wwx" ? WeatherTipText()
                              : (slots[slot].Kind == "clock" ? "Notifications" : "")))))))))));
                Draw();
                tip.SetToolTip(this, text);
            }
        }

        protected override void OnMouseLeave(EventArgs e)
        {
            if (dragKey != null) { return; }   // captured mid-drag: the pointer will be back
            // Shrink back smoothly (ZoomTick drives it to 0 and stops).
            if (hover != -1) { hover = -1; if (animateZoom && maxScale > 1f) { zoomLastTick = 0; zoomTimer.Start(); } }
            if (previews != null) { previews.LeftDock(); }
        }

        // The same Z start menu on Windows 10 and Windows 11: the Z button and
        // the Windows key open ours on both, never the Windows one.
        private void UseOwnStart(bool own)
        {
            if (own && start == null)
            {
                start = new StartMenu(scale);
                // Pin/unpin on the dock bar from the Start menu (including
                // apps whose shortcut sits in a Start-menu folder).
                start.DockPinState = delegate(string path)
                {
                    return pins.Exists(delegate(string pin) { return string.Equals(pin, path, StringComparison.OrdinalIgnoreCase); });
                };
                start.DockPinToggle = delegate(string path)
                {
                    if (start.DockPinState(path))
                    {
                        pins.RemoveAll(delegate(string pin) { return string.Equals(pin, path, StringComparison.OrdinalIgnoreCase); });
                    }
                    else { pins.Add(path); }
                    SavePins();
                    signature = "";
                };
                winKey = new WinKeyHook(
                    delegate { BeginInvoke((MethodInvoker)delegate { if (start != null) { start.Toggle(); } }); },
                    delegate { BeginInvoke((MethodInvoker)delegate { if (notifications != null) { notifications.ShowPanel(); } }); });
                winKey.Search = delegate { BeginInvoke((MethodInvoker)delegate { if (start != null) { start.OpenSearch(); } }); };
                winKey.Tab = delegate { BeginInvoke((MethodInvoker)delegate { SwitchTab(); }); };
                winKey.Back = delegate { BeginInvoke((MethodInvoker)delegate { SwitchStep(-1); }); };
                winKey.Done = delegate { BeginInvoke((MethodInvoker)delegate { SwitchDone(); }); };
                winKey.Cancel = delegate { BeginInvoke((MethodInvoker)delegate { SwitchCancel(); }); };
                winKey.Escape = delegate { BeginInvoke((MethodInvoker)delegate { if (notifications != null) { notifications.ClosePanel(); } }); };
            }
            else if (!own && start != null)
            {
                SwitchCancel();
                winKey.Dispose(); winKey = null;
                start.Dispose(); start = null;
            }
        }

        // ---- auto-update -------------------------------------------------------
        // On every startup, in the background: offer the new version as a dock
        // popup that stays until it is answered. Nothing downloads until the
        // user clicks it, and the click installs quietly (see Updater).
        private void MaybeOfferUpdate()
        {
            if (Settings.Get("autoupdate", 1) != 1) { return; }
            Thread thread = new Thread(delegate()
            {
                Updater.MarkChecked();
                string error;
                UpdateInfo info;
                if (!Updater.TryCheckLatest(out info, out error) || info == null || !AppVersion.IsNewer(info.Version)) { return; }
                try { BeginInvoke((MethodInvoker)delegate { OfferUpdate(info); }); }
                catch (Exception) { }   // dock closing while GitHub answered
            });
            thread.IsBackground = true;
            thread.Start();
        }

        // Right-click Z > Check for updates: the user asked, so answer with a
        // dialog when there is nothing new or the check failed.
        private void CheckUpdatesManually()
        {
            Thread thread = new Thread(delegate()
            {
                Updater.MarkChecked();
                string error;
                UpdateInfo info;
                bool ok = Updater.TryCheckLatest(out info, out error);
                try
                {
                    BeginInvoke((MethodInvoker)delegate
                    {
                        if (!ok)
                        {
                            MessageBox.Show(this, "Z LAG Dock couldn't check for updates.\n\n" + error,
                                            "Z LAG Dock update", MessageBoxButtons.OK, MessageBoxIcon.Error);
                        }
                        else if (info == null || !AppVersion.IsNewer(info.Version))
                        {
                            MessageBox.Show(this, "You are using the latest version (" + AppVersion.Display + ").",
                                            "Z LAG Dock update", MessageBoxButtons.OK, MessageBoxIcon.Information);
                        }
                        else { OfferUpdate(info); }
                    });
                }
                catch (Exception) { }
            });
            thread.IsBackground = true;
            thread.Start();
        }

        private void OfferUpdate(UpdateInfo info)
        {
            if (notifications == null || info == null) { return; }
            Toast toast = new Toast();
            toast.App = "Z LAG Dock";
            toast.Title = "Update available \u00B7 " + info.Tag;
            toast.Body = "Click to download and install it now. Windows will ask for permission.";
            toast.Stays = true;   // our popups normally leave after a few seconds; an update waits to be answered
            toast.Launch = info.PageUrl;
            toast.Protocol = true;
            UpdateInfo wanted = info;
            toast.OpenNow = delegate
            {
                Updater.InstallAsync(wanted, delegate(string error)
                {
                    if (error == null) { return; }   // installer launched; it replaces the dock quietly
                    try
                    {
                        BeginInvoke((MethodInvoker)delegate
                        {
                            MessageBox.Show(this, "The update couldn't be installed.\n\n" + error,
                                            "Z LAG Dock update", MessageBoxButtons.OK, MessageBoxIcon.Error);
                        });
                    }
                    catch (Exception) { }
                });
            };
            notifications.ShowExternal(toast);
        }

        private static void WinKey(byte with)
        {
            Native.keybd_event(0x5B, 0, 0, WinKeyHook.Ours);
            if (with != 0) { Native.keybd_event(with, 0, 0, WinKeyHook.Ours); Native.keybd_event(with, 0, 2, WinKeyHook.Ours); }
            Native.keybd_event(0x5B, 0, 2, WinKeyHook.Ours);
        }

        private static void Start(string file)
        {
            try { Process.Start(file); }
            catch (System.ComponentModel.Win32Exception) { }
            catch (FileNotFoundException) { }
        }

        internal static void Focus(IntPtr w)
        {
            if (Native.IsIconic(w)) { Native.ShowWindow(w, 9); }
            if (!Native.SetForegroundWindow(w)) { Native.SwitchToThisWindow(w, true); }
        }

        // For the preview controller: what is hovered now, where a
        // slot sits on screen (rest rect, unmagnified), the dock's
        // top edge, the DPI scaler and an app's icon bitmap.
        internal List<App> AppsSnapshot { get { return new List<App>(apps); } }

        internal List<Item> ItemsSnapshot { get { return new List<Item>(slots); } }

        internal Item HoverItem
        {
            get { return hover >= 0 && hover < slots.Count ? slots[hover] : null; }
        }

        internal Rectangle ScreenRectOf(Item item)
        {
            return new Rectangle(item.Area.X + dockScreenLeft, item.Area.Y + dockScreenTop, item.Area.Width, item.Area.Height);
        }

        // Screen point at the centre-top of a tile as drawn now
        // (magnification included): where hover previews anchor.
        internal Point TileAnchor(Item item)
        {
            Rectangle rest = ScreenRectOf(item);
            int idx = item != null ? slots.IndexOf(item) : -1;
            if (idx < 0 || idx > apps.Count || lastMagOffsets == null || idx >= lastMagOffsets.Length) { return new Point(rest.X + rest.Width / 2, rest.Y); }
            Rectangle draw = idx == 0 ? Rectangle.Inflate(item.Area, S(4), S(4)) : Rectangle.Inflate(item.Area, -S(2), -S(2));
            float ts = idx < lastMagScales.Length ? lastMagScales[idx] : 1f;
            int cx = item.Area.X + item.Area.Width / 2 + lastMagOffsets[idx];
            int top = item.Area.Y;
            if (ts > 1f) { int nh = (int)Math.Round(draw.Height * ts); top = draw.Bottom - nh; }
            else if (idx == 0) { top = draw.Y; }
            return new Point(cx + dockScreenLeft, top + dockScreenTop);
        }

        internal int DockTop { get { return dockScreenTop; } }

        internal int ScalePx(int value) { return S(value); }
        internal float UiScale { get { return scale; } }

        internal Bitmap AppIcon(App app) { return IconFor(app); }

        protected override void OnMouseWheel(MouseEventArgs e)
        {
            // Volume up or down, from anywhere on the dock.
            byte key = e.Delta > 0 ? (byte)0xAF : (byte)0xAE;
            Native.keybd_event(key, 0, 0, IntPtr.Zero);
            Native.keybd_event(key, 0, 2, IntPtr.Zero);
        }

        private void ActivateApp(App app, Item item)
        {
            if (app == null) { return; }
            if (app.Members != null) { ShowFolderPopup(app, item); return; }
            if (app.Windows.Count == 0) { if (app.Path.Length > 0) { Start(app.Path); } }
            else if (app.Active)
            {
                if (app.Windows.Count == 1) { Native.ShowWindow(app.Windows[0], 6); }
                else { Focus(app.Windows[app.Windows.Count - 1]); }
            }
            else { Focus(app.Windows[0]); }
        }
        
        protected override void OnMouseUp(MouseEventArgs e)
        {
            if (dragKey != null)
            {
                string key = dragKey;
                int target = dragTarget;
                string folderTarget = dragFolderKey;
                bool wasDrag = dragMoved && e.Button == MouseButtons.Left;
                dragKey = null; dragMoved = false; dragTarget = -1; dragFolderKey = null;
                Capture = false;
                if (wasDrag)
                {
                    if (folderTarget != null) { CreateFolder(key, folderTarget); }
                    else { DropDraggedApp(key, target); }
                    Draw(); return;
                }
                // Plain click: fall through to the usual activation.
            }
            int slot = SlotAt(e.Location);
            if (slot < 0) { return; }
            Item item = slots[slot];
            if (item.Kind == "tray")
            {
                if (host != null) { host.Click(item.Icon, e.Button == MouseButtons.Right, Cursor.Position); }
            }
            else if (item.Kind == "wnet") { SystemTrayClick(item, e.Button == MouseButtons.Right); }
            else if (item.Kind == "net" || item.Kind == "vol") { try { TrayHost.LogTray(item.Kind + " click right=" + (e.Button == MouseButtons.Right)); } catch (Exception) { } SystemTrayClick(item, e.Button == MouseButtons.Right); }
            else if (e.Button == MouseButtons.Right) { ShowMenu(item); }
            else if (item.Kind == "z") { if (start != null) { start.Toggle(); } else { WinKey(0); } }
            else if (item.Kind == "app")
            {
                App app = item.App;
                if (e.Button == MouseButtons.Middle && app.Path.Length > 0) { Start(app.Path); }
                else { ActivateApp(app, item); }
            }
            else if (item.Kind == "wsys") { try { TrayHost.LogTray("widget sys click"); } catch (Exception) { } Start("taskmgr.exe"); }
            else if (item.Kind == "wbat") { Start("ms-settings:power"); }
            else if (item.Kind == "wwx") { try { Process.Start("msnweather:"); } catch (Exception) { Start("https://www.msn.com/en-us/weather"); } }
            else if (item.Kind == "wmedia") { try { TrayHost.LogTray("widget media click"); } catch (Exception) { } MediaMeter.Activate(); }
            else if (item.Kind == "batst") { Start("ms-settings:power"); }
            else if (notifications != null) { notifications.ShowPanel(); }
        }

        // Globe/speaker presses behave like the stock tray icons: the
        // click (or right-click) goes to Explorer's own network/volume
        // tray icon, so its real flyout (available networks, volume
        // controls) or real context menu appears -- no custom menus and
        // no Settings pages. When Explorer has no such icon on this
        // machine (e.g. no audio device), fall back to the dock panel so
        // the glyph never does nothing.
        // Move an open stock flyout so its bottom edge sits just above
        // the dock icon that opened it (stock anchors it to the hidden
        // taskbar button at the screen's right edge instead). Called
        // every 25 ms while the flyout is foreground, so it also wins
        // against the shell's open animation.
        private void RepositionFlyout(IntPtr h)
        {
            try
            {
                if (!flyoutAnchored || h == IntPtr.Zero) { return; }
                Native.Rect r;
                if (!Native.GetWindowRect(h, out r)) { return; }
                int w = r.Right - r.Left, hh = r.Bottom - r.Top;
                if (w <= 0 || hh <= 0) { return; }
                var bounds = System.Windows.Forms.Screen.PrimaryScreen.Bounds;
                int x = flyoutAnchorX - w / 2;
                if (x < bounds.Left) { x = bounds.Left; }
                if (x + w > bounds.Right) { x = bounds.Right - w; }
                int y = flyoutAnchorY - hh - 6;
                if (y < bounds.Top) { y = bounds.Top; }
                if (Math.Abs(r.Left - x) > 3 || Math.Abs(r.Top - y) > 3)
                {
                    Native.SetWindowPos(h, new IntPtr(-1), x, y, 0, 0, 0x11);   // NOSIZE|NOACTIVATE
                }
            }
            catch (Exception) { }
        }

        // Poll every few ms for the flyout and move it onto our icon
        // the instant it appears, before the edge watcher would even
        // tick: it is never seen at the stock position first.
        // Any window class a stock tray flyout might wear on this
        // Windows vintage: modern XAML flyouts, the classic volume
        // popup, menus.
        private static bool IsFlyoutClass(string cls)
        {
            return cls == "Windows.UI.Core.CoreWindow" || cls == "ControlCenterWindow" || cls == "#32768" || cls == "VolumeControl";
        }

        // Locate the stock flyout opened by the last press, whatever
        // its window class: first the known classes, then any
        // visible top-level window sitting on the bottom-right edge
        // (where the shell parks flyouts) that is neither the
        // taskbar nor a window of our own. The classic (pre-XAML)
        // volume popup is such a window; modern flyouts are caught
        // by class above.
        private IntPtr FindFlyout()
        {
            foreach (string cls in new string[] { "ControlCenterWindow", "Windows.UI.Core.CoreWindow", "VolumeControl" })
            {
                IntPtr h = Native.FindWindow(cls, null);
                if (h != IntPtr.Zero && h != Handle && Native.IsWindowVisible(h)) { return h; }
            }
            IntPtr found = IntPtr.Zero;
            try
            {
                var bounds = System.Windows.Forms.Screen.PrimaryScreen.Bounds;
                IntPtr tray = Taskbar.Window;
                Native.EnumWindows(delegate(IntPtr h, IntPtr p)
                {
                    if (found != IntPtr.Zero) { return false; }
                    if (h == Handle || h == tray || !Native.IsWindowVisible(h)) { return true; }
                    string cls = Native.ClassOf(h);
                    if (cls == "Shell_TrayWnd" || cls == "Shell_SecondaryTrayWnd") { return true; }
                    if (cls.StartsWith("WindowsForms")) { return true; }
                    Native.Rect r;
                    if (!Native.GetWindowRect(h, out r)) { return true; }
                    int w = r.Right - r.Left, hh = r.Bottom - r.Top;
                    bool bottomRight = r.Left >= bounds.Left + bounds.Width * 55 / 100
                        && Math.Abs(r.Bottom - bounds.Bottom) <= 40;
                    if (bottomRight && w >= 180 && w <= 1500 && hh >= 150 && hh <= 1100) { found = h; return false; }
                    return true;
                }, IntPtr.Zero);
            }
            catch (Exception) { }
            return found;
        }

        // Patient anchor poll for the volume protocol path:
        // Quick Settings can cold-start far slower than the
        // ~400 ms the brief anchor allows, and giving up early
        // there used to drop the press into the bar-show
        // cascade. Poll the full window; break the instant
        // the flyout shows.
        private bool AnchorFlyoutWithin(int ms)
        {
            int steps = Math.Max(1, ms / 4);
            for (int i = 0; i < steps; i++)
            {
                IntPtr fh = Native.GetForegroundWindow();
                if (IsFlyoutClass(Native.ClassOf(fh))) { flyoutHwnd = fh; RepositionFlyout(fh); return true; }
                fh = FindFlyout();
                if (fh != IntPtr.Zero) { flyoutHwnd = fh; RepositionFlyout(fh); return true; }
                Thread.Sleep(4);
            }
            return false;
        }

        private VolumeFlyout volumeFlyout;

        // Our own volume surface: Windows 10 has no protocol for
        // the stock flyout, and on Windows 11 a Quick Settings
        // that never appears must not fall back to showing the
        // parked stock bar. Pressing the speaker while the
        // flyout is open (or just closed by the click itself)
        // toggles it shut instead of reopening it.
        private void ShowVolumeFlyout(Item item)
        {
            if (volumeFlyout != null)
            {
                if (volumeFlyout.Visible) { volumeFlyout.CloseFlyout(); return; }
                if (Environment.TickCount - volumeFlyout.LastCloseTick < 700) { return; }
            }
            try
            {
                if (volumeFlyout == null) { volumeFlyout = new VolumeFlyout(this); }
                if (volumeFlyout.ShowAt(ScreenRectOf(item)))
                {
                    try { TrayHost.LogTray("volume: own flyout"); } catch (Exception) { }
                    return;
                }
            }
            catch (Exception) { }
            // Last resort: the stock mixer window still never shows the bar.
            try { Process.Start("sndvol.exe"); TrayHost.LogTray("volume: sndvol fallback"); } catch (Exception) { }
        }

        private void AfterVolumeFlyoutClosed()
        {
            signature = "";
            try { Draw(); } catch (Exception) { }
        }

        private void AnchorFlyoutBriefly()
        {
            // Poll for the flyout, but do not sit on the UI thread
            // for the full window when nothing is coming (no audio
            // endpoint, unregistered protocol): once the foreground
            // has been completely stable for ~400 ms and no flyout
            // window exists, give up -- the edge watcher still
            // anchors the flyout if it shows up later. (The
            // volume protocol path uses the patient
            // AnchorFlyoutWithin instead, and never falls back
            // to the bar-show cascade.)
            IntPtr lastFg = Native.GetForegroundWindow();
            int stable = 0;
            for (int i = 0; i < 300; i++)
            {
                IntPtr fgNow = Native.GetForegroundWindow();
                if (IsFlyoutClass(Native.ClassOf(fgNow))) { flyoutHwnd = fgNow; RepositionFlyout(fgNow); return; }
                IntPtr fh = FindFlyout();
                if (fh != IntPtr.Zero) { flyoutHwnd = fh; RepositionFlyout(fh); return; }
                if (fgNow == lastFg) { stable++; if (stable >= 100) { return; } }
                else { lastFg = fgNow; stable = 0; }
                Thread.Sleep(4);
            }
        }

        // Our own volume surface: a small CoreAudio flyout above
        // the speaker icon. Windows 10 has no protocol for the
        // stock flyout, and on Windows 11 a Quick Settings that
        // never appears must not fall back to showing the parked
        // stock bar -- either way the press opens this instantly,
        // with no bar show and no cursor movement. Drag the
        // slider, click the speaker to mute; Esc or a click
        // elsewhere closes it.
        private FolderPopup folderPopup;
        
        private void ShowFolderPopup(App folder, Item item)
        {
            if (folderPopup != null) { try { folderPopup.Dispose(); } catch (Exception) { } folderPopup = null; }
            folderPopup = new FolderPopup(this, folder);
            Point anchor = item != null ? TileAnchor(item) : PointToScreen(new Point(Width / 2, 0));
            Size size = folderPopup.PreferredSize2;
            Rectangle area = Screen.PrimaryScreen.WorkingArea;
            int x = Math.Max(area.Left, Math.Min(anchor.X - size.Width / 2, Math.Max(area.Left, area.Right - size.Width)));
            int y = Math.Max(area.Top, anchor.Y - size.Height - S(10));
            folderPopup.Location = new Point(x, y);
            folderPopup.Size = size;
            using (GraphicsPath path = Rounded(new RectangleF(0, 0, size.Width, size.Height), S(14))) { folderPopup.Region = new Region(path); }
            folderPopup.Show();
        }
        
        // A folder's contents: its apps as an icon grid above the dock.
        // Click launches/focuses (like a tile), right-click an app takes
        // it back out of the folder. Loses focus = closes, like Start.
        private sealed class FolderPopup : Form
        {
            private readonly Dock dock;
            private readonly App folder;
            private readonly List<Rectangle> cells = new List<Rectangle>();
            private int hot = -1;
            private int dragIdx = -1;
            private Point downPoint;
            public Size PreferredSize2;
        
            public FolderPopup(Dock dock, App folder)
            {
                this.dock = dock;
                this.folder = folder;
                FormBorderStyle = FormBorderStyle.None;
                ShowInTaskbar = false;
                TopMost = true;
                StartPosition = FormStartPosition.Manual;
                DoubleBuffered = true;
                BackColor = Color.FromArgb(30, 21, 52);
                int n = folder.Members.Count;
                int cols = Math.Min(4, Math.Max(1, n));
                int rows = (n + cols - 1) / cols;
                PreferredSize2 = new Size(dock.S(20) + cols * dock.S(76), dock.S(20) + rows * dock.S(92));
                for (int i = 0; i < n; i++)
                {
                    cells.Add(new Rectangle(dock.S(10) + (i % cols) * dock.S(76), dock.S(10) + (i / cols) * dock.S(92), dock.S(76), dock.S(92)));
                }
            }
        
            protected override void OnDeactivate(EventArgs e) { base.OnDeactivate(e); Close(); }
        
            protected override bool ProcessCmdKey(ref Message msg, Keys keyData)
            {
                if (keyData == Keys.Escape) { Close(); return true; }
                return base.ProcessCmdKey(ref msg, keyData);
            }
        
            protected override void OnPaint(PaintEventArgs e)
            {
                Graphics g = e.Graphics;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
                // Same glass as the dock bubble itself (template paint,
                // bright rim), so the popup reads as part of the dock.
                RectangleF body = new RectangleF(0, 0, Width, Height);
                using (GraphicsPath shell = ZLag.Dock.Rounded(body, dock.S(18)))
                using (Brush fill = dock.DockFillBrush(body))
                using (Pen edge = new Pen(Color.FromArgb(110, 255, 255, 255), dock.scale))
                {
                    g.FillPath(fill, shell);
                    g.DrawPath(edge, shell);
                }
                using (Font text = new Font("Segoe UI", 8.5f * dock.scale))
                using (StringFormat center = new StringFormat())
                {
                    center.Alignment = StringAlignment.Center;
                    center.Trimming = StringTrimming.EllipsisCharacter;
                    for (int i = 0; i < cells.Count; i++)
                    {
                        Rectangle cell = cells[i];
                        if (i == hot)
                        {
                            using (GraphicsPath hp = ZLag.Dock.Rounded(cell, dock.S(10)))
                            using (SolidBrush hb = new SolidBrush(Color.FromArgb(30, 255, 255, 255)))
                            using (Pen he = new Pen(Color.FromArgb(110, 255, 255, 255), dock.scale))
                            { g.FillPath(hb, hp); g.DrawPath(he, hp); }
                        }
                        Rectangle icon = new Rectangle(cell.X + (cell.Width - dock.S(36)) / 2, cell.Y + dock.S(6), dock.S(36), dock.S(36));
                        try { g.DrawImage(dock.IconFor(folder.Members[i]), icon); } catch (Exception) { }
                        g.DrawString(folder.Members[i].Title, text, dock.dockTemplate == 12 ? (Brush)DarkInk : Brushes.White, new RectangleF(cell.X + dock.S(2), cell.Y + dock.S(46), cell.Width - dock.S(4), dock.S(28)), center);
                    }
                }
            }
        
            private int CellAt(Point p)
            {
                for (int i = 0; i < cells.Count; i++) { if (cells[i].Contains(p)) { return i; } }
                return -1;
            }
        
            protected override void OnMouseDown(MouseEventArgs e)
            {
                base.OnMouseDown(e);
                if (e.Button == MouseButtons.Left) { dragIdx = CellAt(e.Location); downPoint = e.Location; }
            }

            protected override void OnMouseMove(MouseEventArgs e)
            {
                // Dragging a member out of the popup hands the drag
                // to the dock (drop it on the dock to ungroup it
                // there; Esc or dropping elsewhere cancels).
                if (dragIdx >= 0 && Math.Abs(e.X - downPoint.X) + Math.Abs(e.Y - downPoint.Y) > dock.S(6))
                {
                    App member = folder.Members[dragIdx];
                    string fk = folder.Key;
                    dragIdx = -1;
                    Close();
                    dock.BeginFolderDrag(member, fk);
                    return;
                }
                int h = CellAt(e.Location);
                if (h != hot) { hot = h; Invalidate(); }
            }
        
            protected override void OnMouseUp(MouseEventArgs e)
            {
                int idx = CellAt(e.Location);
                dragIdx = -1;
                if (idx < 0) { return; }
                App member = folder.Members[idx];
                string fk = folder.Key, mk = member.Key;
                Close();
                if (e.Button == MouseButtons.Right) { dock.RemoveFolderMember(fk, mk); }
                else { dock.ActivateApp(member, null); }
            }
        }
        
        private sealed class VolumeFlyout : Form
        {
            private const float VW = 320f;
            private const float VH = 96f;
            private const float VM = 10f;

            private readonly Dock dock;
            private readonly System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer();
            private IAudioEndpointVolume endpoint;
            private string deviceName = "Volume";
            private float level;
            private bool muted;
            private bool dragging;
            private bool escDown;
            private bool lmbDown;
            private int lastInteract;
            private int lastCloseTick = -100000;
            private RectangleF panelRect, iconRect, nameRect, trackRect, pctRect;
            private float knobR;

            internal int LastCloseTick { get { return lastCloseTick; } }

            [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
            private class MMDeviceEnumeratorComObject { }

            [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
            private interface IMMDeviceEnumerator
            {
                [PreserveSig] int EnumAudioEndpoints(int dataFlow, int stateMask, IntPtr devices);
                [PreserveSig] int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice device);
                [PreserveSig] int GetDevice(string id, out IMMDevice device);
                [PreserveSig] int RegisterEndpointNotificationCallback(IntPtr client);
                [PreserveSig] int UnregisterEndpointNotificationCallback(IntPtr client);
            }

            [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807B0F8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
            private interface IMMDevice
            {
                [PreserveSig] int Activate(ref Guid iid, int clsCtx, IntPtr activationParams, [MarshalAs(UnmanagedType.IUnknown)] out object iface);
                [PreserveSig] int OpenPropertyStore(int access, out IntPtr store);
            }

            [ComImport, Guid("5CDF2C82-841E-4546-9722-0CE8F7A74E34"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
            private interface IAudioEndpointVolume
            {
                [PreserveSig] int RegisterControlChangeNotify(IntPtr notify);
                [PreserveSig] int UnregisterControlChangeNotify(IntPtr notify);
                [PreserveSig] int GetChannelCount(out uint count);
                [PreserveSig] int SetMasterVolumeLevel(float levelDB, ref Guid eventContext);
                [PreserveSig] int SetMasterVolumeLevelScalar(float level, ref Guid eventContext);
                [PreserveSig] int GetMasterVolumeLevel(out float levelDB);
                [PreserveSig] int GetMasterVolumeLevelScalar(out float level);
                [PreserveSig] int SetChannelVolumeLevel(uint channel, float levelDB, ref Guid eventContext);
                [PreserveSig] int SetChannelVolumeLevelScalar(uint channel, float level, ref Guid eventContext);
                [PreserveSig] int GetChannelVolumeLevel(uint channel, out float levelDB);
                [PreserveSig] int GetChannelVolumeLevelScalar(uint channel, out float level);
                [PreserveSig] int SetMute(int mute, ref Guid eventContext);
                [PreserveSig] int GetMute(out int mute);
            }

            [StructLayout(LayoutKind.Sequential)]
            private struct PropertyKey { public Guid fmtid; public uint pid; }

            [StructLayout(LayoutKind.Sequential)]
            private struct PropVariant
            {
                public ushort vt;
                public ushort wReserved1;
                public ushort wReserved2;
                public ushort wReserved3;
                public IntPtr p;
            }

            [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDB166199B8F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
            private interface IPropertyStore
            {
                [PreserveSig] int GetValue(ref PropertyKey key, out PropVariant value);
                [PreserveSig] int SetValue(ref PropertyKey key, ref PropVariant value);
                [PreserveSig] int Commit();
            }

            [DllImport("ole32.dll")]
            private static extern int PropVariantClear(ref PropVariant variant);

            public VolumeFlyout(Dock dock)
            {
                this.dock = dock;
                FormBorderStyle = FormBorderStyle.None;
                ShowInTaskbar = false;
                TopMost = true;
                StartPosition = FormStartPosition.Manual;
                BackColor = Color.FromArgb(30, 21, 52);
                timer.Interval = 50;
                timer.Tick += TimerTick;
                MouseDown += FlyoutMouseDown;
                MouseMove += FlyoutMouseMove;
                MouseUp += FlyoutMouseUp;
            }

            protected override bool ShowWithoutActivation { get { return true; } }

            protected override CreateParams CreateParams
            {
                get
                {
                    CreateParams p = base.CreateParams;
                    p.ExStyle |= 0x00080000 | 0x08000000 | 0x00000080;
                    return p;
                }
            }

            protected override void Dispose(bool disposing)
            {
                try { timer.Stop(); timer.Dispose(); } catch (Exception) { }
                ReleaseEndpoint();
                base.Dispose(disposing);
            }

            private void ReleaseEndpoint()
            {
                if (endpoint != null)
                {
                    try { Marshal.ReleaseComObject(endpoint); } catch (Exception) { }
                    endpoint = null;
                }
            }

            private bool InitAudio()
            {
                ReleaseEndpoint();
                deviceName = "Volume";
                try
                {
                    object enumObj = Activator.CreateInstance(typeof(MMDeviceEnumeratorComObject));
                    IMMDeviceEnumerator enumerator = (IMMDeviceEnumerator)enumObj;
                    IMMDevice device = null;
                    int hr = enumerator.GetDefaultAudioEndpoint(0, 1, out device);
                    if (hr != 0 || device == null) { Marshal.ReleaseComObject(enumObj); return false; }
                    Guid iid = new Guid("5CDF2C82-841E-4546-9722-0CE8F7A74E34");
                    object iface = null;
                    hr = device.Activate(ref iid, 1, IntPtr.Zero, out iface);
                    if (hr != 0 || iface == null)
                    {
                        Marshal.ReleaseComObject(device);
                        Marshal.ReleaseComObject(enumObj);
                        return false;
                    }
                    endpoint = (IAudioEndpointVolume)iface;
                    try
                    {
                        string nm = FriendlyName(device);
                        if (!string.IsNullOrEmpty(nm)) { deviceName = nm; }
                    }
                    catch (Exception) { }
                    Marshal.ReleaseComObject(device);
                    Marshal.ReleaseComObject(enumObj);
                    return true;
                }
                catch (Exception) { return false; }
            }

            private static string FriendlyName(IMMDevice device)
            {
                IntPtr storePtr = IntPtr.Zero;
                if (device.OpenPropertyStore(0, out storePtr) != 0 || storePtr == IntPtr.Zero) { return null; }
                IPropertyStore store = null;
                string name = null;
                try
                {
                    store = (IPropertyStore)Marshal.GetTypedObjectForIUnknown(storePtr, typeof(IPropertyStore));
                    PropertyKey key = new PropertyKey();
                    key.fmtid = new Guid("A45C254E-DF1C-4EFD-8020-67D146A850E0");
                    key.pid = 14;
                    PropVariant pv = new PropVariant();
                    if (store.GetValue(ref key, out pv) == 0 && pv.vt == 31 && pv.p != IntPtr.Zero)
                    {
                        name = Marshal.PtrToStringUni(pv.p);
                        PropVariantClear(ref pv);
                    }
                }
                catch (Exception) { }
                try { if (store != null) { Marshal.ReleaseComObject(store); } } catch (Exception) { }
                try { Marshal.Release(storePtr); } catch (Exception) { }
                return name;
            }

            private void RefreshState()
            {
                try
                {
                    if (endpoint != null)
                    {
                        float l;
                        if (endpoint.GetMasterVolumeLevelScalar(out l) == 0) { level = Math.Max(0f, Math.Min(1f, l)); }
                        int m;
                        muted = endpoint.GetMute(out m) == 0 && m != 0;
                    }
                }
                catch (Exception) { }
            }

            internal bool ShowAt(Rectangle anchor)
            {
                if (!InitAudio()) { return false; }
                RefreshState();
                float k = dock.UiScale > 0f ? dock.UiScale : 1f;
                int w = Math.Max(1, (int)Math.Round(VW * k));
                int h = Math.Max(1, (int)Math.Round(VH * k));
                Layout(k, w, h);
                Rectangle mon;
                try { mon = Screen.FromPoint(new Point(anchor.X + anchor.Width / 2, anchor.Y)).Bounds; }
                catch (Exception) { mon = Screen.PrimaryScreen.Bounds; }
                int x = anchor.X + anchor.Width / 2 - w / 2;
                int y = anchor.Y - h - (int)Math.Round(8f * k);
                x = Math.Max(mon.Left, Math.Min(x, Math.Max(mon.Left, mon.Right - w)));
                y = Math.Max(mon.Top, Math.Min(y, Math.Max(mon.Top, mon.Bottom - h)));
                Size = new Size(w, h);
                Location = new Point(x, y);
                lastInteract = Environment.TickCount;
                dragging = false;
                escDown = false;
                lmbDown = (Native.GetAsyncKeyState(0x01) & 0x8000) != 0;
                if (!Visible) { Show(); }
                Render();
                timer.Start();
                return true;
            }

            private void Layout(float k, int w, int h)
            {
                float m = VM * k;
                panelRect = new RectangleF(m, m, w - 2f * m, h - 2f * m);
                float ix = panelRect.X + 14f * k;
                float iy = panelRect.Y + 10f * k;
                float iw = 44f * k;
                float ih = panelRect.Height - 20f * k;
                iconRect = new RectangleF(ix, iy, iw, ih);
                float textX = ix + iw + 8f * k;
                nameRect = new RectangleF(textX, panelRect.Y + 10f * k, Math.Max(10f, panelRect.Right - textX - 12f * k), 18f * k);
                float trackY = panelRect.Bottom - 30f * k;
                float pctW = 46f * k;
                pctRect = new RectangleF(panelRect.Right - 12f * k - pctW, trackY - 11f * k, pctW, 22f * k);
                float tx0 = textX + 4f * k;
                float tx1 = pctRect.X - 12f * k;
                trackRect = new RectangleF(tx0, trackY - 2f * k, Math.Max(10f, tx1 - tx0), 4f * k);
                knobR = 7f * k;
            }

            private float KnobX() { return trackRect.X + trackRect.Width * Math.Max(0f, Math.Min(1f, level)); }

            private static GraphicsPath Rounded(RectangleF r, float rad)
            {
                float d = Math.Max(0f, Math.Min(rad * 2f, Math.Min(r.Width, r.Height)));
                GraphicsPath p = new GraphicsPath();
                if (d <= 0f) { p.AddRectangle(r); return p; }
                p.AddArc(r.X, r.Y, d, d, 180f, 90f);
                p.AddArc(r.Right - d, r.Y, d, d, 270f, 90f);
                p.AddArc(r.Right - d, r.Bottom - d, d, d, 0f, 90f);
                p.AddArc(r.X, r.Bottom - d, d, d, 90f, 90f);
                p.CloseFigure();
                return p;
            }

            private void PushLayered(Bitmap bmp)
            {
                using (Graphics g = Graphics.FromImage(bmp))
                {
                    IntPtr hdc = g.GetHdc();
                    try
                    {
                        Native.Sz size = new Native.Sz(bmp.Width, bmp.Height);
                        Native.Sz src = new Native.Sz(0, 0);
                        Point dst = Location;
                        Native.Blend blend = new Native.Blend();
                        blend.Op = 0;
                        blend.Flags = 0;
                        blend.Alpha = 255;
                        blend.Format = 1;
                        Native.UpdateLayeredWindow(Handle, IntPtr.Zero, ref dst, ref size, hdc, ref src, 0, ref blend, 2);
                    }
                    finally { g.ReleaseHdc(hdc); }
                }
            }

            private void DrawSpeaker(Graphics g, float k)
            {
                float cx = iconRect.X + iconRect.Width / 2f;
                float cy = iconRect.Y + iconRect.Height / 2f;
                float u = k;
                PointF[] pts = new PointF[]
                {
                    new PointF(cx - 16f * u, cy - 4f * u),
                    new PointF(cx - 10f * u, cy - 4f * u),
                    new PointF(cx - 2f * u, cy - 12f * u),
                    new PointF(cx - 2f * u, cy + 12f * u),
                    new PointF(cx - 10f * u, cy + 4f * u),
                    new PointF(cx - 16f * u, cy + 4f * u)
                };
                Color col = muted ? Color.FromArgb(255, 170, 175, 190) : Color.FromArgb(255, 240, 241, 248);
                using (SolidBrush b = new SolidBrush(col)) { g.FillPolygon(b, pts); }
                using (Pen p = new Pen(col, Math.Max(1f, 1.8f * u)))
                {
                    p.StartCap = LineCap.Round;
                    p.EndCap = LineCap.Round;
                    if (muted || level <= 0.001f)
                    {
                        float x0 = cx + 4f * u, y0 = cy - 7f * u, x1 = cx + 15f * u, y1 = cy + 7f * u;
                        g.DrawLine(p, x0, y0, x1, y1);
                        g.DrawLine(p, x1, y0, x0, y1);
                    }
                    else
                    {
                        int waves = level < 0.35f ? 1 : (level < 0.75f ? 2 : 3);
                        for (int i = 1; i <= waves; i++)
                        {
                            float r = (5f + i * 5f) * u;
                            float bx = cx + 1f * u;
                            g.DrawArc(p, bx, cy - r, r * 2f, r * 2f, -55f, 110f);
                        }
                    }
                }
            }

            private void Render()
            {
                int w = Math.Max(1, ClientSize.Width);
                int h = Math.Max(1, ClientSize.Height);
                if (w <= 1 || h <= 1) { return; }
                float k = dock.UiScale > 0f ? dock.UiScale : 1f;
                using (Bitmap bmp = new Bitmap(w, h, PixelFormat.Format32bppArgb))
                using (Graphics g = Graphics.FromImage(bmp))
                {
                    g.SmoothingMode = SmoothingMode.AntiAlias;
                    g.TextRenderingHint = System.Drawing.Text.TextRenderingHint.AntiAliasGridFit;
                    for (int s = 3; s >= 1; s--)
                    {
                        float grow = s * k;
                        RectangleF sr = new RectangleF(panelRect.X - grow, panelRect.Y - grow + 2f * k, panelRect.Width + 2f * grow, panelRect.Height + 2f * grow);
                        using (GraphicsPath sp = Rounded(sr, 10f * k + grow))
                        using (SolidBrush sb = new SolidBrush(Color.FromArgb(14, 0, 0, 0))) { g.FillPath(sb, sp); }
                    }
                    using (GraphicsPath bp = Rounded(panelRect, 10f * k))
                    {
                        using (LinearGradientBrush bf = new LinearGradientBrush(panelRect, Color.FromArgb(248, 34, 24, 58), Color.FromArgb(248, 20, 14, 40), LinearGradientMode.Vertical)) { g.FillPath(bf, bp); }
                        using (Pen pen = new Pen(Color.FromArgb(30, 255, 255, 255), Math.Max(1f, k))) { g.DrawPath(pen, bp); }
                    }
                    DrawSpeaker(g, k);
                    using (Font nameFont = new Font("Segoe UI", 9f * k, FontStyle.Regular, GraphicsUnit.Point))
                    using (SolidBrush nb = new SolidBrush(Color.FromArgb(205, 205, 215, 235)))
                    using (StringFormat fmt = new StringFormat())
                    {
                        fmt.Trimming = StringTrimming.EllipsisCharacter;
                        fmt.FormatFlags = StringFormatFlags.NoWrap;
                        fmt.LineAlignment = StringAlignment.Center;
                        g.DrawString(deviceName ?? "Volume", nameFont, nb, nameRect, fmt);
                    }
                    using (GraphicsPath tp = Rounded(trackRect, trackRect.Height / 2f))
                    using (SolidBrush tb = new SolidBrush(Color.FromArgb(255, 82, 82, 104))) { g.FillPath(tb, tp); }
                    float kx = KnobX();
                    if (kx > trackRect.X + 1f)
                    {
                        RectangleF fill = new RectangleF(trackRect.X, trackRect.Y, kx - trackRect.X, trackRect.Height);
                        using (GraphicsPath fp = Rounded(fill, trackRect.Height / 2f))
                        using (LinearGradientBrush fb = new LinearGradientBrush(fill, Color.FromArgb(0, 183, 255), Color.FromArgb(160, 80, 255), LinearGradientMode.Horizontal)) { g.FillPath(fb, fp); }
                    }
                    float cy = trackRect.Y + trackRect.Height / 2f;
                    using (SolidBrush sh = new SolidBrush(Color.FromArgb(70, 0, 0, 0))) { g.FillEllipse(sh, kx - knobR, cy - knobR + 1.5f * k, knobR * 2f, knobR * 2f); }
                    using (SolidBrush kb = new SolidBrush(Color.White)) { g.FillEllipse(kb, kx - knobR, cy - knobR, knobR * 2f, knobR * 2f); }
                    using (Font pctFont = new Font("Segoe UI", 10f * k, FontStyle.Bold, GraphicsUnit.Point))
                    using (StringFormat pf = new StringFormat())
                    {
                        pf.Alignment = StringAlignment.Far;
                        pf.LineAlignment = StringAlignment.Center;
                        pf.FormatFlags = StringFormatFlags.NoWrap;
                        int pct = (int)Math.Round(level * 100f);
                        g.DrawString(pct + "%", pctFont, Brushes.White, pctRect, pf);
                    }
                    PushLayered(bmp);
                }
            }

            private static bool InRect(RectangleF r, float x, float y)
            {
                return x >= r.X && x <= r.Right && y >= r.Y && y <= r.Bottom;
            }

            private float LevelFromX(float x)
            {
                if (trackRect.Width <= 0f) { return 0f; }
                float v = (x - trackRect.X) / trackRect.Width;
                if (v < 0f) { v = 0f; }
                if (v > 1f) { v = 1f; }
                return v;
            }

            private void SetLevelFromUser(float v)
            {
                try
                {
                    Guid g0 = Guid.Empty;
                    if (endpoint != null)
                    {
                        endpoint.SetMasterVolumeLevelScalar(v, ref g0);
                        if (v > 0f) { endpoint.SetMute(0, ref g0); }
                    }
                }
                catch (Exception) { }
                RefreshState();
                Render();
            }

            private void FlyoutMouseDown(object sender, MouseEventArgs e)
            {
                lastInteract = Environment.TickCount;
                if (e.Button != MouseButtons.Left) { return; }
                if (InRect(iconRect, e.X, e.Y))
                {
                    try
                    {
                        Guid g0 = Guid.Empty;
                        if (endpoint != null) { endpoint.SetMute(muted ? 0 : 1, ref g0); }
                    }
                    catch (Exception) { }
                    RefreshState();
                    Render();
                    return;
                }
                float k = dock.UiScale > 0f ? dock.UiScale : 1f;
                float cy = trackRect.Y + trackRect.Height / 2f;
                float pad = 14f * k;
                if (e.X >= trackRect.X - pad && e.X <= trackRect.Right + pad && e.Y >= cy - pad && e.Y <= cy + pad)
                {
                    dragging = true;
                    SetLevelFromUser(LevelFromX(e.X));
                    return;
                }
                CloseFlyout();
            }

            private void FlyoutMouseMove(object sender, MouseEventArgs e)
            {
                if (!dragging) { return; }
                lastInteract = Environment.TickCount;
                SetLevelFromUser(LevelFromX(e.X));
            }

            private void FlyoutMouseUp(object sender, MouseEventArgs e)
            {
                dragging = false;
                lastInteract = Environment.TickCount;
            }

            private void TimerTick(object sender, EventArgs e)
            {
                try
                {
                    if (!Visible) { timer.Stop(); return; }
                    bool esc = (Native.GetAsyncKeyState(0x1B) & 0x8000) != 0;
                    if (esc && !escDown) { CloseFlyout(); return; }
                    escDown = esc;
                    bool lmb = (Native.GetAsyncKeyState(0x01) & 0x8000) != 0;
                    if (lmb && !lmbDown)
                    {
                        Point cur = PointToClient(Cursor.Position);
                        if (!ClientRectangle.Contains(cur)) { CloseFlyout(); return; }
                        lastInteract = Environment.TickCount;
                    }
                    lmbDown = lmb;
                    if (!dragging && Environment.TickCount - lastInteract > 20000) { CloseFlyout(); }
                }
                catch (Exception) { }
            }

            internal void CloseFlyout()
            {
                lastCloseTick = Environment.TickCount;
                dragging = false;
                try { timer.Stop(); } catch (Exception) { }
                try { if (Visible) { Hide(); } } catch (Exception) { }
                try { dock.AfterVolumeFlyoutClosed(); } catch (Exception) { }
            }
        }

        private void SystemTrayClick(Item item, bool right)
        {
            try { SystemTrayClickInner(item, right); }
            finally
            {
                TrayHost.RestoreCursor();
                // No flyout/menu was seen during the attempt: keep the
                // bar up only briefly (a flyout that is still opening
                // gets seen by the edge watcher, which then holds it
                // until dismissal). A full-length hold would leave the
                // topmost stock bar covering the dock's own glyphs.
                // Right-clicks show our own menu and never touch the
                // stock bar at all, so no hold bookkeeping for them.
                if (!right && !holdSawFlyout && holdTaskbarSince != DateTime.MinValue)
                {
                    holdTaskbarUntil = DateTime.Now.AddSeconds(2);
                    Taskbar.HoldFor(TimeSpan.FromSeconds(2));
                }
            }
        }

        // Delivery already happened: the flyout is on its way and
        // is an independent top-level window, so the bar goes
        // straight back to sleep instead of staying shown-parked
        // (visible for a second on shells that restore its full
        // rect while shown) until the flyout is dismissed.
        // Anchoring continues on its own deadline.
        private void ReleaseBarHold()
        {
            holdTaskbarUntil = DateTime.MinValue;
            holdTaskbarSince = DateTime.MinValue;
            Taskbar.ReleaseHold();
        }

        private void SystemTrayClickInner(Item item, bool right)
        {
            // Right-click: our own menu, immediately. No stock-bar
            // show, no synthesized clicks at hidden taskbar buttons,
            // no cursor movement -- that delivery path made the dock
            // vanish and the mouse roam to the hidden bar on its own.
            if (right) { ShowTrayMenu(item); return; }
            Guid guid = (item.Kind == "net" || item.Kind == "wnet") ? TrayHost.NetworkGuid : TrayHost.VolumeGuid;
            // Stock flyouts anchor to the (hidden) taskbar button at
            // the right edge; the user expects them above our icon.
            // Remember this icon's top-center and let the edge watcher
            // move the flyout there while it is open.
            flyoutAnchorX = dockScreenLeft + item.Area.X + item.Area.Width / 2;
            flyoutAnchorY = dockScreenTop + item.Area.Y;
            flyoutAnchored = true;
            // The anchoring window runs for the whole attempt, but
            // the stock bar itself is only held up (shown parked at
            // the edge) for the button-click fallbacks below: the
            // protocol paths (ms-availablenetworks:, ms-controlcenter:)
            // never touch the bar, so holding it
            // there only flashed it on screen for a second. The edge
            // watcher releases everything once the flyout has been
            // seen and dismissed again.
            anchorUntil = DateTime.Now.AddSeconds(8);
            holdSawFlyout = false;
            flyoutHwnd = IntPtr.Zero;
            if (!right && (item.Kind == "net" || item.Kind == "wnet"))
            {
                // Proven on Windows 10 and 11 alike: the shell protocol
                // opens the real networks surface (flyout / Quick
                // Settings) directly, taskbar parked or not -- the bar
                // is never shown on-screen for this. Move the flyout
                // onto our icon the instant it appears: it must never
                // be seen at the stock bottom-right first.
                try { Process.Start("ms-availablenetworks:"); try { TrayHost.LogTray("network: ms-availablenetworks launched"); } catch (Exception) { } AnchorFlyoutBriefly(); return; }
                catch (Exception) { }
            }
            if (!right && item.Kind == "vol")
            {
                // Speaker click opens the Volume Mixer (the per-app sliders
                // surface), never the stock bar: no hold, no synthesized
                // clicks, no cursor movement. If sndvol cannot start, our
                // own CoreAudio flyout opens above the icon instead.
                try { Start("sndvol.exe"); TrayHost.LogTray("volume: mixer opened"); }
                catch (Exception) { ShowVolumeFlyout(item); }
                return;
            }
            // Fallbacks against the parked (off-screen) bar: realized
            // for delivery, never visible. Every success anchors the
            // flyout onto our icon immediately. Only these searches
            // and clicks need the bar held up; the protocol paths
            // above returned without ever touching it.
            holdTaskbarUntil = DateTime.Now.AddSeconds(8);
            holdTaskbarSince = DateTime.Now;
            Taskbar.HoldFor(TimeSpan.FromSeconds(8));
            if (host != null && host.ClickSystemButton(guid, right)) { ReleaseBarHold(); AnchorFlyoutBriefly(); return; }
            if (host != null && host.ClickAccessibleButton(guid, right)) { ReleaseBarHold(); AnchorFlyoutBriefly(); return; }
            if (host != null && host.ClickToolbarButton(guid, right)) { ReleaseBarHold(); AnchorFlyoutBriefly(); return; }
            if (host != null && host.ClickByGuid(guid, right, Cursor.Position)) { ReleaseBarHold(); AnchorFlyoutBriefly(); return; }
            if (!right && notifications != null) { notifications.ShowPanel(); }
        }

        // Right-click menu for the globe/speaker icons: our own menu
        // opening above the icon. The stock buttons' context menus
        // cannot be reached invisibly (no UIA invoke for them; the
        // synthesized-click route moved the user's cursor and lost
        // the dock), so right-click delivers the equivalent surfaces
        // directly and leaves the stock bar completely alone.
        private void ShowTrayMenu(Item item)
        {
            ContextMenuStrip menu = new ContextMenuStrip();
            if (item.Kind == "net" || item.Kind == "wnet")
            {
                menu.Items.Add("Available networks", null, delegate { SystemTrayClick(item, false); });
                menu.Items.Add("Network settings", null, delegate { Start("ms-settings:network"); });
                menu.Items.Add("Network Connections", null, delegate { Start("ncpa.cpl"); });
            }
            else
            {
                menu.Items.Add("Open sound settings", null, delegate { Start("ms-settings:sound"); });
                menu.Items.Add("Volume mixer", null, delegate { Start("sndvol.exe"); });
                menu.Items.Add("Playback devices", null, delegate { Start("mmsys.cpl"); });
            }
            Native.SetForegroundWindow(Handle);
            menuOpen = true;
            menu.Closed += delegate { menuOpen = false; };
            Point top = PointToScreen(new Point(item.Area.X + item.Area.Width / 2, item.Area.Y));
            Size pref = menu.GetPreferredSize(new Size(Width, Height));
            if (pref.Width > 0)
            {
                Rectangle area = Screen.PrimaryScreen.WorkingArea;
                int x = Math.Max(area.Left, Math.Min(top.X - pref.Width / 2, area.Right - pref.Width));
                menu.Show(new Point(x, top.Y - S(2)), ToolStripDropDownDirection.AboveRight);
            }
            else
            {
                menu.Show(Cursor.Position, ToolStripDropDownDirection.AboveRight);
            }
        }

        private void ShowMenu(Item item)
        {
            ContextMenuStrip menu = new ContextMenuStrip();
            if (item.Kind == "z")
            {
                menu.Items.Add("Task Manager", null, delegate { Start("taskmgr.exe"); });
                menu.Items.Add("Settings", null, delegate { Start("ms-settings:"); });
                menu.Items.Add("File Explorer", null, delegate { Start("explorer.exe"); });
                menu.Items.Add("Check for updates", null, delegate { CheckUpdatesManually(); });
                menu.Items.Add("Z LAG Dock settings", null, delegate { Process.Start(TrayHost.ToolExe(), "--settings"); });
            }
            else if (item.Kind == "app")
            {
                App app = item.App;
                if (app.Members != null)
                {
                    menu.Items.Add("Open folder", null, delegate { ShowFolderPopup(app, item); });
                    menu.Items.Add("Ungroup folder", null, delegate { UngroupFolder(app.Key); });
                }
                if (!app.Key.StartsWith("title:") && app.Path.Length > 0)
                {
                    menu.Items.Add("Open new window", null, delegate { Start(app.Path); });
                    menu.Items.Add(app.Pinned ? "Unpin from dock" : "Pin to dock", null, delegate
                    {
                        if (app.Pinned) { pins.RemoveAll(delegate(string p) { return p.ToLowerInvariant() == app.Key; }); }
                        else { pins.Add(app.Path); }
                        SavePins();
                        signature = "";
                    });
                }
                if (app.Windows.Count > 0)
                {
                    menu.Items.Add("Close", null, delegate
                    {
                        foreach (IntPtr w in app.Windows) { Native.PostMessage(w, 0x10, IntPtr.Zero, IntPtr.Zero); }
                    });
                }
            }
            else if (item.Kind == "wsys")
            {
                menu.Items.Add("Task Manager", null, delegate { Start("taskmgr.exe"); });
                menu.Items.Add("Resource Monitor", null, delegate { Start("resmon.exe"); });
            }
            else if (item.Kind == "wbat")
            {
                menu.Items.Add("Power and battery settings", null, delegate { Start("ms-settings:power"); });
                menu.Items.Add("Power options", null, delegate { Start("powercfg.cpl"); });
            }
            else if (item.Kind == "wwx")
            {
                menu.Items.Add("Weather forecast", null, delegate { Start("https://wttr.in"); });
                menu.Items.Add("Weather app", null, delegate { Start("msnweather:"); });
            }
            else if (item.Kind == "clock")
            {
                menu.Items.Add("Date and time settings", null, delegate { Start("ms-settings:dateandtime"); });
                menu.Items.Add("Notifications", null, delegate { if (notifications != null) { notifications.ShowPanel(); } });
            }
            else if (item.Kind == "net" || item.Kind == "vol" || item.Kind == "wnet")
            {
                menu.Dispose();
                ShowTrayMenu(item);
                return;
            }
            if (menu.Items.Count == 0) { return; }
            Native.SetForegroundWindow(Handle);
            menuOpen = true;
            menu.Closed += delegate { menuOpen = false; };
            // Shown like a Windows menu: WinForms menus follow the OS menu
            // animation setting themselves (animated where it is on, instant
            // where it is off) -- either way the menu works the same. The
            // menu opens centred above the icon it belongs to (its bottom
            // edge just over the icon's top edge), clamped to the screen,
            // instead of anchored at the exact click point.
            Point top = PointToScreen(new Point(item.Area.X + item.Area.Width / 2, item.Area.Y));
            Size pref = menu.GetPreferredSize(new Size(Width, Height));
            if (pref.Width > 0)
            {
                Rectangle area = Screen.PrimaryScreen.WorkingArea;
                int x = Math.Max(area.Left, Math.Min(top.X - pref.Width / 2, area.Right - pref.Width));
                menu.Show(new Point(x, top.Y - S(2)), ToolStripDropDownDirection.AboveRight);
            }
            else
            {
                menu.Show(Cursor.Position, ToolStripDropDownDirection.AboveRight);
            }
        }

        protected override void WndProc(ref Message m)
        {
            // A restarted Explorer (or a display change) brings its taskbar
            // back at once; hide it now instead of waiting for the next tick.
            if (m.Msg == taskbarCreated || m.Msg == 0x007E) { signature = ""; Taskbar.Hide(); }   // Explorer restarted or display changed
            base.WndProc(ref m);
        }

        public void Open()
        {
            // First, before anything slow below (the tray announcement can
            // make Explorer recreate its taskbar, the Windows-key hook
            // waits for its thread): the stock taskbar must not be visible
            // at any point once our process is running. The supervisor has
            // already been hiding it since it started; this covers a child
            // started directly.
            Taskbar.Hide();
            Show();
            host = new TrayHost();
            // Our own status glyphs already show network/volume/power, so
            // Explorer's copies of those tray icons are not shown again.
            host.HideSystemStatus = showStatus;
            notifications = new Notifications(scale);
            UseOwnStart(true);
            // Explorer shows its auto-hide taskbar the moment the pointer
            // reaches the bottom edge, which is also where the dock waits.
            // Checking every 25 ms (25x faster than the 500 ms main tick,
            // 4x faster than the previous 100 ms edge tick) keeps any flash
            // of it to a frame or two; the checks themselves are a couple of
            // FindWindow calls. The same fast tick also raises the dock at
            // the edge without a visible delay.
            extDragTimer.Interval = 30;
            extDragTimer.Tick += delegate
            {
                if (extDragKey == null) { extDragTimer.Stop(); return; }
                extDragPoint = PointToClient(Cursor.Position);
                if ((Native.GetAsyncKeyState(0x1B) & 0x8000) != 0) { CancelFolderDrag(); return; }
                if ((Native.GetAsyncKeyState(0x01) & 0x8000) == 0) { FinishFolderDrag(); return; }
                Draw();
            };
            mediaTimer.Interval = 120;
            mediaTimer.Tick += delegate
            {
                if (MediaMeter.Active && !hidden && !covered) { Draw(); }
                else { mediaTimer.Stop(); }
            };
            edge.Interval = 25;
            edge.Tick += delegate
            {
                // While a tray click's hold is active, tick fast so a
                // flyout is re-anchored onto our icon within a frame
                // or two of appearing (never visibly at the stock
                // bottom-right position first).
                edge.Interval = DateTime.Now < holdTaskbarUntil || DateTime.Now < anchorUntil ? 10 : 25;
                if (DateTime.Now >= holdTaskbarUntil && DateTime.Now >= anchorUntil) { Taskbar.Hide(); }
                else if (DateTime.Now < anchorUntil)
                {
                    // Once a flyout/menu has been seen, release as soon
                    // as the foreground leaves it again, instead of
                    // waiting for the deadlines. (Before any flyout was
                    // seen a fallback hold must stay: the button search
                    // itself needs the taskbar shown.)
                    IntPtr fgH = Native.GetForegroundWindow();
                    bool flyout = IsFlyoutClass(Native.ClassOf(fgH)) || (flyoutHwnd != IntPtr.Zero && fgH == flyoutHwnd);
                    if (flyout)
                    {
                        holdSawFlyout = true;
                        flyoutHwnd = fgH;
                        RepositionFlyout(fgH);
                    }
                    else if (holdSawFlyout)
                    {
                        holdTaskbarUntil = DateTime.MinValue;
                        holdTaskbarSince = DateTime.MinValue;
                        anchorUntil = DateTime.MinValue;
                        flyoutHwnd = IntPtr.Zero;
                        holdSawFlyout = false;
                        Taskbar.ReleaseHold();
                        Taskbar.Hide();
                    }
                    // Even while the flyout is not foreground (its
                    // open animation), keep it glued to our icon -- it
                    // must not appear at the bottom edge, not even for
                    // a few frames. Tracked by handle once seen, so a
                    // flyout of any window class stays anchored.
                    if (flyoutAnchored && DateTime.Now < anchorUntil)
                    {
                        IntPtr fh = flyoutHwnd;
                        if (fh == IntPtr.Zero || !Native.IsWindowVisible(fh)) { fh = FindFlyout(); }
                        if (fh != IntPtr.Zero) { flyoutHwnd = fh; RepositionFlyout(fh); }
                    }
                }
                if (covered && hidden && Wanted()) { covered = false; SetHidden(false); }
                else if (!hidden) { RaiseDock(); }
            };
            edge.Start();
            Tick();
            MaybeOfferUpdate();
        }
    }

    internal static class Program
    {
        private static void Log(Exception e)
        {
            File.WriteAllText(System.IO.Path.Combine(System.IO.Path.GetTempPath(), "zlagdock.log"), e.ToString());
        }

        // The hosted loader is one-shot: once the dock exists its
        // job is done. End any ZLagDockLoader process still hanging
        // around (a straggler from an older watch-mode install that
        // a file-only update never restarted, a hung one-shot, a
        // manual re-run) so Task Manager never shows a separate
        // loader process. Best effort; never throws.
        internal static void KillStaleLoaders()
        {
            try
            {
                foreach (Process stale in Process.GetProcessesByName("ZLagDockLoader"))
                {
                    using (stale)
                    {
                        try { stale.Kill(); } catch (Exception) { }
                    }
                }
            }
            catch (Exception) { }
        }

        [STAThread]
        private static void Main(string[] args)
        {
            Native.DpiAware();
            AppDomain.CurrentDomain.UnhandledException += delegate(object sender, UnhandledExceptionEventArgs e) { Log((Exception)e.ExceptionObject); Environment.Exit(1); };
            try { Run(args); }
            catch (Exception e) { Log(e); Environment.ExitCode = 1; }
        }

        // Like Explorer, the dock comes back by itself if it crashes or is killed.
        private static void Supervise(string[] args, EventWaitHandle stop)
        {
            bool first;
            using (new Mutex(true, "Local\\ZLagDockSupervisor", out first))
            {
                if (!first) { return; }
                stop.Reset();
                // Total replacement starts here, not when the dock window
                // is drawn: hide the Windows taskbar and switch its
                // banners off right now, and keep hiding the taskbar on a
                // watcher thread for our whole lifetime. The watcher
                // covers the gaps a window cannot: while the child is
                // still starting (two process launches after logon) and
                // while it restarts after a crash. Without it the stock
                // taskbar flashes for about a second at every sign-in --
                // Explorer shows it as the shell starts, before the
                // scheduled task has launched the dock and the dock's own
                // edge timer has begun. (That launch latency itself cannot
                // be beaten without replacing the Explorer shell, which
                // would break the desktop and File Explorer; from the
                // first moment this process runs, the taskbar is gone and
                // stays gone.) A glass-only run (--glass without --dock)
                // keeps the Windows taskbar on purpose, so none of this
                // applies there.
                if (Array.IndexOf(args, "--dock") >= 0)
                {
                    Taskbar.Hide();
                    Banners.SuppressGlobal();
                    Thread watcher = new Thread(delegate()
                    {
                        // Never die and never block: a failed tray lookup
                        // is retried on the next turn, and the stop handle
                        // being disposed during exit just ends the loop.
                        // The main thread meanwhile owns the child process
                        // lifecycle, so a stuck watcher could not wedge it.
                        while (true)
                        {
                            bool stopped;
                            try { stopped = stop.WaitOne(25); }
                            catch (ObjectDisposedException) { return; }
                            if (stopped) { return; }
                            try { if (Taskbar.HeldActive) { Taskbar.ShowLight(); } else { Taskbar.Hide(); } }
                            catch (Exception) { }
                        }
                    });
                    watcher.IsBackground = true;
                    watcher.Name = "ZLagDockTaskbarWatch";
                    watcher.Start();
                }
                List<DateTime> failures = new List<DateTime>();
                while (!stop.WaitOne(0))
                {
                    using (Process child = Process.Start(Application.ExecutablePath, string.Join(" ", args) + " --child"))
                    {
                        child.WaitForExit();
                        if (child.ExitCode == 2) { continue; }   // settings changed
                    }
                    failures.RemoveAll(delegate(DateTime t) { return t < DateTime.Now.AddMinutes(-2); });
                    failures.Add(DateTime.Now);
                    // Keep trying, more slowly if it keeps failing.
                    stop.WaitOne(failures.Count > 4 ? 30000 : 1500);
                }
            }
        }

        private static void Run(string[] args)
        {
            List<string> options = new List<string>(args);
            if (options.Contains("--restore")) { TraySubclass.SignalRestore(); Thread.Sleep(800); Taskbar.RestoreOnScreen(); Banners.Restore(); return; }
            if (options.Contains("--settings"))
            {
                bool only;
                using (new Mutex(true, "Local\\ZLagDockSettings", out only))
                {
                    if (!only) { return; }
                    Native.SetProcessDPIAware();
                    Application.EnableVisualStyles();
                    Application.Run(new SettingsForm());
                }
                return;
            }
            using (EventWaitHandle stop = new EventWaitHandle(false, EventResetMode.ManualReset, "Local\\ZLagDockStop"))
            {
                if (options.Contains("--stop")) { TraySubclass.SignalRestore(); KillStaleLoaders(); stop.Set(); return; }
                if (!options.Contains("--child")) { Supervise(args, stop); return; }
                bool first;
                using (new Mutex(true, "Local\\ZLagDock", out first))
                {
                    if (!first) { return; }
                    // Hide the stock taskbar and its banners before any
                    // window or timer work (the supervisor watcher normally
                    // beats us to it; this covers a directly started child).
                    KillStaleLoaders();
                    if (options.Contains("--dock")) { Taskbar.Hide(); Banners.SuppressGlobal(); }
                    Native.SetProcessDPIAware();
                    Application.EnableVisualStyles();
                    // Must be set before the first window exists.
                    Application.SetUnhandledExceptionMode(UnhandledExceptionMode.CatchException);
                    Glass glass = options.Contains("--glass") ? new Glass() : null;
                    Dock dock = options.Contains("--dock") ? new Dock() : null;
                    System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer();
                    timer.Interval = 500;
                    DateTime settings = Settings.Stamp;
                    timer.Tick += delegate
                    {
                        if (stop.WaitOne(0)) { Application.ExitThread(); return; }
                        if (Settings.Stamp != settings) { Environment.ExitCode = 2; Application.ExitThread(); return; }
                        if (dock != null) { dock.Tick(); }
                        if (glass != null) { glass.Apply(); }
                    };
                    // A failing dock exits and the supervisor starts a fresh one.
                    Application.ThreadException += delegate(object sender, ThreadExceptionEventArgs e) { Log(e.Exception); Environment.ExitCode = 1; Application.ExitThread(); };
                    try
                    {
                        if (dock != null) { dock.Open(); }
                        timer.Start();
                        Application.Run();
                    }
                    catch (Exception e) { Log(e); Environment.ExitCode = 1; }
                    finally
                    {
                        if (dock != null) { dock.Release(stop.WaitOne(0)); }
                        if (glass != null) { glass.Restore(); }
                    }
                }
            }
        }
    }
}
