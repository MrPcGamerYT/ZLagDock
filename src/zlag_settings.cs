// Z LAG Dock settings, opened from its Control Panel item.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.Threading;
using System.Windows.Forms;

namespace ZLag
{
    internal static class Settings
    {
        public static readonly string Folder = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Z-LAG");
        public static readonly string File_ = Path.Combine(Folder, "settings.txt");

        public static int Get(string name, int fallback)
        {
            if (!File.Exists(File_)) { return fallback; }
            foreach (string line in File.ReadAllLines(File_))
            {
                int value;
                if (line.StartsWith(name + "=") && int.TryParse(line.Substring(name.Length + 1), out value)) { return value; }
            }
            return fallback;
        }

        // Text-valued keys (weatherloc): the raw rest of the line.
        public static string GetText(string name, string fallback)
        {
            if (!File.Exists(File_)) { return fallback; }
            foreach (string line in File.ReadAllLines(File_))
            {
                if (line.StartsWith(name + "=")) { return line.Substring(name.Length + 1).Trim(); }
            }
            return fallback;
        }

        // The running dock restarts itself when this changes.
        public static DateTime Stamp { get { return File.GetLastWriteTimeUtc(File_); } }
    }

    internal sealed class SettingsForm : Form
    {
        private readonly ComboBox size, glass, popup, bg, zoomScale, previewDelay, dockTemplate, startStyle;
        private readonly CheckBox alwaysHide, tray, status, clock, hoverZoom, recent, autoUpdate, previews, peek;
        private readonly CheckBox widgetSys, widgetNet, widgetBat, widgetWx, widgetMedia;
        private static readonly int[] Sizes = { 85, 100, 120 };
        private static readonly int[] Alphas = { 255, 240, 226, 205 };
        private static readonly int[] Seconds = { 5, 7, 10, 20 };
        private static readonly int[] Bgs = { 120, 165, 205 };
        private static readonly int[] ZoomScales = { 130, 150, 160, 180, 200 };
        private static readonly int[] PreviewDelays = { 200, 400, 700, 1000 };
        private readonly TextBox weatherLoc;
        private TextBox weatherSearchBox;
        private ListBox weatherResults;
        private Label weatherStatus;
        private Button weatherConfirmBtn;
        private readonly List<string[]> weatherHits = new List<string[]>();   // {display, lat, lon} per result
        private string pendingPlace, pendingCoords;   // picked, awaiting Confirm
        private string weatherPlaceName = Settings.GetText("weatherplace", "");
        private int row;
        // Sidebar-page layout (lumbak-style Settings panel, our backend):
        // helpers add controls to `page` while it is set, else to the form.
        private Panel page;
        private Panel sidebar, content;
        private readonly System.Collections.Generic.List<Panel> pages = new System.Collections.Generic.List<Panel>();
        private readonly System.Collections.Generic.List<Button> navButtons = new System.Collections.Generic.List<Button>();

        private Control HostControl { get { return page != null ? (Control)page : this; } }

        public SettingsForm()
        {
            Text = "Z LAG Dock";
            Icon = Icon.ExtractAssociatedIcon(TrayHost.ToolExe());
            Font = new Font("Segoe UI", 9f);
            AutoScaleDimensions = new SizeF(96f, 96f);
            AutoScaleMode = AutoScaleMode.Dpi;
            ClientSize = new Size(740, 560);
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            // The dock's own navy, so the page belongs to the same product
            // instead of looking like a leftover stock Control Panel page.
            BackColor = Color.FromArgb(24, 12, 64);

            // Header like a stock Control Panel page: the applet icon beside
            // the title (the logo install.ps1 copies next to the EXE).
            PictureBox icon = new PictureBox();
            icon.SetBounds(20, 16, 44, 44);
            icon.SizeMode = PictureBoxSizeMode.Zoom;
            icon.BackColor = BackColor;
            string logoPath = Native.LogoPath();
            if (logoPath != null && File.Exists(logoPath))
            {
                try
                {
                    using (FileStream stream = File.OpenRead(logoPath))
                    using (Image loaded = Image.FromStream(stream)) { icon.Image = new Bitmap(loaded); }
                }
                catch (Exception) { }
            }
            Controls.Add(icon);

            Label title = new Label();
            title.Text = "Customise the taskbar, Start menu, notifications and File Explorer";
            title.ForeColor = Color.White;
            title.Font = new Font("Segoe UI Semibold", 11.5f);
            title.SetBounds(76, 14, 640, 48);
            Controls.Add(title);

            // The real software version, stamped into the executable at build
            // time from the same version the release was made with.
            Label version = new Label();
            // Two short lines: the old single line was wider than the label
            // and got clipped at the right edge.
            version.Text = "Version " + AppVersion.Display + "   \u00B7   Windows 10 and 11\nthe same Start menu on both";
            version.ForeColor = Color.FromArgb(195, 195, 220);
            version.SetBounds(76, 64, 640, 40);
            Controls.Add(version);

            // Panel chrome, in the manner of modern settings apps: a header,
            // a category sidebar on the left and one scrolling page at a
            // time on the right. Same settings, same backend keys, same
            // OK/Cancel behaviour -- only the presentation changed.
            Panel headerLine = new Panel();
            headerLine.BackColor = Color.FromArgb(70, 50, 140);
            headerLine.SetBounds(0, 96, 740, 1);
            Controls.Add(headerLine);

            sidebar = new Panel();
            sidebar.BackColor = Color.FromArgb(18, 9, 48);
            sidebar.SetBounds(0, 97, 180, 419);
            sidebar.Anchor = AnchorStyles.Left | AnchorStyles.Top | AnchorStyles.Bottom;
            Controls.Add(sidebar);
            Panel sideLine = new Panel();
            sideLine.BackColor = Color.FromArgb(43, 26, 110);
            sideLine.SetBounds(180, 97, 1, 419);
            sideLine.Anchor = AnchorStyles.Left | AnchorStyles.Top | AnchorStyles.Bottom;
            Controls.Add(sideLine);

            content = new Panel();
            content.BackColor = BackColor;
            content.SetBounds(181, 97, 559, 419);
            content.Anchor = AnchorStyles.Left | AnchorStyles.Top | AnchorStyles.Right | AnchorStyles.Bottom;
            content.AutoScroll = true;
            Controls.Add(content);

            // -- Look & designs: the design preview card on top, then the
            // design itself and the two dock-wide choices. Fresh installs
            // default to the Dock design (9), lumbak's own default look.
            Panel lookPage = Page("Look & designs");
            page = lookPage;
            row = 14;
            TemplatePreview designPreview = new TemplatePreview();
            designPreview.SetBounds(16, row, 528, 54);
            page.Controls.Add(designPreview);
            row += 62;
            Heading("Dock design");
            dockTemplate = Choice("Design (template)", new string[] { "Z Neon", "Glass", "Aero", "Minimal", "Windows 11", "Windows 10", "Windows 7", "Windows 8.1", "Liquid Glass", "Dock (default)", "Bar", "Islands", "White" }, new int[] { 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12 }, Settings.Get("docktemplate", 9));
            designPreview.Template = dockTemplate.SelectedIndex;
            dockTemplate.SelectedIndexChanged += delegate { designPreview.Template = dockTemplate.SelectedIndex; designPreview.Invalidate(); };
            size = Choice("Size", new string[] { "Small", "Medium", "Large" }, Sizes, Settings.Get("size", 100));
            bg = Choice("Dock background", new string[] { "Soft", "Normal", "Dark" }, Bgs, Settings.Get("bgalpha", 165));
            FinishPage();

            // -- Taskbar
            page = Page("Taskbar");
            row = 14;
            Heading("Taskbar");
            alwaysHide = Tick("Always hide (show at the bottom edge of the screen)", Settings.Get("alwayshide", 0) == 1);
            tray = Tick("Show app icons (tray)", Settings.Get("showtray", 1) == 1);
            status = Tick("Show network, volume and battery", Settings.Get("showstatus", 1) == 1);
            clock = Tick("Show clock and date", Settings.Get("showclock", 1) == 1);
            hoverZoom = Tick("Animate icon zoom on hover", Settings.Get("hoverzoom", 1) == 1);
            zoomScale = Choice("Zoom size", new string[] { "1.3x", "1.5x", "1.6x", "1.8x", "2.0x" }, ZoomScales, Settings.Get("zoomscale", 160));
            previews = Tick("Window previews on hover", Settings.Get("previews", 1) == 1);
            previewDelay = Choice("Preview delay", new string[] { "0.2 seconds", "0.4 seconds", "0.7 seconds", "1 second" }, PreviewDelays, Settings.Get("previewdelay", 400));
            peek = Tick("Peek window while hovering its preview", Settings.Get("peek", 1) == 1);
            FinishPage();

            // -- Widgets in the dock row
            page = Page("Widgets");
            row = 14;
            Heading("Widgets");
            widgetSys = Tick("CPU and memory load", Settings.Get("widgetsys", 1) == 1);
            widgetNet = Tick("Network download/upload speed", Settings.Get("widgetnet", 1) == 1);
            widgetBat = Tick("Battery level", Settings.Get("widgetbat", 1) == 1);
            widgetWx = Tick("Weather", Settings.Get("widgetwx", 1) == 1);
            widgetMedia = Tick("Now-playing media visualizer", Settings.Get("widgetmedia", 1) == 1);
            weatherLoc = TextRow("Weather location (blank = automatic)", Settings.GetText("weatherloc", ""));
            BuildWeatherSearch();
            FinishPage();

            // -- Start menu
            page = Page("Start menu");
            row = 14;
            Heading("Start menu");
            recent = Tick("Show recently opened files", Settings.Get("showrecent", 1) == 1);
            startStyle = Choice("Start menu style", new string[] { "Grid (default)", "Windows 11", "Classic", "Full", "Search", "Board", "Side", "Bento", "Windows 10", "Windows 8" }, new int[] { 0, 1, 2, 3, 4, 5, 6, 7, 8, 9 }, Settings.Get("startstyle", 0));
            FinishPage();

            // -- File Explorer
            page = Page("File Explorer");
            row = 14;
            Heading("File Explorer");
            glass = Choice("See-through windows", new string[] { "Off", "Light", "Medium", "Strong" }, Alphas, Settings.Get("glass", 226));
            FinishPage();

            // -- Notifications
            page = Page("Notifications");
            row = 14;
            Heading("Notifications");
            popup = Choice("Popups stay for", new string[] { "5 seconds", "7 seconds", "10 seconds", "20 seconds" }, Seconds, Settings.Get("popup", 7));
            FinishPage();

            // -- Updates
            page = Page("Updates");
            row = 14;
            Heading("Updates");
            autoUpdate = Tick("Automatically check for updates on startup", Settings.Get("autoupdate", 1) == 1);
            Button check = Push("Check now", 16, row);
            check.Width = 140;
            Label updateStatus = new Label();
            updateStatus.ForeColor = Color.FromArgb(195, 195, 220);
            updateStatus.SetBounds(168, row + 4, 340, 22);
            page.Controls.Add(updateStatus);
            row += 36;
            FinishPage();

            // The content area scrolls as one: its scroll height is the
            // tallest page (no scrollbars while everything fits).
            int tallest = 0;
            foreach (Panel p in pages) { if (p.Height > tallest) { tallest = p.Height; } }
            content.AutoScrollMinSize = new Size(0, tallest);
            check.Click += delegate
            {
                check.Enabled = false;
                updateStatus.Text = "Checking GitHub\u2026";
                Thread thread = new Thread(delegate()
                {
                    Updater.MarkChecked();
                    string error;
                    UpdateInfo info;
                    bool found = Updater.TryCheckLatest(out info, out error);
                    try
                    {
                        BeginInvoke((MethodInvoker)delegate
                        {
                            check.Enabled = true;
                            if (!found)
                            {
                                updateStatus.Text = "Couldn't check \u2014 try again when online.";
                                return;
                            }
                            if (info == null || !AppVersion.IsNewer(info.Version))
                            {
                                updateStatus.Text = "You're up to date (" + AppVersion.Display + ").";
                                return;
                            }
                            updateStatus.Text = info.Tag + " is available.";
                            if (MessageBox.Show(this, "Z LAG Dock " + info.Tag + " is available.\n\nDownload and install it now?",
                                                Text, MessageBoxButtons.YesNo, MessageBoxIcon.Information) != DialogResult.Yes) { return; }
                            check.Enabled = false;
                            updateStatus.Text = "Downloading\u2026";
                            Updater.InstallAsync(info, delegate(string installError)
                            {
                                try
                                {
                                    BeginInvoke((MethodInvoker)delegate
                                    {
                                        check.Enabled = true;
                                        updateStatus.Text = installError == null ? "Installing\u2026" : "Update failed.";
                                        if (installError != null)
                                        {
                                            MessageBox.Show(this, "The update couldn't be installed.\n\n" + installError,
                                                            Text, MessageBoxButtons.OK, MessageBoxIcon.Error);
                                        }
                                    });
                                }
                                catch (Exception) { }
                            });
                        });
                    }
                    catch (Exception) { }   // settings closed while GitHub answered
                });
                thread.IsBackground = true;
                thread.Start();
            };

            // Utility buttons at the bottom-left, OK/Cancel at the
            // bottom-right, under every page. (They used to be squeezed
            // together with OK overlapping Uninstall.) Anchored to the
            // bottom so the small-screen shrink below keeps them visible.
            int buttonsY = ClientSize.Height - 36;
            Button reset = Push("Reset Start pins", 20, buttonsY);
            reset.Click += delegate
            {
                // Only the pins: resetting must not silently save whatever
                // else happens to be changed on the page.
                if (MessageBox.Show(this, "Remove every pinned app from the dock?\nRunning apps stay where they are.",
                                    Text, MessageBoxButtons.YesNo, MessageBoxIcon.Warning, MessageBoxDefaultButton.Button2) != DialogResult.Yes) { return; }
                try { File.Delete(Path.Combine(Settings.Folder, "start-pins.txt")); } catch (IOException) { }
            };
            Button remove = Push("Uninstall...", 140, buttonsY);
            remove.Click += delegate
            {
                if (MessageBox.Show(this, "Remove Z LAG Dock and go back to the Windows taskbar, popups and File Explorer look?",
                                    Text, MessageBoxButtons.YesNo, MessageBoxIcon.Warning, MessageBoxDefaultButton.Button2) != DialogResult.Yes) { return; }
                try { Process.Start(Path.Combine(Application.StartupPath, "Remove Z LAG Dock.cmd")); Close(); }
                catch (System.ComponentModel.Win32Exception) { }
            };
            Button ok = Push("OK", 520, buttonsY), cancel = Push("Cancel", 624, buttonsY);
            ok.Width = 96;
            ok.BackColor = Color.FromArgb(0, 150, 215);
            cancel.Width = 96;
            ok.Click += delegate { Save(); Close(); };
            cancel.Click += delegate { Close(); };
            reset.Anchor = remove.Anchor = AnchorStyles.Bottom | AnchorStyles.Left;
            ok.Anchor = cancel.Anchor = AnchorStyles.Bottom | AnchorStyles.Right;
            AcceptButton = ok;
            CancelButton = cancel;

            // Never taller than the screen: on small displays at high DPI
            // a fixed-height page runs off the bottom and hides OK/Cancel
            // below the edge. The sidebar and content area are anchored
            // (following the shrink), and the content scrolls instead of
            // clipping; the bottom buttons are anchored too.
            float dpi;
            using (Graphics g = Graphics.FromHwnd(IntPtr.Zero)) { dpi = g.DpiX; }
            int screenHeight = (int)(Screen.PrimaryScreen.WorkingArea.Height * 96f / dpi);
            if (560 > screenHeight - 8)
            {
                ClientSize = new Size(740, Math.Max(420, screenHeight - 8));
            }
            ShowPage(lookPage);
        }

        // One settings page in the content area, with its sidebar button.
        private Panel Page(string title)
        {
            Panel panel = new Panel();
            panel.BackColor = BackColor;
            panel.SetBounds(0, 0, 559, 100);
            panel.Anchor = AnchorStyles.Left | AnchorStyles.Top | AnchorStyles.Right;
            panel.Visible = false;
            content.Controls.Add(panel);
            pages.Add(panel);
            NavButton(title, panel);
            return panel;
        }

        private void NavButton(string text, Panel target)
        {
            Button button = new Button();
            button.Text = text;
            button.FlatStyle = FlatStyle.Flat;
            button.FlatAppearance.BorderSize = 0;
            button.FlatAppearance.MouseOverBackColor = Color.FromArgb(36, 22, 92);
            button.FlatAppearance.MouseDownBackColor = Color.FromArgb(36, 22, 92);
            button.BackColor = Color.FromArgb(18, 9, 48);
            button.ForeColor = Color.FromArgb(205, 205, 230);
            button.Font = new Font("Segoe UI", 9.5f);
            button.TextAlign = ContentAlignment.MiddleLeft;
            button.Padding = new Padding(12, 0, 0, 0);
            button.SetBounds(8, 12 + navButtons.Count * 36, 164, 32);
            button.Tag = target;
            button.Click += delegate { ShowPage(target); };
            sidebar.Controls.Add(button);
            navButtons.Add(button);
        }

        private void ShowPage(Panel target)
        {
            foreach (Panel p in pages) { p.Visible = (p == target); }
            foreach (Button b in navButtons)
            {
                bool on = (b.Tag == target);
                b.BackColor = on ? Color.FromArgb(0, 120, 195) : Color.FromArgb(18, 9, 48);
                b.ForeColor = on ? Color.White : Color.FromArgb(205, 205, 230);
            }
        }

        private void FinishPage()
        {
            if (page != null) { page.Height = row + 12; page = null; }
        }

        // Weather place picker: search real places (Open-Meteo geocoding),
        // pick one, Confirm -- the dock then shows that place's weather
        // by name. Auto-detect resolves this machine's own position via
        // wttr.in and fills the same pending slot. Nothing is saved until
        // Confirm copies lat,long into the location box above (OK then
        // persists location + confirmed place name together).
        private void BuildWeatherSearch()
        {
            Label label = new Label();
            label.Text = "\u2026or search a place";
            label.ForeColor = Color.FromArgb(220, 220, 235);
            label.SetBounds(16, row + 3, 200, 22);
            HostControl.Controls.Add(label);
            weatherSearchBox = new TextBox();
            weatherSearchBox.BackColor = Color.FromArgb(52, 40, 110);
            weatherSearchBox.ForeColor = Color.White;
            weatherSearchBox.BorderStyle = BorderStyle.FixedSingle;
            weatherSearchBox.SetBounds(224, row, 200, 24);
            HostControl.Controls.Add(weatherSearchBox);
            Button searchBtn = new Button();
            searchBtn.Text = "Search";
            searchBtn.SetBounds(430, row - 1, 82, 26);
            searchBtn.Click += delegate { WeatherSearchGo(); };
            HostControl.Controls.Add(searchBtn);
            row += 34;
            weatherResults = new ListBox();
            weatherResults.BackColor = Color.FromArgb(40, 30, 88);
            weatherResults.ForeColor = Color.White;
            weatherResults.BorderStyle = BorderStyle.FixedSingle;
            weatherResults.SetBounds(224, row, 288, 96);
            weatherResults.Visible = false;
            weatherResults.SelectedIndexChanged += delegate { WeatherPick(); };
            HostControl.Controls.Add(weatherResults);
            row += 100;
            weatherStatus = new Label();
            weatherStatus.Text = weatherPlaceName.Length > 0
                ? "Current place: " + weatherPlaceName + " - search to change it, or blank the location above to go automatic."
                : "Type a place, Search, click a result, then Confirm.";
            weatherStatus.ForeColor = Color.FromArgb(170, 175, 200);
            weatherStatus.SetBounds(16, row + 2, 496, 22);
            HostControl.Controls.Add(weatherStatus);
            row += 28;
            Button autoBtn = new Button();
            autoBtn.Text = "Auto-detect";
            autoBtn.SetBounds(224, row - 1, 110, 26);
            autoBtn.Click += delegate { WeatherAutoGo(); };
            HostControl.Controls.Add(autoBtn);
            weatherConfirmBtn = new Button();
            weatherConfirmBtn.Text = "Confirm";
            weatherConfirmBtn.SetBounds(340, row - 1, 110, 26);
            weatherConfirmBtn.Enabled = false;
            weatherConfirmBtn.Click += delegate { WeatherConfirmGo(); };
            HostControl.Controls.Add(weatherConfirmBtn);
            weatherSearchBox.KeyDown += delegate(object sender, KeyEventArgs e)
            {
                if (e.KeyCode == Keys.Enter) { e.SuppressKeyPress = true; WeatherSearchGo(); }
            };
            row += 34;
        }
        
        private void WeatherSearchGo()
        {
            string q = weatherSearchBox.Text.Trim();
            if (q.Length == 0) { weatherStatus.Text = "Type a place name first (city or town)."; return; }
            weatherStatus.Text = "Searching\u2026";
            weatherSearchBox.Enabled = false;
            Thread t = new Thread(delegate()
            {
                List<string[]> hits = null;
                string error = null;
                try { hits = GeocodeSearch(q); } catch (Exception e) { error = e.Message; }
                BeginInvoke((MethodInvoker)delegate
                {
                    weatherSearchBox.Enabled = true;
                    if (error != null) { weatherStatus.Text = "Search failed: " + error; return; }
                    weatherHits.Clear();
                    weatherHits.AddRange(hits);
                    weatherResults.Items.Clear();
                    foreach (string[] h in hits) { weatherResults.Items.Add(h[0]); }
                    weatherResults.Visible = hits.Count > 0;
                    weatherStatus.Text = hits.Count == 0 ? "No places found - try another spelling." : "Click a result, then Confirm.";
                });
            });
            t.IsBackground = true;
            t.Start();
        }
        
        private void WeatherPick()
        {
            int idx = weatherResults.SelectedIndex;
            if (idx < 0 || idx >= weatherHits.Count) { return; }
            pendingPlace = weatherHits[idx][0];
            pendingCoords = weatherHits[idx][1] + "," + weatherHits[idx][2];
            weatherStatus.Text = "Use " + pendingPlace + "? Press Confirm.";
            weatherConfirmBtn.Enabled = true;
        }
        
        private void WeatherAutoGo()
        {
            weatherStatus.Text = "Detecting where this PC is\u2026";
            Thread t = new Thread(delegate()
            {
                string place = null, coords = null, error = null;
                try
                {
                    string json = FetchText("https://wttr.in/?format=j1");
                    int na = json.IndexOf("\"nearest_area\"");
                    if (na >= 0)
                    {
                        string slice = json.Substring(na, Math.Min(600, json.Length - na));
                        string area = JsonValueAfter(slice, "\"areaName\"");
                        string country = JsonValueAfter(slice, "\"country\"");
                        place = area;
                        if (place != null && country != null && country.Length > 0 && country != place) { place = place + ", " + country; }
                        string lat = JsonNumValue(slice, "\"latitude\"");
                        string lon = JsonNumValue(slice, "\"longitude\"");
                        if (lat != null && lon != null) { coords = lat + "," + lon; }
                    }
                    if (place == null || coords == null) { error = "no position in the reply"; }
                }
                catch (Exception e) { error = e.Message; }
                BeginInvoke((MethodInvoker)delegate
                {
                    if (error != null) { weatherStatus.Text = "Auto-detect failed: " + error; return; }
                    pendingPlace = place;
                    pendingCoords = coords;
                    weatherStatus.Text = "Detected: " + place + " - press Confirm (or leave the location blank to stay automatic).";
                    weatherConfirmBtn.Enabled = true;
                });
            });
            t.IsBackground = true;
            t.Start();
        }
        
        private void WeatherConfirmGo()
        {
            if (pendingCoords == null) { return; }
            weatherLoc.Text = pendingCoords;
            weatherPlaceName = pendingPlace ?? "";
            weatherStatus.Text = "Saved: " + pendingPlace + ". The dock weather will show it.";
            weatherConfirmBtn.Enabled = false;
        }
        
        private static string FetchText(string url)
        {
            try { System.Net.ServicePointManager.SecurityProtocol = System.Net.SecurityProtocolType.Tls12; } catch (Exception) { }
            System.Net.HttpWebRequest req = (System.Net.HttpWebRequest)System.Net.WebRequest.Create(url);
            req.Timeout = 10000;
            req.UserAgent = "ZLagDock";
            using (System.Net.HttpWebResponse resp = (System.Net.HttpWebResponse)req.GetResponse())
            using (StreamReader sr = new StreamReader(resp.GetResponseStream()))
            {
                return sr.ReadToEnd();
            }
        }
        
        // Open-Meteo geocoding: real places for a typed name.
        // Returns {display, latitude, longitude} rows (max 6).
        private static List<string[]> GeocodeSearch(string query)
        {
            List<string[]> hits = new List<string[]>();
            string url = "https://geocoding-api.open-meteo.com/v1/search?name=" + Uri.EscapeDataString(query) + "&count=6&language=en&format=json";
            string json = FetchText(url);
            int at = json.IndexOf("\"results\"");
            if (at < 0) { return hits; }
            int i = at;
            while (hits.Count < 6)
            {
                int open = json.IndexOf('{', i);
                if (open < 0) { break; }
                int close = ScanObject(json, open);
                if (close < 0) { break; }
                string obj = json.Substring(open, close - open + 1);
                string name = JsonStrValue(obj, "\"name\"");
                string lat = JsonNumValue(obj, "\"latitude\"");
                string lon = JsonNumValue(obj, "\"longitude\"");
                if (name != null && lat != null && lon != null)
                {
                    string admin1 = JsonStrValue(obj, "\"admin1\"");
                    string country = JsonStrValue(obj, "\"country\"");
                    string display = name;
                    if (!string.IsNullOrEmpty(admin1) && admin1 != name && admin1 != country) { display += ", " + admin1; }
                    if (!string.IsNullOrEmpty(country) && country != name) { display += ", " + country; }
                    hits.Add(new string[] { display, lat, lon });
                }
                i = close + 1;
            }
            return hits;
        }
        
        // Index of the '}' matching the '{' at open (string-aware), -1 if none.
        private static int ScanObject(string s, int open)
        {
            int depth = 0;
            bool inStr = false, esc = false;
            for (int i = open; i < s.Length; i++)
            {
                char c = s[i];
                if (inStr)
                {
                    if (esc) { esc = false; }
                    else if (c == '\\') { esc = true; }
                    else if (c == '"') { inStr = false; }
                }
                else if (c == '"') { inStr = true; }
                else if (c == '{') { depth++; }
                else if (c == '}' && --depth == 0) { return i; }
            }
            return -1;
        }
        
        // First string value after marker ("name":"..." style), or null.
        private static string JsonStrValue(string s, string marker)
        {
            int m = s.IndexOf(marker);
            if (m < 0) { return null; }
            int q1 = s.IndexOf('"', m + marker.Length);
            if (q1 < 0) { return null; }
            int q2 = s.IndexOf('"', q1 + 1);
            if (q2 < 0) { return null; }
            return s.Substring(q1 + 1, q2 - q1 - 1);
        }
        
        // First "value":"..." string after marker (wttr.in style), or null.
        private static string JsonValueAfter(string s, string marker)
        {
            int m = s.IndexOf(marker);
            if (m < 0) { return null; }
            int v = s.IndexOf("\"value\"", m);
            if (v < 0) { return null; }
            int q1 = s.IndexOf('"', v + 7);
            if (q1 < 0) { return null; }
            int q2 = s.IndexOf('"', q1 + 1);
            if (q2 < 0) { return null; }
            return s.Substring(q1 + 1, q2 - q1 - 1);
        }
        
        // First number after marker, quoted (wttr.in) or bare (geocoding).
        private static string JsonNumValue(string s, string marker)
        {
            int m = s.IndexOf(marker);
            if (m < 0) { return null; }
            int i = s.IndexOf(':', m + marker.Length);
            if (i < 0) { return null; }
            i++;
            while (i < s.Length && (s[i] == ' ' || s[i] == '\t' || s[i] == '"')) { i++; }
            int start = i;
            while (i < s.Length && ((s[i] >= '0' && s[i] <= '9') || s[i] == '.' || s[i] == '-')) { i++; }
            return i > start ? s.Substring(start, i - start) : null;
        }
        
        private TextBox TextRow(string text, string current)
        {
            Label label = new Label();
            label.Text = text;
            label.ForeColor = Color.FromArgb(220, 220, 235);
            label.SetBounds(16, row + 3, 200, 22);
            TextBox box = new TextBox();
            box.Text = current;
            box.BackColor = Color.FromArgb(52, 40, 110);
            box.ForeColor = Color.White;
            box.BorderStyle = BorderStyle.FixedSingle;
            box.SetBounds(224, row, 300, 24);
            HostControl.Controls.Add(label);
            HostControl.Controls.Add(box);
            row += 36;
            return box;
        }

        private void Heading(string text)
        {
            Label label = new Label();
            label.Text = text;
            label.ForeColor = Color.FromArgb(110, 215, 255);
            label.Font = new Font("Segoe UI Semibold", 9.5f);
            label.SetBounds(16, row, 500, 22);
            HostControl.Controls.Add(label);
            Panel line = new Panel();
            line.BackColor = Color.FromArgb(70, 50, 140);
            line.SetBounds(16, row + 22, 528, 1);
            HostControl.Controls.Add(line);
            row += 26;
        }

        private CheckBox Tick(string text, bool on)
        {
            CheckBox box = new CheckBox();
            box.Text = text;
            box.ForeColor = Color.FromArgb(235, 235, 245);
            box.Checked = on;
            box.SetBounds(32, row, 500, 24);
            HostControl.Controls.Add(box);
            row += 28;
            return box;
        }

        private ComboBox Choice(string text, string[] names, int[] values, int current)
        {
            Label label = new Label();
            label.Text = text;
            label.ForeColor = Color.FromArgb(220, 220, 235);
            label.SetBounds(16, row + 3, 170, 22);
            ComboBox box = new ComboBox();
            box.DropDownStyle = ComboBoxStyle.DropDownList;
            box.BackColor = Color.FromArgb(52, 40, 110);
            box.ForeColor = Color.White;
            box.Items.AddRange(names);
            box.SelectedIndex = Math.Max(0, Array.IndexOf(values, current));
            box.SetBounds(196, row, 320, 24);
            HostControl.Controls.Add(label);
            HostControl.Controls.Add(box);
            row += 36;
            return box;
        }

        private Button Push(string text, int x, int y)
        {
            Button button = new Button();
            button.Text = text;
            button.FlatStyle = FlatStyle.Flat;
            button.BackColor = Color.FromArgb(66, 44, 150);
            button.ForeColor = Color.White;
            button.FlatAppearance.BorderColor = Color.FromArgb(0, 183, 255);
            button.FlatAppearance.BorderSize = 1;
            button.FlatAppearance.MouseOverBackColor = Color.FromArgb(92, 64, 190);
            button.FlatAppearance.MouseDownBackColor = Color.FromArgb(48, 32, 120);
            button.SetBounds(x, y, 112, 28);
            HostControl.Controls.Add(button);
            return button;
        }

        // A live paint sample of the dock design: the same fills,
        // edges and gloss as the dock's templates, drawn on demand only
        // (nothing here polls or animates; OK still saves, as before).
        private sealed class TemplatePreview : Control
        {
            public int Template;

            public TemplatePreview()
            {
                SetStyle(ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.UserPaint, true);
                BackColor = Color.FromArgb(24, 12, 64);
            }

            private static GraphicsPath Rounded(RectangleF r, int d)
            {
                GraphicsPath path = new GraphicsPath();
                if (d <= 0) { path.AddRectangle(r); return path; }
                path.AddArc(r.X, r.Y, d, d, 180, 90);
                path.AddArc(r.Right - d, r.Y, d, d, 270, 90);
                path.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
                path.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
                path.CloseFigure();
                return path;
            }

            private static Brush FillFor(int template, RectangleF body)
            {
                if (template == 1) { return new LinearGradientBrush(body, Color.FromArgb(150, 58, 62, 78), Color.FromArgb(175, 24, 26, 36), LinearGradientMode.Vertical); }
                if (template == 2) { return new LinearGradientBrush(body, Color.FromArgb(205, 96, 150, 205), Color.FromArgb(215, 38, 78, 130), LinearGradientMode.Vertical); }
                if (template == 3) { return new LinearGradientBrush(body, Color.FromArgb(150, 34, 40, 58), Color.FromArgb(168, 18, 22, 34), LinearGradientMode.Vertical); }
                if (template == 4) { return new LinearGradientBrush(body, Color.FromArgb(165, 46, 60, 96), Color.FromArgb(165, 8, 13, 31), LinearGradientMode.Vertical); }
                if (template == 5) { return new SolidBrush(Color.FromArgb(165, 10, 10, 10)); }
                if (template == 6) { return new LinearGradientBrush(body, Color.FromArgb(185, 130, 170, 205), Color.FromArgb(200, 66, 104, 150), LinearGradientMode.Vertical); }
                if (template == 7) { return new SolidBrush(Color.FromArgb(235, 70, 23, 180)); }
                if (template == 8) { return new LinearGradientBrush(body, Color.FromArgb(56, 210, 225, 245), Color.FromArgb(38, 160, 190, 225), LinearGradientMode.Vertical); }
                if (template == 9) { return new LinearGradientBrush(body, Color.FromArgb(56, 255, 255, 255), Color.FromArgb(30, 255, 255, 255), LinearGradientMode.Vertical); }
                if (template == 10) { return new LinearGradientBrush(body, Color.FromArgb(96, 240, 244, 252), Color.FromArgb(52, 205, 215, 235), LinearGradientMode.Vertical); }
                if (template == 11) { return new LinearGradientBrush(body, Color.FromArgb(76, 217, 224, 242), Color.FromArgb(58, 185, 195, 220), LinearGradientMode.Vertical); }
                if (template == 12) { return new LinearGradientBrush(body, Color.FromArgb(190, 248, 248, 251), Color.FromArgb(168, 228, 231, 240), LinearGradientMode.Vertical); }
                return new SolidBrush(Color.FromArgb(165, 22, 10, 58));
            }

            protected override void OnPaint(PaintEventArgs e)
            {
                Graphics g = e.Graphics;
                g.SmoothingMode = SmoothingMode.AntiAlias;
                RectangleF body = new RectangleF(2, 2, Width - 4, Height - 4);
                int corner = Template == 7 ? 2 : Template == 5 ? 4 : Template == 10 ? 8 : Template == 4 ? 16 : Template == 2 ? 20 : Template == 6 ? 24 : Template == 1 ? 42 : (Template == 3 || Template == 8 || Template == 9 || Template == 11 || Template == 12) ? 22 : 38;
                using (GraphicsPath path = Rounded(body, corner))
                {
                    using (Brush fill = FillFor(Template, body)) { g.FillPath(fill, path); }
                    if (Template == 1 || Template == 2 || Template == 3 || Template == 4 || Template == 5 || Template == 6 || Template == 8 || Template == 9 || Template == 11)
                    {
                        int ga = Template == 6 ? 110 : Template == 8 ? 70 : Template == 2 ? 64 : Template == 11 ? 44 : Template == 9 ? 36 : Template == 4 ? 30 : Template == 3 ? 20 : Template == 5 ? 14 : 28;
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
                    if (Template == 0)
                    {
                        using (LinearGradientBrush neon = new LinearGradientBrush(body, Color.FromArgb(0, 183, 255), Color.FromArgb(160, 80, 255), 0f))
                        using (Pen edge = new Pen(neon, 2f)) { g.DrawPath(edge, path); }
                    }
                    else
                    {
                        Color edgeColor = Template == 12 ? Color.FromArgb(115, 140, 146, 162) : Template == 10 ? Color.FromArgb(70, 255, 255, 255) : Template == 3 ? Color.FromArgb(80, 255, 255, 255) : Template == 11 ? Color.FromArgb(130, 255, 255, 255) : Template == 9 ? Color.FromArgb(110, 255, 255, 255) : Template == 8 ? Color.FromArgb(200, 255, 255, 255) : Template == 6 ? Color.FromArgb(190, 220, 240, 255) : Template == 1 ? Color.FromArgb(110, 255, 255, 255) : Template == 2 ? Color.FromArgb(140, 190, 220, 255) : Color.FromArgb(60, 255, 255, 255);
                        using (Pen edge = new Pen(edgeColor, (Template == 8 || Template == 11) ? 2f : 1.2f)) { g.DrawPath(edge, path); }
                    }
                    // Five little app icons, spread over the card width;
                    // the first is the Z start button.
                    float cy = body.Y + body.Height / 2;
                    float step = Math.Max(52f, (Width - 90) / 4f);
                    for (int i = 0; i < 5; i++)
                    {
                        float cx = body.X + 36 + i * step;
                        float s = i == 0 ? 30 : 24;
                        using (SolidBrush iconBrush = new SolidBrush(i == 0 ? Color.FromArgb(0, 150, 215) : Color.FromArgb(120, 235, 235, 245)))
                        { g.FillEllipse(iconBrush, cx - s / 2, cy - s / 2, s, s); }
                        if (i == 0)
                        {
                            using (Font font = new Font("Segoe UI Semibold", 13f))
                            using (SolidBrush textBrush = new SolidBrush(Color.White))
                            using (StringFormat format = new StringFormat())
                            {
                                format.Alignment = StringAlignment.Center;
                                format.LineAlignment = StringAlignment.Center;
                                g.DrawString("Z", font, textBrush, new RectangleF(cx - s / 2, cy - s / 2, s, s), format);
                            }
                        }
                    }
                }
            }
        }

        private void Save()
        {
            Directory.CreateDirectory(Settings.Folder);
            File.WriteAllLines(Settings.File_, new string[]
            {
                "size=" + Sizes[size.SelectedIndex], "bgalpha=" + Bgs[bg.SelectedIndex],
                "alwayshide=" + (alwaysHide.Checked ? 1 : 0),
                "showtray=" + (tray.Checked ? 1 : 0), "showstatus=" + (status.Checked ? 1 : 0),
                "showclock=" + (clock.Checked ? 1 : 0), "hoverzoom=" + (hoverZoom.Checked ? 1 : 0),
                "zoomscale=" + ZoomScales[zoomScale.SelectedIndex], "previews=" + (previews.Checked ? 1 : 0),
                "previewdelay=" + PreviewDelays[previewDelay.SelectedIndex],
                "peek=" + (peek.Checked ? 1 : 0), "docktemplate=" + dockTemplate.SelectedIndex,
                "widgetsys=" + (widgetSys.Checked ? 1 : 0), "widgetnet=" + (widgetNet.Checked ? 1 : 0),
                "widgetbat=" + (widgetBat.Checked ? 1 : 0), "widgetwx=" + (widgetWx.Checked ? 1 : 0), "widgetmedia=" + (widgetMedia.Checked ? 1 : 0),
                "showrecent=" + (recent.Checked ? 1 : 0),
                "startstyle=" + startStyle.SelectedIndex,
                "glass=" + Alphas[glass.SelectedIndex], "popup=" + Seconds[popup.SelectedIndex],
                "autoupdate=" + (autoUpdate.Checked ? 1 : 0),
                "weatherloc=" + weatherLoc.Text.Trim(),
                "weatherplace=" + weatherPlaceName,
            });
        }
    }
}
