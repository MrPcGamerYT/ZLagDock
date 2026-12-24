// Z LAG Dock settings, opened from its Control Panel item.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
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

        // The running dock restarts itself when this changes.
        public static DateTime Stamp { get { return File.GetLastWriteTimeUtc(File_); } }
    }

    internal sealed class SettingsForm : Form
    {
        private readonly ComboBox size, glass, popup;
        private readonly CheckBox alwaysHide, tray, status, recent, autoUpdate;
        private static readonly int[] Sizes = { 85, 100, 120 };
        private static readonly int[] Alphas = { 255, 240, 226, 205 };
        private static readonly int[] Seconds = { 5, 7, 10, 20 };
        private int row = 84;

        public SettingsForm()
        {
            Text = "Z LAG Dock";
            Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            Font = new Font("Segoe UI", 9f);
            AutoScaleDimensions = new SizeF(96f, 96f);
            AutoScaleMode = AutoScaleMode.Dpi;
            ClientSize = new Size(460, 580);
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false;
            StartPosition = FormStartPosition.CenterScreen;
            BackColor = Color.White;

            // Header like a stock Control Panel page: the applet icon beside
            // the title (the logo install.ps1 copies next to the EXE).
            PictureBox icon = new PictureBox();
            icon.SetBounds(20, 14, 40, 40);
            icon.SizeMode = PictureBoxSizeMode.Zoom;
            icon.BackColor = BackColor;
            string logoPath = Path.Combine(Application.StartupPath, "zlogo.png");
            if (File.Exists(logoPath))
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
            title.ForeColor = Color.FromArgb(0, 51, 153);
            title.Font = new Font("Segoe UI", 11f);
            title.SetBounds(68, 14, 372, 44);
            Controls.Add(title);

            // The real software version, stamped into the executable at build
            // time from the same version the release was made with.
            Label version = new Label();
            version.Text = "Version " + AppVersion.Display + "   \u00B7   Windows 10 and Windows 11   \u00B7   the same Start menu on both";
            version.ForeColor = Color.DimGray;
            version.SetBounds(68, 58, 372, 20);
            Controls.Add(version);

            Heading("Taskbar");
            size = Choice("Size", new string[] { "Small", "Medium", "Large" }, Sizes, Settings.Get("size", 100));
            alwaysHide = Tick("Always hide (show at the bottom edge of the screen)", Settings.Get("alwayshide", 0) == 1);
            tray = Tick("Show app icons (tray)", Settings.Get("showtray", 1) == 1);
            status = Tick("Show network, volume and battery", Settings.Get("showstatus", 1) == 1);
            row += 8;
            Heading("Start menu");
            recent = Tick("Show recently opened files", Settings.Get("showrecent", 1) == 1);
            row += 8;
            Heading("File Explorer");
            glass = Choice("See-through windows", new string[] { "Off", "Light", "Medium", "Strong" }, Alphas, Settings.Get("glass", 226));
            Heading("Notifications");
            popup = Choice("Popups stay for", new string[] { "5 seconds", "7 seconds", "10 seconds", "20 seconds" }, Seconds, Settings.Get("popup", 7));

            Heading("Updates");
            autoUpdate = Tick("Automatically check for updates once a day", Settings.Get("autoupdate", 1) == 1);
            Button check = Push("Check now", 36, row);
            check.Width = 140;
            Label updateStatus = new Label();
            updateStatus.SetBounds(188, row + 4, 252, 22);
            Controls.Add(updateStatus);
            row += 36;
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

            Button reset = Push("Reset Start pins", 20, 536);
            reset.Click += delegate
            {
                File.Delete(Path.Combine(Settings.Folder, "start-pins.txt"));
                Save();
            };
            Button remove = Push("Uninstall...", 140, 536);
            remove.Click += delegate
            {
                if (MessageBox.Show(this, "Remove Z LAG Dock and go back to the Windows taskbar, popups and File Explorer look?",
                                    Text, MessageBoxButtons.YesNo, MessageBoxIcon.Warning, MessageBoxDefaultButton.Button2) != DialogResult.Yes) { return; }
                try { Process.Start(Path.Combine(Application.StartupPath, "Remove Z LAG Dock.cmd")); Close(); }
                catch (System.ComponentModel.Win32Exception) { }
            };
            Button ok = Push("OK", 240, 536), cancel = Push("Cancel", 344, 536);
            ok.Width = 96;
            cancel.Width = 96;
            ok.Click += delegate { Save(); Close(); };
            cancel.Click += delegate { Close(); };
            AcceptButton = ok;
            CancelButton = cancel;
        }

        private void Heading(string text)
        {
            Label label = new Label();
            label.Text = text;
            label.Font = new Font("Segoe UI Semibold", 9.5f);
            label.SetBounds(20, row, 400, 22);
            Controls.Add(label);
            row += 26;
        }

        private CheckBox Tick(string text, bool on)
        {
            CheckBox box = new CheckBox();
            box.Text = text;
            box.Checked = on;
            box.SetBounds(36, row, 400, 24);
            Controls.Add(box);
            row += 28;
            return box;
        }

        private ComboBox Choice(string text, string[] names, int[] values, int current)
        {
            Label label = new Label();
            label.Text = text;
            label.SetBounds(36, row + 3, 160, 22);
            ComboBox box = new ComboBox();
            box.DropDownStyle = ComboBoxStyle.DropDownList;
            box.Items.AddRange(names);
            box.SelectedIndex = Math.Max(0, Array.IndexOf(values, current));
            box.SetBounds(210, row, 180, 24);
            Controls.Add(label);
            Controls.Add(box);
            row += 36;
            return box;
        }

        private Button Push(string text, int x, int y)
        {
            Button button = new Button();
            button.Text = text;
            button.FlatStyle = FlatStyle.System;
            button.SetBounds(x, y, 112, 28);
            Controls.Add(button);
            return button;
        }

        private void Save()
        {
            Directory.CreateDirectory(Settings.Folder);
            File.WriteAllLines(Settings.File_, new string[]
            {
                "size=" + Sizes[size.SelectedIndex], "alwayshide=" + (alwaysHide.Checked ? 1 : 0),
                "showtray=" + (tray.Checked ? 1 : 0), "showstatus=" + (status.Checked ? 1 : 0), "showrecent=" + (recent.Checked ? 1 : 0),
                "glass=" + Alphas[glass.SelectedIndex], "popup=" + Seconds[popup.SelectedIndex],
                "autoupdate=" + (autoUpdate.Checked ? 1 : 0)
            });
        }
    }
}
