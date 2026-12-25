// Z LAG Dock notifications: neon popups at the bottom right and a history panel
// behind the dock clock. Windows still records every notification; the dock reads
// that record and switches Windows' own banner off (master switch plus per-app,
// both restored whenever the dock stops), so a notification gets our popup
// only -- never the Windows banner as well, and never only the Windows one.
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Text;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;
using System.Xml;
using Microsoft.Win32;

namespace ZLag
{
    internal sealed class Toast
    {
        public long Id, Arrived;
        public string App = "", Title = "", Body = "", Image = "", Launch = "";
        public bool Protocol, Stays, HasActions;
        public Action OpenNow;   // our own toasts (e.g. an update): what a click does instead of opening App
        public DateTime Time { get { return DateTime.FromFileTime(Arrived); } }
    }

    // The notification record, read with the SQLite that ships with Windows.
    internal static class NotificationStore
    {
        [DllImport("winsqlite3.dll")] private static extern int sqlite3_open_v2(byte[] file, out IntPtr db, int flags, IntPtr vfs);
        [DllImport("winsqlite3.dll")] private static extern int sqlite3_close(IntPtr db);
        [DllImport("winsqlite3.dll")] private static extern int sqlite3_busy_timeout(IntPtr db, int ms);
        [DllImport("winsqlite3.dll")] private static extern int sqlite3_prepare_v2(IntPtr db, byte[] sql, int length, out IntPtr statement, IntPtr tail);
        [DllImport("winsqlite3.dll")] private static extern int sqlite3_step(IntPtr statement);
        [DllImport("winsqlite3.dll")] private static extern int sqlite3_finalize(IntPtr statement);
        [DllImport("winsqlite3.dll")] private static extern long sqlite3_column_int64(IntPtr statement, int column);
        [DllImport("winsqlite3.dll")] private static extern IntPtr sqlite3_column_blob(IntPtr statement, int column);
        [DllImport("winsqlite3.dll")] private static extern int sqlite3_column_bytes(IntPtr statement, int column);

        public static readonly string Folder = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Microsoft\\Windows\\Notifications");
        private static readonly string File_ = Path.Combine(Folder, "wpndatabase.db");

        // Changes whenever Windows writes a notification.
        public static long Stamp
        {
            get { return File.GetLastWriteTimeUtc(File_).Ticks ^ File.GetLastWriteTimeUtc(File_ + "-wal").Ticks; }
        }

        private static byte[] Utf8(string text) { return Encoding.UTF8.GetBytes(text + "\0"); }

        private static string Text_(IntPtr statement, int column)
        {
            IntPtr data = sqlite3_column_blob(statement, column);
            int length = sqlite3_column_bytes(statement, column);
            if (data == IntPtr.Zero || length <= 0) { return ""; }
            byte[] bytes = new byte[length];
            Marshal.Copy(data, bytes, 0, length);
            return Encoding.UTF8.GetString(bytes).TrimEnd('\0');
        }

        private delegate void Row(IntPtr statement);

        private static bool Query(string sql, Row row)
        {
            if (!File.Exists(File_)) { return false; }
            IntPtr db, statement = IntPtr.Zero;
            // Read-write without create: a WAL database cannot always be read read-only.
            if (sqlite3_open_v2(Utf8(File_), out db, 2, IntPtr.Zero) != 0) { sqlite3_close(db); return false; }
            try
            {
                sqlite3_busy_timeout(db, 200);
                if (sqlite3_prepare_v2(db, Utf8(sql), -1, out statement, IntPtr.Zero) != 0) { return false; }
                int result;
                while ((result = sqlite3_step(statement)) == 100) { row(statement); }
                return result == 101;
            }
            finally
            {
                if (statement != IntPtr.Zero) { sqlite3_finalize(statement); }
                sqlite3_close(db);
            }
        }

        public static List<string> Apps()
        {
            List<string> apps = new List<string>();
            Query("SELECT PrimaryId FROM NotificationHandler", delegate(IntPtr s) { apps.Add(Text_(s, 0)); });
            return apps;
        }

        public static List<Toast> Read()
        {
            List<Toast> all = new List<Toast>();
            bool ok = Query("SELECT n.Id, n.ArrivalTime, h.PrimaryId, n.Payload FROM Notification n "
                            + "JOIN NotificationHandler h ON n.HandlerId = h.RecordId "
                            + "WHERE n.Type = 'toast' ORDER BY n.ArrivalTime DESC LIMIT 60", delegate(IntPtr s)
            {
                Toast toast = new Toast();
                toast.Id = sqlite3_column_int64(s, 0);
                toast.Arrived = sqlite3_column_int64(s, 1);
                toast.App = Text_(s, 2);
                if (Parse(toast, Text_(s, 3))) { all.Add(toast); }
            });
            return ok ? all : null;
        }

        private static bool Parse(Toast toast, string payload)
        {
            XmlDocument xml = new XmlDocument();
            xml.XmlResolver = null;
            try { xml.LoadXml(payload); }
            catch (XmlException) { return false; }
            XmlElement root = xml.DocumentElement;
            if (root == null || root.Name != "toast") { return false; }
            toast.Launch = root.GetAttribute("launch");
            toast.Protocol = root.GetAttribute("activationType") == "protocol";
            string scenario = root.GetAttribute("scenario");
            toast.Stays = scenario == "reminder" || scenario == "alarm" || scenario == "incomingCall";
            toast.HasActions = root.SelectSingleNode("actions/action") != null;
            foreach (XmlNode node in root.SelectNodes("visual/binding//text"))
            {
                XmlElement text = (XmlElement)node;
                if (text.GetAttribute("placement") == "attribution") { continue; }
                if (toast.Title.Length == 0) { toast.Title = text.InnerText; }
                else { toast.Body += (toast.Body.Length > 0 ? "\n" : "") + text.InnerText; }
            }
            foreach (XmlNode node in root.SelectNodes("visual/binding//image"))
            {
                Uri source;
                if (Uri.TryCreate(((XmlElement)node).GetAttribute("src"), UriKind.Absolute, out source)
                    && source.IsFile && !source.IsUnc) { toast.Image = source.LocalPath; break; }
            }
            return toast.Title.Length > 0 || toast.Body.Length > 0;
        }
    }

    // Turns Windows' banner off while the dock runs, remembering what it
    // was. Two levels: the master banner switch (ToastEnabled) plus the
    // per-app ShowBanner. The master switch is what actually guarantees
    // that only our popup shows: Windows decides on its banner the instant
    // a toast arrives, while the dock only polls the record afterwards, so
    // per-app settings alone raced -- the first toast from a newly
    // installed app (or one whose setting Windows had cached) showed the
    // Windows banner, and then ours on top of it. With the master switch
    // off, Windows records the toast and shows nothing; the dock shows
    // its popup for every app the user has not individually silenced.
    internal static class Banners
    {
        private const string Settings = "Software\\Microsoft\\Windows\\CurrentVersion\\Notifications\\Settings";
        private const string PushSettings = "Software\\Microsoft\\Windows\\CurrentVersion\\PushNotifications";
        private static readonly string Backup = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Z-LAG\\notify-banners.txt");
        private static readonly string GlobalBackup = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Z-LAG\\notify-banners-global.txt");
        // Apps the user had already silenced (ShowBanner was 0 before we
        // touched anything): no popup from us either. Rebuilt by TakeOver.
        private static readonly HashSet<string> disabled = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        public static bool UserDisabled(string app) { return app != null && disabled.Contains(app); }

        // The user had the master notifications switch off themselves
        // before the dock first touched it: then we stay quiet too.
        public static bool UserTurnedOffGlobally
        {
            get
            {
                try
                {
                    if (!File.Exists(GlobalBackup)) { return false; }
                    string[] lines = File.ReadAllLines(GlobalBackup);
                    return lines.Length > 0 && lines[0].Trim() == "0";
                }
                catch (Exception) { return false; }
            }
        }

        // Switch Windows' own banners off, remembering the previous value
        // first (a missing value means Windows' default: on). The backup
        // file is also what makes a crash safe: the next run sees it and
        // does not overwrite the remembered original with our own 0.
        // Internal so Program can switch Windows banners off from the
        // supervisor's first moment, before the dock window even exists.
        internal static void SuppressGlobal()
        {
            try
            {
                if (!File.Exists(GlobalBackup))
                {
                    object before = null;
                    using (RegistryKey key = Registry.CurrentUser.OpenSubKey(PushSettings))
                    {
                        if (key != null) { before = key.GetValue("ToastEnabled"); }
                    }
                    object nocBefore = null;
                    using (RegistryKey key = Registry.CurrentUser.OpenSubKey(Settings))
                    {
                        if (key != null) { nocBefore = key.GetValue("NOC_GLOBAL_SETTING_TOASTS_ENABLED"); }
                    }
                    Directory.CreateDirectory(Path.GetDirectoryName(GlobalBackup));
                    // Line 1: previous PushNotifications ToastEnabled.
                    // Line 2: previous NOC_GLOBAL_SETTING_TOASTS_ENABLED
                    // ("" = value absent; old backups have only line 1
                    // and their NOC value is left alone on restore).
                    File.WriteAllText(GlobalBackup,
                        (before == null ? "" : before.ToString()) + "\n" +
                        (nocBefore == null ? "" : nocBefore.ToString()));
                }
                using (RegistryKey key = Registry.CurrentUser.CreateSubKey(PushSettings))
                {
                    key.SetValue("ToastEnabled", 0, RegistryValueKind.DWord);
                }
                // Windows 11 24H2 ignores the value above on its own:
                // its Settings toggle writes BOTH switches together
                // (this one = 1 means banners silent). Without it the
                // stock banner shows AND ours on top of it: twice.
                using (RegistryKey key = Registry.CurrentUser.CreateSubKey(Settings))
                {
                    key.SetValue("NOC_GLOBAL_SETTING_TOASTS_ENABLED", 1, RegistryValueKind.DWord);
                }
            }
            catch (Exception) { }   // if this fails the per-app settings below still apply
        }

        // Their per-app setting is left untouched (system handlers), but
        // the master switch still stops their Windows banner, so the dock
        // popup is the one that shows; clicking it opens the app.
        private static readonly string[] LeaveAlone =
        {
            "windows.systemtoast.", "windowsalarms", "yourphone", "teams", "whatsapp", "skype",
            "securityandmaintenance", "sechealthui", "defender"
        };

        private static Dictionary<string, string> Load()
        {
            Dictionary<string, string> saved = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            if (!File.Exists(Backup)) { return saved; }
            foreach (string line in File.ReadAllLines(Backup))
            {
                int split = line.LastIndexOf('|');
                if (split > 0) { saved[line.Substring(0, split)] = line.Substring(split + 1); }
            }
            return saved;
        }

        // Returns the apps whose per-app banner we have switched off.
        // Also rebuilds the user-silenced set and switches the master
        // banner switch off for as long as the dock runs.
        public static Dictionary<string, string> TakeOver(List<string> apps)
        {
            SuppressGlobal();
            Dictionary<string, string> saved = Load();
            disabled.Clear();
            bool changed = false;
            foreach (string app in apps)
            {
                string lower = app.ToLowerInvariant();
                if (app.Length == 0 || app.IndexOf('\n') >= 0) { continue; }
                using (RegistryKey key = Registry.CurrentUser.CreateSubKey(Settings + "\\" + app))
                {
                    object before = key.GetValue("ShowBanner");
                    if (before is int && (int)before == 0 && !saved.ContainsKey(app))
                    {
                        disabled.Add(app);   // the user wants no popups from it
                        continue;
                    }
                    if (saved.ContainsKey(app)) { continue; }
                    if (Array.Exists(LeaveAlone, delegate(string part) { return lower.Contains(part); })) { continue; }
                    saved[app] = before == null ? "" : before.ToString();
                    Directory.CreateDirectory(Path.GetDirectoryName(Backup));
                    File.AppendAllText(Backup, app + "|" + saved[app] + "\r\n");   // saved before changing
                    key.SetValue("ShowBanner", 0, RegistryValueKind.DWord);
                    changed = true;
                }
            }
            if (changed) { saved = Load(); }
            return saved;
        }

        public static void Restore()
        {
            foreach (KeyValuePair<string, string> app in Load())
            {
                using (RegistryKey key = Registry.CurrentUser.OpenSubKey(Settings + "\\" + app.Key, true))
                {
                    if (key == null) { continue; }
                    int before;
                    if (int.TryParse(app.Value, out before)) { key.SetValue("ShowBanner", before, RegistryValueKind.DWord); }
                    else { key.DeleteValue("ShowBanner", false); }
                }
            }
            if (File.Exists(Backup)) { File.Delete(Backup); }
            // Hand the master banner switch back exactly as it was (a
            // remembered "" means the value did not exist).
            if (File.Exists(GlobalBackup))
            {
                string[] remembered = File.ReadAllLines(GlobalBackup);
                string toastBefore = remembered.Length > 0 ? remembered[0].Trim() : "";
                using (RegistryKey key = Registry.CurrentUser.CreateSubKey(PushSettings))
                {
                    int before;
                    if (int.TryParse(toastBefore, out before)) { key.SetValue("ToastEnabled", before, RegistryValueKind.DWord); }
                    else { key.DeleteValue("ToastEnabled", false); }
                }
                if (remembered.Length > 1)
                {
                    string nocBefore = remembered[1].Trim();
                    using (RegistryKey key = Registry.CurrentUser.CreateSubKey(Settings))
                    {
                        int before;
                        if (int.TryParse(nocBefore, out before)) { key.SetValue("NOC_GLOBAL_SETTING_TOASTS_ENABLED", before, RegistryValueKind.DWord); }
                        else { key.DeleteValue("NOC_GLOBAL_SETTING_TOASTS_ENABLED", false); }
                    }
                }
                File.Delete(GlobalBackup);
            }
            disabled.Clear();
        }
    }

    internal static class Look
    {
        [DllImport("shell32.dll")] private static extern int SHQueryUserNotificationState(out int state);
        [DllImport("ntdll.dll")] private static extern int NtQueryWnfStateData(ref ulong name, IntPtr type, IntPtr scope, out int stamp, out int buffer, ref int size);

        // Full-screen games, presentations and Do not disturb stay quiet.
        public static bool Quiet
        {
            get
            {
                int state = State;
                // Not 6: that is only the first hour of a new account.
                return state == 2 || state == 3 || state == 4 || FocusProfile != 0;
            }
        }

        public static int State
        {
            get { int state; return SHQueryUserNotificationState(out state) == 0 ? state : 0; }
        }

        public static int FocusProfile
        {
            get
            {
                ulong focusAssist = 0xD83063EA3BF1C75UL;
                int stamp, profile, size = 4;
                return NtQueryWnfStateData(ref focusAssist, IntPtr.Zero, IntPtr.Zero, out stamp, out profile, ref size) == 0
                       && size == 4 ? profile : 0;
            }
        }

        private static readonly Dictionary<string, string> names = new Dictionary<string, string>();

        public static string NameOf(string app)
        {
            string name;
            if (names.TryGetValue(app, out name)) { return name; }
            foreach (RegistryKey root in new RegistryKey[] { Registry.CurrentUser, Registry.LocalMachine })
            {
                using (RegistryKey key = root.OpenSubKey("Software\\Classes\\AppUserModelId\\" + app))
                {
                    if (name == null && key != null)
                    {
                        string value = key.GetValue("DisplayName") as string;
                        if (value != null && !value.StartsWith("@")) { name = value; }
                    }
                }
            }
            if (name == null)
            {
                // Packaged_family!App or a path: keep the readable part.
                name = app.Split('!')[0].Split('_')[0];
                name = name.Substring(name.LastIndexOf('\\') + 1);
                name = name.Substring(name.LastIndexOf('.', Math.Max(0, name.Length - (name.EndsWith(".exe") ? 5 : 1))) + 1);
                if (name.EndsWith(".exe")) { name = name.Substring(0, name.Length - 4); }
            }
            names[app] = name;
            return name;
        }

        public static void Open(Toast toast)
        {
            if (toast.OpenNow != null)
            {
                try { toast.OpenNow(); }
                catch (Exception) { }
                return;
            }
            Uri link;
            bool web = toast.Protocol && Uri.TryCreate(toast.Launch, UriKind.Absolute, out link) && !link.IsFile && !link.IsUnc;
            try
            {
                if (web) { System.Diagnostics.Process.Start(toast.Launch); }
                else if (toast.App.IndexOf('"') < 0) { System.Diagnostics.Process.Start("explorer.exe", "\"shell:AppsFolder\\" + toast.App + "\""); }
            }
            catch (System.ComponentModel.Win32Exception) { }
            catch (FileNotFoundException) { }
        }

        public static GraphicsPath Round(RectangleF r, float radius)
        {
            GraphicsPath path = new GraphicsPath();
            float d = radius * 2;
            path.AddArc(r.X, r.Y, d, d, 180, 90);
            path.AddArc(r.Right - d, r.Y, d, d, 270, 90);
            path.AddArc(r.Right - d, r.Bottom - d, d, d, 0, 90);
            path.AddArc(r.X, r.Bottom - d, d, d, 90, 90);
            path.CloseFigure();
            return path;
        }

        // One notification: app and time, title, two lines of text, close cross.
        public static void Card(Graphics g, Rectangle r, float scale, Toast toast)
        {
            Func<int, int> s = delegate(int v) { return (int)Math.Round(v * scale); };
            using (GraphicsPath path = Round(r, s(14)))
            using (LinearGradientBrush fill = new LinearGradientBrush(r, Color.FromArgb(34, 20, 82), Color.FromArgb(14, 10, 38), 90f))
            using (LinearGradientBrush edge = new LinearGradientBrush(r, Color.FromArgb(0, 190, 255), Color.FromArgb(160, 80, 255), 0f))
            using (Pen pen = new Pen(edge, s(2)))
            {
                g.FillPath(fill, path);
                g.DrawPath(pen, path);
            }
            Rectangle tile = new Rectangle(r.X + s(14), r.Y + s(16), s(40), s(40));
            Image picture = null;
            try { if (toast.Image.Length > 0 && File.Exists(toast.Image)) { picture = Image.FromStream(new MemoryStream(File.ReadAllBytes(toast.Image))); } }
            catch (ArgumentException) { }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
            using (Font small = new Font("Segoe UI", 8f))
            using (Font smallEmoji = new Font("Segoe UI Emoji", 8f))
            using (Font bold = new Font("Segoe UI Semibold", 10f))
            using (Font titleEmoji = new Font("Segoe UI Emoji", 10f))
            using (Font text = new Font("Segoe UI", 9f))
            using (Font bodyEmoji = new Font("Segoe UI Emoji", 9f))
            using (Font letter = new Font("Segoe UI Semibold", 15f))
            using (Font letterEmoji = new Font("Segoe UI Emoji", 14f))
            using (StringFormat center = new StringFormat())
            {
                center.Alignment = center.LineAlignment = StringAlignment.Center;
                string app = NameOf(toast.App);
                if (picture != null) { g.DrawImage(picture, tile); picture.Dispose(); }
                else
                {
                    using (GraphicsPath path = Round(tile, s(10)))
                    using (LinearGradientBrush fill = new LinearGradientBrush(tile, Color.FromArgb(0, 150, 255), Color.FromArgb(130, 60, 230), 45f))
                    {
                        g.FillPath(fill, path);
                    }
                    string initial = "Z";
                    if (app.Length > 0)
                    {
                        int take = char.IsHighSurrogate(app[0]) && app.Length > 1 ? 2 : 1;
                        initial = app.Substring(0, take).ToUpper();
                    }
                    g.DrawString(initial, EmojiText.IsEmoji(initial) ? letterEmoji : letter, Brushes.White, tile, center);
                }
                int x = tile.Right + s(12), width = r.Right - x - s(14);
                using (SolidBrush accent = new SolidBrush(Color.FromArgb(125, 215, 255)))
                {
                    EmojiText.Draw(g, app + "  \u00B7  " + toast.Time.ToShortTimeString(), small, smallEmoji, accent, new RectangleF(x, r.Y + s(8), width - s(18), s(18)));
                }
                g.DrawString("\u00D7", bold, Brushes.Silver, r.Right - s(24), r.Y + s(5));
                EmojiText.Draw(g, toast.Title, bold, titleEmoji, Brushes.White, new RectangleF(x, r.Y + s(26), width, s(20)));
                string body = toast.Body + (toast.HasActions && toast.Body.Length == 0 ? "Open the app to respond" : "");
                EmojiText.Draw(g, body, text, bodyEmoji, Brushes.Gainsboro, new RectangleF(x, r.Y + s(46), width, s(36)));
            }
        }

        // The screen above the dock, which reserves no space of its own.
        public static Rectangle AboveDock(float scale)
        {
            Rectangle area = Screen.PrimaryScreen.WorkingArea;
            area.Height -= (int)Math.Round(70 * scale);
            return area;
        }

        public static bool OnCross(Rectangle card, Point p, float scale)
        {
            return new Rectangle(card.Right - (int)(32 * scale), card.Y, (int)(32 * scale), (int)(30 * scale)).Contains(p);
        }
    }

    // Notification text can contain emoji, which Segoe UI has no glyphs for:
    // GDI+ then draws hollow boxes. Emoji runs are drawn with Segoe UI Emoji
    // instead (monochrome outlines under GDI, but the right shapes), keeping
    // the same word wrap and ellipsis behaviour as the single-font layout.
    internal static class EmojiText
    {
        private sealed class Token
        {
            public string Text;
            public bool Emoji;
            public bool SpaceBefore;
            public float Width;
        }

        private static bool EmojiStart(int cp)
        {
            if (cp >= 0x1F000 && cp <= 0x1FAFF) { return true; }
            if (cp >= 0x2600 && cp <= 0x27BF) { return true; }
            if (cp >= 0x2300 && cp <= 0x23FF) { return true; }
            if (cp >= 0x2B00 && cp <= 0x2BFF) { return true; }
            if (cp >= 0x2194 && cp <= 0x21AA) { return true; }
            return cp == 0x203C || cp == 0x2049 || cp == 0x2122 || cp == 0x2139 || cp == 0x24C2
                || cp == 0x2934 || cp == 0x2935 || cp == 0x3030 || cp == 0x303D || cp == 0x3297 || cp == 0x3299;
        }

        private static bool Extender(int cp)
        {
            return cp == 0xFE0F || cp == 0x20E3 || (cp >= 0x1F3FB && cp <= 0x1F3FF);
        }

        private static int CodePoint(string s, int i, out int length)
        {
            if (char.IsHighSurrogate(s[i]) && i + 1 < s.Length && char.IsLowSurrogate(s[i + 1]))
            {
                length = 2;
                return char.ConvertToUtf32(s[i], s[i + 1]);
            }
            length = 1;
            return s[i];
        }

        private static bool Keycap(string s, int i)
        {
            char c = s[i];
            if (!((c >= '0' && c <= '9') || c == '#' || c == '*')) { return false; }
            int j = i + 1, len;
            if (j < s.Length && CodePoint(s, j, out len) == 0xFE0F) { j += len; }
            return j < s.Length && CodePoint(s, j, out len) == 0x20E3;
        }

        public static bool IsEmoji(string s)
        {
            if (string.IsNullOrEmpty(s)) { return false; }
            int len;
            return EmojiStart(CodePoint(s, 0, out len)) || Keycap(s, 0);
        }

        private static void FlushWord(List<Token> tokens, StringBuilder word, ref bool spaceBefore)
        {
            if (word.Length == 0) { return; }
            Token token = new Token();
            token.Text = word.ToString();
            token.Emoji = false;
            token.SpaceBefore = spaceBefore;
            tokens.Add(token);
            word.Length = 0;
            spaceBefore = false;
        }

        private static List<Token> Tokens(string s)
        {
            List<Token> tokens = new List<Token>();
            StringBuilder word = new StringBuilder();
            bool pendingSpace = false;
            int i = 0, len;
            while (i < s.Length)
            {
                int cp = CodePoint(s, i, out len);
                if (cp == ' ')
                {
                    FlushWord(tokens, word, ref pendingSpace);
                    pendingSpace = tokens.Count > 0;
                    i += len;
                    continue;
                }
                if (EmojiStart(cp) || Keycap(s, i))
                {
                    FlushWord(tokens, word, ref pendingSpace);
                    StringBuilder seq = new StringBuilder();
                    seq.Append(s, i, len);
                    i += len;
                    while (i < s.Length)
                    {
                        int atLen;
                        int next = CodePoint(s, i, out atLen);
                        if (Extender(next)) { seq.Append(s, i, atLen); i += atLen; continue; }
                        if (next == 0x200D && i + atLen < s.Length)
                        {
                            int joinedLen;
                            int joined = CodePoint(s, i + atLen, out joinedLen);
                            if (EmojiStart(joined))
                            {
                                seq.Append(s, i, atLen + joinedLen);
                                i += atLen + joinedLen;
                                continue;
                            }
                        }
                        break;
                    }
                    Token token = new Token();
                    token.Text = seq.ToString();
                    token.Emoji = true;
                    token.SpaceBefore = pendingSpace;
                    tokens.Add(token);
                    pendingSpace = false;
                    continue;
                }
                word.Append(s, i, len);
                i += len;
                if (word.Length >= 24) { FlushWord(tokens, word, ref pendingSpace); }
            }
            FlushWord(tokens, word, ref pendingSpace);
            return tokens;
        }

        public static void Draw(Graphics g, string text, Font font, Font emojiFont, Brush brush, RectangleF bounds)
        {
            if (string.IsNullOrEmpty(text) || bounds.Width <= 0 || bounds.Height <= 0) { return; }
            using (StringFormat fmt = (StringFormat)StringFormat.GenericTypographic.Clone())
            {
                fmt.FormatFlags |= StringFormatFlags.MeasureTrailingSpaces;
                float spaceWidth = g.MeasureString(" ", font, new SizeF(100000, 1000), fmt).Width;
                List<Token> tokens = Tokens(text);
                foreach (Token token in tokens)
                {
                    token.Width = g.MeasureString(token.Text, token.Emoji ? emojiFont : font, new SizeF(100000, 1000), fmt).Width;
                }
                float lineHeight = Math.Max(font.GetHeight(g), emojiFont.GetHeight(g));
                int maxLines = Math.Max(1, (int)(bounds.Height / lineHeight));
                List<List<Token>> lines = new List<List<Token>>();
                List<Token> line = new List<Token>();
                float width = 0;
                foreach (Token token in tokens)
                {
                    float add = token.Width + (token.SpaceBefore && line.Count > 0 ? spaceWidth : 0);
                    if (line.Count > 0 && width + add > bounds.Width)
                    {
                        lines.Add(line);
                        line = new List<Token>();
                        width = 0;
                        add = token.Width;
                    }
                    line.Add(token);
                    width += add;
                }
                if (line.Count > 0) { lines.Add(line); }
                bool ellipsized = lines.Count > maxLines;
                if (ellipsized) { lines.RemoveRange(maxLines, lines.Count - maxLines); }
                float ellipsisWidth = g.MeasureString("\u2026", font, new SizeF(100000, 1000), fmt).Width;
                float y = bounds.Y;
                for (int li = 0; li < lines.Count; li++)
                {
                    List<Token> tokensLine = lines[li];
                    bool lastLine = ellipsized && li == lines.Count - 1;
                    if (lastLine)
                    {
                        float w = 0;
                        foreach (Token token in tokensLine) { w += token.Width + (token.SpaceBefore ? spaceWidth : 0); }
                        while (tokensLine.Count > 0 && w + ellipsisWidth > bounds.Width)
                        {
                            Token last = tokensLine[tokensLine.Count - 1];
                            tokensLine.RemoveAt(tokensLine.Count - 1);
                            w -= last.Width + (last.SpaceBefore ? spaceWidth : 0);
                        }
                    }
                    float x = bounds.X;
                    foreach (Token token in tokensLine)
                    {
                        if (token.SpaceBefore && x > bounds.X) { x += spaceWidth; }
                        g.DrawString(token.Text, token.Emoji ? emojiFont : font, brush, new PointF(x, y), fmt);
                        x += token.Width;
                    }
                    if (lastLine) { g.DrawString("\u2026", font, brush, new PointF(x, y), fmt); }
                    y += lineHeight;
                }
            }
        }
    }

    internal sealed class Popup : Form
    {
        public readonly Toast Toast;
        private readonly float scale;
        private int remaining;          // half seconds
        private int targetX;
        private int ageTicks;         // Age() calls so far (2/sec)
        private int maxTicks;         // hard cap even while hovered
        private readonly Timer slide = new Timer();

        public Popup(Toast toast, float scale)
        {
            Toast = toast;
            this.scale = scale;
            remaining = toast.Stays ? int.MaxValue : Settings.Get("popup", 7) * 2;
            maxTicks = toast.Stays ? int.MaxValue : Settings.Get("popup", 7) * 8;
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            DoubleBuffered = true;
            StartPosition = FormStartPosition.Manual;
            BackColor = Color.FromArgb(20, 12, 50);
            Size = new Size((int)(360 * scale), (int)(90 * scale));
            using (GraphicsPath path = Look.Round(new RectangleF(0, 0, Width, Height), 15 * scale)) { Region = new Region(path); }
            slide.Interval = 15;
            slide.Tick += delegate
            {
                Left = Math.Max(targetX, Left - Math.Max(2, (Left - targetX) / 4));
                if (Left <= targetX) { slide.Stop(); }
            };
        }

        protected override CreateParams CreateParams
        {
            get { CreateParams p = base.CreateParams; p.ExStyle |= 0x80 | 0x08000000; return p; }
        }

        protected override bool ShowWithoutActivation { get { return true; } }

        public void Place(int x, int y)
        {
            targetX = x;
            if (!Visible) { Location = new Point(x + Width / 2, y); Show(); slide.Start(); }
            else { Location = new Point(x, y); }
        }

        // Called twice a second; false once the popup should go.
        public bool Age()
        {
            if (remaining == int.MaxValue) { return true; }   // Stays (reminder/alarm): waits to be answered
            // Hover pauses the countdown, but only up to a hard cap:
            // a cursor resting where popups appear (bottom-right)
            // must never freeze one on screen forever.
            ageTicks++;
            if (ageTicks > maxTicks) { return false; }
            if (!Bounds.Contains(Cursor.Position)) { remaining--; }
            return remaining > 0;
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            e.Graphics.SmoothingMode = SmoothingMode.AntiAlias;
            e.Graphics.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
            Look.Card(e.Graphics, new Rectangle(1, 1, Width - 3, Height - 3), scale, Toast);
        }

        protected override void OnMouseUp(MouseEventArgs e)
        {
            remaining = 0;
            if (!Look.OnCross(ClientRectangle, e.Location, scale)) { Look.Open(Toast); }
            Hide();
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing) { slide.Dispose(); }
            base.Dispose(disposing);
        }
    }

    // History and a month calendar, opened from the dock clock.
    internal sealed class Panel_ : Form
    {
        private readonly float scale;
        private readonly Notifications owner;
        private readonly List<KeyValuePair<Rectangle, Toast>> cards = new List<KeyValuePair<Rectangle, Toast>>();
        private Rectangle clear, previous, next;
        private int scroll, month;
        private readonly System.Windows.Forms.Timer focusRetry = new System.Windows.Forms.Timer();
        private int focusTries;

        public Panel_(Notifications owner, float scale)
        {
            this.owner = owner;
            this.scale = scale;
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            DoubleBuffered = true;
            KeyPreview = true;
            StartPosition = FormStartPosition.Manual;
            BackColor = Color.FromArgb(12, 8, 32);
            Rectangle area = Look.AboveDock(scale);
            Size = new Size(S(384), Math.Min(S(640), area.Height - S(24)));
            Location = new Point(area.Right - Width - S(12), area.Bottom - Height - S(8));
            using (GraphicsPath path = Look.Round(new RectangleF(0, 0, Width, Height), 18 * scale)) { Region = new Region(path); }
        }

        private int S(int value) { return (int)Math.Round(value * scale); }

        protected override CreateParams CreateParams
        {
            get { CreateParams p = base.CreateParams; p.ExStyle |= 0x80; return p; }
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
            using (GraphicsPath path = Look.Round(new RectangleF(1, 1, Width - 3, Height - 3), 18 * scale))
            using (Pen pen = new Pen(Color.FromArgb(120, 90, 255), S(2))) { g.DrawPath(pen, path); }
            int calendarTop = Height - S(232);
            cards.Clear();
            using (Font head = new Font("Segoe UI Semibold", 12f))
            using (Font text = new Font("Segoe UI", 9f))
            using (StringFormat center = new StringFormat())
            using (SolidBrush accent = new SolidBrush(Color.FromArgb(125, 215, 255)))
            {
                center.Alignment = center.LineAlignment = StringAlignment.Center;
                g.DrawString("Notifications", head, Brushes.White, S(16), S(12));
                clear = new Rectangle(Width - S(86), S(14), S(70), S(22));
                g.DrawString("Clear all", text, accent, clear, center);
                List<Toast> all = owner.History();
                scroll = Math.Max(0, Math.Min(scroll, all.Count - 1));
                int y = S(46);
                for (int i = scroll; i < all.Count && y + S(90) <= calendarTop; i++, y += S(96))
                {
                    Rectangle card = new Rectangle(S(12), y, Width - S(24), S(90));
                    Look.Card(g, card, scale, all[i]);
                    cards.Add(new KeyValuePair<Rectangle, Toast>(card, all[i]));
                }
                if (all.Count == 0) { g.DrawString(owner.Off ? "Notifications are turned off" : "No new notifications", text, Brushes.Silver, new Rectangle(0, S(46), Width, S(80)), center); }

                DateTime today = DateTime.Today, first = new DateTime(today.Year, today.Month, 1).AddMonths(month);
                g.DrawString(first.ToString("MMMM yyyy"), head, Brushes.White, S(16), calendarTop + S(8));
                previous = new Rectangle(Width - S(76), calendarTop + S(10), S(28), S(24));
                next = new Rectangle(Width - S(42), calendarTop + S(10), S(28), S(24));
                g.DrawString("\u2039", head, accent, previous, center);
                g.DrawString("\u203A", head, accent, next, center);
                System.Globalization.DateTimeFormatInfo format = System.Globalization.CultureInfo.CurrentCulture.DateTimeFormat;
                int start = (int)format.FirstDayOfWeek, cell = (Width - S(24)) / 7;
                for (int column = 0; column < 7; column++)
                {
                    g.DrawString(format.ShortestDayNames[(start + column) % 7], text, accent,
                                 new Rectangle(S(12) + column * cell, calendarTop + S(40), cell, S(20)), center);
                }
                int offset = ((int)first.DayOfWeek - start + 7) % 7;
                for (int day = 1; day <= DateTime.DaysInMonth(first.Year, first.Month); day++)
                {
                    int place = offset + day - 1;
                    Rectangle box = new Rectangle(S(12) + place % 7 * cell, calendarTop + S(62) + place / 7 * S(27), cell, S(26));
                    if (first.AddDays(day - 1) == today)
                    {
                        using (SolidBrush mark = new SolidBrush(Color.FromArgb(110, 70, 240)))
                        {
                            g.FillEllipse(mark, box.X + (cell - S(26)) / 2, box.Y, S(26), S(26));
                        }
                    }
                    g.DrawString(day.ToString(), text, Brushes.White, box, center);
                }
            }
        }

        protected override void OnMouseUp(MouseEventArgs e)
        {
            if (clear.Contains(e.Location)) { owner.Clear(); scroll = 0; }
            else if (previous.Contains(e.Location)) { month--; }
            else if (next.Contains(e.Location)) { month++; }
            else
            {
                foreach (KeyValuePair<Rectangle, Toast> card in cards)
                {
                    if (!card.Key.Contains(e.Location)) { continue; }
                    bool cross = Look.OnCross(card.Key, e.Location, scale);
                    owner.Dismiss(card.Value);
                    if (!cross) { Look.Open(card.Value); Close(); return; }
                    break;
                }
            }
            Invalidate();
        }

        protected override void OnMouseWheel(MouseEventArgs e) { scroll -= Math.Sign(e.Delta); Invalidate(); }
        protected override void OnKeyDown(KeyEventArgs e) { if (e.KeyCode == Keys.Escape) { Close(); } }
        protected override void OnDeactivate(EventArgs e) { base.OnDeactivate(e); Close(); }

        protected override void OnShown(EventArgs e)
        {
            base.OnShown(e);
            focusRetry.Interval = 150;
            focusRetry.Tick += OnFocusRetryTick;
            focusTries = 0;
            focusRetry.Start();
        }

        // Show()+Activate() can be refused while the foreground lock from
        // the input that opened us is still in force. Until the panel is
        // really the active form it receives no keys, so Escape cannot
        // close it and it lingers inactive over the desktop (caught by
        // CI: it stayed open through the Win+A check and only closed
        // when Start activated, swapping the dock window count). Keep
        // asking briefly, the same retries Start's search box gets.
        private void OnFocusRetryTick(object sender, EventArgs e)
        {
            if (!Visible || ActiveForm == this || ++focusTries > 12) { focusRetry.Stop(); return; }
            Native.SetForegroundWindow(Handle);
            Activate();
        }

        protected override void OnFormClosed(FormClosedEventArgs e)
        {
            focusRetry.Stop();
            focusRetry.Dispose();
            base.OnFormClosed(e);
        }
    }

    internal sealed class Notifications : IDisposable
    {
        private readonly float scale;
        private readonly List<Popup> popups = new List<Popup>();
        private readonly HashSet<long> dismissed = new HashSet<long>();
        private readonly string folder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "Z-LAG");
        // For the automated test only: written when the test has created the file.
        private readonly string testFile = Path.Combine(Path.GetTempPath(), "zlagdock-notify.txt");
        private List<Toast> toasts = new List<Toast>();
        private Dictionary<string, string> ours = new Dictionary<string, string>();
        private Panel_ panel;
        private DateTime panelClosed = DateTime.MinValue;
        private long stamp, newest = -1, seen;
        private readonly Dictionary<string, DateTime> recentShown = new Dictionary<string, DateTime>();   // newest: latest arrival time read
        private int beats, unreadable;

        public int Changes;
        public bool PanelOpen { get { return panel != null; } }
        public void ClosePanel() { if (panel != null) { panel.Close(); } }
        public int Unread { get { return History().FindAll(delegate(Toast t) { return t.Arrived > seen; }).Count; } }

        public Notifications(float scale)
        {
            this.scale = scale;
            seen = DateTime.Now.ToFileTime();
            string file = Path.Combine(folder, "notify-cleared.txt");
            if (!File.Exists(file)) { return; }
            foreach (string line in File.ReadAllLines(file))
            {
                long arrived;
                if (long.TryParse(line, out arrived)) { dismissed.Add(arrived); }
            }
        }

        // Chosen in the installer: then there is nothing to show or restyle.
        public readonly bool Off = object.Equals(Registry.GetValue("HKEY_LOCAL_MACHINE\\SOFTWARE\\Z-LAG-OS", "DisableNotifications", 0), 1);

        private bool Restyle { get { return !Off; } }

        public List<Toast> History()
        {
            return toasts.FindAll(delegate(Toast t) { return !dismissed.Contains(t.Arrived); });
        }

        public void Dismiss(Toast toast) { dismissed.Add(toast.Arrived); Save(); }

        public void Clear()
        {
            foreach (Toast toast in toasts) { dismissed.Add(toast.Arrived); }
            Save();
        }

        private void Save()
        {
            Changes++;
            // Only what Windows still keeps needs remembering.
            List<string> lines = new List<string>();
            foreach (Toast toast in toasts) { if (dismissed.Contains(toast.Arrived)) { lines.Add(toast.Arrived.ToString()); } }
            Directory.CreateDirectory(folder);
            File.WriteAllLines(Path.Combine(folder, "notify-cleared.txt"), lines.ToArray());
        }

        // A toast of our own (the update offer): the same popup, but it is not
        // part of the Windows record, so it lives only as a popup until it is
        // answered or dismissed. With Stays set it waits instead of leaving.
        public void ShowExternal(Toast toast)
        {
            if (toast == null || panel != null) { return; }
            string key = toast.Arrived + "|" + toast.App + "|" + toast.Title;
            DateTime shownAt;
            if (recentShown.TryGetValue(key, out shownAt) && (DateTime.Now - shownAt).TotalSeconds < 120) { return; }
            recentShown[key] = DateTime.Now;
            popups.Add(new Popup(toast, scale));
            if (popups.Count > 3) { popups[0].Dispose(); popups.RemoveAt(0); }
            Arrange();
        }

        public void ShowPanel()
        {
            // The click that took focus away from the panel must not reopen it.
            if (DateTime.Now < panelClosed.AddMilliseconds(400)) { return; }
            if (panel != null) { panel.Close(); return; }
            seen = DateTime.Now.ToFileTime();
            Changes++;
            CloseAll();
            panel = new Panel_(this, scale);
            panel.FormClosed += delegate { panel = null; panelClosed = DateTime.Now; };
            panel.Show();
            panel.Activate();
        }

        // Called twice a second by the dock.
        public void Tick()
        {
            // Look at the record when it changes, and every few seconds in any case.
            if (Off) { return; }
            long now = NotificationStore.Stamp;
            if (now != stamp || ++beats >= 6)
            {
                stamp = now;
                beats = 0;
                Read();
            }
            bool moved = false;
            for (int i = popups.Count - 1; i >= 0; i--)
            {
                if (popups[i].Age() && popups[i].Visible) { continue; }
                popups[i].Dispose();
                popups.RemoveAt(i);
                moved = true;
            }
            if (moved) { Arrange(); }
        }

        private void Read()
        {
            List<Toast> read = NotificationStore.Read();
            if (read == null)
            {
                // A Windows update could change the record. Never leave the user
                // without popups: hand them back to Windows.
                if (++unreadable == 5) { Banners.Restore(); ours = new Dictionary<string, string>(); }
                return;
            }
            unreadable = 0;
            if (Restyle) { ours = Banners.TakeOver(NotificationStore.Apps()); }
            // Windows' banner is switched off (master switch, above), so it
            // showed no banner for any of these -- including the first toast
            // of an app installed after the dock started, which used to get
            // the Windows banner and then ours as well (or, when the app was
            // not yet known to us, only the Windows one). An app is skipped
            // here only when the user had silenced it themselves, or had
            // notifications off entirely before the dock touched anything.
            bool userOff = Restyle && Banners.UserTurnedOffGlobally;
            long top = newest;
            List<Toast> fresh = new List<Toast>();
            foreach (Toast toast in read)
            {
                top = Math.Max(top, toast.Arrived);
                if (newest >= 0 && toast.Arrived > newest && !userOff && !Banners.UserDisabled(toast.App)) { fresh.Add(toast); }
            }
            if (read.Count != toasts.Count || top != newest) { Changes++; if (panel != null) { panel.Invalidate(); } }
            newest = Math.Max(top, 0);
            toasts = read;
            if (fresh.Count > 0 && File.Exists(testFile))
            {
                File.AppendAllText(testFile, "state|" + Look.State + "|focus=" + Look.FocusProfile + "|fresh=" + fresh.Count + "\r\n");
            }
            // The test may ask to see popups on a runner that has Do not disturb on.
            bool forced = File.Exists(testFile) && File.ReadAllText(testFile).StartsWith("ignore-quiet");
            if (panel != null || (Look.Quiet && !forced)) { return; }
            fresh.Reverse();
            foreach (Toast toast in fresh)
            {
                // Never show our own popup twice for the same notification:
                // neither while it is up, nor again within two minutes
                // (a re-read must not resurrect it).
                string key = toast.Arrived + "|" + toast.App + "|" + toast.Title;
                DateTime shownAt;
                if (recentShown.TryGetValue(key, out shownAt) && (DateTime.Now - shownAt).TotalSeconds < 120) { continue; }
                if (toast.Arrived != 0 && popups.Exists(delegate(Popup p) { return p.Toast.Arrived == toast.Arrived; })) { continue; }
                recentShown[key] = DateTime.Now;
                popups.Add(new Popup(toast, scale));
                if (popups.Count > 3) { popups[0].Dispose(); popups.RemoveAt(0); }
            }
            if (fresh.Count > 0) { Arrange(); }
        }

        private void Arrange()
        {
            Rectangle area = Look.AboveDock(scale);
            int y = area.Bottom - (int)(8 * scale);
            StringBuilder test = new StringBuilder();
            for (int i = popups.Count - 1; i >= 0; i--)
            {
                Popup popup = popups[i];
                y -= popup.Height;
                int x = area.Right - popup.Width - (int)(12 * scale);
                popup.Place(x, y);
                test.AppendLine("popup|" + (x + popup.Width / 2) + "|" + (y + popup.Height / 2) + "|" + popup.Toast.Title);
                y -= (int)(8 * scale);
            }
            if (!File.Exists(testFile)) { return; }
            try { File.AppendAllText(testFile, test.ToString()); }
            catch (IOException) { }
        }

        public void CloseAll()
        {
            foreach (Popup popup in popups) { popup.Dispose(); }
            popups.Clear();
        }

        public void Dispose()
        {
            CloseAll();
            if (panel != null) { panel.Close(); }
            Banners.Restore();
        }
    }
}
