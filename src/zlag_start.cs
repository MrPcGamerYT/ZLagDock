// Z LAG Start: a centred, Windows 11 style Start menu, identical on Windows 10
// and Windows 11. Opened by the dock's Z button and by the Windows key; the
// Windows menu is never opened while the dock is running.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

namespace ZLag
{
    internal sealed class StartEntry
    {
        public string Name = "", Id = "", File = "";   // Id: shell:AppsFolder item; File: document or setting
        public Bitmap Icon;
        public bool Loaded;
    }

    // Names, ids and icons of everything Windows lists as an app.
    internal static class AppList
    {
        [ComImport, Guid("bcc18b79-ba16-442f-80c4-8a59c30c463b"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IImageFactory
        {
            [PreserveSig] int GetImage(Native.Sz size, int flags, out IntPtr bitmap);
        }

        [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
        private static extern void SHCreateItemFromParsingName(string name, IntPtr context, ref Guid id, [MarshalAs(UnmanagedType.Interface)] out IImageFactory item);
        [DllImport("gdi32.dll")] private static extern int GetObject(IntPtr obj, int size, out BitmapObject data);
        [DllImport("gdi32.dll")] private static extern int GetDIBits(IntPtr dc, IntPtr bitmap, int start, int lines, IntPtr bits, ref BitmapHeader header, int usage);

        [StructLayout(LayoutKind.Sequential)] private struct BitmapObject { public int Type, Width, Height, Stride; public short Planes, Pixel; public IntPtr Bits; }
        [StructLayout(LayoutKind.Sequential)] private struct BitmapHeader
        {
            public int Size, Width, Height; public short Planes, Pixel; public int Compression, Image, X, Y, Used, Important, Colors;
        }

        private static object Get(object target, string member, BindingFlagsKind kind, params object[] args)
        {
            return target.GetType().InvokeMember(member,
                kind == BindingFlagsKind.Property ? System.Reflection.BindingFlags.GetProperty : System.Reflection.BindingFlags.InvokeMethod,
                null, target, args);
        }
        private enum BindingFlagsKind { Property, Method }

        public static List<StartEntry> Read()
        {
            List<StartEntry> list = new List<StartEntry>();
            object shell = Activator.CreateInstance(Type.GetTypeFromProgID("Shell.Application"));
            object folder = Get(shell, "NameSpace", BindingFlagsKind.Method, "shell:AppsFolder");
            object items = Get(folder, "Items", BindingFlagsKind.Method);
            int count = (int)Get(items, "Count", BindingFlagsKind.Property);
            for (int i = 0; i < count; i++)
            {
                object item = Get(items, "Item", BindingFlagsKind.Method, i);
                if (item == null) { continue; }
                StartEntry entry = new StartEntry();
                entry.Name = (string)Get(item, "Name", BindingFlagsKind.Property);
                entry.Id = (string)Get(item, "Path", BindingFlagsKind.Property);
                string lower = entry.Name.ToLowerInvariant();
                if (entry.Id.Length == 0 || entry.Id.IndexOf('"') >= 0 || lower.Contains("uninstall")
                    || entry.Id.StartsWith("http", StringComparison.OrdinalIgnoreCase)) { continue; }
                list.Add(entry);
            }
            list.Sort(delegate(StartEntry a, StartEntry b) { return string.Compare(a.Name, b.Name, StringComparison.CurrentCultureIgnoreCase); });
            return list;
        }

        // The exe a classic app's shortcut points at. Windows 10 installers
        // usually put the shortcut in a vendor folder under Programs
        // (Programs\Vendor\App.lnk); AppsFolder flattens that folder
        // away, which is why such apps show in search and All apps yet the
        // dock -- which pins by exe path -- cannot pin them from the
        // folder structure alone. The path is recovered from the shortcut
        // itself, searched recursively in both Programs folders.
        public static string TargetOf(string appName)
        {
            string[] roots =
            {
                Environment.GetFolderPath(Environment.SpecialFolder.Programs),
                Environment.GetFolderPath(Environment.SpecialFolder.CommonPrograms),
            };
            foreach (string root in roots)
            {
                if (root.Length == 0 || !Directory.Exists(root)) { continue; }
                string[] links;
                try { links = Directory.GetFiles(root, appName + ".lnk", SearchOption.AllDirectories); }
                catch (Exception) { continue; }
                foreach (string link in links)
                {
                    try
                    {
                        object shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
                        object shortcut = Get(shell, "CreateShortcut", BindingFlagsKind.Method, link);
                        string target = (string)Get(shortcut, "TargetPath", BindingFlagsKind.Property);
                        if (target.Length > 0 && File.Exists(target)) { return target; }
                    }
                    catch (Exception) { }
                }
            }
            return "";
        }

        // The shell's own icon, keeping its transparency.
        public static Bitmap IconOf(string parsingName, int pixels)
        {
            IntPtr handle = IntPtr.Zero;
            try
            {
                Guid id = typeof(IImageFactory).GUID;
                IImageFactory factory;
                SHCreateItemFromParsingName(parsingName, IntPtr.Zero, ref id, out factory);
                int result = factory.GetImage(new Native.Sz(pixels, pixels), 0x4, out handle);
                Marshal.ReleaseComObject(factory);
                if (result != 0) { return null; }
                BitmapObject info;
                GetObject(handle, Marshal.SizeOf(typeof(BitmapObject)), out info);
                Bitmap image = new Bitmap(info.Width, info.Height, PixelFormat.Format32bppPArgb);
                BitmapData data = image.LockBits(new Rectangle(0, 0, info.Width, info.Height), ImageLockMode.WriteOnly, image.PixelFormat);
                BitmapHeader header = new BitmapHeader();
                header.Size = 40; header.Width = info.Width; header.Height = -info.Height; header.Planes = 1; header.Pixel = 32;
                IntPtr dc = Native.GetDC(IntPtr.Zero);
                GetDIBits(dc, handle, 0, info.Height, data.Scan0, ref header, 0);
                Native.ReleaseDC(IntPtr.Zero, dc);
                image.UnlockBits(data);
                return image;
            }
            catch (COMException) { return null; }
            catch (IOException) { return null; }
            catch (ArgumentException) { return null; }
            catch (UnauthorizedAccessException) { return null; }
            finally { if (handle != IntPtr.Zero) { Native.DeleteObject(handle); } }
        }
    }

    // The Windows key on its own opens our menu on Windows 10 and 11 alike;
    // every Win+key shortcut is left alone. The physical Win key-down is
    // swallowed (Windows 11 can act on the down event alone), and if another
    // key follows while Win is held, a marked Win key-down is synthesized
    // first so the shortcut (Win+R, Win+Tab, ...) reaches Windows intact.
    // A lone Win key-up then opens our menu and is swallowed too.
    internal sealed class WinKeyHook : IDisposable
    {
        public static readonly IntPtr Ours = new IntPtr(0x5A4C4147);   // marks the dock's own key presses

        private delegate IntPtr Proc(int code, IntPtr wp, IntPtr lp);
        [StructLayout(LayoutKind.Sequential)] private struct Key { public int Code, Scan, Flags, Time; public IntPtr Extra; }
        [DllImport("user32.dll")] private static extern IntPtr SetWindowsHookEx(int id, Proc proc, IntPtr module, int thread);
        [DllImport("user32.dll")] private static extern bool UnhookWindowsHookEx(IntPtr hook);
        [DllImport("user32.dll")] private static extern IntPtr CallNextHookEx(IntPtr hook, int code, IntPtr wp, IntPtr lp);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] private static extern IntPtr GetModuleHandle(string name);

        // The hook runs on its own message-pumping thread, never the dock UI
        // thread: Windows drops low-level hook events whose callback does not
        // return within ~300 ms, and a busy UI tick (draw, glass, notification
        // reads) used to make it skip the Win key-down - after which Win+N
        // reached Windows and opened its notification centre instead of ours.
        [StructLayout(LayoutKind.Sequential)]
        private struct Msg { public IntPtr Window; public uint Message; public IntPtr WParam; public IntPtr LParam; public uint Time; public Point Point; }
        [DllImport("kernel32.dll")] private static extern int GetCurrentThreadId();
        [DllImport("user32.dll")] private static extern int GetMessage(out Msg msg, IntPtr window, uint min, uint max);
        [DllImport("user32.dll")] private static extern bool TranslateMessage(ref Msg msg);
        [DllImport("user32.dll")] private static extern IntPtr DispatchMessage(ref Msg msg);
        [DllImport("user32.dll")] private static extern bool PostThreadMessage(int thread, uint message, IntPtr wparam, IntPtr lparam);

        [DllImport("user32.dll")] private static extern short GetAsyncKeyState(int key);
        private static bool Held(int code) { return (GetAsyncKeyState(code) & 0x8000) != 0; }

        private readonly Proc proc;
        private readonly Action pressed;
        private readonly Action notify;
        public Action Search, Tab, Back, Done, Cancel, Escape;   // wired by the dock after construction
        private readonly Thread thread;
        private readonly ManualResetEvent installed;
        private int threadId;
        private IntPtr hook;
        private bool alone;
        private bool notified;   // Win+N already answered for this Win press
        private bool injected;   // a marked Win key-down was synthesized for a chord
        private volatile bool switching;   // our switcher is open (Win+Tab / Alt+Tab)
        public bool PanelShown;   // the notification panel is open (kept in sync by the dock)
        private int held;

        public WinKeyHook(Action pressed) : this(pressed, null) { }

        public WinKeyHook(Action pressed, Action notify)
        {
            this.pressed = pressed;
            this.notify = notify;
            proc = Callback;
            installed = new ManualResetEvent(false);
            thread = new Thread(Pump);
            thread.IsBackground = true;
            thread.Start();
            installed.WaitOne(5000);
        }

        private void Pump()
        {
            threadId = GetCurrentThreadId();
            hook = SetWindowsHookEx(13, proc, GetModuleHandle(null), 0);
            installed.Set();
            Msg msg;
            while (GetMessage(out msg, IntPtr.Zero, 0, 0) > 0)
            {
                TranslateMessage(ref msg);
                DispatchMessage(ref msg);
            }
            if (hook != IntPtr.Zero) { UnhookWindowsHookEx(hook); hook = IntPtr.Zero; }
        }

        private IntPtr Callback(int code, IntPtr wp, IntPtr lp)
        {
            if (code >= 0)
            {
                Key key = (Key)Marshal.PtrToStructure(lp, typeof(Key));
                if (key.Extra != Ours)
                {
                    int message = wp.ToInt32();
                    bool down = message == 0x100 || message == 0x104;
                    bool up = message == 0x101 || message == 0x105;
                    if (down && key.Code == 0x1B && switching)
                    {
                        switching = false;
                        if (Cancel != null) { Cancel(); }
                        return new IntPtr(1);
                    }
                    // Escape also closes our panel when the foreground lock
                    // kept it inactive: such a window never sees the key
                    // (and never gets the deactivation that would close
                    // it), so without this it would linger until clicked.
                    // The dock keeps PanelShown in sync with its lifetime.
                    if (down && key.Code == 0x1B && PanelShown && !Held(0x11) && !Held(0x10) && !Held(0x12)
                        && !Held(0x5B) && !Held(0x5C))
                    {
                        PanelShown = false;
                        if (Escape != null) { Escape(); }
                        return new IntPtr(1);
                    }
                    // Ctrl+Esc is the other way into our menu, on both systems.
                    if (down && key.Code == 0x1B && Held(0x11) && !Held(0x10) && !Held(0x12)
                        && !Held(0x5B) && !Held(0x5C))
                    {
                        pressed();
                        return new IntPtr(1);
                    }
                    bool win = key.Code == 0x5B || key.Code == 0x5C;
                    if (down && win)
                    {
                        if (held == 0) { held = key.Code; alone = true; injected = false; notified = false; }
                        return new IntPtr(1);   // swallowed; a chord re-synthesizes it below
                    }
                    // Win+N is Windows' notification centre on both systems:
                    // ours is the dock panel, so answer it here and keep the
                    // synthesized Win key-down (and Start) out of it. Repeat
                    // key-downs while held do not toggle it shut again.
                    // Win+Ctrl+N (Narrator) and Win+Shift+N stay Windows shortcuts.
                    if (down && key.Code == 0x4E && (held != 0 || Held(0x5B) || Held(0x5C)) && !Held(0x11) && !Held(0x10) && !Held(0x12))
                    {
                        if (held == 0) { held = Held(0x5B) ? 0x5B : 0x5C; }
                        alone = false;
                        if (!notified) { notified = true; if (notify != null) { notify(); } }
                        return new IntPtr(1);
                    }
                    if (down && key.Code == 0x09 && Held(0x12))
                    {
                        // Alt+Tab: our switcher, not the Windows one.
                        if (!switching) { switching = true; if (Tab != null) { Tab(); } }
                        else if (Held(0x10)) { if (Back != null) { Back(); } }
                        else if (Tab != null) { Tab(); }
                        return new IntPtr(1);
                    }
                    if (down && held != 0)
                    {
                        alone = false;
                        // Stock shell surfaces that must never appear while the
                        // dock runs: quick settings / action centre (Win+A),
                        // Widgets (Win+W), search (Win+S, Win+Q), tray and
                        // taskbar focus (Win+B, Win+T), Task View (Win+Tab).
                        if (key.Code == 0x41 || key.Code == 0x57)
                        {
                            if (!notified) { notified = true; if (notify != null) { notify(); } }
                            return new IntPtr(1);
                        }
                        if (key.Code == 0x53 || key.Code == 0x51)
                        {
                            if (Search != null) { Search(); }
                            return new IntPtr(1);
                        }
                        if (key.Code == 0x42 || key.Code == 0x54)
                        {
                            return new IntPtr(1);
                        }
                        if (key.Code == 0x09)
                        {
                            if (!switching) { switching = true; if (Tab != null) { Tab(); } }
                            else if (Held(0x10)) { if (Back != null) { Back(); } }
                            else if (Tab != null) { Tab(); }
                            return new IntPtr(1);
                        }
                    }
                    if (down && held != 0)
                    {
                        // Win is held and another key (or modifier) arrived: this
                        // is a Win shortcut, so give Windows its Win key-down
                        // (marked as ours) and let the key itself through.
                        alone = false;
                        if (!injected)
                        {
                            Native.keybd_event((byte)held, 0, 0, Ours);
                            injected = true;
                        }
                        return CallNextHookEx(hook, code, wp, lp);
                    }
                    if (up && (key.Code == 0xA4 || key.Code == 0xA5) && switching && held == 0)   // VK_LMENU / VK_RMENU (VK_MENU never arrives from the hook)
                    {
                        switching = false;
                        if (Done != null) { Done(); }
                        return CallNextHookEx(hook, code, wp, lp);
                    }
                    if (up && win && held == key.Code)
                    {
                        bool wasAlone = alone && !injected;
                        bool wasInjected = injected;
                        bool wasSwitching = switching;
                        switching = false;
                        held = 0;
                        alone = false;
                        notified = false;
                        injected = false;
                        if (wasInjected) { Native.keybd_event((byte)key.Code, 0, 2, Ours); }
                        if (wasAlone) { pressed(); }
                        if (wasSwitching && Done != null) { Done(); }
                        return new IntPtr(1);
                    }
                }
            }
            return CallNextHookEx(hook, code, wp, lp);
        }

        public void EndSwitch()
        {
            switching = false;
        }

        public void Dispose()
        {
            if (thread != null)
            {
                installed.WaitOne(5000);
                PostThreadMessage(threadId, 0x0012, IntPtr.Zero, IntPtr.Zero);   // WM_QUIT
                thread.Join(2000);
            }
            installed.Close();
        }
    }

    internal sealed class StartMenu : Form
    {
        private sealed class Spot
        {
            public Rectangle Area;
            public string Kind;      // app, recent, all, back, user, power
            public StartEntry Entry;
        }

        [DllImport("user32.dll")] private static extern bool LockWorkStation();
        [DllImport("user32.dll")] private static extern IntPtr SendMessage(IntPtr hWnd, int msg, IntPtr wParam, IntPtr lParam);

        private readonly float scale;
        private readonly TextBox search = new TextBox();
        private readonly System.Windows.Forms.Timer focusRetry = new System.Windows.Forms.Timer();
        private int focusTries;
        private Bitmap logo;   // user face: stock account picture, else our custom Z
        private string logoSource;   // file the account picture came from (null = our Z)
        private DateTime logoStamp;   // that file's write time when loaded
        private readonly List<Spot> spots = new List<Spot>();
        private readonly List<string> pins = new List<string>();
        private readonly string pinFile = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Z-LAG\\start-pins.txt");
        // For the automated test only: written when the test has created the file.
        private readonly string testFile = Path.Combine(Path.GetTempPath(), "zlagdock-start.txt");
        private List<StartEntry> apps = new List<StartEntry>();
        private List<StartEntry> recent = new List<StartEntry>();
        private DateTime loaded = DateTime.MinValue, closed = DateTime.MinValue;
        private bool all, loading;
        // Set by the dock: (un)pins an exe path on the dock bar from an
        // app's right-click menu (see AppList.TargetOf for folder apps).
        public Func<string, bool> DockPinState;
        public Action<string> DockPinToggle;
        private int scroll, hover = -1, selected;

        public StartMenu(float scale)
        {
            this.scale = scale;
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            DoubleBuffered = true;
            KeyPreview = true;
            StartPosition = FormStartPosition.Manual;
            BackColor = Color.FromArgb(18, 12, 44);
            search.BorderStyle = BorderStyle.None;
            search.BackColor = Color.FromArgb(34, 26, 74);
            search.ForeColor = Color.White;
            search.Font = new Font("Segoe UI", 11f);
            search.TextChanged += delegate { scroll = 0; selected = 0; Invalidate(); };
            search.KeyDown += OnSearchKey;
            Controls.Add(search);
            search.HandleCreated += delegate { SetCue(); };
            focusRetry.Interval = 150;
            focusRetry.Tick += OnFocusRetryTick;
            // The stock Start menu shows the user's account picture in
            // this face, so we do the same: the real Windows account image
            // when there is one, otherwise our custom Z logo (the same
            // file the dock's Z button and Settings use). Loaded through a
            // stream copy so the files are not held open.
            logo = LoadLogo(out logoSource, out logoStamp);
            if (File.Exists(pinFile)) { pins.AddRange(File.ReadAllLines(pinFile)); }
            IntPtr created = Handle;   // so background loading can report back
            Load_();
        }

        // The signed-in user's stock account picture -- the same image
        // Settings (Accounts > Your info) and the stock Start menu show.
        // Sources, best first: the AccountPicture registry values for this
        // SID (the scaled copies Windows itself maintains), the same files
        // directly under the SID folder, the per-user copies under
        // %APPDATA%\Microsoft\Windows\AccountPictures (newest first), then
        // the legacy per-user file. sourcePath/stamp identify the winner
        // so Toggle can detect a picture changed in Settings while the
        // dock was running. Null when no picture exists anywhere.
        private static Bitmap AccountPicture(out string sourcePath, out DateTime stamp)
        {
            sourcePath = null;
            stamp = DateTime.MinValue;
            List<string> candidates = new List<string>();
            try
            {
                string sid = System.Security.Principal.WindowsIdentity.GetCurrent().User.Value;
                using (RegistryKey key = Registry.LocalMachine.OpenSubKey(@"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\" + sid))
                {
                    if (key != null)
                    {
                        foreach (string valueName in new string[] { "Image1080", "Image448", "Image256", "Image240", "Image192", "Image128", "Image96", "Image64", "Image48", "Image40", "Image32" })
                        {
                            string path = key.GetValue(valueName) as string;
                            if (!string.IsNullOrEmpty(path)) { candidates.Add(Environment.ExpandEnvironmentVariables(path)); }
                        }
                    }
                }
                string sidFolder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData),
                    "Microsoft\\User Account Pictures\\" + sid);
                if (Directory.Exists(sidFolder))
                {
                    foreach (string name in new string[] { "AccountPicture-Image1080", "AccountPicture-Image448", "AccountPicture-Image256", "AccountPicture-Image240", "AccountPicture-Image192", "AccountPicture-Image128", "AccountPicture-Image96", "AccountPicture-Image64", "AccountPicture-Image48", "AccountPicture-Image40", "AccountPicture-Image32" })
                    {
                        foreach (string ext in new string[] { ".jpg", ".png", ".bmp" })
                        {
                            string path = Path.Combine(sidFolder, name + ext);
                            if (File.Exists(path)) { candidates.Add(path); }
                        }
                    }
                }
            }
            catch (Exception) { }
            try
            {
                string roaming = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),
                    "Microsoft\\Windows\\AccountPictures");
                if (Directory.Exists(roaming))
                {
                    List<FileInfo> files = new List<FileInfo>();
                    foreach (FileInfo fi in new DirectoryInfo(roaming).GetFiles())
                    {
                        string ext = fi.Extension.ToLowerInvariant();
                        if (ext == ".png" || ext == ".jpg" || ext == ".jpeg" || ext == ".bmp") { files.Add(fi); }
                    }
                    files.Sort(delegate(FileInfo a, FileInfo b) { return b.LastWriteTimeUtc.CompareTo(a.LastWriteTimeUtc); });
                    foreach (FileInfo fi in files) { candidates.Add(fi.FullName); }
                }
            }
            catch (Exception) { }
            try
            {
                string folder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), "Microsoft\\User Account Pictures");
                foreach (string ext in new string[] { ".png", ".bmp", ".jpg" })
                {
                    candidates.Add(Path.Combine(folder, Environment.UserName + ext));
                }
            }
            catch (Exception) { }
            foreach (string path in candidates)
            {
                try
                {
                    if (!File.Exists(path)) { continue; }
                    using (FileStream stream = File.OpenRead(path))
                    using (Image loaded = Image.FromStream(stream))
                    {
                        Bitmap bmp = new Bitmap(loaded);
                        sourcePath = path;
                        stamp = File.GetLastWriteTimeUtc(path);
                        return bmp;
                    }
                }
                catch (Exception) { }
            }
            return null;
        }

        // Account picture when one exists, else the Windows default
        // user avatar, else our custom Z logo.
        // the stock Start menu shows when no photo was ever picked.
        private static Bitmap DefaultAvatar(out string sourcePath, out DateTime stamp)
        {
            sourcePath = null;
            stamp = DateTime.MinValue;
            List<string> candidates = new List<string>();
            try
            {
                string folder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), "Microsoft\\User Account Pictures");
                if (Directory.Exists(folder))
                {
                    foreach (string pat in new string[] { "default_user.png", "default_user_*.png", "default_user*.jpg", "default_user*.bmp", "guest_user*.png", "guest_user*.jpg" })
                    {
                        foreach (string hit in Directory.GetFiles(folder, pat)) { candidates.Add(hit); }
                    }
                }
                string pub = Path.Combine(Path.GetPathRoot(Environment.SystemDirectory), "Users\\Public\\AccountPictures");
                if (Directory.Exists(pub))
                {
                    List<FileInfo> files = new List<FileInfo>();
                    foreach (FileInfo fi in new DirectoryInfo(pub).GetFiles())
                    {
                        string ext = fi.Extension.ToLowerInvariant();
                        if (ext == ".png" || ext == ".jpg" || ext == ".jpeg" || ext == ".bmp") { files.Add(fi); }
                    }
                    files.Sort(delegate(FileInfo a, FileInfo b) { return b.LastWriteTimeUtc.CompareTo(a.LastWriteTimeUtc); });
                    foreach (FileInfo fi in files) { candidates.Add(fi.FullName); }
                }
            }
            catch (Exception) { }
            foreach (string path in candidates)
            {
                try
                {
                    if (!File.Exists(path)) { continue; }
                    using (FileStream stream = File.OpenRead(path))
                    using (Image loaded = Image.FromStream(stream))
                    {
                        Bitmap bmp = new Bitmap(loaded);
                        sourcePath = path;
                        stamp = File.GetLastWriteTimeUtc(path);
                        return bmp;
                    }
                }
                catch (Exception) { }
            }
            return null;
        }

        // Account picture when one exists, else our custom Z logo.
        private static Bitmap LoadLogo(out string sourcePath, out DateTime stamp)
        {
            Bitmap pic = AccountPicture(out sourcePath, out stamp);
            if (pic != null) { return pic; }
            pic = DefaultAvatar(out sourcePath, out stamp);
            if (pic != null) { return pic; }
            sourcePath = null;
            stamp = DateTime.MinValue;
            try
            {
                string zpath = Native.LogoPath();
                if (zpath == null) { return null; }
                using (FileStream stream = File.OpenRead(zpath))
                using (Image loaded = Image.FromStream(stream)) { return new Bitmap(loaded); }
            }
            catch (Exception) { }
            return null;
        }

        private int S(int value) { return (int)Math.Round(value * scale); }

        protected override CreateParams CreateParams
        {
            get { CreateParams p = base.CreateParams; p.ExStyle |= 0x80; return p; }
        }

        // Listing apps takes a moment, so it happens off the UI thread.
        private void Load_()
        {
            if (loading) { return; }
            loading = true;
            Thread thread = new Thread(delegate()
            {
                List<StartEntry> read = null;
                try { read = AppList.Read(); }
                catch (COMException) { }
                catch (System.Reflection.TargetInvocationException) { }
                try
                {
                    BeginInvoke((MethodInvoker)delegate
                    {
                        loading = false;
                        if (read == null) { return; }
                        foreach (StartEntry entry in read)
                        {
                            StartEntry old = apps.Find(delegate(StartEntry a) { return a.Id == entry.Id; });
                            if (old != null) { entry.Icon = old.Icon; entry.Loaded = old.Loaded; }
                        }
                        apps = read;
                        loaded = DateTime.Now;
                        if (pins.Count == 0) { DefaultPins(); }
                        if (Visible) { Invalidate(); }
                    });
                }
                catch (InvalidOperationException) { }
            });
            thread.IsBackground = true;
            thread.SetApartmentState(ApartmentState.STA);
            thread.Start();
        }

        private void DefaultPins()
        {
            string[] wanted = { "google chrome", "brave", "opera", "firefox", "file explorer", "settings", "microsoft store", "xbox",
                "steam", "epic games", "calculator", "notepad", "paint", "photos", "snipping tool", "camera", "task manager",
                "control panel", "command prompt", "windows powershell", "wordpad" };
            foreach (string name in wanted)
            {
                StartEntry app = apps.Find(delegate(StartEntry a) { return a.Name.ToLowerInvariant().StartsWith(name); });
                if (app != null && pins.Count < 18 && !pins.Contains(app.Id)) { pins.Add(app.Id); }
            }
        }

        private void SavePins()
        {
            Directory.CreateDirectory(Path.GetDirectoryName(pinFile));
            File.WriteAllLines(pinFile, pins.ToArray());
        }

        // Recently opened files, like Windows 11's "Recommended".
        private void ReadRecent()
        {
            recent.Clear();
            DirectoryInfo folder = new DirectoryInfo(Environment.GetFolderPath(Environment.SpecialFolder.Recent));
            if (!folder.Exists || Settings.Get("showrecent", 1) != 1) { return; }
            List<FileInfo> links = new List<FileInfo>(folder.GetFiles("*.lnk"));
            links.Sort(delegate(FileInfo a, FileInfo b) { return b.LastWriteTime.CompareTo(a.LastWriteTime); });
            foreach (FileInfo link in links)
            {
                StartEntry entry = new StartEntry();
                entry.Name = Path.GetFileNameWithoutExtension(link.Name);
                entry.File = link.FullName;
                if (entry.Name.IndexOf('.') < 0) { continue; }   // folders and shell places
                recent.Add(entry);
                if (recent.Count == 6) { break; }
            }
        }

        // Placeholder ("Search apps") drawn by the edit control
        // itself via EM_SETCUEBANNER, so it shows inside the box
        // while empty (lumbak grid spec) without a fake label.
        private void SetCue()
        {
            try
            {
                IntPtr ptr = System.Runtime.InteropServices.Marshal.StringToHGlobalUni("Search apps");
                try { SendMessage(search.Handle, 0x1501, (IntPtr)1, ptr); }
                finally { System.Runtime.InteropServices.Marshal.FreeHGlobal(ptr); }
            }
            catch (Exception) { }
        }

        public void Toggle()
        {
            if (Visible) { Hide(); return; }
            // The click that took focus away from the menu must not reopen it.
            if (DateTime.Now < closed.AddMilliseconds(300)) { return; }
            // Refresh on every open (Load_ itself ignores a load already in
            // flight): the old one-minute gate meant a just-installed app --
            // e.g. one whose installer only added a shortcut inside a
            // Start-menu folder -- stayed invisible to search for a minute.
            // The face shows whatever Settings currently shows, even if
            // the picture changed while the dock was running.
            try
            {
                string freshPath; DateTime freshStamp;
                Bitmap fresh = AccountPicture(out freshPath, out freshStamp);
                if (fresh != null)
                {
                    if (freshPath != logoSource || freshStamp != logoStamp)
                    {
                        if (logo != null) { logo.Dispose(); }
                        logo = fresh; logoSource = freshPath; logoStamp = freshStamp;
                    }
                    else { fresh.Dispose(); }
                }
                else if (logoSource != null)
                {
                    if (logo != null) { logo.Dispose(); }
                    logo = LoadLogo(out logoSource, out logoStamp);
                }
            }
            catch (Exception) { }
            Load_();
            ReadRecent();
            int st = Style;
            all = (st == 2 || st == 6 || st == 8);   // classic / side / win10 open on the app list
            scroll = 0; selected = 0;
            search.Text = "";
            Rectangle area = Look.AboveDock(scale);
            int wSpec = S(640), hSpec = S(700);
            if (st == 6) { wSpec = S(400); }                                   // side: narrow panel
            else if (st == 9) { wSpec = S(980); hSpec = area.Height - S(16); } // win8: near-fullscreen
            else if (st == 8) { hSpec = area.Height - S(16); }                 // win10: full height
            Size = new Size(Math.Min(wSpec, area.Width), Math.Min(hSpec, area.Height - S(16)));
            int locX = area.Left + (area.Width - Width) / 2;
            if (st == 6) { locX = area.Right - Width - S(8); }
            Location = new Point(locX, area.Bottom - Height - S(8));
            using (GraphicsPath path = Look.Round(new RectangleF(0, 0, Width, Height), 12 * scale)) { Region = new Region(path); }
            search.SetBounds(S(72), S(34), Width - S(112), S(22));
            Show();
            FocusSearch();
            // Retry on the next UI turn, then briefly on a timer. The input
            // that opened us (the Windows key released via the hook thread,
            // or the Z click) is only fully processed after this returns,
            // and until then Windows treats the dock as a background
            // process and refuses the foreground/focus change -- the box
            // looked ready, but typed keys went to the previous window
            // until the menu itself was clicked. The Win key was swallowed
            // by the hook, so no new input reaches that previous window
            // and its foreground lock lapses within a few hundred
            // milliseconds; the retries land as soon as it has.
            BeginInvoke((MethodInvoker)delegate { FocusSearch(); });
            StartFocusRetries();
            Invalidate();
        }

        // Bring the menu to the front and put the caret in the search box.
        // The Win key that opened us was swallowed by the hook thread, so
        // it granted this process no foreground rights: plain
        // SetForegroundWindow calls fail from a background process, the
        // form shows inactive and typed keys land in the previously
        // focused app. So briefly attach this thread's input queue to
        // the current foreground thread's, take the foreground while
        // attached, and detach in the finally the instant it is taken
        // (an earlier attempt stayed attached across calls, which
        // corrupted later Activate() behaviour on Windows 11; here the
        // attach lasts a handful of calls). The retries in Toggle /
        // OpenSearch remain as a backstop.
        private void FocusSearch()
        {
            if (!Visible || !IsHandleCreated) { return; }
            IntPtr fg = Native.GetForegroundWindow();
            uint fgThread = 0;
            if (fg != IntPtr.Zero)
            {
                uint ignoredPid;
                fgThread = Native.GetWindowThreadProcessId(fg, out ignoredPid);
            }
            uint curThread = Native.GetCurrentThreadId();
            bool attached = false;
            try
            {
                if (fgThread != 0 && fgThread != curThread)
                {
                    attached = Native.AttachThreadInput(curThread, fgThread, true);
                }
                Native.BringWindowToTop(Handle);
                Native.SetForegroundWindow(Handle);
            }
            finally
            {
                if (attached) { Native.AttachThreadInput(curThread, fgThread, false); }
            }
            Native.SetActiveWindow(Handle);
            search.Focus();
            if (!search.Focused && search.IsHandleCreated) { Native.SetFocus(search.Handle); }
        }

        private void StartFocusRetries()
        {
            focusTries = 0;
            focusRetry.Start();
        }

        private void OnFocusRetryTick(object sender, EventArgs e)
        {
            // Focused alone is not enough: Focus() on a still-inactive form
            // can report focused while the form never became foreground
            // (CI caught the menu visible but inactive, foreground stuck
            // on the desktop). Keep retrying until we really are active.
            if (!Visible || (search.Focused && ActiveForm == this) || ++focusTries > 24) { focusRetry.Stop(); return; }
            FocusSearch();
        }

        protected override void OnActivated(EventArgs e)
        {
            base.OnActivated(e);
            // Clicking anywhere in the menu (not just in the box) activates
            // it: hand the caret to the search box at that moment too, so
            // typing works after any click inside the menu.
            if (Visible && IsHandleCreated && !search.Focused) { search.Focus(); }
        }

        // Win+S / Win+Q: our Start with the search box ready, never the stock
        // Search panel. Toggle would close an open menu, so it cannot be reused.
        public void OpenSearch()
        {
            if (!Visible) { Toggle(); return; }
            FocusSearch();
            StartFocusRetries();
            search.SelectAll();
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing)
            {
                focusRetry.Dispose();
                if (logo != null) { logo.Dispose(); }
            }
            base.Dispose(disposing);
        }

        // Alt+F4 only closes the menu.
        protected override void OnFormClosing(FormClosingEventArgs e)
        {
            if (e.CloseReason == CloseReason.UserClosing) { e.Cancel = true; Hide(); }
            base.OnFormClosing(e);
        }

        protected override void OnDeactivate(EventArgs e)
        {
            base.OnDeactivate(e);
            if (Visible) { closed = DateTime.Now; Hide(); }
        }

        private List<StartEntry> Matches()
        {
            string text = search.Text.Trim().ToLowerInvariant();
            List<StartEntry> found = apps.FindAll(delegate(StartEntry a) { return a.Name.ToLowerInvariant().Contains(text); });
            found.Sort(delegate(StartEntry a, StartEntry b)
            {
                int first = b.Name.ToLowerInvariant().StartsWith(text).CompareTo(a.Name.ToLowerInvariant().StartsWith(text));
                return first != 0 ? first : string.Compare(a.Name, b.Name, StringComparison.CurrentCultureIgnoreCase);
            });
            string[,] settings = { { "Display settings", "ms-settings:display" }, { "Sound settings", "ms-settings:sound" },
                { "Wi-Fi settings", "ms-settings:network-wifi" }, { "Network settings", "ms-settings:network" },
                { "Bluetooth and devices", "ms-settings:bluetooth" }, { "Apps and features", "ms-settings:appsfeatures" },
                { "Windows Update", "ms-settings:windowsupdate" }, { "Power and sleep", "ms-settings:powersleep" },
                { "Personalisation", "ms-settings:personalization" }, { "About this PC", "ms-settings:about" } };
            for (int i = 0; i < settings.GetLength(0); i++)
            {
                if (!settings[i, 0].ToLowerInvariant().Contains(text)) { continue; }
                StartEntry entry = new StartEntry();
                entry.Name = settings[i, 0];
                entry.File = settings[i, 1];
                found.Add(entry);
            }
            return found;
        }

        private void Run(StartEntry entry)
        {
            Hide();
            try
            {
                if (entry.File.Length > 0) { Process.Start(entry.File); }
                else { Process.Start("explorer.exe", "\"shell:AppsFolder\\" + entry.Id + "\""); }
            }
            catch (System.ComponentModel.Win32Exception) { }
            catch (FileNotFoundException) { }
        }

        private void OnSearchKey(object sender, KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Escape) { e.SuppressKeyPress = true; Hide(); }
            else if (search.Text.Length == 0) { return; }
            else if (e.KeyCode == Keys.Down || e.KeyCode == Keys.Up)
            {
                e.SuppressKeyPress = true;
                int stepK = GridStyle(Style) ? GridCols(Style) : 1;
                selected = Math.Max(0, Math.Min(Matches().Count - 1, selected + (e.KeyCode == Keys.Down ? stepK : -stepK)));
                scroll = GridStyle(Style) ? Math.Max(0, (selected / GridCols(Style) - 3) * GridCols(Style)) : Math.Max(0, selected - 7);
                Invalidate();
            }
            else if (e.KeyCode == Keys.Enter)
            {
                e.SuppressKeyPress = true;
                List<StartEntry> found = Matches();
                if (selected < found.Count) { Run(found[selected]); }
            }
        }

        // ---- drawing ------------------------------------------------------------
        private Bitmap IconFor(StartEntry entry)
        {
            if (!entry.Loaded)
            {
                entry.Loaded = true;
                entry.Icon = entry.File.Length == 0 ? AppList.IconOf("shell:AppsFolder\\" + entry.Id, S(48))
                             : (File.Exists(entry.File) ? AppList.IconOf(entry.File, S(48)) : null);
            }
            return entry.Icon;
        }

        private Spot Add(string kind, Rectangle area, StartEntry entry, Graphics g)
        {
            Spot spot = new Spot();
            spot.Kind = kind; spot.Area = area; spot.Entry = entry;
            if (spots.Count == hover)
            {
                using (GraphicsPath path = Look.Round(area, S(6)))
                using (SolidBrush light = new SolidBrush(Color.FromArgb(30, 255, 255, 255))) { g.FillPath(light, path); }
            }
            spots.Add(spot);
            return spot;
        }

        private void Picture(Graphics g, StartEntry entry, Rectangle box)
        {
            Bitmap icon = IconFor(entry);
            if (icon != null) { g.DrawImage(icon, box); return; }
            using (GraphicsPath path = Look.Round(box, S(8)))
            using (SolidBrush fill = new SolidBrush(Color.FromArgb(110, 70, 240))) { g.FillPath(fill, path); }
            using (Font letter = new Font("Segoe UI Semibold", 12f))
            using (StringFormat center = new StringFormat())
            {
                center.Alignment = center.LineAlignment = StringAlignment.Center;
                g.DrawString(entry.Name.Length > 0 ? entry.Name.Substring(0, 1).ToUpper() : "?", letter, Brushes.White, box, center);
            }
        }

        private void Pill(Graphics g, string kind, string text, Rectangle area, Font font, StringFormat center)
        {
            using (GraphicsPath path = Look.Round(area, S(5)))
            using (SolidBrush fill = new SolidBrush(Color.FromArgb(48, 38, 100))) { g.FillPath(fill, path); }
            Add(kind, area, null, g);
            g.DrawString(text, font, Brushes.White, area, center);
        }

        private void Row(Graphics g, StartEntry entry, Rectangle area, Font font, StringFormat left, bool marked)
        {
            if (marked)
            {
                using (GraphicsPath path = Look.Round(area, S(6)))
                using (SolidBrush fill = new SolidBrush(Color.FromArgb(70, 120, 90, 255))) { g.FillPath(fill, path); }
            }
            Add("app", area, entry, g);
            Picture(g, entry, new Rectangle(area.X + S(10), area.Y + (area.Height - S(28)) / 2, S(28), S(28)));
            g.DrawString(entry.Name, font, Brushes.White, new RectangleF(area.X + S(50), area.Y, area.Width - S(56), area.Height), left);
        }

        // Start styles (Settings "startstyle", default 0 = the
        // lumbak grid): 0 grid, 1 win11, 2 classic, 3 full,
        // 4 search, 5 board, 6 side, 7 bento, 8 win10, 9 win8.
        private int Style { get { return Settings.Get("startstyle", 0); } }

        private static bool GridStyle(int st) { return st == 0 || st == 5 || st == 7 || st == 9; }
        private static int GridCols(int st) { return st == 5 ? 4 : (st == 9 ? 8 : 6); }
        private int GridIcon(int st) { return st == 5 ? S(56) : S(44); }
        private int GridCellH(int st) { return st == 5 ? S(124) : S(98); }

        private void DrawTile(Graphics g, StartEntry entry, Rectangle area, int iconPx, bool marked, Font font)
        {
            if (marked)
            {
                using (GraphicsPath path = Look.Round(area, S(8)))
                using (SolidBrush fill = new SolidBrush(Color.FromArgb(70, 120, 90, 255))) { g.FillPath(fill, path); }
            }
            Add("app", area, entry, g);
            Picture(g, entry, new Rectangle(area.X + (area.Width - iconPx) / 2, area.Y + S(8), iconPx, iconPx));
            using (StringFormat lab = new StringFormat())
            {
                lab.Alignment = StringAlignment.Center;
                lab.Trimming = StringTrimming.EllipsisCharacter;
                g.DrawString(entry.Name, font, Brushes.White, new RectangleF(area.X + S(4), area.Y + S(10) + iconPx, area.Width - S(8), area.Height - iconPx - S(12)), lab);
            }
        }

        // Icon-tile grid of `list` from item `scroll`, between the
        // search pill and the footer. Bento (st 7) opens with a 2x2
        // block of large tiles, then the same grid for the rest.
        private void DrawGrid(Graphics g, List<StartEntry> list, int cols, int iconPx, int cellH, int topY, int bottomY, bool bento, bool keyboardMark, Font font)
        {
            int gridW = Width - S(64);
            int cellW = gridW / cols;
            int y = topY;
            int start = Math.Max(0, Math.Min(scroll, Math.Max(0, list.Count - 1)));
            if (bento && start == 0 && list.Count > 0)
            {
                int bigW = gridW / 2, bigH = S(118), idx = 0;
                for (int r2 = 0; r2 < 2 && idx < list.Count; r2++)
                {
                    for (int c2 = 0; c2 < 2 && idx < list.Count; c2++, idx++)
                    {
                        Rectangle area = new Rectangle(S(32) + c2 * bigW, y + r2 * bigH, bigW, bigH);
                        DrawTile(g, list[idx], area, S(56), keyboardMark && idx == selected, font);
                    }
                }
                y += 2 * bigH;
                start = 4;
            }
            for (int i = start; i < list.Count; i++)
            {
                int col = i % cols, row = (i - start) / cols;
                int cy = y + row * cellH;
                if (cy + cellH > bottomY) { break; }
                Rectangle area = new Rectangle(S(32) + col * cellW, cy, cellW, cellH);
                DrawTile(g, list[i], area, iconPx, keyboardMark && i == selected, font);
            }
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
            g.InterpolationMode = InterpolationMode.HighQualityBicubic;
            spots.Clear();
            int st = Style;
            int bottom = Height - S(64);
            using (Font head = new Font("Segoe UI Semibold", 10f))
            using (Font text = new Font("Segoe UI", 9f))
            using (Font glyph = new Font("Segoe MDL2 Assets", 12f))
            using (StringFormat center = new StringFormat())
            using (StringFormat left = new StringFormat(StringFormatFlags.NoWrap))
            using (SolidBrush soft = new SolidBrush(Color.FromArgb(160, 160, 200)))
            {
                center.Alignment = center.LineAlignment = StringAlignment.Center;
                center.Trimming = left.Trimming = StringTrimming.EllipsisCharacter;
                left.LineAlignment = StringAlignment.Center;

                Rectangle box = new Rectangle(S(32), S(24), Width - S(64), S(40));
                using (GraphicsPath path = Look.Round(box, S(20)))
                using (SolidBrush fill = new SolidBrush(search.BackColor))
                using (Pen line = new Pen(Color.FromArgb(0, 170, 255), S(1)))
                {
                    g.FillPath(fill, path);
                    g.DrawPath(line, path);
                }
                g.DrawString("\uE721", glyph, soft, new Rectangle(S(40), S(24), S(28), S(40)), center);

                if (search.Text.Trim().Length > 0)
                {
                    List<StartEntry> found = Matches();
                    if (GridStyle(st))
                    {
                        DrawGrid(g, found, GridCols(st), GridIcon(st), GridCellH(st), S(92), bottom, st == 7, true, text);
                        if (found.Count == 0) { g.DrawString("No results", text, soft, S(56), S(110)); }
                    }
                    else
                    {
                        g.DrawString("Best match", head, Brushes.White, S(40), S(84));
                        for (int i2 = scroll, y2 = S(110); i2 < found.Count && y2 + S(44) <= bottom; i2++, y2 += S(46))
                        {
                            Row(g, found[i2], new Rectangle(S(32), y2, Width - S(64), S(44)), text, left, i2 == selected);
                        }
                        if (found.Count == 0) { g.DrawString("No results", text, soft, S(40), S(110)); }
                    }
                }
                else if (all)
                {
                    g.DrawString("All apps", head, Brushes.White, S(56), S(92));
                    if (st != 2 && st != 6 && st != 8) { Pill(g, "back", "\u2039  Back", new Rectangle(Width - S(140), S(88), S(84), S(26)), text, center); }
                    scroll = Math.Max(0, Math.Min(scroll, apps.Count - 1));
                    char group = '\0';
                    for (int i = scroll, y = S(122); i < apps.Count && y + S(40) <= bottom; i++)
                    {
                        char first = apps[i].Name.Length > 0 ? char.ToUpper(apps[i].Name[0]) : '#';
                        if (!char.IsLetter(first)) { first = '#'; }
                        if (first != group)
                        {
                            if (y + S(68) > bottom) { break; }
                            group = first;
                            g.DrawString(first.ToString(), head, soft, S(56), y + S(4));
                            y += S(28);
                        }
                        Row(g, apps[i], new Rectangle(S(46), y, Width - S(92), S(40)), text, left, false);
                        y += S(42);
                    }
                }
                else
                {
                    if (GridStyle(st))
                    {
                        // lumbak grid family: every app as an icon
                        // tile, search pill above, footer below.
                        scroll = Math.Max(0, Math.Min(scroll, Math.Max(0, apps.Count - 1)));
                        DrawGrid(g, apps, GridCols(st), GridIcon(st), GridCellH(st), S(92), bottom, st == 7, false, text);
                        if (apps.Count == 0) { g.DrawString("Loading apps\u2026", text, soft, S(56), S(110)); }
                    }
                    else if (st == 4)
                    {
                        // Search style: recent files as full rows;
                        // typing switches to the match list above.
                        g.DrawString("Recent", head, Brushes.White, S(56), S(92));
                        int shownR = 0;
                        foreach (StartEntry entryR in recent)
                        {
                            int ry = S(122) + shownR * S(48);
                            if (ry + S(48) > bottom) { break; }
                            Row(g, entryR, new Rectangle(S(46), ry, Width - S(92), S(46)), text, left, false);
                            shownR++;
                        }
                        if (recent.Count == 0) { g.DrawString("Type to search your apps.", text, soft, S(56), S(126)); }
                    }
                    else
                    {
                        g.DrawString("Pinned", head, Brushes.White, S(56), S(92));
                        Pill(g, "all", "All apps  \u203A", new Rectangle(Width - S(146), S(88), S(90), S(26)), text, center);
                        int cap = st == 3 ? 24 : 18;   // full: four pinned rows
                        int cell = (Width - S(64)) / 6, shown = 0;
                        foreach (string pin in pins)
                        {
                            StartEntry app = apps.Find(delegate(StartEntry a) { return a.Id == pin; });
                            if (app == null) { continue; }
                            Rectangle area = new Rectangle(S(32) + shown % 6 * cell, S(126) + shown / 6 * S(94), cell, S(88));
                            Add("app", area, app, g);
                            Picture(g, app, new Rectangle(area.X + (cell - S(32)) / 2, area.Y + S(12), S(32), S(32)));
                            g.DrawString(app.Name, text, Brushes.White, new RectangleF(area.X + S(2), area.Y + S(50), cell - S(4), S(32)), center);
                            if (++shown == cap) { break; }
                        }
                        if (apps.Count == 0) { g.DrawString("Loading apps\u2026", text, soft, S(56), S(130)); }
                        int top = S(126) + ((shown + 5) / 6) * S(94) + S(18);
                        g.DrawString("Recommended", head, Brushes.White, S(56), top);
                        int half = (Width - S(96)) / 2;
                        for (int i = 0; i < recent.Count && top + S(32) + i / 2 * S(54) + S(48) <= bottom; i++)
                        {
                            Rectangle area = new Rectangle(S(46) + i % 2 * half, top + S(32) + i / 2 * S(54), half, S(48));
                            Add("recent", area, recent[i], g);
                            Picture(g, recent[i], new Rectangle(area.X + S(8), area.Y + S(8), S(32), S(32)));
                            g.DrawString(recent[i].Name, text, Brushes.White, new RectangleF(area.X + S(48), area.Y, half - S(52), S(48)), left);
                        }
                        if (recent.Count == 0) { g.DrawString("Files you open will appear here.", text, soft, S(56), top + S(34)); }
                    }
                    }

                using (SolidBrush bar = new SolidBrush(Color.FromArgb(12, 8, 32))) { g.FillRectangle(bar, 0, bottom, Width, Height - bottom); }
                Rectangle user = new Rectangle(S(48), bottom + S(12), S(200), S(40));
                Add("user", user, null, g);
                Rectangle face = new Rectangle(user.X + S(6), user.Y + S(4), S(32), S(32));
                using (LinearGradientBrush fill = new LinearGradientBrush(face, Color.FromArgb(0, 150, 255), Color.FromArgb(130, 60, 230), 45f)) { g.FillEllipse(fill, face); }
                if (logo != null)
                {
                    // The account picture (or our Z), center-cropped to
                    // the circle exactly like the stock face.
                    using (GraphicsPath circle = new GraphicsPath())
                    {
                        circle.AddEllipse(face);
                        GraphicsState state = g.Save();
                        g.SetClip(circle);
                        int side = Math.Min(logo.Width, logo.Height);
                        Rectangle srcRect = new Rectangle((logo.Width - side) / 2, (logo.Height - side) / 2, side, side);
                        g.DrawImage(logo, face, srcRect, GraphicsUnit.Pixel);
                        g.Restore(state);
                    }
                }
                else
                {
                    g.DrawString(Environment.UserName.Substring(0, 1).ToUpper(), head, Brushes.White, face, center);
                }
                g.DrawString(Environment.UserName, text, Brushes.White, new RectangleF(user.X + S(46), user.Y, S(150), S(40)), left);
                if (GridStyle(st))
                {
                    // lumbak grid footer: lock / sleep / restart /
                    // power, right-aligned like the reference shot.
                    string[] kinds = new string[] { "lock", "sleep", "restart", "power" };
                    string[] glyphs = new string[] { "\uE72E", "\uE708", "\uE72C", "\uE7E8" };
                    int px = Width - S(48) - 4 * S(40);
                    for (int k = 0; k < 4; k++)
                    {
                        Rectangle btn = new Rectangle(px + k * S(40), bottom + S(12), S(40), S(40));
                        Add(kinds[k], btn, null, g);
                        g.DrawString(glyphs[k], glyph, Brushes.White, btn, center);
                    }
                }
                else
                {
                    Rectangle power = new Rectangle(Width - S(88), bottom + S(12), S(40), S(40));
                    Add("power", power, null, g);
                    g.DrawString("\uE7E8", glyph, Brushes.White, power, center);
                }
                using (Pen edge = new Pen(Color.FromArgb(110, 90, 230), S(2)))
                using (GraphicsPath path = Look.Round(new RectangleF(1, 1, Width - 3, Height - 3), 12 * scale)) { g.DrawPath(edge, path); }
            }
            WriteTest();
        }

        private void WriteTest()
        {
            StringBuilder lines = new StringBuilder();
            foreach (Spot spot in spots)
            {
                lines.AppendLine(spot.Kind + "|" + (Left + spot.Area.X + spot.Area.Width / 2) + "|" + (Top + spot.Area.Y + spot.Area.Height / 2)
                                 + "|" + (spot.Entry != null ? spot.Entry.Name : ""));
            }
            string text = "apps=" + apps.Count + " left=" + Left + " width=" + Width + " logo=" + (logo != null ? 1 : 0) + "\r\n" + lines;
            // Written only where the test pre-created the file. In
            // hosted mode Explorer's %TEMP% may differ from any
            // reader's, so every plausible temp directory counts.
            foreach (string dir in StartTempDirs())
            {
                try
                {
                    string path = Path.Combine(dir, "zlagdock-start.txt");
                    if (File.Exists(path)) { File.WriteAllText(path, text); }
                }
                catch (Exception) { }
            }
        }

        private static string[] StartTempDirs()
        {
            List<string> dirs = new List<string>();
            try { dirs.Add(Path.GetTempPath()); } catch (Exception) { }
            try { dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Temp")); } catch (Exception) { }
            try { dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "AppData", "Local", "Temp")); } catch (Exception) { }
            try { dirs.Add(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows), "Temp")); } catch (Exception) { }
            try { dirs.Add(Environment.GetFolderPath(Environment.SpecialFolder.Windows)); } catch (Exception) { }
            return dirs.ToArray();
        }

        // ---- input --------------------------------------------------------------
        private int SpotAt(Point point) { return spots.FindIndex(delegate(Spot s) { return s.Area.Contains(point); }); }

        protected override void OnMouseMove(MouseEventArgs e)
        {
            int at = SpotAt(e.Location);
            if (at != hover) { hover = at; Invalidate(); }
        }

        protected override void OnMouseWheel(MouseEventArgs e)
        {
            if (all || search.Text.Length > 0 || GridStyle(Style))
            {
                int step = GridStyle(Style) && !all ? GridCols(Style) : 3;
                scroll = Math.Max(0, scroll - Math.Sign(e.Delta) * step);
                Invalidate();
            }
        }

        protected override void OnMouseUp(MouseEventArgs e)
        {
            int at = SpotAt(e.Location);
            if (at < 0) { return; }
            Spot spot = spots[at];
            ContextMenuStrip menu = new ContextMenuStrip();
            if (e.Button == MouseButtons.Right)
            {
                if (spot.Kind != "app" || spot.Entry.Id.Length == 0) { return; }
                string id = spot.Entry.Id;
                bool pinned = pins.Contains(id);
                menu.Items.Add(pinned ? "Unpin from Start" : "Pin to Start", null, delegate
                {
                    if (pinned) { pins.Remove(id); } else { pins.Add(id); }
                    SavePins();
                    Invalidate();
                });
                // Pinning to the dock needs an exe path. For apps installed
                // into a Start-menu folder that path is the shortcut's
                // target; Store apps have no classic shortcut and simply
                // do not get this item (they pin to the Start grid above).
                if (DockPinToggle != null)
                {
                    string target = AppList.TargetOf(spot.Entry.Name);
                    if (target.Length > 0)
                    {
                        bool dockPinned = DockPinState != null && DockPinState(target);
                        string pinTarget = target;
                        menu.Items.Add(dockPinned ? "Unpin from dock" : "Pin to dock", null, delegate
                        {
                            DockPinToggle(pinTarget);
                            Hide();
                        });
                    }
                }
            }
            else if (spot.Kind == "app" || spot.Kind == "recent") { Run(spot.Entry); return; }
            else if (spot.Kind == "all" || spot.Kind == "back") { all = spot.Kind == "all"; scroll = 0; hover = -1; Invalidate(); return; }
            else if (spot.Kind == "user")
            {
                menu.Items.Add("Account settings", null, delegate { Hide(); Process.Start("ms-settings:yourinfo"); });
                menu.Items.Add("Lock", null, delegate { Hide(); LockWorkStation(); });
                menu.Items.Add("Sign out", null, delegate { Power("/l"); });
            }
            else if (spot.Kind == "lock") { Hide(); LockWorkStation(); return; }
            else if (spot.Kind == "sleep") { if (!PolicyFlag("NoClose") && !PolicyFlag("NoSleep")) { Hide(); Application.SetSuspendState(PowerState.Suspend, false, false); } return; }
            else if (spot.Kind == "restart") { if (!PolicyFlag("NoClose")) { Power("/r /t 0"); } return; }
            else if (spot.Kind == "power")
            {
                if (GridStyle(Style)) { if (!PolicyFlag("NoClose")) { Power("/s /t 0"); } return; }   // grid footer: direct shut down
                // Mirror what the stock menu shows on this machine: the
                // NoClose policy removes every power command, and Sleep
                // also disappears when a policy or optimizer removed it
                // (NoSleep), so our menu matches either way.
                bool noClose = PolicyFlag("NoClose");
                if (!noClose && !PolicyFlag("NoSleep"))
                {
                    menu.Items.Add("Sleep", null, delegate { Hide(); Application.SetSuspendState(PowerState.Suspend, false, false); });
                }
                if (!noClose)
                {
                    menu.Items.Add("Shut down", null, delegate { Power("/s /t 0"); });
                    menu.Items.Add("Restart", null, delegate { Power("/r /t 0"); });
                }
                if (menu.Items.Count == 0) { menu.Dispose(); return; }
            }
            // The menu belongs to us, so it must not count as leaving the Start menu.
            menu.Show(this, e.Location);
        }

        // Policies\Explorer DWORDs, user and machine: NoClose removes
        // Sleep/Shut down/Restart from the stock Start power menu;
        // NoSleep (set by some debloat tools) removes only Sleep.
        private static bool PolicyFlag(string name)
        {
            foreach (bool machine in new bool[] { false, true })
            {
                try
                {
                    using (RegistryKey key = (machine ? Registry.LocalMachine : Registry.CurrentUser)
                        .OpenSubKey(@"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Explorer"))
                    {
                        if (key == null) { continue; }
                        object v = key.GetValue(name);
                        if (v is int && (int)v == 1) { return true; }
                    }
                }
                catch (Exception) { }
            }
            return false;
        }

        private void Power(string arguments)
        {
            Hide();
            ProcessStartInfo info = new ProcessStartInfo("shutdown.exe", arguments);
            info.UseShellExecute = false;
            info.CreateNoWindow = true;
            Process.Start(info);
        }
    }
}
