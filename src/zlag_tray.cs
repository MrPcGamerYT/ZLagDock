// Z LAG Dock tray: receives the notification-area icons that apps publish and
// shows them in the dock. Every message is passed on to Explorer's own tray, so
// the Windows taskbar keeps a complete copy and works again if the dock closes.
// Explorer's own network/volume/power copies are received and forwarded like
// everything else, but not shown a second time next to the dock's status
// glyphs (see HideSystemStatus).
using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Automation;

namespace ZLag
{
    internal sealed class TrayIcon
    {
        public IntPtr Window;
        public int Id, Callback, Version;
        public Guid Guid;
        public string Tip = "";
        public Bitmap Image;
        public bool Hidden;
    }

    internal sealed class TrayHost : IDisposable
    {
        private delegate IntPtr WindowProc(IntPtr w, int message, IntPtr wp, IntPtr lp);

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct WindowClass
        {
            public int Style; public WindowProc Proc; public int ClassExtra, WindowExtra;
            public IntPtr Instance, Icon, Cursor, Background; public string Menu, Name;
        }

        [StructLayout(LayoutKind.Sequential)] private struct CopyData { public IntPtr Kind; public int Size; public IntPtr Data; }
        [StructLayout(LayoutKind.Sequential)] private struct Rect32 { public int L, T, R, B; }

        [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern ushort RegisterClass(ref WindowClass c);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern IntPtr CreateWindowEx(int ex, string cls, string title, int style, int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr param);
        [DllImport("user32.dll")] private static extern bool DestroyWindow(IntPtr w);
        [DllImport("user32.dll")] private static extern IntPtr DefWindowProc(IntPtr w, int message, IntPtr wp, IntPtr lp);
        [DllImport("user32.dll")] private static extern bool SendNotifyMessage(IntPtr w, int message, IntPtr wp, IntPtr lp);
        [DllImport("user32.dll")] private static extern bool IsWindow(IntPtr w);
        [DllImport("user32.dll")] private static extern bool AllowSetForegroundWindow(uint pid);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] private static extern IntPtr GetModuleHandle(string name);

        private readonly List<TrayIcon> icons = new List<TrayIcon>();
        private readonly WindowProc procedure;   // kept alive for the native window
        private IntPtr window;

        public int Changes;                      // bumps whenever an icon changes
        // True while the dock draws its own network/volume/power glyphs:
        // Explorer publishes copies of those three icons to this host too,
        // and showing them as well duplicates the status icons (and clicking
        // the copies opens Explorer's stock notification centre).
        public bool HideSystemStatus;
        public IntPtr Handle { get { return window; } }

        public TrayHost()
        {
            procedure = Handle32;
            WindowClass c = new WindowClass();
            c.Proc = procedure;
            c.Instance = GetModuleHandle(null);
            c.Name = "Shell_TrayWnd";            // apps look the tray up by this name
            RegisterClass(ref c);
            window = CreateWindowEx(0x80 | 0x8, c.Name, "", unchecked((int)0x80000000), 0, 0, 0, 0,
                                    IntPtr.Zero, IntPtr.Zero, c.Instance, IntPtr.Zero);
            Raise();
            Announce();
        }

        // FindWindow returns the highest window of that name, so stay above Explorer's.
        public void Raise()
        {
            if (window != IntPtr.Zero) { Native.SetWindowPos(window, new IntPtr(-1), 0, 0, 0, 0, 0x13); }
        }

        // Ask running apps to publish their icons again.
        private static void Announce()
        {
            SendNotifyMessage(new IntPtr(0xFFFF), Native.RegisterWindowMessage("TaskbarCreated"), IntPtr.Zero, IntPtr.Zero);
        }

        public List<TrayIcon> Visible()
        {
            if (icons.RemoveAll(delegate(TrayIcon i) { return !IsWindow(i.Window); }) > 0) { Changes++; }
            List<TrayIcon> shown = new List<TrayIcon>();
            IntPtr tray = HideSystemStatus ? Taskbar.Window : IntPtr.Zero;
            foreach (TrayIcon icon in icons)
            {
                if (icon.Hidden || icon.Image == null) { continue; }
                if (HideSystemStatus && IsSystemStatus(icon, tray)) { continue; }
                shown.Add(icon);
            }
            return shown;
        }

        // Windows' own network/volume/power tray icons, by GUID. The GUID
        // is the one identifier that survives every difference between
        // Windows 10 (Explorer owns them) and Windows 11 (the shell hosts
        // them), every language, and every tooltip (a Wi-Fi name, "50%",
        // nothing at all) -- which is why other bars filter on these
        // exact values. Filtering on owner process + tooltip text alone
        // missed duplicates on Windows 11, where the same icons showed a
        // second time next to the dock's status glyphs.
        internal static readonly Guid VolumeGuid = new Guid("7820ae73-23e3-4229-82c1-e41cb67d5b9c");
        internal static readonly Guid NetworkGuid = new Guid("7820ae74-23e3-4229-82c1-e41cb67d5b9c");
        internal static readonly Guid BatteryGuid = new Guid("7820ae75-23e3-4229-82c1-e41cb67d5b9c");

        private static readonly Guid[] SystemStatusGuids =
        {
            VolumeGuid, NetworkGuid, BatteryGuid,
        };

        // Shell processes whose tray icons are Windows' own status icons
        // (and close relatives such as the notification-centre icon), all
        // of which the dock replaces with its own glyphs and panels.
        private static readonly string[] ShellHostFiles =
        {
            "explorer.exe", "shellexperiencehost.exe", "startmenuexperiencehost.exe",
        };

        // A real app's tray icon is owned by the app's own window and
        // process and carries its own GUID (or none), so those are never
        // matched here -- their clicks and right-clicks keep working
        // exactly as before.
        private static bool IsSystemStatus(TrayIcon icon, IntPtr tray)
        {
            if (Array.Exists(SystemStatusGuids, delegate(Guid g) { return g == icon.Guid; })) { return true; }
            if (tray != IntPtr.Zero && icon.Window == tray) { return true; }
            string cls = Native.ClassOf(icon.Window);
            if (cls == "Shell_TrayWnd" || cls == "TrayNotifyWnd") { return true; }
            string path = Dock.PathOf(icon.Window);
            if (path.Length == 0) { return false; }
            string file = path.Substring(path.LastIndexOf('\\') + 1);
            return Array.Exists(ShellHostFiles, delegate(string name)
            {
                return string.Equals(name, file, StringComparison.OrdinalIgnoreCase);
            });
        }

        private IntPtr Handle32(IntPtr w, int message, IntPtr wp, IntPtr lp)
        {
            bool forward = message == 0x4A || message == 0x1C || message == 0x111 || message >= 0x400;
            if (message == 0x4A)
            {
                try
                {
                    CopyData data = (CopyData)Marshal.PtrToStructure(lp, typeof(CopyData));
                    if (data.Kind.ToInt64() == 1 && data.Size >= 32) { Read(data.Data, data.Size); }
                }
                catch (ArgumentException) { }
                catch (ExternalException) { }
            }
            if (forward)
            {
                IntPtr explorer = Taskbar.Window;
                if (explorer != IntPtr.Zero)
                {
                    IntPtr result;
                    Native.SendMessageTimeout(explorer, message, wp, lp, 2, 3000, out result);
                    return result;
                }
                return IntPtr.Zero;
            }
            return DefWindowProc(w, message, wp, lp);
        }

        // Layout: signature, operation, then a 32-bit NOTIFYICONDATA.
        private void Read(IntPtr data, int size)
        {
            int operation = Marshal.ReadInt32(data, 4);
            IntPtr n = new IntPtr(data.ToInt64() + 8);
            int length = Math.Min(Marshal.ReadInt32(n, 0), size - 8);
            if (length < 24) { return; }
            IntPtr owner = new IntPtr(Marshal.ReadInt32(n, 4));
            int id = Marshal.ReadInt32(n, 8), flags = Marshal.ReadInt32(n, 12);
            Guid guid = Guid.Empty;
            if ((flags & 0x20) != 0 && length >= 952)
            {
                byte[] raw = new byte[16];
                Marshal.Copy(new IntPtr(n.ToInt64() + 936), raw, 0, 16);
                guid = new Guid(raw);
            }
            TrayIcon icon = icons.Find(delegate(TrayIcon i)
            {
                return guid != Guid.Empty ? i.Guid == guid : i.Window == owner && i.Id == id;
            });
            if (operation == 2) { if (icon != null) { icons.Remove(icon); Changes++; } return; }
            if (operation == 4) { if (icon != null && length >= 804) { icon.Version = Marshal.ReadInt32(n, 800); } return; }
            if (operation != 0 && operation != 1) { return; }
            if (icon == null)
            {
                icon = new TrayIcon();
                icon.Guid = guid;
                icons.Add(icon);
            }
            icon.Window = owner;
            icon.Id = id;
            if (guid != Guid.Empty) { icon.Guid = guid; }   // an icon first seen without one may publish it later
            if ((flags & 1) != 0) { icon.Callback = Marshal.ReadInt32(n, 16); }
            if ((flags & 2) != 0)
            {
                IntPtr handle = new IntPtr(Marshal.ReadInt32(n, 20));
                try { using (Icon source = Icon.FromHandle(handle)) { icon.Image = source.ToBitmap(); } }
                catch (ArgumentException) { }
                catch (ExternalException) { }
            }
            if ((flags & 4) != 0 && length >= 280)
            {
                string tip = Marshal.PtrToStringUni(new IntPtr(n.ToInt64() + 24), 128);
                int end = tip.IndexOf('\0');
                icon.Tip = end >= 0 ? tip.Substring(0, end) : tip;
            }
            if ((flags & 8) != 0 && length >= 288 && (Marshal.ReadInt32(n, 284) & 1) != 0)
            {
                icon.Hidden = (Marshal.ReadInt32(n, 280) & 1) != 0;
            }
            Changes++;
        }

        public void Click(TrayIcon icon, bool right, Point cursor)
        {
            if (icon.Callback == 0 || !IsWindow(icon.Window)) { return; }
            uint pid;
            Native.GetWindowThreadProcessId(icon.Window, out pid);
            AllowSetForegroundWindow(pid);
            Send(icon, right ? 0x204 : 0x201, cursor);
            Send(icon, right ? 0x205 : 0x202, cursor);
            if (icon.Version >= 3) { Send(icon, right ? 0x7B : 0x400, cursor); }
        }

        // Forward a click to one of Windows' own tray icons by GUID (the
        // network/volume copies Explorer publishes, which the dock hides
        // because its glyphs replace them). Explorer then shows its real
        // flyout/menu exactly as from the stock taskbar. False when
        // Explorer has no such icon on this machine.
        public bool ClickByGuid(Guid guid, bool right, Point cursor)
        {
            foreach (TrayIcon icon in icons)
            {
                if (icon.Guid == guid) { Click(icon, right, cursor); return true; }
            }
            return false;
        }

        // Explorer owns visibility while its taskbar is in auto-hide:
        // a bare SW_SHOW is re-hidden by its own timer unless the
        // ABM_SETSTATE to ABS_ALWAYSONTOP actually sticks, and only a
        // fully on-screen bar has live UIA/MSAA trees. Try the appbar
        // state first (logging it via ABM_GETSTATE); hover the bottom
        // edge -- Explorer's own show trigger -- as the reliable
        // fallback, restoring the cursor after the attempt.
        private static bool TrayFullyShown(IntPtr tray)
        {
            try
            {
                if (!Native.IsWindowVisible(tray)) { return false; }
                Native.Rect r;
                var bounds = System.Windows.Forms.Screen.PrimaryScreen.Bounds;
                if (!Native.GetWindowRect(tray, out r)) { return false; }
                return r.Top >= bounds.Top && bounds.Bottom - r.Top > 20 && r.Bottom <= bounds.Bottom + 2;
            }
            catch (Exception) { return false; }
        }

        private static int AppBarState(IntPtr tray)
        {
            try
            {
                Native.AppBarData data = new Native.AppBarData();
                data.Size = Marshal.SizeOf(typeof(Native.AppBarData));
                data.Window = tray;
                IntPtr ret = Native.SHAppBarMessage(11, ref data);   // ABM_GETSTATE
                return ret.ToInt32() & 0xFFFF;
            }
            catch (Exception) { return -1; }
        }

        private static int savedCursorX, savedCursorY;
        private static bool savedCursor;

        public static void RestoreCursor()
        {
            try { if (savedCursor) { SetCursorPos(savedCursorX, savedCursorY); savedCursor = false; } }
            catch (Exception) { }
        }

        private static string FlyoutForeground()
        {
            try { return Native.ClassOf(Native.GetForegroundWindow()); }
            catch (Exception) { return "?"; }
        }

        // Poll briefly: a flyout/menu that appears a beat after the
        // click must be seen before the next delivery is tried (a
        // second click on the same button would toggle it shut).
        private static bool MenuVisible()
        {
            for (int i = 0; i < 6; i++)
            {
                Thread.Sleep(200);
                if (FlyoutForeground() == "#32768") { return true; }
                try { if (Native.FindWindowEx(IntPtr.Zero, IntPtr.Zero, "#32768", null) != IntPtr.Zero) { return true; } }
                catch (Exception) { }
            }
            return false;
        }

        private static bool FlyoutVisible()
        {
            for (int i = 0; i < 5; i++)
            {
                Thread.Sleep(200);
                string fg = FlyoutForeground();
                if (fg == "Windows.UI.Core.CoreWindow" || fg == "ControlCenterWindow") { return true; }
            }
            return false;
        }

        // Interpolated movement (not a teleport): Explorer's mouse
        // hook tracks movement into the bottom edge, and the Windows
        // 11 island realizes content on genuine hover paths.
        private static void MoveCursorSmoothly(int targetX, int targetY)
        {
            try
            {
                System.Drawing.Point start = System.Windows.Forms.Cursor.Position;
                for (int i = 1; i <= 12; i++)
                {
                    SetCursorPos(start.X + (targetX - start.X) * i / 12, start.Y + (targetY - start.Y) * i / 12);
                    Thread.Sleep(18);
                }
            }
            catch (Exception) { }
        }

        private static void EnsureTaskbarVisible(IntPtr tray, string which)
        {
            try
            {
                if (TrayFullyShown(tray))
                {
                    // Hovering the tray cluster also nudges the
                    // Windows 11 island to realize its content (its
                    // UIA tree is empty until then in CI).
                    try
                    {
                        var boundsShown = System.Windows.Forms.Screen.PrimaryScreen.Bounds;
                        System.Drawing.Point cursorShown = System.Windows.Forms.Cursor.Position;
                        savedCursorX = cursorShown.X; savedCursorY = cursorShown.Y; savedCursor = true;
                        MoveCursorSmoothly(boundsShown.Right - 180, boundsShown.Bottom - 24);
                        Thread.Sleep(200);
                        SetCursorPos(cursorShown.X, cursorShown.Y);
                    }
                    catch (Exception) { }
                    return;
                }
                int before = AppBarState(tray);
                Native.AppBarData data = new Native.AppBarData();
                data.Size = Marshal.SizeOf(typeof(Native.AppBarData));
                data.Window = tray;
                data.Param = new IntPtr(2);   // ABS_ALWAYSONTOP
                IntPtr setRet = Native.SHAppBarMessage(10, ref data);   // ABM_SETSTATE
                Thread.Sleep(120);
                Native.ShowWindow(tray, 5);   // SW_SHOW
                Native.SetWindowPos(tray, new IntPtr(-1), 0, 0, 0, 0, 0x13);   // TOPMOST, NOMOVE|NOSIZE|SHOWWINDOW
                Thread.Sleep(120);
                LogTray(which + ": ensure state=" + before + "->" + AppBarState(tray) + " setRet=" + setRet
                    + " vis=" + Native.IsWindowVisible(tray) + " rect=" + TrayRectText(tray));
                if (!TrayFullyShown(tray))
                {
                    var bounds = System.Windows.Forms.Screen.PrimaryScreen.Bounds;
                    try
                    {
                        System.Drawing.Point cursor = System.Windows.Forms.Cursor.Position;
                        savedCursorX = cursor.X; savedCursorY = cursor.Y; savedCursor = true;
                    }
                    catch (Exception) { }
                    MoveCursorSmoothly(bounds.Right - 180, bounds.Bottom - 2);
                    Thread.Sleep(250);
                    LogTray(which + ": ensureCursor state=" + AppBarState(tray) + " vis=" + Native.IsWindowVisible(tray) + " rect=" + TrayRectText(tray));
                }
                if (!TrayFullyShown(tray))
                {
                    Native.ShowWindow(tray, 5);
                    Thread.Sleep(120);
                    LogTray(which + ": ensure2 vis=" + Native.IsWindowVisible(tray) + " rect=" + TrayRectText(tray));
                }
            }
            catch (Exception e) { LogTray(which + ": ensure err " + e.Message); }
        }

        // Windows 11 keeps its taskbar buttons inside a XAML island
        // (a CoreWindow / XamlExplorerHostIslandWindow descendant of the
        // taskbar). Their UI Automation tree hangs off that window's
        // element, not off Shell_TrayWnd's, so collect those handles.
        private static List<IntPtr> IslandWindows(IntPtr tray)
        {
            List<IntPtr> islands = new List<IntPtr>();
            EnumChildWindows(tray, delegate(IntPtr h, IntPtr l)
            {
                string cls = AccWindowClass(h);
                if (cls.IndexOf("Xaml", StringComparison.OrdinalIgnoreCase) >= 0
                    || cls == "Windows.UI.Core.CoreWindow")
                {
                    islands.Add(h);
                }
                return true;
            }, IntPtr.Zero);
            return islands;
        }

        [DllImport("user32.dll")] private static extern bool EnumWindows(EnumProc proc, IntPtr lParam);

        // The island HOST window may be top-level rather than a
        // Shell_TrayWnd descendant on some builds; its element is the
        // one carrying the taskbar XAML tree.
        private static List<IntPtr> TopLevelIslandWindows()
        {
            List<IntPtr> hosts = new List<IntPtr>();
            EnumWindows(delegate(IntPtr h, IntPtr l)
            {
                string cls = AccWindowClass(h);
                if (cls.IndexOf("Xaml", StringComparison.OrdinalIgnoreCase) >= 0
                    || cls == "Windows.UI.Core.CoreWindow")
                {
                    hosts.Add(h);
                }
                return true;
            }, IntPtr.Zero);
            return hosts;
        }

        public bool ClickSystemButton(Guid guid, bool right)
        {
            bool network = guid == NetworkGuid;
            string which = network ? "network" : "volume";
            try
            {
                IntPtr tray = Taskbar.Window;
                if (tray == IntPtr.Zero) { LogTray(which + ": no taskbar window"); return false; }
                // The buttons only exist in the tree while the taskbar
                // is shown (a hidden taskbar exposes no UIA buttons at
                // all), so show it first; the dock holds it up until
                // the flyout/menu it opens has been dismissed.
                Taskbar.Show();
                LogTray(which + ": taskbar shown vis=" + Native.IsWindowVisible(tray) + " rect=" + TrayRectText(tray));
                EnsureTaskbarVisible(tray, which);
                // Find the button from the desktop root: starting at
                // the taskbar HWND alone misses the tray buttons (the
                // tree does not cross into the taskbar's child fragments
                // from there -- CI saw only Start/Search/Task View, or
                // nothing at all). The root child with our HWND is the
                // full taskbar subtree, XAML island included; the
                // HWND-element search is kept as a second source. Shown
                // a moment ago the tree may still be building, so poll
                // briefly (bounded, so the fallbacks stay timely).
                List<AutomationElement> buttons = new List<AutomationElement>();
                AutomationElement chosen = null;
                int tries = 0;
                DateTime searchStart = DateTime.Now;
                while (chosen == null && tries < 6 && DateTime.Now - searchStart < TimeSpan.FromMilliseconds(1000))
                {
                    tries++;
                    buttons.Clear();
                    try
                    {
                        AutomationElement trayElement = AutomationElement.RootElement.FindFirst(
                            TreeScope.Children,
                            new PropertyCondition(AutomationElement.NativeWindowHandleProperty, (int)tray));
                        if (trayElement != null)
                        {
                            AutomationElementCollection matches = trayElement.FindAll(
                                TreeScope.Descendants,
                                Condition.TrueCondition);
                            foreach (AutomationElement button in matches) { buttons.Add(button); }
                        }
                    }
                    catch (Exception e) { if (tries == 1) { LogTray(which + ": uia root err " + e.Message); } }
                    if (tries == 1) { LogTray(which + ": uia root total=" + buttons.Count + " (" + ButtonNames(buttons) + ")"); }
                    chosen = PickSystemButton(buttons, network);
                    if (chosen == null)
                    {
                        try
                        {
                            AutomationElement viaHandle = AutomationElement.FromHandle(tray);
                            AutomationElementCollection matches = viaHandle.FindAll(
                                TreeScope.Descendants,
                                Condition.TrueCondition);
                            if (tries == 1)
                            {
                                List<AutomationElement> fhButtons = new List<AutomationElement>();
                                foreach (AutomationElement fb in matches) { fhButtons.Add(fb); }
                                LogTray(which + ": uia fh n=" + matches.Count + " (" + ButtonNames(fhButtons) + ")");
                            }
                            foreach (AutomationElement button in matches)
                            {
                                if (!AlreadyHave(buttons, button)) { buttons.Add(button); }
                            }
                        }
                        catch (Exception) { }
                        chosen = PickSystemButton(buttons, network);
                    }
                    if (chosen == null)
                    {
                        List<IntPtr> islands = IslandWindows(tray);
                        islands.AddRange(TopLevelIslandWindows());
                        string islandDiag = "islands=" + islands.Count;
                        foreach (IntPtr island in islands)
                        {
                            try
                            {
                                AutomationElement islandElement = AutomationElement.FromHandle(island);
                                string elInfo = "";
                                if (tries == 1)
                                {
                                    try { elInfo = " <" + islandElement.Current.ClassName + "/" + islandElement.Current.ControlType.ProgrammaticName + " '" + (islandElement.Current.Name ?? "") + "'>"; }
                                    catch (Exception) { }
                                }
                                AutomationElementCollection islandMatches = islandElement.FindAll(
                                    TreeScope.Descendants,
                                    new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Button));
                                islandDiag += " [" + AccWindowClass(island) + elInfo + ": btn=" + islandMatches.Count + "]";
                                foreach (AutomationElement button in islandMatches)
                                {
                                    if (!AlreadyHave(buttons, button)) { buttons.Add(button); }
                                }
                                if (islandMatches.Count == 0)
                                {
                                    AutomationElementCollection islandAll = islandElement.FindAll(
                                        TreeScope.Descendants, Condition.TrueCondition);
                                    islandDiag += " all=" + islandAll.Count;
                                    foreach (AutomationElement button in islandAll)
                                    {
                                        if (!AlreadyHave(buttons, button)) { buttons.Add(button); }
                                    }
                                }
                            }
                            catch (Exception e) { islandDiag += " err:" + e.Message; }
                        }
                        LogTray(which + ": uia " + islandDiag + " total=" + buttons.Count);
                        chosen = PickSystemButton(buttons, network);
                    }
                    if (chosen == null)
                    {
                        // UI Automation for the XAML island may hang off
                        // the host element instead of the taskbar: search
                        // the whole desktop, keeping only small elements
                        // on the right side of the screen above the
                        // bottom edge (the system tray cluster lives
                        // there).
                        try
                        {
                            AutomationElementCollection all = AutomationElement.RootElement.FindAll(
                                TreeScope.Descendants,
                                new PropertyCondition(AutomationElement.ControlTypeProperty, ControlType.Button));
                            if (tries == 1)
                            {
                                string hostDiag = which + ": uia host buttons=" + all.Count;
                                int shownCount = 0;
                                foreach (AutomationElement el in all)
                                {
                                    if (shownCount++ >= 14) { break; }
                                    try
                                    {
                                        var hr2 = el.Current.BoundingRectangle;
                                        hostDiag += " ['" + (el.Current.Name ?? "") + "' " + (int)hr2.Width + "x" + (int)hr2.Height + "@" + (int)hr2.Left + "," + (int)hr2.Top + "]";
                                    }
                                    catch (Exception) { hostDiag += " [err]"; }
                                    if (hostDiag.Length > 430) { break; }
                                }
                                LogTray(hostDiag);
                            }
                            foreach (AutomationElement el in all)
                            {
                                try
                                {
                                    var r = el.Current.BoundingRectangle;
                                    if (r.Width > 200 || r.Height > 120 || r.Right < 200) { continue; }
                                    if (r.Top < System.Windows.Forms.Screen.PrimaryScreen.Bounds.Height - 120) { continue; }
                                    string nm = el.Current.Name ?? "";
                                    if (nm.Length == 0 && el.Current.ControlType != ControlType.Button) { continue; }
                                    if (!AlreadyHave(buttons, el)) { buttons.Add(el); }
                                }
                                catch (Exception) { }
                            }
                            chosen = PickSystemButton(buttons, network);
                        }
                        catch (Exception e) { if (tries == 1) { LogTray(which + ": uia host err " + e.Message); } }
                    }
                    if (chosen == null) { Thread.Sleep(160); }
                }
                if (chosen == null)
                {
                    LogTray(which + ": no button after " + tries + " tries, last " + buttons.Count + " (" + ButtonNames(buttons) + ")");
                    return false;
                }
                string name = "";
                System.Drawing.Rectangle rect = new System.Drawing.Rectangle();
                try { name = chosen.Current.Name ?? ""; } catch (Exception) { }
                try
                {
                    var r = chosen.Current.BoundingRectangle;
                    rect = new System.Drawing.Rectangle((int)r.Left, (int)r.Top, (int)Math.Round(r.Width), (int)Math.Round(r.Height));
                }
                catch (Exception) { }
                if (right)
                {
                    // A context menu has no UI Automation invoke: show
                    // the taskbar and post a real right-click onto the
                    // button. The dock holds the taskbar up briefly
                    // (holdTaskbarUntil) so the menu is not dismissed
                    // by the next watcher tick.
                    Point center = new Point(rect.Left + rect.Width / 2, rect.Top + rect.Height / 2);
                    IntPtr target = WindowFromPoint(center);
                    if (target == IntPtr.Zero) { target = tray; }
                    Point local = center;
                    ScreenToClient(target, ref local);
                    IntPtr lp = new IntPtr(((local.Y & 0xFFFF) << 16) | (local.X & 0xFFFF));
                    Native.PostMessage(target, 0x204, IntPtr.Zero, lp);   // WM_RBUTTONDOWN
                    Native.PostMessage(target, 0x205, IntPtr.Zero, lp);   // WM_RBUTTONUP
                    LogTray(which + ": right-click posted tries=" + tries + " name='" + name + "' rect=" + rect.Width + "x" + rect.Height + "@" + rect.X + "," + rect.Y);
                    return true;
                }
                bool invoked = InvokeElement(chosen);
                LogTray(which + ": invoke=" + invoked + " tries=" + tries + " name='" + name + "' rect=" + rect.Width + "x" + rect.Height + "@" + rect.X + "," + rect.Y);
                return invoked;
            }
            catch (Exception e)
            {
                LogTray(which + ": error " + e.Message);
                return false;
            }
        }

        private static string ButtonNames(List<AutomationElement> buttons)
        {
            string text = "";
            foreach (AutomationElement button in buttons)
            {
                try { text += "'" + (button.Current.Name ?? "") + "<" + button.Current.ControlType.ProgrammaticName + ">' "; } catch (Exception) { }
                if (text.Length > 400) { break; }
            }
            return text;
        }

        private static bool ContainsAny(string text, string[] words)
        {
            foreach (string word in words) { if (text.Contains(word)) { return true; } }
            return false;
        }

        // Which taskbar button is the network/volume one. Windows 11
        // has a single combined Quick Settings button for network +
        // volume + power (either of our presses opens it, exactly like
        // clicking either icon there); Windows 10 has separate buttons.
        // Names first (the English words cover the CI runners and most
        // installs); then the left-to-right order in the system
        // cluster, which is network, volume, power on every Windows
        // (present ones only -- a machine without a battery has two).
        private static readonly string[] NetworkWords = { "network", "wi-fi", "wifi", "wi fi", "ethernet", "internet" };
        private static readonly string[] VolumeWords = { "volume", "speaker", "speakers", "sound", "audio" };

        private static AutomationElement PickSystemButton(List<AutomationElement> buttons, bool network)
        {
            string[] networkWords = NetworkWords;
            string[] volumeWords = VolumeWords;
            List<AutomationElement> system = new List<AutomationElement>();
            string[] names = new string[buttons.Count];
            for (int i = 0; i < buttons.Count; i++)
            {
                string name = "";
                try { name = (buttons[i].Current.Name ?? "").ToLowerInvariant(); } catch (Exception) { }
                names[i] = name;
                if (name.Contains("quick")) { return buttons[i]; }   // combined button (Windows 11)
                if (ContainsAny(name, networkWords) || ContainsAny(name, volumeWords)
                    || name.Contains("battery") || name.Contains("power")) { system.Add(buttons[i]); }
            }
            for (int i = 0; i < buttons.Count; i++)
            {
                if (!system.Contains(buttons[i])) { continue; }
                if (network && ContainsAny(names[i], networkWords)) { return buttons[i]; }
                if (!network && ContainsAny(names[i], volumeWords)) { return buttons[i]; }
            }
            system.Sort(delegate(AutomationElement a, AutomationElement b)
            {
                double x = 0, y = 0;
                try { x = a.Current.BoundingRectangle.Left; } catch (Exception) { }
                try { y = b.Current.BoundingRectangle.Left; } catch (Exception) { }
                return x.CompareTo(y);
            });
            int index = network ? 0 : 1;
            return system.Count > index ? system[index] : null;
        }

        private static bool InvokeElement(AutomationElement element)
        {
            try
            {
                object pattern;
                if (element.TryGetCurrentPattern(InvokePattern.Pattern, out pattern)) { ((InvokePattern)pattern).Invoke(); return true; }
            }
            catch (Exception) { }
            try
            {
                object pattern;
                if (element.TryGetCurrentPattern(TogglePattern.Pattern, out pattern)) { ((TogglePattern)pattern).Toggle(); return true; }
            }
            catch (Exception) { }
            return false;
        }

        // Windows 10 fallback: the classic notification-area toolbar
        // (SysPager) hosts the system buttons there -- find the
        // network/volume item by its tooltip text and post a real
        // click onto it (the caller holds the taskbar up). Windows 11
        // keeps those buttons in XAML instead, where this finds
        // nothing and the caller falls back further.
        public bool ClickToolbarButton(Guid guid, bool right)
        {
            bool network = guid == NetworkGuid;
            string which = network ? "network" : "volume";
            string[] words = network ? NetworkWords : VolumeWords;
            try
            {
                IntPtr trayWnd = Taskbar.Window;
                if (trayWnd == IntPtr.Zero) { return false; }
                IntPtr notify = Native.FindWindowEx(trayWnd, IntPtr.Zero, "TrayNotifyWnd", null);
                IntPtr pager = notify == IntPtr.Zero ? IntPtr.Zero : Native.FindWindowEx(notify, IntPtr.Zero, "SysPager", null);
                IntPtr toolbar = pager == IntPtr.Zero ? IntPtr.Zero : Native.FindWindowEx(pager, IntPtr.Zero, "ToolbarWindow32", null);
                if (toolbar == IntPtr.Zero) { LogTray(which + ": no SysPager toolbar"); return false; }
                IntPtr result;
                Native.SendMessageTimeout(toolbar, 0x418, IntPtr.Zero, IntPtr.Zero, 2, 3000, out result);   // TB_BUTTONCOUNT
                int count = result.ToInt32();
                for (int i = 0; i < count; i++)
                {
                    IntPtr rectMem = Marshal.AllocHGlobal(16);
                    IntPtr textMem = Marshal.AllocHGlobal(1024);
                    try
                    {
                        for (int b = 0; b < 256; b++) { Marshal.WriteByte(textMem, b, 0); }
                        Native.SendMessageTimeout(toolbar, 0x474, new IntPtr(i), textMem, 2, 3000, out result);   // TB_GETBUTTONTEXTW
                        string tip = (Marshal.PtrToStringUni(textMem) ?? "").ToLowerInvariant();
                        if (!ContainsAny(tip, words)) { continue; }
                        Native.SendMessageTimeout(toolbar, 0x41D, new IntPtr(i), rectMem, 2, 3000, out result);   // TB_GETITEMRECT
                        Rect32 rect = (Rect32)Marshal.PtrToStructure(rectMem, typeof(Rect32));
                        int x = (rect.L + rect.R) / 2, y = (rect.T + rect.B) / 2;
                        IntPtr lp = new IntPtr(((y & 0xFFFF) << 16) | (x & 0xFFFF));
                        Native.PostMessage(toolbar, right ? 0x204 : 0x201, right ? IntPtr.Zero : new IntPtr(1), lp);
                        Native.PostMessage(toolbar, right ? 0x205 : 0x202, IntPtr.Zero, lp);
                        LogTray(which + ": toolbar click i=" + i + " tip='" + tip + "' at " + x + "," + y);
                        return true;
                    }
                    finally
                    {
                        Marshal.FreeHGlobal(rectMem);
                        Marshal.FreeHGlobal(textMem);
                    }
                }
                LogTray(which + ": toolbar has " + count + " items, none matched" + ItemTexts(toolbar, count));
                return false;
            }
            catch (Exception e)
            {
                LogTray(which + ": toolbar error " + e.Message);
                return false;
            }
        }

        // ---- IAccessible route -------------------------------------------------
        // The classic MSAA tree exposes the tray buttons on both shells:
        // on Windows 10 as children of the SysPager toolbar, on Windows 11
        // inside the taskbar's XAML island. accDoDefaultAction on the
        // network/volume child opens the real stock surface (this is how
        // tray tools have clicked those buttons for years), and the child
        // location gives us a point for a real right-click post.
        private static readonly Guid AccGuid = new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");

        private sealed class AccHit
        {
            public Accessibility.IAccessible Acc;
            public object Var;
            public string Name;
            public int X, Y, W, H;
            public bool HasRect;
        }

        private delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
        [DllImport("user32.dll")] private static extern bool EnumChildWindows(IntPtr hwnd, EnumProc proc, IntPtr lParam);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetClassName(IntPtr hwnd, System.Text.StringBuilder text, int count);
        [DllImport("oleacc.dll")] private static extern int AccessibleObjectFromWindow(IntPtr hwnd, int idObject, ref Guid iid, ref Accessibility.IAccessible acc);

        private static string AccWindowClass(IntPtr hwnd)
        {
            try
            {
                System.Text.StringBuilder sb = new System.Text.StringBuilder(256);
                GetClassName(hwnd, sb, 256);
                return sb.ToString();
            }
            catch (Exception) { return ""; }
        }

        private static string SafeAccName(Accessibility.IAccessible acc, object varChild)
        {
            try { return acc.get_accName(varChild) ?? ""; }
            catch (Exception) { return ""; }
        }

        private static bool AccMatches(string name, bool network)
        {
            string n = (name ?? "").ToLowerInvariant();
            if (n.Contains("quick")) { return true; }   // combined button (Windows 11)
            return ContainsAny(n, network ? NetworkWords : VolumeWords);
        }

        private static AccHit MakeAccHit(Accessibility.IAccessible acc, object varChild, string name)
        {
            AccHit hit = new AccHit();
            hit.Acc = acc; hit.Var = varChild; hit.Name = name ?? "";
            try
            {
                acc.accLocation(out hit.X, out hit.Y, out hit.W, out hit.H, varChild);
                hit.HasRect = hit.W > 0 && hit.H > 0;
            }
            catch (Exception) { }
            return hit;
        }

        private static void SearchAcc(Accessibility.IAccessible acc, bool network, int depth, List<string> names, ref AccHit hit, ref int visited)
        {
            if (hit != null || acc == null || visited > 250) { return; }
            visited++;
            int count = 0;
            try { count = acc.accChildCount; } catch (Exception) { return; }
            if (count <= 0 || count > 1000) { return; }
            int limit = count < 80 ? count : 80;
            for (int i = 1; i <= limit && hit == null; i++)
            {
                object child = null;
                try { child = acc.get_accChild(i); } catch (Exception) { }
                Accessibility.IAccessible childAcc = child as Accessibility.IAccessible;
                if (childAcc != null)
                {
                    string name = SafeAccName(childAcc, 0);
                    if (names.Count < 14) { names.Add("'" + name + "'"); }
                    if (AccMatches(name, network)) { hit = MakeAccHit(childAcc, 0, name); return; }
                    if (depth < 3) { SearchAcc(childAcc, network, depth + 1, names, ref hit, ref visited); }
                }
                else
                {
                    string name = SafeAccName(acc, i);
                    if (names.Count < 14) { names.Add("'" + name + "'"); }
                    if (AccMatches(name, network)) { hit = MakeAccHit(acc, i, name); return; }
                }
            }
        }

        [DllImport("user32.dll")] private static extern void mouse_event(uint flags, uint dx, uint dy, uint data, IntPtr extraInfo);

        // A genuine input click at a point (cursor saved/restored).
        // Synthetic posted messages and accDoDefaultAction both fail
        // to activate Explorer's tray buttons in CI even with the bar
        // shown and the rect exact, while real cursor input works.
        private static bool RealClick(int x, int y, bool right)
        {
            try
            {
                System.Drawing.Point cursor = System.Windows.Forms.Cursor.Position;
                if (!SetCursorPos(x, y)) { return false; }
                Thread.Sleep(120);
                SetCursorPos(x + 3, y - 2);
                Thread.Sleep(60);
                SetCursorPos(x, y);
                Thread.Sleep(80);
                mouse_event(right ? 0x0008u : 0x0002u, 0, 0, 0, IntPtr.Zero);   // LEFTDOWN / RIGHTDOWN
                Thread.Sleep(90);
                mouse_event(right ? 0x0010u : 0x0004u, 0, 0, 0, IntPtr.Zero);   // LEFTUP / RIGHTUP
                Thread.Sleep(60);
                SetCursorPos(cursor.X, cursor.Y);
                return true;
            }
            catch (Exception) { return false; }
        }

        private static bool PostButtonClick(IntPtr fallbackWindow, int cx, int cy, bool right)
        {
            try
            {
                Point center = new Point(cx, cy);
                IntPtr target = WindowFromPoint(center);
                if (target == IntPtr.Zero) { target = fallbackWindow; }
                if (target == IntPtr.Zero) { return false; }
                Point local = center;
                ScreenToClient(target, ref local);
                IntPtr lp = new IntPtr(((local.Y & 0xFFFF) << 16) | (local.X & 0xFFFF));
                Native.PostMessage(target, right ? 0x204 : 0x201, right ? IntPtr.Zero : new IntPtr(1), lp);
                Native.PostMessage(target, right ? 0x205 : 0x202, IntPtr.Zero, lp);
                return true;
            }
            catch (Exception) { return false; }
        }

        public bool ClickAccessibleButton(Guid guid, bool right)
        {
            bool network = guid == NetworkGuid;
            string which = network ? "network" : "volume";
            try
            {
                IntPtr trayWnd = Taskbar.Window;
                if (trayWnd == IntPtr.Zero) { return false; }
                EnsureTaskbarVisible(trayWnd, which);
                List<IntPtr> candidates = new List<IntPtr>();
                EnumChildWindows(trayWnd, delegate(IntPtr h, IntPtr l)
                {
                    string cls = AccWindowClass(h);
                    if (cls.IndexOf("Xaml", StringComparison.OrdinalIgnoreCase) >= 0
                        || cls == "Windows.UI.Core.CoreWindow" || cls == "ToolbarWindow32")
                    {
                        candidates.Add(h);
                    }
                    return true;
                }, IntPtr.Zero);
                candidates.Add(trayWnd);
                foreach (IntPtr hwnd in candidates)
                {
                    Accessibility.IAccessible acc = null;
                    Guid iid = AccGuid;
                    int hr = AccessibleObjectFromWindow(hwnd, -4, ref iid, ref acc);   // OBJID_CLIENT
                    if (acc == null) { continue; }
                    string selfName = SafeAccName(acc, 0);
                    string role = "";
                    try { object r = acc.get_accRole(0); role = r == null ? "" : r.ToString(); } catch (Exception) { }
                    int childCount = -1;
                    try { childCount = acc.accChildCount; } catch (Exception) { }
                    string navInfo = "";
                    if (childCount == 0)
                    {
                        try
                        {
                            object first = acc.accNavigate(2, 0);   // NAVDIR_FIRSTCHILD
                            Accessibility.IAccessible firstAcc = first as Accessibility.IAccessible;
                            navInfo = " nav1=" + (firstAcc != null ? "'" + SafeAccName(firstAcc, 0) + "'" : (first == null ? "null" : first.ToString()));
                        }
                        catch (Exception e) { navInfo = " nav1err=" + e.Message; }
                    }
                    if (AccWindowClass(hwnd) == "Shell_TrayWnd" && childCount > 0)
                    {
                        string segDiag = which + ": traysegs";
                        for (int i = 1; i <= childCount && i <= 10; i++)
                        {
                            string typeName = "?";
                            try { object ch = acc.get_accChild(i); typeName = ch == null ? "null" : ch.GetType().Name; } catch (Exception) { }
                            string rectText = "";
                            try
                            {
                                int rx, ry, rw, rh;
                                acc.accLocation(out rx, out ry, out rw, out rh, i);
                                rectText = rw + "x" + rh + "@" + rx + "," + ry;
                            }
                            catch (Exception) { }
                            segDiag += " [" + i + ":" + typeName + " " + rectText + " '" + SafeAccName(acc, i) + "']";
                            if (segDiag.Length > 340) { break; }
                        }
                        LogTray(segDiag);
                    }
                    List<string> names = new List<string>();
                    AccHit hit = null;
                    int visited = 0;
                    SearchAcc(acc, network, 0, names, ref hit, ref visited);
                    string seen = string.Join(" ", names.ToArray());
                    if (seen.Length > 300) { seen = seen.Substring(0, 300); }
                    LogTray(which + ": acc " + AccWindowClass(hwnd) + " hr=" + hr + " self='" + selfName + "' role=" + role
                        + " kids=" + childCount + navInfo + " visited=" + visited
                        + " hit=" + (hit == null ? "-" : "'" + hit.Name + "'") + " names=[" + seen + "]");
                    if (hit == null) { continue; }
                    if (right)
                    {
                        // As with left clicks: verify the menu actually
                        // appeared before claiming success, else try
                        // the next delivery instead of stopping here.
                        // Posted first: it is the delivery that has been
                        // seen to raise this menu in CI.
                        if (hit.HasRect && PostButtonClick(hwnd, hit.X + hit.W / 2, hit.Y + hit.H / 2, true))
                        {
                            LogTray(which + ": acc right-click posted name='" + hit.Name + "' fg=" + FlyoutForeground());
                            if (MenuVisible()) { return true; }
                        }
                        if (hit.HasRect && RealClick(hit.X + hit.W / 2, hit.Y + hit.H / 2, true))
                        {
                            LogTray(which + ": acc right-click real name='" + hit.Name + "' fg=" + FlyoutForeground());
                            if (MenuVisible()) { return true; }
                        }
                        continue;
                    }
                    string hitInfo = which + ": acc hit trayvis=" + Native.IsWindowVisible(trayWnd) + " trayrect=" + TrayRectText(trayWnd) + " rect=" + (hit.HasRect ? (hit.W + "x" + hit.H + "@" + hit.X + "," + hit.Y) : "none")
                        + " simple=" + (hit.Var is int) + " screen=" + System.Windows.Forms.Screen.PrimaryScreen.Bounds.Width + "x" + System.Windows.Forms.Screen.PrimaryScreen.Bounds.Height;
                    if (hit.HasRect)
                    {
                        IntPtr atPoint = WindowFromPoint(new Point(hit.X + hit.W / 2, hit.Y + hit.H / 2));
                        hitInfo += " atPoint=" + (atPoint == IntPtr.Zero ? "-" : AccWindowClass(atPoint));
                    }
                    LogTray(hitInfo);
                    if (!TrayFullyShown(trayWnd)) { EnsureTaskbarVisible(trayWnd, which); }
                    // Try each delivery and verify by the foreground: a
                    // delivery that opened nothing must not stop the
                    // chain (the GUID callback further down still gets
                    // its chance), and a verified flyout must not be
                    // toggled shut by a second delivery.
                    if (hit.Var is int && hit.HasRect && RealClick(hit.X + hit.W / 2, hit.Y + hit.H / 2, false))
                    {
                        LogTray(which + ": acc real click name='" + hit.Name + "' fg=" + FlyoutForeground());
                        if (FlyoutVisible()) { return true; }
                    }
                    try
                    {
                        hit.Acc.accDoDefaultAction(hit.Var);
                        LogTray(which + ": accDoDefault ok name='" + hit.Name + "' fg=" + FlyoutForeground());
                        if (FlyoutVisible()) { return true; }
                    }
                    catch (Exception e)
                    {
                        LogTray(which + ": accDoDefault err " + e.Message + " name='" + hit.Name + "'");
                    }
                    if (hit.HasRect && PostButtonClick(hwnd, hit.X + hit.W / 2, hit.Y + hit.H / 2, false))
                    {
                        LogTray(which + ": acc posted click name='" + hit.Name + "' fg=" + FlyoutForeground());
                        if (FlyoutVisible()) { return true; }
                    }
                }
                return false;
            }
            catch (Exception e)
            {
                LogTray(which + ": acc error " + e.Message);
                return false;
            }
        }

        private static string ItemTexts(IntPtr toolbar, int count)
        {
            string seen = " [";
            try
            {
                for (int i = 0; i < count; i++)
                {
                    IntPtr textMem = Marshal.AllocHGlobal(1024);
                    try
                    {
                        for (int b = 0; b < 256; b++) { Marshal.WriteByte(textMem, b, 0); }
                        IntPtr result;
                        Native.SendMessageTimeout(toolbar, 0x474, new IntPtr(i), textMem, 2, 3000, out result);
                        seen += "'" + (Marshal.PtrToStringUni(textMem) ?? "") + "' ";
                        if (seen.Length > 300) { break; }
                    }
                    finally { Marshal.FreeHGlobal(textMem); }
                }
            }
            catch (Exception) { }
            return seen + "]";
        }

        private static bool AlreadyHave(List<AutomationElement> buttons, AutomationElement candidate)
        {
            string key = ButtonKey(candidate);
            foreach (AutomationElement button in buttons)
            {
                if (ButtonKey(button) == key) { return true; }
            }
            return false;
        }

        private static string ButtonKey(AutomationElement element)
        {
            try
            {
                var r = element.Current.BoundingRectangle;
                return (element.Current.Name ?? "") + "@" + (int)r.Left + "," + (int)r.Top;
            }
            catch (Exception) { return element.GetHashCode().ToString(); }
        }

        private static string TrayRectText(IntPtr w)
        {
            try
            {
                Native.Rect r;
                if (Native.GetWindowRect(w, out r)) { return (r.Right - r.Left) + "x" + (r.Bottom - r.Top) + "@" + r.Left + "," + r.Top; }
            }
            catch (Exception) { }
            return "?";
        }

        private static void LogTray(string text)
        {
            // Every plausible temp directory: in hosted mode this runs
            // inside Explorer, whose %TEMP% may be a per-session subdir
            // no reader (the test) knows about -- the same divergence
            // the hosted/layout logs already handle by writing widely.
            string line = DateTime.Now.ToString("HH:mm:ss") + " " + text + "\r\n";
            List<string> dirs = new List<string>();
            try { dirs.Add(Path.GetTempPath()); } catch (Exception) { }
            try { dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Temp")); } catch (Exception) { }
            try { dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "AppData", "Local", "Temp")); } catch (Exception) { }
            try { dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows), "Temp")); } catch (Exception) { }
            try { dirs.Add(Environment.GetFolderPath(Environment.SpecialFolder.Windows)); } catch (Exception) { }
            foreach (string dir in dirs)
            {
                if (string.IsNullOrEmpty(dir)) { continue; }
                try { File.AppendAllText(Path.Combine(dir, "zlagdock-tray.log"), line); } catch (Exception) { }
            }
        }

        [DllImport("user32.dll")] private static extern bool SetCursorPos(int x, int y);
        [DllImport("user32.dll")] private static extern IntPtr WindowFromPoint(Point point);
        [DllImport("user32.dll")] private static extern bool ScreenToClient(IntPtr window, ref Point point);

        private static void Send(TrayIcon icon, int what, Point cursor)
        {
            IntPtr wp = new IntPtr(icon.Id), lp = new IntPtr(what);
            if (icon.Version >= 4)
            {
                wp = new IntPtr((cursor.Y << 16) | (cursor.X & 0xFFFF));
                lp = new IntPtr((icon.Id << 16) | what);
            }
            Native.PostMessage(icon.Window, icon.Callback, wp, lp);
        }

        public void Dispose()
        {
            if (window == IntPtr.Zero) { return; }
            DestroyWindow(window);
            window = IntPtr.Zero;
            Announce();   // apps go back to Explorer's tray directly
        }
    }

}
