// Z LAG Dock, hosted inside explorer.exe (StartAllBack-style).
//
// Compiled (with the rest of the dock sources) into ZLagDockHost.dll
// and loaded into explorer.exe by the one-shot ZLagDockLoader
// (src/zlag_inject.cs), which runs HostEntry.RunHost there; the
// COM deskband registration is kept as an alternative host. The
// dock then runs in-process: the band's window is detached from the
// taskbar frame and shown as our own top-level dock, the stock
// taskbar is hidden, and a watcher thread keeps it hidden -- the
// same behaviour as the .exe supervisor, minus the separate
// process. Uninstalling unregisters the band and restarts Explorer.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

namespace ZLag
{
    [ComImport, Guid("00000114-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IOleWindowZ
    {
        [PreserveSig] int GetWindow(out IntPtr phwnd);
    }

    [ComImport, Guid("BDB57FF1-30CE-11D2-85F8-00C04FC2A8E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IDockingWindowZ : IOleWindowZ
    {
        [PreserveSig] int ContextSensitiveHelp([MarshalAs(UnmanagedType.Bool)] bool fEnterMode);
        [PreserveSig] int ShowDW([MarshalAs(UnmanagedType.Bool)] bool fShow);
        [PreserveSig] int ResizeBorderDW(ref RectZ prc, [MarshalAs(UnmanagedType.IUnknown)] object puiObject, [MarshalAs(UnmanagedType.Bool)] bool bReserved);
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct RectZ { public int Left, Top, Right, Bottom; }

    [ComImport, Guid("EB0FE172-1A80-11D2-A55E-00C04FD72B00"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IDeskBandZ : IDockingWindowZ
    {
        [PreserveSig] int GetBandInfo(uint dwBandID, uint dwViewMode, ref DeskBandInfoZ pdbi);
    }

    [StructLayout(LayoutKind.Sequential, Pack = 8)]
    public struct DeskBandInfoZ
    {
        public uint dwMask;
        public int MinX, MinY, MaxX, MaxY, IntegralX, IntegralY, GrowX, GrowY;
        public uint dwStateMask;
        public uint wID;
        public IntPtr pszTitle;
    }

    [ComImport, Guid("0000010C-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IPersistZ
    {
        [PreserveSig] int GetClassID(out Guid pClassID);
    }

    [ComImport, Guid("00000109-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IPersistStreamZ : IPersistZ
    {
        [PreserveSig] int IsDirty();
        [PreserveSig] int Load(IntPtr pStm);
        [PreserveSig] int Save(IntPtr pStm, [MarshalAs(UnmanagedType.Bool)] bool fClearDirty);
        [PreserveSig] int GetSizeMax(out long pcbSize);
    }

    [ComImport, Guid("FC4801A3-2BA9-11CF-A229-00AA003D02F1"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IObjectWithSiteZ
    {
        [PreserveSig] int SetSite([MarshalAs(UnmanagedType.IUnknown)] object pUnkSite);
        [PreserveSig] int GetSite(ref Guid riid, [MarshalAs(UnmanagedType.IUnknown)] out object ppvSite);
    }

    // OLECMD as the shell passes it to IOleCommandTarget::QueryStatus.
    [StructLayout(LayoutKind.Sequential)]
    public struct OleCmdZ
    {
        public uint cmdID;
        public uint cmdf;
    }

    // IOleCommandTarget (B722B405-4804-11D2-BCE5-00C04F68BAA7): the
    // interface Explorer talks to when it creates us as a shell
    // service object at startup. QI for it must succeed or Explorer
    // unloads the DLL again immediately. Commands arrive in the
    // CGID_ShellServiceObject group: 2 = open/init, 3 = close.
    [ComVisible(true)]
    [ComImport, Guid("B722B405-4804-11D2-BCE5-00C04F68BAA7"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    public interface IOleCommandTargetZ
    {
        [PreserveSig] int QueryStatus(IntPtr pguidCmdGroup, uint cCmds, [In, Out] OleCmdZ[] prgCmds, IntPtr pCmdText);
        [PreserveSig] int Exec(IntPtr pguidCmdGroup, uint nCmdID, uint nCmdexecopt, IntPtr pvaIn, IntPtr pvaOut);
    }

    [ComVisible(true)]
    [Guid("7C3A9E52-4D6B-4F1A-9E8D-2B5C6A7D8E9F")]
    [ClassInterface(ClassInterfaceType.None)]
    [ProgId("ZLagDock.DeskBand")]
    // No [ThreadingModel] here: .NET has no such attribute and RegAsm
    // registers managed classes as "Both", which is fine -- Explorer
    // creates shell service objects on its main (STA) thread anyway.
    public sealed class DeskBand : IDeskBandZ, IPersistStreamZ, IObjectWithSiteZ, IOleCommandTargetZ
    {
        private const int S_OK = 0;
        private const int S_FALSE = 1;
        private const int E_NOINTERFACE = unchecked((int)0x80004002);

        private static readonly Guid BandGuid = new Guid("7C3A9E52-4D6B-4F1A-9E8D-2B5C6A7D8E9F");
        // CGID_ShellServiceObject (shlguid.h): command group for shell
        // service objects; command 2 = open/init, 3 = close.
        private static readonly Guid CgidShellServiceObject = new Guid("000214D2-0000-0000-C000-000000000046");
        private const int OLECMDERR_NOTSUPPORTED = unchecked((int)0x80040100);
        private const int OLECMDERR_UNKNOWNGROUP = unchecked((int)0x80040101);
        private const int E_FAIL = unchecked((int)0x80004005);
        // Keeps this instance (and thus the loaded assembly) alive for
        // the shell lifetime; Explorer also holds its own COM ref.
        private static DeskBand keepAlive;
        private static readonly object Gate = new object();
        private static bool started;
        private static int hostedStartTick;   // TickCount of (last) StartDock claim
        private static Dock dock;
        private static IntPtr site;

        [DllImport("user32.dll")] private static extern IntPtr GetParent(IntPtr w);
        [DllImport("user32.dll")] private static extern IntPtr SetParent(IntPtr w, IntPtr parent);
        [DllImport("user32.dll")] private static extern bool SetWindowPos(IntPtr w, IntPtr after, int x, int y, int cx, int cy, uint flags);

        public DeskBand()
        {
            LogSso("ctor enter");
            keepAlive = this;
            Log("DeskBand created");
            // Whichever shell host creates us first -- deskband,
            // shell service object, or browser helper object --
            // starts the dock. Explorer creates all of these on its
            // main thread while the shell starts.
            StartDock();
        }

        // IOleCommandTarget: Explorer creates this class as a shell
        // service object at startup (enrolled under ShellServiceObjects
        // with AutoStart) and sends OPEN (2) in the
        // CGID_ShellServiceObject group. The constructor already
        // started the dock; StartDock is single-guarded, so this is a
        // no-op confirmation. CLOSE (3) needs nothing: the shell is
        // going away. Runs on Explorer's main thread, returns at once.
        public int QueryStatus(IntPtr pguidCmdGroup, uint cCmds, OleCmdZ[] prgCmds, IntPtr pCmdText)
        {
            try
            {
                if (pguidCmdGroup == IntPtr.Zero || prgCmds == null) { return OLECMDERR_UNKNOWNGROUP; }
                Guid group = (Guid)Marshal.PtrToStructure(pguidCmdGroup, typeof(Guid));
                if (group != CgidShellServiceObject) { return OLECMDERR_UNKNOWNGROUP; }
                for (int i = 0; i < prgCmds.Length && i < cCmds; i++)
                {
                    if (prgCmds[i].cmdID == 2 || prgCmds[i].cmdID == 3)
                    {
                        prgCmds[i].cmdf = 1 | 2;   // OLECMDF_SUPPORTED | OLECMDF_ENABLED
                    }
                }
                return S_OK;
            }
            catch (Exception) { return OLECMDERR_NOTSUPPORTED; }
        }

        public int Exec(IntPtr pguidCmdGroup, uint nCmdID, uint nCmdexecopt, IntPtr pvaIn, IntPtr pvaOut)
        {
            try
            {
                if (pguidCmdGroup == IntPtr.Zero) { return OLECMDERR_UNKNOWNGROUP; }
                Guid group = (Guid)Marshal.PtrToStructure(pguidCmdGroup, typeof(Guid));
                if (group != CgidShellServiceObject) { return OLECMDERR_UNKNOWNGROUP; }
                LogSso("Exec id=" + nCmdID);
                if (nCmdID == 2) { Log("sso: OPEN"); StartDock(); return S_OK; }
                if (nCmdID == 3) { Log("sso: CLOSE"); return S_OK; }
                return OLECMDERR_NOTSUPPORTED;
            }
            catch (Exception e) { Log("sso Exec err " + e); return E_FAIL; }
        }

        internal static void Log(string text)
        {
            // Explorer's environment may resolve %TEMP% somewhere the
            // reader does not look, so write to every plausible temp
            // directory that accepts the append.
            string line = DateTime.Now.ToString("HH:mm:ss") + " " + text + "\r\n";
            List<string> dirs = new List<string>(TempDirs());
            foreach (string dir in dirs)
            {
                if (string.IsNullOrEmpty(dir)) { continue; }
                try { File.AppendAllText(Path.Combine(dir, "zlagdock-hosted.log"), line); } catch (Exception) { }
            }
        }

        private static void Log(Exception e) { Log("ERR " + e); }

        // SSO lifecycle log: ctor/Exec/StartDock steps, so a
        // sign-in log shows whether Explorer created us at
        // all, called OPEN, or we failed during early shell
        // startup. Never throws (called from the ctor).
        internal static void LogSso(string text)
        {
            try
            {
                string line = DateTime.Now.ToString("HH:mm:ss.fff") + " " + text + "\r\n";
                foreach (string dir in TempDirs())
                {
                    if (string.IsNullOrEmpty(dir)) { continue; }
                    try { File.AppendAllText(Path.Combine(dir, "zlagdock-sso.log"), line); } catch (Exception) { }
                }
            }
            catch (Exception) { }
        }

        internal static string[] TempDirs()
        {
            List<string> dirs = new List<string>();
            try { dirs.Add(Path.GetTempPath()); } catch (Exception) { }
            try { dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Temp")); } catch (Exception) { }
            try { dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "AppData", "Local", "Temp")); } catch (Exception) { }
            try { dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows), "Temp")); } catch (Exception) { }
            try { dirs.Add(Environment.GetFolderPath(Environment.SpecialFolder.Windows)); } catch (Exception) { }
            return dirs.ToArray();
        }

        private static void LogTrayState(string when)
        {
            try
            {
                IntPtr w = Taskbar.Window;
                Native.Rect r;
                string rect = Native.GetWindowRect(w, out r) ? (r.Left + "," + r.Top + "-" + r.Right + "," + r.Bottom) : "?";
                Log("tray " + when + " hwnd=0x" + w.ToInt64().ToString("X") +
                    " visible=" + (w != IntPtr.Zero && Native.IsWindowVisible(w)) + " rect=" + rect);
            }
            catch (Exception e) { Log("tray state err " + e.Message); }
        }

        // Runs once, on Explorer's main thread (the band is created
        // there): hide the stock taskbar, keep it hidden from a
        // watcher thread, and open the dock exactly as the .exe
        // child does. No Application.Run -- Explorer's own message
        // loop pumps our timers and windows.
        internal static void StartDock()
        {
            lock (Gate)
            {
                if (started) { return; }
                started = true;
            }
            hostedStartTick = Environment.TickCount;
            try
            {
                LogSso("StartDock enter");
                Log("hosted start (pid " + System.Diagnostics.Process.GetCurrentProcess().Id + ")");
                // The loader's job is done the moment we exist:
                // clear any straggler so no separate ZLagDockLoader
                // process ever lingers in Task Manager.
                Program.KillStaleLoaders();
                // The dock only writes its layout file if it already
                // exists (the exe-mode test pre-creates it). In hosted
                // mode nobody does, and Explorer's %TEMP% resolution may
                // differ from any reader's, so create it everywhere.
                foreach (string dir in TempDirs())
                {
                    try { File.WriteAllText(Path.Combine(dir, "zlagdock-layout.txt"), ""); } catch (Exception) { }
                    try { File.WriteAllText(Path.Combine(dir, "zlagdock-start.txt"), ""); } catch (Exception) { }
                }
                Taskbar.Hide();
                LogTrayState("after first hide");
                Banners.SuppressGlobal();
                ManualResetEvent stop = new ManualResetEvent(false);
                bool watchErrLogged = false;
                int watchIterations = 0;
                bool? lastTrayVisible = null;
                Thread watcher = new Thread(delegate()
                {
                    while (true)
                    {
                        bool stopped;
                        try { stopped = stop.WaitOne(25); }
                        catch (ObjectDisposedException) { return; }
                        if (stopped) { return; }
                        watchIterations++;
                        try
                        {
                            if (!TraySubclass.Retired)
                            {
                                if (Taskbar.HeldActive) { if (!TraySubclass.Active) { Taskbar.ShowLight(); } }
                                // Even with the subclass installed, keep parking a bar
                                // that is still painted on-screen: during shell startup
                                // the clamp can install before it takes effect, and the
                                // stock bar must never sit visible for seconds.
                                else if (!TraySubclass.Active || Taskbar.PrimaryOnScreen()) { Taskbar.Hide(); }
                            }
                        }
                        catch (Exception e)
                        {
                            if (!watchErrLogged) { watchErrLogged = true; Log("watcher err " + e); }
                        }
                        try
                        {
                            IntPtr tw = Taskbar.Window;
                            bool vis = tw != IntPtr.Zero && Native.IsWindowVisible(tw);
                            if (lastTrayVisible != null && vis != lastTrayVisible.Value)
                            {
                                Log("tray transition visible=" + vis + " held=" + Taskbar.HeldActive +
                                    " cursor=" + System.Windows.Forms.Cursor.Position.X + "," + System.Windows.Forms.Cursor.Position.Y);
                            }
                            lastTrayVisible = vis;
                        }
                        catch (Exception) { }
                        if (watchIterations == 80) { LogTrayState("watcher ~2s"); }
                        if (watchIterations == 200)
                        {
                            foreach (string dir in TempDirs())
                            {
                                try
                                {
                                    FileInfo fi = new FileInfo(Path.Combine(dir, "zlagdock-layout.txt"));
                                    string kinds = "";
                                    if (fi.Exists && fi.Length > 0)
                                    {
                                        List<string> found = new List<string>();
                                        using (StreamReader reader = fi.OpenText())
                                        {
                                            string line;
                                            while ((line = reader.ReadLine()) != null)
                                            {
                                                string[] parts = line.Split('|');
                                                if (parts.Length > 0) { found.Add(parts[0]); }
                                            }
                                        }
                                        kinds = string.Join(",", found.ToArray());
                                    }
                                    Log("layout cand " + dir + " exists=" + fi.Exists + " len=" + (fi.Exists ? fi.Length : -1) + " kinds=[" + kinds + "]");
                                }
                                catch (Exception) { }
                            }
                        }
                    }
                });
                watcher.IsBackground = true;
                watcher.Name = "ZLagDockTaskbarWatch";
                watcher.Start();
                DateTime settingsStamp = DateTime.MinValue;
                try { settingsStamp = Settings.Stamp; } catch (Exception) { }
                System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer();
                timer.Interval = 500;
                timer.Tick += delegate
                {
                    try
                    {
                        // Fast cadence for the first seconds:
                        // while the shell is still starting
                        // (SSO created us before Shell_TrayWnd
                        // exists), re-Ensure at 25 ms so the
                        // clamp lands the instant the tray
                        // window appears; then relax to 500 ms.
                        timer.Interval = Environment.TickCount - hostedStartTick < 5000 ? 25 : 500;
                        try { TraySubclass.Ensure(); } catch (Exception) { }
                        try { if (TraySubclass.Active) { Dock.RemoveTrayLocHook(); } } catch (Exception) { }
                        // Self-heal: a dead/disposed dock form is
                        // recreated while the subclass clamp
                        // (static, independent of the form) stays
                        // installed -- never leave the user with
                        // no taskbar at all.
                        if ((dock == null || dock.IsDisposed) && !TraySubclass.Retired)
                        {
                            try
                            {
                                dock = new Dock();
                                dock.Open();
                                Banners.SuppressGlobal();
                                Log("hosted dock recreated (self-heal)");
                            }
                            catch (Exception e) { Log(e); }
                        }
                        // Settings reload: standalone restarts its child
                        // on a stamp change; hosted must recreate the
                        // dock, whose settings are read once at
                        // construction -- otherwise the Settings window
                        // writes a file nobody reads until sign-in.
                        DateTime now = DateTime.MinValue;
                        try { now = Settings.Stamp; } catch (Exception) { }
                        if (now != DateTime.MinValue && settingsStamp != DateTime.MinValue && now != settingsStamp)
                        {
                            settingsStamp = now;
                            // After a restore (--stop/--restore) the user
                            // has their stock taskbar back on purpose:
                            // recreating the dock here would hide it again
                            // and re-arm the hook machinery. Stay retired
                            // (the Tick below still runs and no-ops).
                            if (!TraySubclass.Retired)
                            {
                                Dock old = dock;
                                dock = null;
                                try { old.Release(false); } catch (Exception) { }
                                try { old.Retire(); } catch (Exception) { }
                                dock = new Dock();
                                dock.Open();
                                Banners.SuppressGlobal();
                                Log("hosted dock recreated for settings change");
                            }
                        }
                        if (dock != null) { dock.Tick(); }
                    }
                    catch (Exception e) { Log(e); }
                };
                timer.Start();
                // Create the dock LAST, after the watcher thread and
                // the self-healing timer above are running: when an
                // SSO start reaches us while the shell is still
                // initializing, Dock construction can throw (or the
                // shell is simply not ready yet). The watcher keeps
                // the stock bar hidden regardless, and the timer
                // recreates the dock on its next tick -- a failed
                // first attempt must never leave nothing running.
                try
                {
                    dock = new Dock();
                    dock.Open();
                    Log("hosted dock open");
                }
                catch (Exception e)
                {
                    Log("dock create failed; timer will retry: " + e);
                    dock = null;
                }
            }
            catch (Exception e)
            {
                Log(e);
                LogSso("StartDock FAILED");
                // A failed first attempt must not poison the
                // guard: the next create/OPEN retries clean.
                lock (Gate) { started = false; }
                try
                {
                    if (dock != null) { Dock broken = dock; dock = null; broken.Retire(); }
                }
                catch (Exception) { }
            }
        }

        // The band window must be our own top-level dock, not a child
        // of the taskbar frame (which we hide). Re-assert that every
        // time Explorer touches the band.
        private static void DetachTopLevel()
        {
            try
            {
                if (dock == null || !dock.IsHandleCreated) { return; }
                if (GetParent(dock.Handle) != IntPtr.Zero) { SetParent(dock.Handle, IntPtr.Zero); }
                SetWindowPos(dock.Handle, new IntPtr(-1), 0, 0, 0, 0, 0x13);   // TOPMOST, NOMOVE|NOSIZE|NOACTIVATE
            }
            catch (Exception e) { Log(e); }
        }

        public int GetWindow(out IntPtr phwnd)
        {
            StartDock();
            DetachTopLevel();
            phwnd = dock != null && dock.IsHandleCreated ? dock.Handle : IntPtr.Zero;
            return phwnd == IntPtr.Zero ? E_NOINTERFACE : S_OK;
        }

        public int ContextSensitiveHelp(bool fEnterMode) { return S_OK; }

        public int ShowDW(bool fShow)
        {
            StartDock();
            DetachTopLevel();
            return S_OK;
        }

        public int ResizeBorderDW(ref RectZ prc, object puiObject, bool bReserved) { return S_OK; }

        public int GetBandInfo(uint dwBandID, uint dwViewMode, ref DeskBandInfoZ pdbi)
        {
            pdbi.dwMask = 0x1 | 0x2 | 0x4;   // DBIM_MINSIZE | DBIM_MAXSIZE | DBIM_INTEGRALSIZE
            pdbi.MinX = 360; pdbi.MinY = 44;
            pdbi.MaxX = 4000; pdbi.MaxY = 240;
            pdbi.IntegralX = 1; pdbi.IntegralY = 1;
            pdbi.GrowX = 1; pdbi.GrowY = 1;
            pdbi.dwStateMask = 0;
            pdbi.wID = dwBandID;
            pdbi.pszTitle = IntPtr.Zero;
            return S_OK;
        }

        public int GetClassID(out Guid pClassID)
        {
            pClassID = BandGuid;
            return S_OK;
        }

        public int IsDirty() { return S_FALSE; }
        public int Load(IntPtr pStm) { return S_OK; }
        public int Save(IntPtr pStm, bool fClearDirty) { return S_OK; }

        public int GetSizeMax(out long pcbSize)
        {
            pcbSize = 0;
            return S_OK;
        }

        public int SetSite(object pUnkSite)
        {
            site = pUnkSite == null ? IntPtr.Zero : Marshal.GetIUnknownForObject(pUnkSite);
            return S_OK;
        }

        public int GetSite(ref Guid riid, out object ppvSite)
        {
            ppvSite = null;
            return E_NOINTERFACE;
        }
    }
    // Entry point for the injected loader: starts the dock on its
    // own STA thread inside Explorer (with its own message pump),
    // sharing DeskBand.StartDock with the COM hosts.
    public static class HostEntry
    {
        public static int RunHost(string argument)
        {
            DeskBand.Log("RunHost entered: " + argument);
            try
            {
                Thread thread = new Thread(HostThread);
                thread.SetApartmentState(ApartmentState.STA);
                thread.Name = "ZLagDockHost";
                thread.Start();
                return 1;
            }
            catch (Exception e)
            {
                DeskBand.Log("RunHost err " + e);
                return 0;
            }
        }

        private static void HostThread()
        {
            try
            {
                // The dock lives on this thread inside Explorer: a UI
                // exception must be logged and swallowed, never kill
                // the loop (or take Explorer's message pump down).
                Application.SetUnhandledExceptionMode(UnhandledExceptionMode.CatchException);
                Application.ThreadException += delegate(object sender, System.Threading.ThreadExceptionEventArgs e)
                {
                    DeskBand.Log("thread err " + e.Exception);
                };
                AppDomain.CurrentDomain.UnhandledException += delegate(object sender, UnhandledExceptionEventArgs e)
                {
                    DeskBand.Log("unhandled err " + e.ExceptionObject);
                };
                DeskBand.StartDock();
                Application.Run();
            }
            catch (Exception e) { DeskBand.Log("HostThread err " + e); }
        }
    }

}
