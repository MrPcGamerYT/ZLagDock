using System;
using System.Collections.Generic;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Windows.Forms;

// Hover window previews, lumbak-style (apps/dock popups/preview.rs):
// hover an app tile -> after a delay, a card floats above it showing
// its window(s) as live DWM thumbnails with a title header; moving
// to another tile switches instantly; leaving starts a grace timer,
// then the card closes. Clicking a thumbnail focuses that window.
namespace ZLagDock
{
    internal sealed class PreviewController : IDisposable
    {
        // Card geometry / timing (lumbak preview.rs), scaled by DPI.
        private const int CardWConst = 220;
        private const int PadConst = 16;
        private const int HeadConst = 30;
        private const int LiftConst = 8;
        private const int GraceDockMs = 350;    // close after leaving the dock
        private const int GracePopMs = 300;     // close after leaving the card
        private const int SwitchMs = 200;       // folder-panel switch (readability, not the preview)
        private const int PeekMs = 400;         // thumbnail registration fade-in window
        private const int HoldMs = 600;         // min dwell before a thumbnail may be replaced
        private const int HoldCardMs = 400;     // min dwell before the card may close/switch
        private const int TickMs = 40;

        private readonly Dock dock;
        private readonly bool enabled = true;
        private readonly int delayMs;

        private readonly System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer();

        private Form card;
        private Panel headerPanel;
        private Label titleLabel;
        private PictureBox bodyBox;          // home of the current thumbnail
        private List<Panel> thumbHomes;
        private string shownKey;             // app key whose windows we show
        private int shownTile = -1;
        private long shownAt;                // Environment.TickCount when shown
        private bool showing;
        private App generating;              // app a generation pass is running for
        private App pending;                 // app scheduled to open after the delay
        private long pendingAt;
        private long closeAt;                // 0 = none; else tick to close at
        private bool cursorInCard;
        private bool thumbQueued;
        private PictureBox pendingThumb;     // queued thumbnail control (drawn later)
        private int pendingSrcW, pendingSrcH;

        private const int ThumbId = 1;

        private sealed class ThumbHost : PictureBox
        {
            public IntPtr Window;
            public string Title;
            public long RegisteredAt;
            public bool Ready;
        }

        public PreviewController(Dock dock)
        {
            this.dock = dock;
            enabled = Settings.Get("previews", 1) == 1;
            delayMs = Math.Max(0, Settings.Get("previewdelay", 400));
            timer.Interval = TickMs;
            timer.Tick += Tick;
        }

        public void Dispose()
        {
            StopTimer();
            HideCard();
        }

        private void StartTimer()
        {
            try { if (!timer.Enabled) { timer.Start(); } } catch (Exception) { }
        }

        private void StopTimer()
        {
            try { timer.Stop(); } catch (Exception) { }
        }

        // Called from Dock.OnMouseMove whenever the hovered slot changes.
        public void HoverChanged()
        {
            Item item = dock.HoverItem;
            bool onCardTrigger = item != null && item.Kind == "app" && item.App != null && item.App.Windows.Count > 0;
            if (!enabled)
            {
                if (showing) { HideCard(); }
                pending = null;
                return;
            }
            if (showing)
            {
                // Moving between tiles while a preview is up switches
                // immediately (lumbak: the summary updates under the
                // pointer; no second delay).
                if (onCardTrigger && item.App != hoverShownApp())
                {
                    Generate(item.App);
                }
                else if (!onCardTrigger)
                {
                    ScheduleClose(Environment.TickCount + GraceDockMs);
                }
                else
                {
                    closeAt = 0;
                    StartTimer();
                }
                return;
            }
            if (onCardTrigger)
            {
                if (pending != item.App)
                {
                    pending = item.App;
                    pendingAt = Environment.TickCount + Math.Max(50, delayMs);
                }
                StartTimer();
            }
            else
            {
                pending = null;
            }
        }

        // Called from Dock.OnMouseLeave.
        public void LeftDock()
        {
            if (showing) { ScheduleClose(Environment.TickCount + GraceDockMs); }
            pending = null;
        }

        private App hoverShownApp()
        {
            return generating != null ? generating : pending;
        }

        private void ScheduleClose(int at)
        {
            closeAt = at;
            StartTimer();
        }

        private void Tick(object sender, EventArgs e)
        {
            int now = Environment.TickCount;
            if (pending != null && now >= pendingAt)
            {
                App app = pending;
                pending = null;
                Generate(app);
            }
            if (thumbQueued && pendingThumb != null && !ThumbReady(pendingThumb))
            {
                // The DWM delivers the first thumbnail frames
                // asynchronously; check every tick until visible.
                CheckThumbnail(pendingThumb);
            }
            if (closeAt != 0 && now >= closeAt && !cursorInCard)
            {
                if (now - shownAt < HoldCardMs && !AppGone(shownKey == null ? null : FindApp(shownKey)))
                {
                    closeAt = now + 25;
                }
                else
                {
                    HideCard();
                    return;
                }
            }
            if (!showing && pending == null && closeAt == 0 && !thumbQueued)
            {
                StopTimer();
            }
        }

        private bool AppGone(App app) { return app == null || app.Windows.Count == 0; }

        private App FindApp(string key)
        {
            foreach (App a in dock.AppsSnapshot())
            {
                if (AppKey(a) == key) { return a; }
            }
            return null;
        }

        private static string AppKey(App app)
        {
            return app == null ? null : app.Exe + "|" + app.Args;
        }

        private bool ThumbReady(Control c)
        {
            ThumbHost host = c as ThumbHost;
            return host != null && host.Ready;
        }

        // lumbak preview.rs generate(): rebuild the card for an app.
        private void Generate(App app)
        {
            if (app == null || app.Windows.Count == 0) { return; }
            string key = AppKey(app);
            long now = Environment.TickCount;
            if (key == shownKey && showing && now - shownAt < HoldCardMs)
            {
                closeAt = 0;
                StartTimer();
                return;
            }
            showing = true;
            shownKey = key;
            shownAt = now;
            generating = app;
            pending = null;
            closeAt = 0;

            Item tileItem = FindItem(app);
            if (tileItem == null) { showing = false; return; }
            Rectangle tile = dock.ScreenRectOf(tileItem);
            PlaceCard(tile, app.Windows.Count);
        }

        private Item FindItem(App app)
        {
            foreach (Item item in dock.ItemsSnapshot())
            {
                if (item.Kind == "app" && item.App == app) { return item; }
            }
            return null;
        }

        private void PlaceCard(Rectangle tile, int windowCount)
        {
            int cardW = dock.ScalePx(CardWConst);
            int pad = dock.ScalePx(PadConst);
            int head = dock.ScalePx(HeadConst);
            int lift = dock.ScalePx(LiftConst);
            int bodyH = dock.ScalePx(124);
            int listH = dock.ScalePx(18) + dock.ScalePx(6);
            int visualW = cardW + pad * 2;
            int listFormH = windowCount > 1 ? listH * windowCount : 0;
            int cardH = head + (windowCount > 1 ? bodyH * windowCount : bodyH) + listFormH;

            var screen = Screen.FromPoint(new Point(tile.X + tile.Width / 2, tile.Y));
            Rectangle work = screen.WorkingArea;
            int x = tile.X + tile.Width / 2 - visualW / 2;
            int y = dock.DockTop - lift - cardH;
            if (x < work.Left) { x = work.Left; }
            if (x + visualW > work.Right) { x = work.Right - visualW; }
            if (y < work.Top) { y = work.Top; }

            EnsureCard();
            card.Location = new Point(x, y);
            card.ClientSize = new Size(visualW, cardH);
            BuildCardBody(FindApp(shownKey), pad, head, bodyH, listH);
            if (!card.Visible) { card.Show(); }
            card.BringToFront();
            StartTimer();
        }

        private void EnsureCard()
        {
            if (card != null) { return; }
            card = new Form();
            card.FormBorderStyle = FormBorderStyle.None;
            card.ShowInTaskbar = false;
            card.TopMost = true;
            card.BackColor = Color.FromArgb(32, 32, 38);
            card.Padding = new Padding(0);

            headerPanel = new Panel();
            headerPanel.BackColor = Color.FromArgb(38, 38, 46);
            headerPanel.Dock = DockStyle.Top;

            titleLabel = new Label();
            titleLabel.AutoSize = false;
            titleLabel.ForeColor = Color.White;
            titleLabel.BackColor = Color.Transparent;
            titleLabel.Dock = DockStyle.Fill;
            titleLabel.TextAlign = ContentAlignment.MiddleLeft;
            headerPanel.Controls.Add(titleLabel);

            Panel bodyWrap = new Panel();
            bodyWrap.Dock = DockStyle.Fill;
            bodyWrap.BackColor = Color.FromArgb(32, 32, 38);
            bodyBox = new PictureBox();
            bodyBox.BackColor = Color.FromArgb(32, 32, 38);
            bodyBox.Dock = DockStyle.Fill;
            bodyBox.SizeMode = PictureBoxSizeMode.Zoom;
            bodyWrap.Controls.Add(bodyBox);

            card.Controls.Add(bodyWrap);
            card.Controls.Add(headerPanel);

            card.MouseEnter += CardEnter;
            card.MouseLeave += CardLeave;
            headerPanel.MouseEnter += CardEnter;
            headerPanel.MouseLeave += CardLeave;
            bodyWrap.MouseEnter += CardEnter;
            bodyWrap.MouseLeave += CardLeave;
            bodyBox.MouseEnter += CardEnter;
            bodyBox.MouseLeave += CardLeave;
        }

        // Dispose every thumbnail host (and list row) from the last
        // card body. The single-window bodyBox always survives.
        private void ClearThumbs()
        {
            if (thumbHomes == null) { return; }
            Panel bodyWrap = bodyBox != null ? bodyBox.Parent : null;
            foreach (Panel home in thumbHomes)
            {
                for (int i = home.Controls.Count - 1; i >= 0; i--)
                {
                    Control c = home.Controls[i];
                    ThumbHost th = c as ThumbHost;
                    if (th != null && th.Tag is IntPtr) { try { Native.DwmUnregisterThumbnail((IntPtr)th.Tag); } catch (Exception) { } th.Tag = null; }
                    home.Controls.RemoveAt(i);
                    c.Dispose();
                }
                if (home != bodyWrap)
                {
                    if (home.Parent != null) { home.Parent.Controls.Remove(home); }
                    home.Dispose();
                }
            }
            thumbHomes.Clear();
        }

        private void BuildCardBody(App app, int pad, int head, int bodyH, int listH)
        {
            if (app == null) { return; }
            // Clear previous thumbnail controls.
            ClearThumbs();
            thumbHomes = new List<Panel>();
            pendingThumb = null;
            thumbQueued = false;

            headerPanel.Height = head;
            Bitmap icon = null;
            try { icon = dock.AppIcon(app); } catch (Exception) { }
            string title = app.Name;
            if (app.Windows.Count == 1)
            {
                try { title = Native.TitleOf(app.Windows[0]); if (string.IsNullOrEmpty(title)) { title = app.Name; } } catch (Exception) { }
            }
            titleLabel.Text = "  " + title;
            titleLabel.Font = new Font("Segoe UI", 9f * (float)dock.ScalePx(100) / 96f, FontStyle.Regular);
            if (icon != null)
            {
                PictureBox ico = new PictureBox();
                ico.Image = icon;
                ico.SizeMode = PictureBoxSizeMode.Zoom;
                ico.Location = new Point(pad / 2, (head - dock.ScalePx(18)) / 2);
                ico.Size = new Size(dock.ScalePx(18), dock.ScalePx(18));
                ico.BackColor = Color.Transparent;
                headerPanel.Controls.Add(ico);
                ico.SendToBack();
                titleLabel.Padding = new Padding(dock.ScalePx(22), 0, 0, 0);
            }
            else
            {
                titleLabel.Padding = new Padding(0);
            }

            Panel bodyWrap = bodyBox.Parent;
            if (app.Windows.Count == 1 && bodyWrap != null)
            {
                IntPtr win = app.Windows[0];
                ThumbHost host = new ThumbHost();
                host.Window = win;
                host.Title = null;
                try { host.Title = Native.TitleOf(win); } catch (Exception) { }
                host.BackColor = Color.Black;
                host.Dock = DockStyle.Fill;
                host.Cursor = Cursors.Hand;
                host.MouseClick += ThumbClick;
                host.MouseEnter += CardEnter;
                host.MouseLeave += CardLeave;
                bodyWrap.Controls.Add(host);
                host.BringToFront();
                RegisterThumbnail(host, win);
                thumbHomes.Add(bodyWrap);
                pendingThumb = host;
                thumbQueued = true;
                CheckThumbnail(host);
            }
            else if (app.Windows.Count > 1)
            {
                // List form: one row per window with a live thumbnail
                // strip on the left and the title on the right.
                int y = 0;
                foreach (IntPtr win in app.Windows)
                {
                    Panel row = new Panel();
                    row.Height = bodyH;
                    row.Dock = DockStyle.Top;
                    row.BackColor = Color.FromArgb(32, 32, 38);
                    row.MouseEnter += CardEnter;
                    row.MouseLeave += CardLeave;

                    ThumbHost host = new ThumbHost();
                    host.Window = win;
                    try { host.Title = Native.TitleOf(win); } catch (Exception) { }
                    host.Width = dock.ScalePx(96);
                    host.Height = bodyH - pad / 2;
                    host.Left = pad / 2;
                    host.Top = pad / 4;
                    host.BackColor = Color.Black;
                    host.Cursor = Cursors.Hand;
                    host.MouseClick += ThumbClick;
                    host.MouseEnter += CardEnter;
                    host.MouseLeave += CardLeave;
                    row.Controls.Add(host);
                    RegisterThumbnail(host, win);
                    CheckThumbnail(host);

                    Label lbl = new Label();
                    lbl.AutoSize = false;
                    lbl.Left = host.Width + pad;
                    lbl.Top = pad / 2;
                    lbl.Width = card.ClientSize.Width - lbl.Left - pad / 2;
                    lbl.Height = bodyH - pad;
                    lbl.ForeColor = Color.Gainsboro;
                    lbl.TextAlign = ContentAlignment.MiddleLeft;
                    string t = host.Title;
                    lbl.Text = string.IsNullOrEmpty(t) ? app.Name : t;
                    lbl.Font = new Font("Segoe UI", 9f * (float)dock.ScalePx(100) / 96f, FontStyle.Regular);
                    lbl.MouseClick += ThumbClick;
                    lbl.Tag = win;
                    lbl.MouseEnter += CardEnter;
                    lbl.MouseLeave += CardLeave;
                    row.Controls.Add(lbl);

                    bodyWrap.Controls.Add(row);
                    row.BringToFront();
                    thumbHomes.Add(row);
                    y += bodyH;
                }
            }
        }

        private void RegisterThumbnail(ThumbHost host, IntPtr win)
        {
            try
            {
                IntPtr thumb;
                int hr = Native.DwmRegisterThumbnail(host.Handle, win, out thumb);
                if (hr != 0 || thumb == IntPtr.Zero) { return; }
                host.Tag = thumb;
            }
            catch (Exception) { }
        }

        private void CheckThumbnail(PictureBox hostControl)
        {
            ThumbHost host = hostControl as ThumbHost;
            if (host == null || host.Tag == null) { return; }
            IntPtr thumb = (IntPtr)host.Tag;
            try
            {
                int w = 0, h = 0;
                int hr = Native.DwmQueryThumbnailSourceSize(thumb, out w, out h);
                if (hr == 0 && w > 0 && h > 0)
                {
                    if (!host.Ready)
                    {
                        pendingSrcW = w; pendingSrcH = h;
                    }
                    ApplyThumbnailLayout(host, w, h);
                    host.Ready = true;
                    host.RegisteredAt = Environment.TickCount;
                    if (pendingThumb == host) { thumbQueued = false; pendingThumb = null; }
                }
            }
            catch (Exception) { }
        }

        private void ApplyThumbnailLayout(ThumbHost host, int srcW, int srcH)
        {
            try
            {
                Native.DwmThumbProps props = new Native.DwmThumbProps();
                props.Flags = 0x1 | 0x2 | 0x4 | 0x8;   // RECTDEST | RECTSOURCE | OPACITY | VISIBLE
                props.Dest = host.ClientRectangle;
                props.Src = new Rectangle(0, 0, srcW, srcH);
                props.Opacity = 255;
                props.FVisible = true;
                props.FSourceWindow = false;
                Native.DwmUpdateThumbnailProperties(thumbHandle(host), ref props);
            }
            catch (Exception) { }
        }

        private IntPtr thumbHandle(ThumbHost host)
        {
            return host.Tag is IntPtr ? (IntPtr)host.Tag : IntPtr.Zero;
        }

        private void ThumbClick(object sender, MouseEventArgs e)
        {
            ThumbHost host = sender as ThumbHost;
            IntPtr win = IntPtr.Zero;
            if (host != null) { win = host.Window; }
            else
            {
                Label lbl = sender as Label;
                if (lbl != null && lbl.Tag is IntPtr) { win = (IntPtr)lbl.Tag; }
            }
            if (win != IntPtr.Zero)
            {
                try { Dock.Focus(win); } catch (Exception) { }
            }
            HideCard();
        }

        private void CardEnter(object sender, EventArgs e)
        {
            cursorInCard = true;
            closeAt = 0;
        }

        private void CardLeave(object sender, EventArgs e)
        {
            // Only schedule when really leaving the whole card: the
            // child controls raise their own enter/leave pairs.
            try
            {
                Point p = Cursor.Position;
                Rectangle r = card.Bounds;
                if (!r.Contains(p))
                {
                    cursorInCard = false;
                    ScheduleClose(Environment.TickCount + GracePopMs);
                }
            }
            catch (Exception) { }
        }

        private void HideCard()
        {
            showing = false;
            shownKey = null;
            generating = null;
            pending = null;
            closeAt = 0;
            thumbQueued = false;
            pendingThumb = null;
            if (card != null)
            {
                try { card.Hide(); } catch (Exception) { }
            }
            ClearThumbs();
            StopTimer();
        }
    }
}
