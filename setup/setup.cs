// One-file installer for Z LAG Dock: unpacks itself and runs install.ps1.
using System;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Windows.Forms;

static class Setup
{
    // The version stamped into this installer at build time (build-setup.ps1,
    // from the same -Version the dock itself was built with).
    static string VersionText()
    {
        try
        {
            object[] found = typeof(Setup).Assembly.GetCustomAttributes(typeof(AssemblyInformationalVersionAttribute), false);
            if (found.Length > 0)
            {
                string value = ((AssemblyInformationalVersionAttribute)found[0]).InformationalVersion;
                if (!string.IsNullOrEmpty(value)) { return value.Trim(); }
            }
            Version version = typeof(Setup).Assembly.GetName().Version;
            return version != null ? version.ToString() : "";
        }
        catch (Exception) { return ""; }
    }

    [STAThread]
    static int Main(string[] args)
    {
        string version = VersionText();
        string title = "Z LAG Dock Setup" + (version.Length > 0 ? " " + version : "");
        bool quiet = Array.IndexOf(args, "/quiet") >= 0;
        if (!quiet && MessageBox.Show(
            "Install Z LAG Dock" + (version.Length > 0 ? " " + version : "") + "?\n\n" +
            "It replaces the Windows taskbar, notification popups and the Start menu (the same on Windows 10 and 11).\n" +
            "To get them back, uninstall it in:\n" +
            "Control Panel > Appearance and Personalization > Z LAG Dock",
            title, MessageBoxButtons.OKCancel, MessageBoxIcon.Information) != DialogResult.OK) { return 2; }

        string work = Path.Combine(Path.GetTempPath(), "zlag-dock-setup-" + Guid.NewGuid().ToString("N"));
        string log = Path.Combine(Path.GetTempPath(), "zlag-dock-setup.log");
        int code = 1;
        try
        {
            Directory.CreateDirectory(work);
            string zip = Path.Combine(work, "payload.zip");
            using (Stream from = Assembly.GetExecutingAssembly().GetManifestResourceStream("payload.zip"))
            using (FileStream to = File.Create(zip)) { from.CopyTo(to); }
            string files = Path.Combine(work, "files");
            ZipFile.ExtractToDirectory(zip, files);

            ProcessStartInfo info = new ProcessStartInfo(
                Path.Combine(Environment.SystemDirectory, "WindowsPowerShell\\v1.0\\powershell.exe"),
                "-NoProfile -ExecutionPolicy Bypass -File \"" + Path.Combine(files, "install.ps1") + "\"");
            info.UseShellExecute = false;
            info.CreateNoWindow = true;
            info.RedirectStandardOutput = true;
            using (Process run = Process.Start(info))
            {
                File.WriteAllText(log, run.StandardOutput.ReadToEnd());
                run.WaitForExit();
                code = run.ExitCode;
            }
        }
        catch (Exception error) { File.WriteAllText(log, error.ToString()); }
        finally { try { Directory.Delete(work, true); } catch { } }

        if (!quiet)
        {
            if (code == 0) { MessageBox.Show("Z LAG Dock" + (version.Length > 0 ? " " + version : "") + " is installed and running.", title); }
            else { MessageBox.Show("Z LAG Dock was not installed.\n\nDetails: " + log, title, MessageBoxButtons.OK, MessageBoxIcon.Error); }
        }
        return code;
    }
}
