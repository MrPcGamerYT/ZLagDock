// Z LAG Dock: our own globe/volume panels.
//
// The stock flyouts fight anchoring on real machines (they open at the
// hidden taskbar button, animate, and the protocol paths differ per
// Windows version). These panels are ours: positioned above the dock
// icon before they are ever shown, styled like the dock, and they
// never involve the stock taskbar at all. Volume drives the real
// endpoint through CoreAudio; networking lists and joins Wi-Fi via
// netsh (no console window: CreateNoWindow). Each panel keeps a
// "Windows controls" button that falls back to the stock delivery
// chain in zlag_dock.cs for anything we do not cover.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Security;
using System.Threading;
using System.Windows.Forms;

namespace ZLag
{
    internal abstract class DockPopup : Form
    {
        protected readonly float scale;

        protected DockPopup(float scale)
        {
            this.scale = scale;
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            DoubleBuffered = true;
            KeyPreview = true;
            StartPosition = FormStartPosition.Manual;
            BackColor = Color.FromArgb(18, 12, 44);
            ForeColor = Color.White;
        }

        protected int S(int value) { return (int)Math.Round(value * scale); }

        protected override CreateParams CreateParams
        {
            get { CreateParams p = base.CreateParams; p.ExStyle |= 0x80; return p; }   // tool window
        }

        protected override void OnDeactivate(EventArgs e)
        {
            base.OnDeactivate(e);
            if (Visible) { Close(); }
        }

        protected override void OnKeyDown(KeyEventArgs e)
        {
            if (e.KeyCode == Keys.Escape) { Close(); return; }
            base.OnKeyDown(e);
        }

        // Place above the icon (bottom edge just over its top), centred
        // on it and clamped to the screen -- set BEFORE the first show,
        // so there is no flash at any other position, ever.
        public void PlaceAbove(int anchorX, int anchorY)
        {
            Rectangle bounds = Screen.PrimaryScreen.Bounds;
            int x = anchorX - ClientSize.Width / 2;
            if (x < bounds.Left) { x = bounds.Left; }
            if (x + ClientSize.Width > bounds.Right) { x = bounds.Right - ClientSize.Width; }
            int y = anchorY - ClientSize.Height - S(6);
            if (y < bounds.Top) { y = bounds.Top; }
            Location = new Point(x, y);
        }

        protected Label MakeLabel(string text, float size, Color color, int x, int y, int w, int h, bool bold)
        {
            Label label = new Label();
            label.Text = text;
            label.Font = new Font(bold ? "Segoe UI Semibold" : "Segoe UI", size * scale);
            label.ForeColor = color;
            label.BackColor = Color.Transparent;
            label.SetBounds(x, y, w, h);
            Controls.Add(label);
            return label;
        }

        protected Button MakeButton(string text, int x, int y, int w)
        {
            Button button = new Button();
            button.Text = text;
            button.Font = new Font("Segoe UI", 9.5f * scale);
            button.FlatStyle = FlatStyle.Flat;
            button.FlatAppearance.BorderColor = Color.FromArgb(70, 60, 140);
            button.BackColor = Color.FromArgb(34, 26, 74);
            button.ForeColor = Color.White;
            button.SetBounds(x, y, w, S(28));
            Controls.Add(button);
            return button;
        }

        protected static void Start(string file)
        {
            try { Process.Start(file); } catch (Exception) { }
        }
    }

    // ---- volume ----------------------------------------------------------

    internal static class AudioEngine
    {
        [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IMMDeviceEnumerator
        {
            [PreserveSig] int EnumAudioEndpoints(int dataFlow, int stateMask, out IntPtr devices);
            [PreserveSig] int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice device);
        }

        [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IMMDevice
        {
            [PreserveSig] int Activate(ref Guid iid, int clsCtx, IntPtr p, out IAudioEndpointVolume volume);
            [PreserveSig] int OpenPropertyStore(int access, out IPropertyStore store);
            [PreserveSig] int GetId([MarshalAs(UnmanagedType.LPWStr)] out string id);
            [PreserveSig] int GetState(out uint state);
        }

        [ComImport, Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IAudioEndpointVolume
        {
            [PreserveSig] int RegisterControlChangeNotify(IntPtr n);
            [PreserveSig] int UnregisterControlChangeNotify(IntPtr n);
            [PreserveSig] int GetChannelCount(out uint channels);
            [PreserveSig] int SetMasterVolumeLevel(float levelDb, ref Guid ctx);
            [PreserveSig] int SetMasterVolumeLevelScalar(float level, ref Guid ctx);
            [PreserveSig] int GetMasterVolumeLevel(out float levelDb);
            [PreserveSig] int GetMasterVolumeLevelScalar(out float level);
            [PreserveSig] int SetChannelVolumeLevel(uint channel, float levelDb, ref Guid ctx);
            [PreserveSig] int SetChannelVolumeLevelScalar(uint channel, float level, ref Guid ctx);
            [PreserveSig] int GetChannelVolumeLevel(uint channel, out float levelDb);
            [PreserveSig] int GetChannelVolumeLevelScalar(uint channel, out float level);
            [PreserveSig] int SetMute([MarshalAs(UnmanagedType.Bool)] bool mute, ref Guid ctx);
            [PreserveSig] int GetMute([MarshalAs(UnmanagedType.Bool)] out bool mute);
            [PreserveSig] int GetVolumeStepInfo(out uint step, out uint steps);
            [PreserveSig] int QueryHardwareSupport(out uint mask);
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct PropertyKey { public Guid FormatId; public uint PropertyId; }

        [StructLayout(LayoutKind.Sequential)]
        private struct PropVariant
        {
            public ushort Vt;
            public ushort R1, R2, R3;
            public IntPtr P;
        }

        [ComImport, Guid("886D8EEB-8CF2-4446-8D02-CDB2BA1937FD"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IPropertyStore
        {
            [PreserveSig] int GetCount(out uint count);
            [PreserveSig] int GetAt(uint index, out PropertyKey key);
            [PreserveSig] int GetValue(ref PropertyKey key, out PropVariant value);
            [PreserveSig] int SetValue(ref PropertyKey key, ref PropVariant value);
            [PreserveSig] int Commit();
        }

        private static readonly Guid VolumeIid = new Guid("5CDF2C82-841E-4546-9722-0CF74078229A");

        private static bool WithVolume(Func<IAudioEndpointVolume, IMMDevice, bool> use)
        {
            IMMDeviceEnumerator enumerator = null;
            IMMDevice device = null;
            IAudioEndpointVolume volume = null;
            try
            {
                Type clsid = Type.GetTypeFromCLSID(new Guid("BCDE0395-E52F-467C-8E3D-C4579291692E"));
                enumerator = (IMMDeviceEnumerator)Activator.CreateInstance(clsid);
                if (enumerator.GetDefaultAudioEndpoint(0, 1, out device) != 0 || device == null) { return false; }   // eRender, eMultimedia
                Guid iid = VolumeIid;
                if (device.Activate(ref iid, 23, IntPtr.Zero, out volume) != 0 || volume == null) { return false; }   // CLSCTX_ALL
                return use(volume, device);
            }
            catch (Exception) { return false; }
            finally
            {
                if (volume != null) { Marshal.ReleaseComObject(volume); }
                if (device != null) { Marshal.ReleaseComObject(device); }
                if (enumerator != null) { Marshal.ReleaseComObject(enumerator); }
            }
        }

        public static bool TryGet(out float level, out bool mute, out string name)
        {
            // Locals, not the out params: lambdas cannot capture out/ref.
            float gotLevel = 0;
            bool gotMute = false;
            string gotName = null;
            bool ok = WithVolume(delegate(IAudioEndpointVolume volume, IMMDevice device)
            {
                if (volume.GetMasterVolumeLevelScalar(out gotLevel) != 0) { return false; }
                if (volume.GetMute(out gotMute) != 0) { gotMute = false; }
                gotName = FriendName(device);
                return true;
            });
            level = gotLevel;
            mute = gotMute;
            name = gotName;
            return ok;
        }

        public static bool SetLevel(float level)
        {
            Guid ctx = Guid.Empty;
            return WithVolume(delegate(IAudioEndpointVolume volume, IMMDevice device)
            {
                return volume.SetMasterVolumeLevelScalar(level, ref ctx) == 0;
            });
        }

        public static bool SetMute(bool mute)
        {
            Guid ctx = Guid.Empty;
            return WithVolume(delegate(IAudioEndpointVolume volume, IMMDevice device)
            {
                return volume.SetMute(mute, ref ctx) == 0;
            });
        }

        private static string FriendName(IMMDevice device)
        {
            IPropertyStore store = null;
            try
            {
                if (device.OpenPropertyStore(0, out store) != 0 || store == null) { return null; }   // STGM_READ
                PropertyKey key;
                key.FormatId = new Guid("A45C254E-DF1C-4EFD-8020-67D146A850E0");   // PKEY_Device_FriendlyName
                key.PropertyId = 14;
                PropVariant value;
                if (store.GetValue(ref key, out value) != 0) { return null; }
                if (value.Vt != 31 || value.P == IntPtr.Zero) { return null; }   // VT_LPWSTR
                return Marshal.PtrToStringUni(value.P);
            }
            catch (Exception) { return null; }
            finally
            {
                if (store != null) { Marshal.ReleaseComObject(store); }
            }
        }
    }

    internal sealed class VolPopup : DockPopup
    {
        private readonly TrackBar slider = new TrackBar();
        private readonly Label deviceLabel, pctLabel;
        private readonly Button muteButton;
        private bool setting;

        public VolPopup(float scale, int anchorX, int anchorY, Action stockControls)
            : base(scale)
        {
            ClientSize = new Size(S(300), S(150));

            MakeLabel("Volume", 11.5f, Color.White, S(14), S(10), S(180), S(22), true);
            pctLabel = MakeLabel("", 11.5f, Color.White, S(220), S(10), S(66), S(22), true);
            pctLabel.TextAlign = ContentAlignment.TopRight;
            deviceLabel = MakeLabel("Audio output", 9f, Color.Silver, S(14), S(34), S(272), S(18), false);

            slider.SetBounds(S(14), S(56), S(272), S(30));
            slider.Minimum = 0;
            slider.Maximum = 100;
            slider.TickFrequency = 10;
            slider.ValueChanged += delegate
            {
                if (setting) { return; }
                AudioEngine.SetLevel(slider.Value / 100f);
                RefreshText();
            };
            Controls.Add(slider);

            muteButton = MakeButton("Mute", S(14), S(100), S(86));
            muteButton.Click += delegate
            {
                float level; bool mute; string name;
                if (AudioEngine.TryGet(out level, out mute, out name)) { AudioEngine.SetMute(!mute); }
                RefreshText();
            };
            Button sound = MakeButton("Sound settings", S(108), S(100), S(96));
            sound.Click += delegate { Close(); Start("ms-settings:sound"); };
            Button windows = MakeButton("Windows controls", S(212), S(100), S(96));
            windows.Click += delegate { Close(); if (stockControls != null) { stockControls(); } };

            float startLevel; bool startMuted; string startName;
            setting = true;
            if (AudioEngine.TryGet(out startLevel, out startMuted, out startName))
            {
                slider.Value = Math.Max(0, Math.Min(100, (int)Math.Round(startLevel * 100)));
                deviceLabel.Text = string.IsNullOrEmpty(startName) ? "Audio output" : startName;
            }
            else
            {
                slider.Enabled = false;
                muteButton.Enabled = false;
                deviceLabel.Text = "No audio output device found";
            }
            setting = false;
            RefreshText();

            PlaceAbove(anchorX, anchorY);
        }

        private void RefreshText()
        {
            float level; bool mute; string name;
            if (setting) { return; }
            if (AudioEngine.TryGet(out level, out mute, out name))
            {
                setting = true;
                slider.Value = Math.Max(0, Math.Min(100, (int)Math.Round(level * 100)));
                setting = false;
                pctLabel.Text = mute ? "Muted" : slider.Value + "%";
                muteButton.Text = mute ? "Unmute" : "Mute";
            }
        }
    }

    // ---- network ---------------------------------------------------------

    internal sealed class NetEntry
    {
        public string Ssid = "";
        public string Auth = "";
        public int Signal;
        public bool Secured;

        public override string ToString()
        {
            return Ssid + "  \u00B7  " + Signal + "%  \u00B7  " + (Secured ? Auth : "Open");
        }
    }

    internal static class NetEngine
    {
        public static string RunNetsh(string args)
        {
            try
            {
                ProcessStartInfo psi = new ProcessStartInfo("netsh.exe", args);
                psi.CreateNoWindow = true;
                psi.UseShellExecute = false;
                psi.RedirectStandardOutput = true;
                psi.RedirectStandardError = true;
                psi.WindowStyle = ProcessWindowStyle.Hidden;
                using (Process p = Process.Start(psi))
                {
                    string output = p.StandardOutput.ReadToEnd();
                    if (!p.WaitForExit(15000)) { try { p.Kill(); } catch (Exception) { } }
                    return output ?? "";
                }
            }
            catch (Exception) { return ""; }
        }

        // The SSID and signal of the Wi-Fi we are joined to ("" when none).
        public static void ConnectedWifi(out string ssid, out int signal)
        {
            ssid = "";
            signal = 0;
            string text = RunNetsh("wlan show interfaces");
            foreach (string line in text.Split('\n'))
            {
                string t = line.Trim();
                if (t.StartsWith("SSID", StringComparison.OrdinalIgnoreCase) && t.IndexOf(':') > 0)
                {
                    string value = t.Substring(t.IndexOf(':') + 1).Trim();
                    if (value.Length > 0 && ssid.Length == 0) { ssid = value; }
                }
                else if (t.StartsWith("Signal", StringComparison.OrdinalIgnoreCase) && t.IndexOf(':') > 0)
                {
                    string value = t.Substring(t.IndexOf(':') + 1).Trim().TrimEnd('%');
                    int parsed;
                    if (int.TryParse(value, out parsed)) { signal = parsed; }
                }
            }
        }

        // Available Wi-Fi networks from a scan (seconds; call off-thread).
        public static List<NetEntry> Scan()
        {
            List<NetEntry> found = new List<NetEntry>();
            string text = RunNetsh("wlan show networks");
            NetEntry current = null;
            foreach (string raw in text.Split('\n'))
            {
                string line = raw.TrimEnd('\r');
                string t = line.Trim();
                if (t.StartsWith("SSID ", StringComparison.Ordinal) && t.IndexOf(':') > 0)
                {
                    if (current != null && current.Ssid.Length > 0) { found.Add(current); }
                    current = new NetEntry();
                    current.Ssid = t.Substring(t.IndexOf(':') + 1).Trim();
                    continue;
                }
                int colon = t.IndexOf(':');
                if (current == null || colon <= 0) { continue; }
                string field = t.Substring(0, colon).Trim();
                string value = t.Substring(colon + 1).Trim();
                if (field.Equals("Authentication", StringComparison.OrdinalIgnoreCase))
                {
                    current.Auth = value;
                    current.Secured = value.IndexOf("Open", StringComparison.OrdinalIgnoreCase) < 0;
                }
                else if (field.Equals("Signal", StringComparison.OrdinalIgnoreCase))
                {
                    int parsed;
                    if (int.TryParse(value.TrimEnd('%'), out parsed)) { current.Signal = parsed; }
                }
            }
            if (current != null && current.Ssid.Length > 0) { found.Add(current); }
            return found;
        }

        // Join a network: write a profile (open or WPA2-PSK) and connect.
        // Runs netsh twice; call off-thread. Returns netsh's verdict text.
        public static string Connect(string ssid, string password, bool secured)
        {
            string file = Path.Combine(Path.GetTempPath(), "zlagdock-wifi.xml");
            try
            {
                string name = SecurityElement.Escape(ssid);
                string security = secured
                    ? "<security><authEncryption><authentication>WPA2PSK</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption><sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>" + SecurityElement.Escape(password ?? "") + "</keyMaterial></sharedKey></security>"
                    : "<security><authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption></security>";
                string xml = "<?xml version=\"1.0\"?>"
                    + "<WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\">"
                    + "<name>" + name + "</name>"
                    + "<SSIDConfig><SSID><name>" + name + "</name></SSID></SSIDConfig>"
                    + "<connectionType>ESS</connectionType><connectionMode>auto</connectionMode><MSM>" + security + "</MSM>"
                    + "</WLANProfile>";
                File.WriteAllText(file, xml);
            }
            catch (Exception e) { return "Could not prepare the connection: " + e.Message; }
            string added = RunNetsh("wlan add profile filename=\"" + file + "\"");
            try { File.Delete(file); } catch (Exception) { }
            string joined = RunNetsh("wlan connect name=\"" + ssid + "\"");
            string all = (added + " " + joined).Trim();
            return all.Length == 0 ? "Connected to " + ssid : all;
        }
    }

    internal sealed class NetPopup : DockPopup
    {
        private readonly Label headerLabel, statusLabel, scanLabel;
        private readonly ListBox list = new ListBox();
        private readonly TextBox passwordBox = new TextBox();
        private readonly Button connectButton;
        private List<NetEntry> entries = new List<NetEntry>();
        private NetEntry pending;

        public NetPopup(float scale, int anchorX, int anchorY, Action stockControls)
            : base(scale)
        {
            ClientSize = new Size(S(330), S(372));

            headerLabel = MakeLabel("Network", 11.5f, Color.White, S(14), S(10), S(302), S(40), true);

            scanLabel = MakeLabel("Scanning for Wi-Fi networks\u2026", 9.5f, Color.Silver, S(14), S(52), S(302), S(18), false);

            list.BackColor = Color.FromArgb(34, 26, 74);
            list.ForeColor = Color.White;
            list.BorderStyle = BorderStyle.None;
            list.IntegralHeight = false;
            list.SetBounds(S(14), S(74), S(302), S(168));
            list.SelectedIndexChanged += delegate
            {
                pending = list.SelectedItem as NetEntry;
                bool showPassword = pending != null && pending.Secured;
                passwordBox.Visible = showPassword;
                connectButton.Visible = showPassword || pending != null;
                connectButton.Text = pending == null ? "Connect" : (pending.Secured ? "Connect" : "Join network");
                if (showPassword) { passwordBox.Focus(); }
            };
            Controls.Add(list);

            passwordBox.PasswordChar = (char)0x25CF;
            passwordBox.BackColor = Color.FromArgb(34, 26, 74);
            passwordBox.ForeColor = Color.White;
            passwordBox.BorderStyle = BorderStyle.FixedSingle;
            passwordBox.Font = new Font("Segoe UI", 10f * scale);
            passwordBox.SetBounds(S(14), S(248), S(190), S(26));
            passwordBox.Visible = false;
            passwordBox.KeyDown += delegate(object sender, KeyEventArgs e)
            {
                if (e.KeyCode == Keys.Enter) { e.SuppressKeyPress = true; ConnectPending(); }
            };
            Controls.Add(passwordBox);

            connectButton = MakeButton("Connect", S(212), S(248), S(104));
            connectButton.Visible = false;
            connectButton.Click += delegate { ConnectPending(); };

            statusLabel = MakeLabel("", 9f, Color.Silver, S(14), S(282), S(302), S(18), false);

            Button wifiSettings = MakeButton("Wi-Fi settings", S(14), S(306), S(98));
            wifiSettings.Click += delegate { Close(); DockPopup.Start("ms-settings:network-wifi"); };
            Button netSettings = MakeButton("Network settings", S(120), S(306), S(104));
            netSettings.Click += delegate { Close(); DockPopup.Start("ms-settings:network"); };
            Button windows = MakeButton("Windows networks", S(232), S(306), S(104));
            windows.Click += delegate { Close(); if (stockControls != null) { stockControls(); } };

            PlaceAbove(anchorX, anchorY);
            Shown += delegate { RefreshAsync(); };
        }

        private void RefreshAsync()
        {
            Thread t = new Thread(delegate()
            {
                string ssid; int signal;
                NetEngine.ConnectedWifi(out ssid, out signal);
                List<NetEntry> found = NetEngine.Scan();
                if (IsDisposed) { return; }
                try
                {
                    BeginInvoke((MethodInvoker)delegate
                    {
                        entries = found;
                        list.Items.Clear();
                        foreach (NetEntry e in entries)
                        {
                            list.Items.Add(e);
                        }
                        scanLabel.Visible = entries.Count == 0;
                        scanLabel.Text = entries.Count == 0 ? "No Wi-Fi networks found (Wi-Fi off?)" : "Wi-Fi networks";
                        UpdateHeader(ssid, signal);
                    });
                }
                catch (Exception) { }
            });
            t.IsBackground = true;
            t.Start();
        }

        private void UpdateHeader(string wifiSsid, int wifiSignal)
        {
            string state = ZLag.Dock.NetState();   // qualified: Form.Dock (DockStyle) would shadow the type
            if (state == "ethernet")
            {
                headerLabel.Text = "Ethernet connected" + WiredDetail();
            }
            else if (state == "wifi")
            {
                headerLabel.Text = string.IsNullOrEmpty(wifiSsid)
                    ? "Wi-Fi connected"
                    : "Wi-Fi \u00B7 " + wifiSsid + Environment.NewLine + wifiSignal + "% signal";
            }
            else
            {
                headerLabel.Text = "Not connected";
            }
        }

        private static string WiredDetail()
        {
            try
            {
                foreach (System.Net.NetworkInformation.NetworkInterface ni in System.Net.NetworkInformation.NetworkInterface.GetAllNetworkInterfaces())
                {
                    if (ni.OperationalStatus != System.Net.NetworkInformation.OperationalStatus.Up) { continue; }
                    if (ni.NetworkInterfaceType == System.Net.NetworkInformation.NetworkInterfaceType.Loopback) { continue; }
                    if (ni.NetworkInterfaceType == System.Net.NetworkInformation.NetworkInterfaceType.Wireless80211) { continue; }
                    foreach (System.Net.NetworkInformation.UnicastIPAddressInformation addr in ni.GetIPProperties().UnicastAddresses)
                    {
                        if (addr.Address.AddressFamily == System.Net.Sockets.AddressFamily.InterNetwork)
                        {
                            return Environment.NewLine + ni.Name + " \u00B7 " + addr.Address;
                        }
                    }
                    return Environment.NewLine + ni.Name;
                }
            }
            catch (Exception) { }
            return "";
        }

        private void ConnectPending()
        {
            if (pending == null) { return; }
            string ssid = pending.Ssid;
            string password = passwordBox.Text;
            bool secured = pending.Secured;
            statusLabel.Text = "Connecting to " + ssid + "\u2026";
            connectButton.Enabled = false;
            Thread t = new Thread(delegate()
            {
                string verdict = NetEngine.Connect(ssid, password, secured);
                if (IsDisposed) { return; }
                try
                {
                    BeginInvoke((MethodInvoker)delegate
                    {
                        connectButton.Enabled = true;
                        string lowered = verdict.ToLowerInvariant();
                        if (lowered.IndexOf("connected successfully") >= 0 || lowered.IndexOf("connection request was completed successfully") >= 0)
                        {
                            statusLabel.Text = "Connected to " + ssid;
                            RefreshAsync();
                        }
                        else
                        {
                            string one = verdict.Replace("\r", " ").Replace("\n", " ").Trim();
                            if (one.Length > 90) { one = one.Substring(0, 90) + "\u2026"; }
                            statusLabel.Text = string.IsNullOrEmpty(one) ? "Could not connect" : one;
                        }
                    });
                }
                catch (Exception) { }
            });
            t.IsBackground = true;
            t.Start();
        }

    }
}
