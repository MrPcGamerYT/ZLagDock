// Z LAG Dock version and auto-update.
//
// The version shown to the user is the one stamped into the executable at
// build time (see build.ps1 / zlag_version.cs), never a number typed into
// the UI code, so the release workflow's version textbox is the single
// source of truth for the release tag, the file version and this check.
//
// Updates come from this repository's latest GitHub release. The check is a
// plain HTTPS request (no BITS, no "net session", no Windows service), it
// runs at most once a day in the background, and it never installs anything
// by itself: it offers a popup in the dock (or answers Settings > Check
// now), and only a click downloads ZLagDockSetup.exe, verifies its SHA-256
// against the release checksum when one is published, and launches it
// quietly elevated. The installer then replaces the dock in place.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Threading;

namespace ZLag
{
    internal static class AppVersion
    {
        // Informational version first ("1.2.3"), then the assembly version
        // ("1.2.3.0"), then a sane fallback for hand-built binaries.
        public static string Current
        {
            get
            {
                try
                {
                    Assembly assembly = typeof(AppVersion).Assembly;
                    object[] found = assembly.GetCustomAttributes(typeof(AssemblyInformationalVersionAttribute), false);
                    if (found.Length > 0)
                    {
                        string value = ((AssemblyInformationalVersionAttribute)found[0]).InformationalVersion;
                        if (!string.IsNullOrEmpty(value)) { return value.Trim(); }
                    }
                    Version version = assembly.GetName().Version;
                    if (version != null) { return version.ToString(); }
                }
                catch (Exception) { }
                return "6.0.0";
            }
        }

        // "1.2.3.0" displays as "1.2.3"; a real fourth part is kept.
        public static string Display
        {
            get
            {
                List<int> parts = Parts(Current);
                while (parts.Count < 3) { parts.Add(0); }
                while (parts.Count > 3 && parts[parts.Count - 1] == 0) { parts.RemoveAt(parts.Count - 1); }
                StringBuilder text = new StringBuilder();
                foreach (int part in parts)
                {
                    if (text.Length > 0) { text.Append('.'); }
                    text.Append(part);
                }
                return text.ToString();
            }
        }

        public static List<int> Parts(string text)
        {
            List<int> parts = new List<int>();
            if (text == null) { return parts; }
            string value = text.Trim().TrimStart('v', 'V');
            int cut = value.IndexOfAny(new char[] { '-', '+' });
            if (cut >= 0) { value = value.Substring(0, cut); }
            foreach (string piece in value.Split('.'))
            {
                int number;
                parts.Add(int.TryParse(piece, out number) ? number : 0);
            }
            return parts;
        }

        public static int Compare(string left, string right)
        {
            List<int> a = Parts(left), b = Parts(right);
            int count = Math.Max(a.Count, b.Count);
            for (int i = 0; i < count; i++)
            {
                int x = i < a.Count ? a[i] : 0, y = i < b.Count ? b[i] : 0;
                if (x != y) { return x < y ? -1 : 1; }
            }
            return 0;
        }

        public static bool IsNewer(string candidate)
        {
            return Compare(candidate, Current) > 0;
        }
    }

    internal sealed class UpdateInfo
    {
        public string Tag = "", Version = "", SetupUrl = "", ShaUrl = "", PageUrl = "";
    }

    internal static class Updater
    {
        private const string LatestApi = "https://api.github.com/repos/MrPcGamerYT/ZLagDock/releases/latest";
        private const string LatestPage = "https://github.com/MrPcGamerYT/ZLagDock/releases/latest";
        private static readonly string StateFile = Path.Combine(Settings.Folder, "update-check.txt");

        // True when the daily automatic check is due. The timestamp lives in
        // its own file, not settings.txt, so checking never triggers the
        // dock's settings-change restart.
        public static bool IsDue()
        {
            try
            {
                if (!File.Exists(StateFile)) { return true; }
                long ticks;
                if (!long.TryParse(File.ReadAllText(StateFile).Trim(), out ticks)) { return true; }
                return DateTime.UtcNow.Ticks - ticks > TimeSpan.TicksPerDay;
            }
            catch (Exception) { return true; }
        }

        public static void MarkChecked()
        {
            try
            {
                Directory.CreateDirectory(Settings.Folder);
                File.WriteAllText(StateFile, DateTime.UtcNow.Ticks.ToString());
            }
            catch (Exception) { }
        }

        // Fetch the latest release. Returns true when GitHub answered (info
        // is then the latest release, newer or not); false sets error.
        public static bool TryCheckLatest(out UpdateInfo info, out string error)
        {
            info = null;
            error = "";
            try
            {
                // 3072 is TLS 1.2, which GitHub requires. Direct HTTPS only:
                // nothing here needs a Windows service to be running.
                ServicePointManager.SecurityProtocol = (SecurityProtocolType)3072;
                HttpWebRequest request = (HttpWebRequest)WebRequest.Create(LatestApi);
                request.Method = "GET";
                request.UserAgent = "ZLagDock-Updater/" + AppVersion.Current;
                request.Accept = "application/vnd.github+json";
                request.AutomaticDecompression = DecompressionMethods.GZip | DecompressionMethods.Deflate;
                request.Timeout = 15000;
                request.ReadWriteTimeout = 15000;
                string json;
                using (HttpWebResponse response = (HttpWebResponse)request.GetResponse())
                using (StreamReader reader = new StreamReader(response.GetResponseStream(), Encoding.UTF8))
                {
                    json = reader.ReadToEnd();
                }
                string tag = JsonString(json, "\"tag_name\"", 0).Trim();
                if (tag.Length == 0)
                {
                    error = "GitHub did not return a version.";
                    return false;
                }
                UpdateInfo latest = new UpdateInfo();
                latest.Tag = tag.StartsWith("v", StringComparison.OrdinalIgnoreCase) ? tag : "v" + tag;
                latest.Version = tag.TrimStart('v', 'V');
                latest.PageUrl = JsonString(json, "\"html_url\"", 0);
                if (latest.PageUrl.Length == 0) { latest.PageUrl = LatestPage; }
                latest.SetupUrl = AssetUrl(json, "ZLagDockSetup.exe");
                latest.ShaUrl = AssetUrl(json, "ZLagDockSetup.exe.sha256");
                if (latest.SetupUrl.Length == 0)
                {
                    error = "The latest release has no ZLagDockSetup.exe download.";
                    return false;
                }
                info = latest;
                return true;
            }
            catch (Exception e)
            {
                error = e.Message;
                info = null;
                return false;
            }
        }

        // Download the setup executable in the background, verify it when a
        // checksum was published, then launch it quietly (it still asks
        // Windows for administrator permission, and its own installer stops
        // the running dock). done is called on a background thread with null
        // on success or an error message.
        public static void InstallAsync(UpdateInfo info, Action<string> done)
        {
            Thread thread = new Thread(delegate()
            {
                string error = null;
                string file = null;
                bool badChecksum = false;
                try
                {
                    ServicePointManager.SecurityProtocol = (SecurityProtocolType)3072;
                    file = Path.Combine(Path.GetTempPath(), "ZLagDockSetup-" + info.Version + ".exe");
                    if (File.Exists(file)) { File.Delete(file); }
                    using (WebClient client = new WebClient())
                    {
                        client.Headers[HttpRequestHeader.UserAgent] = "ZLagDock-Updater/" + AppVersion.Current;
                        client.DownloadFile(info.SetupUrl, file);
                    }
                    if (info.ShaUrl.Length > 0)
                    {
                        string expected;
                        using (WebClient client = new WebClient())
                        {
                            client.Headers[HttpRequestHeader.UserAgent] = "ZLagDock-Updater/" + AppVersion.Current;
                            expected = client.DownloadString(info.ShaUrl).Trim();
                        }
                        int split = expected.IndexOfAny(new char[] { ' ', '\t', '\r', '\n' });
                        if (split > 0) { expected = expected.Substring(0, split); }
                        if (!expected.Equals(HashFile(file), StringComparison.OrdinalIgnoreCase))
                        {
                            badChecksum = true;
                            throw new Exception("The downloaded installer did not match the release checksum, so nothing was installed.");
                        }
                    }
                    if (!File.Exists(file) || new FileInfo(file).Length < 10240)
                    {
                        throw new Exception("The downloaded installer was incomplete.");
                    }
                    ProcessStartInfo start = new ProcessStartInfo(file, "/quiet");
                    start.UseShellExecute = true;
                    Process.Start(start);
                }
                catch (Exception e)
                {
                    error = e.Message;
                    if (badChecksum)
                    {
                        try { if (file != null && File.Exists(file)) { File.Delete(file); } }
                        catch (Exception) { }
                    }
                }
                if (done != null)
                {
                    try { done(error); }
                    catch (Exception) { }
                }
            });
            thread.IsBackground = true;
            thread.Start();
        }

        private static string HashFile(string file)
        {
            using (SHA256Managed sha = new SHA256Managed())
            using (FileStream stream = File.OpenRead(file))
            {
                StringBuilder hex = new StringBuilder();
                foreach (byte b in sha.ComputeHash(stream)) { hex.Append(b.ToString("x2")); }
                return hex.ToString();
            }
        }

        // The string value after "key" : in a JSON document, starting the
        // search at from. Enough for "tag_name", "html_url" and asset URLs,
        // and it avoids taking a JSON library dependency for three fields.
        private static string JsonString(string json, string key, int from)
        {
            int at = json.IndexOf(key, from, StringComparison.Ordinal);
            if (at < 0) { return ""; }
            int colon = json.IndexOf(':', at + key.Length);
            if (colon < 0) { return ""; }
            int quote = json.IndexOf('"', colon);
            if (quote < 0) { return ""; }
            StringBuilder value = new StringBuilder();
            for (int i = quote + 1; i < json.Length; i++)
            {
                char c = json[i];
                if (c == '\\' && i + 1 < json.Length) { value.Append(json[++i]); }
                else if (c == '"') { break; }
                else { value.Append(c); }
            }
            return value.ToString();
        }

        private static string AssetUrl(string json, string suffix)
        {
            int from = 0;
            while (from < json.Length)
            {
                int at = json.IndexOf("\"browser_download_url\"", from, StringComparison.Ordinal);
                if (at < 0) { return ""; }
                string url = JsonString(json, "\"browser_download_url\"", at);
                if (url.EndsWith(suffix, StringComparison.OrdinalIgnoreCase)) { return url; }
                from = at + 1;
            }
            return "";
        }
    }
}
