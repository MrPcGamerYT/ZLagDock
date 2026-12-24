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
using System.Text;
using System.Windows.Forms;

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
        private static readonly Guid[] SystemStatusGuids =
        {
            new Guid("7820ae73-23e3-4229-82c1-e41cb67d5b9c"),   // volume
            new Guid("7820ae74-23e3-4229-82c1-e41cb67d5b9c"),   // network
            new Guid("7820ae75-23e3-4229-82c1-e41cb67d5b9c"),   // battery / power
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

    // Windows 11 overflow: every tray icon gathered behind the dock's ^
    // button. Clicking ^ opens this panel just above the dock, anchored
    // at the bottom and growing upward, with the icons in big slots --
    // their clicks and right-clicks are the owning apps' own, forwarded
    // exactly like the stock tray (Discord's real Exit menu and all),
    // never custom dock menus. With more than ten icons the panel shows
    // the first ten plus "..."; hovering "..." shifts it to the start
    // and shows every icon.
    internal sealed class TrayOverflow : Form
    {
        private sealed class Spot
        {
            public Rectangle Area;
            public bool More;
            public TrayIcon Icon;
        }

        private const int MaxShown = 10;
        private readonly TrayHost host;
        private readonly float scale;
        private readonly List<TrayIcon> icons = new List<TrayIcon>();
        private readonly List<Spot> spots = new List<Spot>();
        private readonly Timer hideTimer = new Timer();
        private readonly Timer growTimer = new Timer();
        private readonly string testFile = Path.Combine(Path.GetTempPath(), "zlagdock-tray.txt");
        private bool expanded;
        private int hover = -1;
        private float grow;
        private Point anchor;          // screen point the panel's bottom-centre sits at
        private Size fullSize;

        public TrayOverflow(TrayHost host, float scale)
        {
            this.host = host;
            this.scale = scale;
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            DoubleBuffered = true;
            StartPosition = FormStartPosition.Manual;
            BackColor = Color.FromArgb(20, 12, 50);
            hideTimer.Interval = 300;
            hideTimer.Tick += delegate { hideTimer.Stop(); Hide(); };
            growTimer.Interval = 16;
            growTimer.Tick += GrowTick;
        }

        private int S(int value) { return (int)Math.Round(value * scale); }

        protected override CreateParams CreateParams
        {
            get { CreateParams p = base.CreateParams; p.ExStyle |= 0x80 | 0x08000000; return p; }
        }

        protected override bool ShowWithoutActivation { get { return true; } }

        protected override void OnVisibleChanged(EventArgs e)
        {
            if (!Visible) { growTimer.Stop(); hideTimer.Stop(); }
            base.OnVisibleChanged(e);
        }

        public void Toggle(Point centre, int dockTop)
        {
            if (Visible) { Hide(); return; }
            anchor = new Point(centre.X, dockTop - S(6));
            expanded = false;
            hover = -1;
            grow = 0f;
            RefreshIcons();
            if (icons.Count == 0) { return; }
            Place();
            Show();
            growTimer.Start();
        }

        public void RefreshIcons()
        {
            icons.Clear();
            icons.AddRange(host.Visible());
            if (icons.Count == 0) { Hide(); return; }
            Arrange();
            if (Visible) { Place(); Invalidate(); }
        }

        private void Arrange()
        {
            spots.Clear();
            int slot = S(36), pad = S(10);
            List<TrayIcon> shown = expanded || icons.Count <= MaxShown ? icons : icons.GetRange(0, MaxShown);
            bool more = icons.Count > MaxShown;
            int count = shown.Count + (more ? 1 : 0);
            int cols = Math.Min(MaxShown + 1, Math.Max(1, count));
            int rows = Math.Max(1, (count + MaxShown) / (MaxShown + 1));
            int index = 0;
            if (expanded && more) { AddSpot(index++, true, null, cols, slot, pad); }
            foreach (TrayIcon icon in shown) { AddSpot(index++, false, icon, cols, slot, pad); }
            if (more && !expanded) { AddSpot(index++, true, null, cols, slot, pad); }
            fullSize = new Size(pad * 2 + cols * slot, pad * 2 + rows * slot);
        }

        private void AddSpot(int index, bool more, TrayIcon icon, int cols, int slot, int pad)
        {
            Spot spot = new Spot();
            spot.More = more;
            spot.Icon = icon;
            spot.Area = new Rectangle(pad + (index % cols) * slot, pad + (index / cols) * slot, slot, slot);
            spots.Add(spot);
        }

        private void Place()
        {
            Rectangle area = Screen.PrimaryScreen.WorkingArea;
            int x = anchor.X - fullSize.Width / 2;
            x = Math.Max(area.Left + S(4), Math.Min(x, Math.Max(area.Left + S(4), area.Right - fullSize.Width - S(4))));
            int h = Math.Max(1, (int)(fullSize.Height * grow));
            Size = new Size(fullSize.Width, h);
            Location = new Point(x, anchor.Y - h);
            float radius = Math.Min(12 * scale, Height / 2f);
            using (System.Drawing.Drawing2D.GraphicsPath path = Look.Round(new RectangleF(0, 0, Width, Height), radius)) { Region = new Region(path); }
        }

        private void GrowTick(object sender, EventArgs e)
        {
            if (!Visible) { growTimer.Stop(); return; }
            grow = Math.Min(1f, grow + 0.25f);
            Place();
            Invalidate();
            if (grow >= 1f) { growTimer.Stop(); }
        }

        private int SpotAt(Point point)
        {
            if (grow < 1f) { return -1; }
            return spots.FindIndex(delegate(Spot s) { return s.Area.Contains(point); });
        }

        protected override void OnMouseMove(MouseEventArgs e)
        {
            int at = SpotAt(e.Location);
            if (at != hover)
            {
                hover = at;
                // Hovering "..." shifts it to the start and shows every
                // icon; hovering it there gathers them back.
                if (at >= 0 && spots[at].More) { expanded = !expanded; Arrange(); Place(); }
                Invalidate();
            }
        }

        protected override void OnMouseEnter(EventArgs e) { hideTimer.Stop(); base.OnMouseEnter(e); }

        protected override void OnMouseLeave(EventArgs e) { hideTimer.Start(); base.OnMouseLeave(e); }

        protected override void OnMouseUp(MouseEventArgs e)
        {
            int at = SpotAt(e.Location);
            if (at < 0) { Hide(); return; }
            Spot spot = spots[at];
            if (spot.More)
            {
                expanded = !expanded;
                Arrange();
                Place();
                Invalidate();
                return;
            }
            TrayIcon icon = spot.Icon;
            Hide();
            if (icon != null) { host.Click(icon, e.Button == MouseButtons.Right, Cursor.Position); }
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = System.Drawing.Drawing2D.SmoothingMode.AntiAlias;
            g.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
            g.TextRenderingHint = System.Drawing.Text.TextRenderingHint.AntiAliasGridFit;
            using (Pen edge = new Pen(Color.FromArgb(0, 183, 255), 1.4f * scale)) { g.DrawRectangle(edge, 1, 1, Width - 3, Height - 3); }
            // While growing, the panel's bottom part is visible first: the
            // icons rise from the dock instead of dropping from the top.
            int offsetY = fullSize.Height - Height;
            using (StringFormat middle = new StringFormat())
            {
                middle.Alignment = StringAlignment.Center;
                middle.LineAlignment = StringAlignment.Center;
                for (int i = 0; i < spots.Count; i++)
                {
                    Spot spot = spots[i];
                    Rectangle area = new Rectangle(spot.Area.X, spot.Area.Y - offsetY, spot.Area.Width, spot.Area.Height);
                    bool hot = i == hover;
                    if (spot.More)
                    {
                        using (Font font = new Font("Segoe UI Semibold", 14f * scale)) { g.DrawString("...", font, hot ? Brushes.White : Brushes.Gainsboro, area, middle); }
                    }
                    else if (spot.Icon != null && spot.Icon.Image != null)
                    {
                        Rectangle draw = new Rectangle(area.X + (area.Width - S(28)) / 2, area.Y + (area.Height - S(28)) / 2, S(28), S(28));
                        if (hot) { draw = Rectangle.Inflate(draw, S(3), S(3)); }
                        g.DrawImage(spot.Icon.Image, draw);
                    }
                }
            }
            WriteTest();
        }

        // For the automated test only: written when the test has created the file.
        private void WriteTest()
        {
            if (!File.Exists(testFile)) { return; }
            StringBuilder lines = new StringBuilder();
            foreach (Spot spot in spots)
            {
                string name = spot.More ? "" : spot.Icon.Tip + (spot.Icon.Guid != Guid.Empty ? " guid=" + spot.Icon.Guid : "");
                lines.AppendLine((spot.More ? "more" : "tray") + "|" + (Location.X + spot.Area.X + spot.Area.Width / 2) + "|" + (Location.Y + spot.Area.Y + spot.Area.Height / 2) + "|" + name);
            }
            try { File.WriteAllText(testFile, lines.ToString()); }
            catch (IOException) { }
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing) { hideTimer.Dispose(); growTimer.Dispose(); }
            base.Dispose(disposing);
        }
    }
}
