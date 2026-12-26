using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Windows.Forms;

// Hover window previews, modeled on lumbak's popups/preview.rs:
// hovering an app tile for the configured delay opens one layered
// popup above it with a live DWM thumbnail per window -- registered
// on the popup's own HWND, aspect-shaped cards side by side, each
// with the app icon + window title header and a close button.
// Moving to another tile swaps content at once; leaving closes
// after a short grace. Hovering a card peeks: the monitor dims and
// the window shows full size where it is. Clicking a card activates
// its window; its X closes it. The popup never takes activation.
//
// Portions derived from lumbak (https://github.com/Joansitoh/lumbak),
// MIT License, Copyright (c) Joansitoh.
namespace ZLag
{
    internal sealed class PreviewController : IDisposable
    {
        // Logical px (lumbak preview.rs constants).
        private const float PAD = 16f;      // shadow margin inside the window
        private const float CARD_W = 262f;  // widest thumbnail
        private const float SIDE = 6f;
        private const float GAP = 8f;
        private const float EDGE = 5f;
        private const float HEAD = 30f;
        private const float FOOT = 6f;
        private const float LIFT = 8f;
        private const int GRACE_DOCK = 350;
        private const int GRACE_POP = 300;
        private const int PEEK_MS = 400;
        private const int FADE_MS = 160;
        private const int PEEK_FADE_MS = 180;

        private readonly Dock dock;
        private readonly bool enabled;
        private readonly bool peekOn;
        private readonly int delayMs;
        private readonly System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer();

        private CardForm card;              // layered popup, created lazily
        private PeekForm peekForm;          // click-through dim layer, lazy
        private Bitmap peekBmp;             // solid black, monitor-sized (cached)
        private IntPtr peekThumb;
        private IntPtr peekWin;
        private bool peekVisible;
        private bool peekPlaced;
        private bool peekFadeIn;
        private bool peekFadingOut;
        private int peekFadeStart;
        private float peekAt;               // 0..1 dim amount now
        private float peekFromAt;
        private IntPtr peekPendingWin;
        private int peekPendingAt;

        private string shownKey;
        private List<WinInfo> shownWins = new List<WinInfo>();
        private float cw, tallest, winW, winH;
        private float[] thumbHts = new float[0];
        private Rectangle monRect;
        private int hot = -1;
        private bool hotX;
        private int downCard = -1;
        private bool downX;
        private bool cursorInCard;
        private App pending;
        private int pendingAt;
        private int closeAt;
        private bool showing;
        private bool fading;
        private int fadeStart;
        private byte curAlpha = 255;
        private readonly List<IntPtr> thumbs = new List<IntPtr>();
        private readonly List<bool> thumbPlaced = new List<bool>();

        private sealed class WinInfo
        {
            public IntPtr Hwnd;
            public string Title;
        }

        private sealed class CardForm : Form
        {
            public CardForm()
            {
                FormBorderStyle = FormBorderStyle.None;
                ShowInTaskbar = false;
                TopMost = true;
                StartPosition = FormStartPosition.Manual;
                BackColor = Color.FromArgb(30, 21, 52);
            }

            protected override bool ShowWithoutActivation { get { return true; } }

            protected override CreateParams CreateParams
            {
                get
                {
                    CreateParams p = base.CreateParams;
                    p.ExStyle |= 0x00080000 | 0x08000000 | 0x00000080;   // LAYERED | NOACTIVATE | TOOLWINDOW
                    return p;
                }
            }
        }

        private sealed class PeekForm : Form
        {
            public PeekForm()
            {
                FormBorderStyle = FormBorderStyle.None;
                ShowInTaskbar = false;
                TopMost = true;
                StartPosition = FormStartPosition.Manual;
                BackColor = Color.Black;
            }

            protected override bool ShowWithoutActivation { get { return true; } }

            protected override CreateParams CreateParams
            {
                get
                {
                    CreateParams p = base.CreateParams;
                    p.ExStyle |= 0x00080000 | 0x08000000 | 0x00000080 | 0x00000020;   // LAYERED | NOACTIVATE | TOOLWINDOW | TRANSPARENT
                    return p;
                }
            }
        }

        public PreviewController(Dock dock)
        {
            this.dock = dock;
            enabled = Settings.Get("previews", 1) == 1;
            peekOn = Settings.Get("peek", 1) == 1;
            delayMs = Math.Max(0, Settings.Get("previewdelay", 400));
            timer.Interval = 40;
            timer.Tick += Tick;
        }

        public void Dispose()
        {
            try { timer.Stop(); } catch (Exception) { }
            try { timer.Dispose(); } catch (Exception) { }
            HideCard();
            if (card != null) { try { card.Dispose(); } catch (Exception) { } card = null; }
            if (peekForm != null) { try { peekForm.Dispose(); } catch (Exception) { } peekForm = null; }
            if (peekBmp != null) { peekBmp.Dispose(); peekBmp = null; }
        }

        private int Px(float v) { return (int)Math.Round(v * dock.UiScale); }

        private static int ClampInt(int v, int lo, int hi)
        {
            if (v < lo) { return lo; }
            if (v > hi) { return hi; }
            return v;
        }

        private void StartTimer()
        {
            try { if (!timer.Enabled) { timer.Start(); } } catch (Exception) { }
        }

        private void MaybeStopTimer()
        {
            try
            {
                if (!showing && pending == null && closeAt == 0 && !fading
                    && !peekFadeIn && !peekFadingOut && peekPendingWin == IntPtr.Zero)
                {
                    timer.Stop();
                }
            }
            catch (Exception) { }
        }

        // Called from Dock.OnMouseMove whenever the hovered slot changes.
        public void HoverChanged()
        {
            Item item = dock.HoverItem;
            App app = null;
            if (item != null && item.Kind == "app" && item.App != null && item.App.Windows.Count > 0) { app = item.App; }
            if (!enabled || app == null)
            {
                pending = null;
                if (showing) { closeAt = Environment.TickCount + GRACE_DOCK; StartTimer(); }
                return;
            }
            closeAt = 0;
            if (showing && shownKey == app.Key) { StartTimer(); return; }
            pending = app;
            // Once a popup is up, moving to another tile switches at
            // once; with none up, the configured delay applies.
            pendingAt = showing ? 0 : Environment.TickCount + delayMs;
            StartTimer();
        }

        // Called from Dock.OnMouseLeave.
        public void LeftDock()
        {
            pending = null;
            if (showing) { closeAt = Environment.TickCount + GRACE_DOCK; StartTimer(); }
        }

        private App FindApp(string key)
        {
            if (key == null) { return null; }
            foreach (App a in dock.AppsSnapshot)
            {
                if (a.Key == key) { return a; }
            }
            return null;
        }

        private Item FindItem(App app)
        {
            foreach (Item item in dock.ItemsSnapshot)
            {
                if (item.Kind == "app" && item.App == app) { return item; }
            }
            return null;
        }

        private static List<WinInfo> WinsOf(App app)
        {
            List<WinInfo> list = new List<WinInfo>();
            if (app == null) { return list; }
            foreach (IntPtr w in app.Windows)
            {
                WinInfo info = new WinInfo();
                info.Hwnd = w;
                try { info.Title = Native.TitleOf(w); } catch (Exception) { }
                list.Add(info);
            }
            return list;
        }

        // A window's rect on screen (its restored one while minimized).
        private static Rectangle WindowRectOf(IntPtr h)
        {
            Rectangle r = Rectangle.Empty;
            try
            {
                if (Native.IsIconic(h))
                {
                    Native.WindowPlacement wp = new Native.WindowPlacement();
                    wp.length = Marshal.SizeOf(typeof(Native.WindowPlacement));
                    if (Native.GetWindowPlacement(h, ref wp))
                    {
                        r = wp.rcNormalPosition;
                        if ((wp.flags & 2) != 0)   // restores to maximized: work area
                        {
                            try { r = Screen.FromRectangle(r).WorkingArea; } catch (Exception) { }
                        }
                    }
                }
                else
                {
                    Native.Rect nr;
                    if (Native.GetWindowRect(h, out nr)) { r = new Rectangle(nr.Left, nr.Top, nr.Right - nr.Left, nr.Bottom - nr.Top); }
                }
            }
            catch (Exception) { }
            if (r.Width <= 0) { r.Width = 1; }
            if (r.Height <= 0) { r.Height = 1; }
            return r;
        }

        private float CardX(int i) { return PAD + EDGE + i * (cw + 2f * SIDE + GAP); }

        private float CardH { get { return HEAD + tallest + FOOT; } }

        private void ComputeLayout(List<WinInfo> wins)
        {
            int n = Math.Max(1, wins.Count);
            float monW = dock.UiScale > 0f ? monRect.Width / dock.UiScale : 1920f;
            float w = (float)Math.Floor(Math.Min((double)CARD_W, (monW - 2.0 * PAD - 16.0) / n - 14.0));
            cw = Math.Max(40f, w);
            thumbHts = new float[wins.Count];
            tallest = 0f;
            for (int i = 0; i < wins.Count; i++)
            {
                Rectangle r = WindowRectOf(wins[i].Hwnd);
                float a = (float)Math.Max(1, r.Width) / (float)Math.Max(1, r.Height);
                float th = cw / a;
                if (th < 50f) { th = 50f; }
                if (th > cw * 1.1f) { th = cw * 1.1f; }
                thumbHts[i] = (float)Math.Round(th);
                if (thumbHts[i] > tallest) { tallest = thumbHts[i]; }
            }
            winW = 2f * (PAD + EDGE) + n * (cw + 2f * SIDE) + (n - 1) * GAP;
            winH = 2f * (PAD + EDGE) + CardH;
        }

        private Rectangle ThumbRectPhys(int i)
        {
            return new Rectangle(Px(CardX(i) + SIDE), Px(PAD + EDGE + HEAD), Math.Max(1, Px(cw)), Math.Max(1, Px(thumbHts[i])));
        }

        private bool HitCard(float lx, float ly, out int idx, out bool onX)
        {
            idx = -1;
            onX = false;
            float top = PAD + EDGE;
            if (ly < top || ly >= top + CardH) { return false; }
            float w = cw + 2f * SIDE;
            for (int i = 0; i < shownWins.Count; i++)
            {
                float x0 = CardX(i);
                if (lx >= x0 && lx < x0 + w)
                {
                    idx = i;
                    float rx = lx - x0;
                    float ry = ly - top;
                    onX = rx >= w - 28f && rx < w - 6f && ry >= 4f && ry < 26f;
                    return true;
                }
            }
            return false;
        }

        private void OpenApp(App app, bool fresh)
        {
            List<WinInfo> wins = WinsOf(app);
            if (wins.Count == 0) { HideCard(); return; }
            PlaceWins(app, wins, fresh, false);
        }

        private void PlaceWins(App app, List<WinInfo> wins, bool fresh, bool keepPeek)
        {
            if (app == null || wins == null || wins.Count == 0) { HideCard(); return; }
            Item item = FindItem(app);
            if (item == null) { HideCard(); return; }
            if (!keepPeek) { StopPeek(false); }
            Point anchor = dock.TileAnchor(item);
            anchor.Y -= Px(LIFT);
            try { monRect = Screen.FromPoint(anchor).Bounds; }
            catch (Exception) { monRect = Screen.PrimaryScreen.Bounds; }
            shownKey = app.Key;
            shownWins = wins;
            ComputeLayout(wins);
            if (card == null)
            {
                card = new CardForm();
                card.MouseMove += CardMouseMove;
                card.MouseDown += CardMouseDown;
                card.MouseUp += CardMouseUp;
                card.MouseLeave += CardMouseLeave;
            }
            int W = Math.Max(1, Px(winW));
            int H = Math.Max(1, Px(winH));
            int x = ClampInt(anchor.X - W / 2, monRect.Left, Math.Max(monRect.Left, monRect.Right - W));
            int y = ClampInt(anchor.Y - H + Px(PAD), monRect.Top, Math.Max(monRect.Top, monRect.Bottom - H));
            card.Size = new Size(W, H);
            card.Location = new Point(x, y);
            UnregisterThumbs();
            if (!card.Visible) { card.Show(); }
            for (int i = 0; i < wins.Count; i++)
            {
                IntPtr t = IntPtr.Zero;
                int hr = Native.IsWindow(wins[i].Hwnd) ? Native.DwmRegisterThumbnail(card.Handle, wins[i].Hwnd, out t) : -1;
                if (hr == 0 && t != IntPtr.Zero) { thumbs.Add(t); thumbPlaced.Add(false); }
                else { thumbs.Add(IntPtr.Zero); thumbPlaced.Add(true); }
            }
            showing = true;
            closeAt = 0;
            hot = -1;
            hotX = false;
            downCard = -1;
            fading = fresh;
            fadeStart = Environment.TickCount;
            for (int i = 0; i < thumbs.Count; i++) { PlaceThumb(i); }
            Render(fresh ? (byte)0 : (byte)255);
            StartTimer();
        }

        private void HideCard()
        {
            showing = false;
            shownKey = null;
            shownWins = new List<WinInfo>();
            pending = null;
            closeAt = 0;
            hot = -1;
            hotX = false;
            downCard = -1;
            cursorInCard = false;
            UnregisterThumbs();
            StopPeek(false);
            if (card != null && card.Visible) { try { card.Hide(); } catch (Exception) { } }
            MaybeStopTimer();
        }

        private void UnregisterThumbs()
        {
            foreach (IntPtr t in thumbs)
            {
                if (t != IntPtr.Zero) { try { Native.DwmUnregisterThumbnail(t); } catch (Exception) { } }
            }
            thumbs.Clear();
            thumbPlaced.Clear();
        }

        private bool PlaceThumb(int i)
        {
            if (i < 0 || i >= thumbs.Count || thumbs[i] == IntPtr.Zero || thumbPlaced[i]) { return thumbPlaced.Count > i && thumbPlaced[i]; }
            Native.Sz sz;
            int hr = Native.DwmQueryThumbnailSourceSize(thumbs[i], out sz);
            if (hr != 0 || sz.W <= 0 || sz.H <= 0) { return false; }
            Rectangle rect = ThumbRectPhys(i);
            float fw = rect.Width, fh = rect.Height;
            float k = Math.Min(fw / sz.W, fh / sz.H);
            int dw = Math.Max(1, (int)Math.Round(sz.W * k));
            int dh = Math.Max(1, (int)Math.Round(sz.H * k));
            Rectangle dest = new Rectangle(rect.X + (rect.Width - dw) / 2, rect.Y + (rect.Height - dh) / 2, dw, dh);
            Native.DwmThumbProps props = new Native.DwmThumbProps();
            props.Flags = 0x1u | 0x4u | 0x8u;   // RECTDESTINATION | OPACITY | VISIBLE
            props.Dest = dest;
            props.Opacity = 255;
            props.FVisible = true;
            props.FSourceWindow = false;
            if (Native.DwmUpdateThumbnailProperties(thumbs[i], ref props) == 0) { thumbPlaced[i] = true; return true; }
            return false;
        }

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

        private static void PushLayered(IntPtr hwnd, Bitmap bmp, byte alpha, Point dst)
        {
            using (Graphics g = Graphics.FromImage(bmp))
            {
                IntPtr hdc = g.GetHdc();
                try
                {
                    Native.Sz size = new Native.Sz(bmp.Width, bmp.Height);
                    Native.Sz srcPos = new Native.Sz(0, 0);
                    Native.Blend blend = new Native.Blend();
                    blend.Op = 0;
                    blend.Flags = 0;
                    blend.Alpha = alpha;
                    blend.Format = 1;   // AC_SRC_ALPHA
                    Native.UpdateLayeredWindow(hwnd, IntPtr.Zero, ref dst, ref size, hdc, ref srcPos, 0, ref blend, 2);
                }
                finally { g.ReleaseHdc(hdc); }
            }
        }

        private void Render(byte alpha)
        {
            curAlpha = alpha;
            if (card == null || !showing) { return; }
            int W = Math.Max(1, Px(winW));
            int H = Math.Max(1, Px(winH));
            using (Bitmap bmp = new Bitmap(W, H, PixelFormat.Format32bppArgb))
            {
                using (Graphics g = Graphics.FromImage(bmp))
                {
                    g.SmoothingMode = SmoothingMode.AntiAlias;
                    g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                    g.TextRenderingHint = System.Drawing.Text.TextRenderingHint.AntiAliasGridFit;
                    RectangleF box = new RectangleF(Px(PAD), Px(PAD), W - 2 * Px(PAD), H - 2 * Px(PAD));
                    // Soft shadow in the PAD margin (blur ~14 logical px, offset down 4).
                    for (int s = 7; s >= 1; s--)
                    {
                        float grow = Px(2f * s);
                        RectangleF sr = new RectangleF(box.X - grow, box.Y - grow + Px(4f), box.Width + 2 * grow, box.Height + 2 * grow);
                        using (GraphicsPath sp = Rounded(sr, Px(8f) + grow))
                        using (SolidBrush sb = new SolidBrush(Color.FromArgb(12, 0, 0, 0))) { g.FillPath(sb, sp); }
                    }
                    using (GraphicsPath bp = Rounded(box, Px(10f)))
                    {
                        using (LinearGradientBrush bf = new LinearGradientBrush(box, Color.FromArgb(250, 52, 40, 84), Color.FromArgb(250, 26, 20, 48), LinearGradientMode.Vertical)) { g.FillPath(bf, bp); }
                        using (Pen pen = new Pen(Color.FromArgb(46, 255, 255, 255), Math.Max(1f, Px(1f)))) { g.DrawPath(pen, bp); }
                    }
                    Bitmap icon = null;
                    try { App a0 = FindApp(shownKey); if (a0 != null) { icon = dock.AppIcon(a0); } } catch (Exception) { }
                    using (Font font = new Font("Segoe UI Variable Text", 9f * dock.UiScale, FontStyle.Bold, GraphicsUnit.Point))
                    using (StringFormat fmt = new StringFormat())
                    {
                        fmt.Trimming = StringTrimming.EllipsisCharacter;
                        fmt.FormatFlags = StringFormatFlags.NoWrap;
                        fmt.LineAlignment = StringAlignment.Center;
                        fmt.Alignment = StringAlignment.Near;
                        for (int i = 0; i < shownWins.Count; i++)
                        {
                            float cx = CardX(i);
                            float cardW = cw + 2f * SIDE;
                            RectangleF cr = new RectangleF(Px(cx), Px(PAD + EDGE), Px(cardW), Px(CardH));
                            // Each card is its own dark tile (the
                            // lumbak preview spec); the hovered one
                            // lightens and alone carries the close X.
                            using (GraphicsPath cp = Rounded(cr, Px(8f)))
                            using (SolidBrush cb = new SolidBrush(i == hot ? Color.FromArgb(150, 44, 36, 58) : Color.FromArgb(125, 22, 18, 34)))
                            using (Pen ce = new Pen(i == hot ? Color.FromArgb(130, 255, 255, 255) : Color.FromArgb(60, 255, 255, 255), Math.Max(1f, Px(1f))))
                            {
                                g.FillPath(cb, cp);
                                g.DrawPath(ce, cp);
                            }
                            if (icon != null)
                            {
                                g.DrawImage(icon, Px(cx + 6f), Px(PAD + EDGE + 7f), Math.Max(1, Px(16f)), Math.Max(1, Px(16f)));
                            }
                            float tx = cx + (icon != null ? 28f : 6f);
                            float tw = cardW - tx - 34f;
                            if (i == 0 && shownWins.Count > 1) { tw -= 36f; }   // room for the "+N" chip
                            RectangleF tr = new RectangleF(Px(tx), Px(PAD + EDGE + 4f), Math.Max(1, Px(tw)), Px(22f));
                            string title = shownWins[i].Title ?? "";
                            g.DrawString(title, font, Brushes.White, tr, fmt);
                            if (i == 0 && shownWins.Count > 1)
                            {
                                // More windows than the first card: a "+N"
                                // chip in the header (1+ tabs open).
                                string chip = "+" + (shownWins.Count - 1);
                                float chipW = Math.Max(Px(26f), g.MeasureString(chip, font).Width + Px(12f));
                                float chipX = cx + cardW - Px(10f) - chipW - (hot == 0 ? Px(26f) : 0f);
                                RectangleF chr = new RectangleF(Px(chipX), Px(PAD + EDGE + 4f), Px(chipW), Px(20f));
                                using (GraphicsPath chp = Rounded(chr, Px(10f)))
                                using (SolidBrush chb = new SolidBrush(Color.FromArgb(225, 0, 170, 240))) { g.FillPath(chb, chp); }
                                using (StringFormat cf = new StringFormat())
                                {
                                    cf.Alignment = StringAlignment.Center;
                                    cf.LineAlignment = StringAlignment.Center;
                                    g.DrawString(chip, font, Brushes.White, chr, cf);
                                }
                            }
                            Rectangle thr = ThumbRectPhys(i);
                            using (GraphicsPath tp = Rounded(thr, Px(5f)))
                            using (SolidBrush tb = new SolidBrush(Color.FromArgb(255, 10, 10, 16))) { g.FillPath(tb, tp); }
                            if (i == hot)
                            {
                                RectangleF xr = new RectangleF(Px(cx + cardW - 28f), Px(PAD + EDGE + 4f), Px(22f), Px(22f));
                                if (hotX)
                                {
                                    using (GraphicsPath xp = Rounded(xr, Math.Max(1f, Px(4f))))
                                    using (SolidBrush xb = new SolidBrush(Color.FromArgb(232, 17, 35))) { g.FillPath(xb, xp); }
                                }
                                using (Pen xp2 = new Pen(hotX ? Color.White : Color.FromArgb(200, 255, 255, 255), Math.Max(1f, Px(1.3f))))
                                {
                                    float inset = Px(6f);
                                    g.DrawLine(xp2, xr.X + inset, xr.Y + inset, xr.Right - inset, xr.Bottom - inset);
                                    g.DrawLine(xp2, xr.Right - inset, xr.Y + inset, xr.X + inset, xr.Bottom - inset);
                                }
                            }
                        }
                    }
                }
                PushLayered(card.Handle, bmp, alpha, card.Location);
            }
        }

        // ---- peek: dimmed monitor + the window full size where it is ----

        private void EnsurePeekBmp(Size s)
        {
            if (peekBmp != null && peekBmp.Size == s) { return; }
            if (peekBmp != null) { peekBmp.Dispose(); peekBmp = null; }
            peekBmp = new Bitmap(s.Width, s.Height, PixelFormat.Format32bppArgb);
            using (Graphics g = Graphics.FromImage(peekBmp)) { g.Clear(Color.Black); }
        }

        private void PushPeek(byte alpha)
        {
            if (peekForm == null || peekBmp == null) { return; }
            PushLayered(peekForm.Handle, peekBmp, alpha, peekForm.Location);
        }

        private void HidePeekForm()
        {
            try { if (peekForm != null && peekForm.Visible) { peekForm.Hide(); } } catch (Exception) { }
        }

        private bool PlacePeekThumb()
        {
            if (peekThumb == IntPtr.Zero || peekWin == IntPtr.Zero || peekForm == null) { return false; }
            Native.Sz sz;
            int hr = Native.DwmQueryThumbnailSourceSize(peekThumb, out sz);
            if (hr != 0 || sz.W <= 0 || sz.H <= 0) { return false; }
            Rectangle wr = WindowRectOf(peekWin);
            int cx = wr.X + wr.Width / 2 - peekForm.Location.X;
            int cy = wr.Y + wr.Height / 2 - peekForm.Location.Y;
            Rectangle dest = new Rectangle(cx - sz.W / 2, cy - sz.H / 2, sz.W, sz.H);
            Native.DwmThumbProps props = new Native.DwmThumbProps();
            props.Flags = 0x1u | 0x4u | 0x8u;   // RECTDESTINATION | OPACITY | VISIBLE
            props.Dest = dest;
            props.Opacity = 255;
            props.FVisible = true;
            props.FSourceWindow = false;
            if (Native.DwmUpdateThumbnailProperties(peekThumb, ref props) == 0) { peekPlaced = true; return true; }
            return false;
        }

        private void ShowPeek(IntPtr win, bool fresh)
        {
            if (win == IntPtr.Zero || !Native.IsWindow(win)) { return; }
            Rectangle mon;
            try { mon = Screen.FromHandle(win).Bounds; } catch (Exception) { return; }
            if (peekForm == null) { peekForm = new PeekForm(); }
            EnsurePeekBmp(mon.Size);
            peekForm.Size = mon.Size;
            peekForm.Location = mon.Location;
            bool was = peekForm.Visible;
            if (!was) { peekForm.Show(); }
            if (card != null && card.Visible)
            {
                Native.SetWindowPos(peekForm.Handle, card.Handle, 0, 0, 0, 0, 0x13);   // NOMOVE|NOSIZE|NOACTIVATE, below the card
            }
            if (peekThumb != IntPtr.Zero) { try { Native.DwmUnregisterThumbnail(peekThumb); } catch (Exception) { } peekThumb = IntPtr.Zero; }
            IntPtr t;
            int hr = Native.DwmRegisterThumbnail(peekForm.Handle, win, out t);
            if (hr == 0 && t != IntPtr.Zero) { peekThumb = t; }
            peekWin = win;
            peekPlaced = false;
            peekVisible = true;
            peekFadingOut = false;
            if (fresh || !was)
            {
                peekAt = 0f;
                peekFadeStart = Environment.TickCount;
                peekFadeIn = true;
                PushPeek(0);
            }
            else
            {
                peekAt = 1f;
                peekFadeIn = false;
                PushPeek(140);
            }
            PlacePeekThumb();
            StartTimer();
        }

        private void StopPeek(bool fade)
        {
            peekPendingWin = IntPtr.Zero;
            if (peekThumb != IntPtr.Zero) { try { Native.DwmUnregisterThumbnail(peekThumb); } catch (Exception) { } peekThumb = IntPtr.Zero; }
            peekWin = IntPtr.Zero;
            peekPlaced = false;
            if (peekVisible && fade && peekForm != null && peekForm.Visible)
            {
                peekVisible = false;
                peekFadingOut = true;
                peekFadeStart = Environment.TickCount;
                peekFromAt = peekAt;
                StartTimer();
            }
            else
            {
                peekVisible = false;
                peekFadingOut = false;
                peekFadeIn = false;
                HidePeekForm();
            }
        }

        // ---- popup mouse ----

        private void CardMouseMove(object sender, MouseEventArgs e)
        {
            cursorInCard = true;
            closeAt = 0;
            float k = dock.UiScale > 0f ? dock.UiScale : 1f;
            int idx;
            bool onX;
            bool hit = HitCard(e.X / k, e.Y / k, out idx, out onX);
            if (!hit) { idx = -1; onX = false; }
            bool changed = idx != hot || onX != hotX;
            bool cardChanged = idx != hot;
            hot = idx;
            hotX = onX;
            if (changed)
            {
                Render(curAlpha);
                card.Cursor = idx >= 0 ? Cursors.Hand : Cursors.Default;
            }
            if (cardChanged && peekOn)
            {
                peekPendingWin = IntPtr.Zero;
                if (idx >= 0 && idx < shownWins.Count)
                {
                    if (peekVisible) { ShowPeek(shownWins[idx].Hwnd, false); }
                    else { peekPendingWin = shownWins[idx].Hwnd; peekPendingAt = Environment.TickCount + PEEK_MS; StartTimer(); }
                }
            }
        }

        private void CardMouseLeave(object sender, EventArgs e)
        {
            cursorInCard = false;
            hot = -1;
            hotX = false;
            downCard = -1;
            downX = false;
            StopPeek(true);
            closeAt = Environment.TickCount + GRACE_POP;
            Render(curAlpha);
            StartTimer();
        }

        private void CardMouseDown(object sender, MouseEventArgs e)
        {
            if (e.Button != MouseButtons.Left) { return; }
            float k = dock.UiScale > 0f ? dock.UiScale : 1f;
            int idx;
            bool onX;
            if (HitCard(e.X / k, e.Y / k, out idx, out onX)) { downCard = idx; downX = onX; }
            else { downCard = -1; downX = false; }
        }

        private void CardMouseUp(object sender, MouseEventArgs e)
        {
            if (e.Button != MouseButtons.Left || downCard < 0) { return; }
            float k = dock.UiScale > 0f ? dock.UiScale : 1f;
            int idx;
            bool onX;
            bool hit = HitCard(e.X / k, e.Y / k, out idx, out onX);
            int dc = downCard;
            bool dx = downX;
            downCard = -1;
            downX = false;
            if (!hit || idx != dc || onX != dx || dc >= shownWins.Count) { return; }
            IntPtr win = shownWins[dc].Hwnd;
            StopPeek(false);
            if (dx)
            {
                try { Native.PostMessage(win, 0x10, IntPtr.Zero, IntPtr.Zero); } catch (Exception) { }   // WM_CLOSE
                shownWins.RemoveAt(dc);
                if (shownWins.Count == 0) { HideCard(); return; }
                App app = FindApp(shownKey);
                if (app == null) { HideCard(); return; }
                PlaceWins(app, shownWins, false, false);
            }
            else
            {
                HideCard();
                try { Dock.Focus(win); } catch (Exception) { }
            }
        }

        // ---- timer: open/close deadlines, fades, peek, live sync ----

        private void SyncShown()
        {
            App app = FindApp(shownKey);
            if (app == null || app.Windows.Count == 0) { HideCard(); return; }
            bool same = app.Windows.Count == shownWins.Count;
            if (same)
            {
                for (int i = 0; i < shownWins.Count; i++)
                {
                    if (app.Windows[i] != shownWins[i].Hwnd) { same = false; break; }
                }
            }
            if (!same)
            {
                List<WinInfo> cur = WinsOf(app);
                bool keepPeek = false;
                if (peekVisible)
                {
                    foreach (WinInfo w in cur) { if (w.Hwnd == peekWin) { keepPeek = true; break; } }
                }
                PlaceWins(app, cur, false, keepPeek);
                return;
            }
            bool titles = false;
            for (int i = 0; i < shownWins.Count; i++)
            {
                string t;
                try { t = Native.TitleOf(shownWins[i].Hwnd); } catch (Exception) { continue; }
                if (t != shownWins[i].Title) { shownWins[i].Title = t; titles = true; }
            }
            if (titles && !fading) { Render(curAlpha); }
        }

        private void Tick(object sender, EventArgs e)
        {
            int now = Environment.TickCount;
            if (pending != null && now >= pendingAt)
            {
                App a = pending;
                pending = null;
                OpenApp(a, true);
            }
            if (showing)
            {
                SyncShown();
                for (int i = 0; i < thumbs.Count; i++)
                {
                    if (!thumbPlaced[i]) { PlaceThumb(i); }
                }
            }
            if (fading)
            {
                float t = Math.Min(1f, (now - fadeStart) / (float)FADE_MS);
                float left = 1f - t;
                Render((byte)Math.Round(255f * (1f - left * left)));
                if (t >= 1f) { fading = false; }
            }
            if (peekPendingWin != IntPtr.Zero && now >= peekPendingAt)
            {
                IntPtr w = peekPendingWin;
                peekPendingWin = IntPtr.Zero;
                ShowPeek(w, !peekVisible);
            }
            if (peekVisible && peekFadeIn)
            {
                float t = Math.Min(1f, (now - peekFadeStart) / (float)PEEK_FADE_MS);
                float left = 1f - t;
                peekAt = 1f - left * left;
                PushPeek((byte)Math.Round(peekAt * 140f));
                if (t >= 1f)
                {
                    peekFadeIn = false;
                    PushPeek(140);
                }
            }
            if (peekFadingOut)
            {
                float t = Math.Min(1f, (now - peekFadeStart) / (float)PEEK_FADE_MS);
                float left = 1f - t;
                float at = peekFromAt * left * left;
                PushPeek((byte)Math.Round(at * 140f));
                if (t >= 1f) { peekFadingOut = false; HidePeekForm(); }
            }
            if (peekVisible && !peekPlaced) { PlacePeekThumb(); }
            if (closeAt != 0 && now >= closeAt && !cursorInCard) { HideCard(); }
            MaybeStopTimer();
        }
    }
}
