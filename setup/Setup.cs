// HeatwaveSetup.exe: one file that gets the newest package from GitHub, checks it, puts it in a folder, asks
// for the game's folder, makes a shortcut and starts the launcher. Started again, it updates.
//
// A Heatwave-windows.zip beside it is used instead of GitHub's (with its .sha256, if that lies there too).
// Without a window, for tests:  HeatwaveSetup.exe --quiet --to <folder> [--from <zip> | --url <address of the files>] [--game <folder>]
// Built by build.cmd with the compiler Windows has (C# 5).
using System;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Linq;
using System.Net;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Media.Imaging;

[assembly: AssemblyTitle("Heatwave setup")]
[assembly: AssemblyProduct("Heatwave")]
[assembly: AssemblyVersion("1.0.0.0")]

namespace Heatwave
{

/// What setup does, without its window.
sealed class Work
{
    public string From = "https://github.com/cokko22/heatwave/releases/latest/download/";
    public const string Zip = "Heatwave-windows.zip", Program = "game_scarlett_master.exe";
    /// Files that are the user's own once they are there: an update leaves them.
    static readonly string[] Kept = { "options.ini", "controls.ini", "heatwave.ini", "game-dir.txt", "user.ps1" };

    public string To, Game, Local;
    /// What goes on, and how far (0 to 1).
    public Action<string, double> Tell = delegate { };
    public volatile bool Stop;

    [DllImport("kernel32.dll")]
    static extern bool IsProcessorFeaturePresent(int feature);

    public static bool Installed(string folder) { return File.Exists(Path.Combine(folder, "Heatwave.exe")) && File.Exists(Path.Combine(folder, @"bin\launch.ps1")); }

    /// What stands in the way, or null.
    public string Against()
    {
        if (!Environment.Is64BitOperatingSystem) return "Heatwave needs a 64-bit Windows.";
        if (!IsProcessorFeaturePresent(40)) return "This PC's processor is too old: it has no AVX2.";
        if (Game != null && !File.Exists(Path.Combine(Game, Program))) return "That is not the game's folder: there is no " + Program + " in it.";
        if (Game != null && Files.Within(To, Game)) return "Choose a folder outside the game's own.";
        if (!Installed(To) && Directory.Exists(To) && Directory.EnumerateFileSystemEntries(To).Any()) return "That folder has other things in it: choose an empty one.";
        long free = Files.Free(To);
        if (free >= 0 && free < 4L << 30) return "There is not enough room: 4 GB are needed and " + Files.Size(free) + " are free.";
        foreach (var p in Process.GetProcesses())
            using (p)
            {
                if (!p.ProcessName.StartsWith("larp", StringComparison.OrdinalIgnoreCase) && !p.ProcessName.Equals("Heatwave", StringComparison.OrdinalIgnoreCase)) continue;
                try { if (Files.Within(p.MainModule.FileName, To)) return "Close Heatwave and the game first."; } catch (Exception) { }
            }
        return null;
    }

    /// Whether it came to its end (false: stopped).
    public bool Run()
    {
        var against = Against();
        if (against != null) throw new IOException(against);
        Directory.CreateDirectory(To);
        var got = Local;
        string sum;
        if (got == null)
        {
            got = Path.Combine(To, "setup-download.tmp");
            try
            {
                sum = Encoding.ASCII.GetString(Fetch(Zip + ".sha256", null));
                if (Fetch(Zip, got) == null) { File.Delete(got); return false; }
            }
            catch (WebException e)
            {
                if (File.Exists(got)) File.Delete(got);
                var r = e.Response as HttpWebResponse;
                throw new IOException(r != null && r.StatusCode == HttpStatusCode.NotFound ? "There is no package on GitHub at the moment." : "The download did not work: " + e.Message);
            }
        }
        else sum = File.Exists(got + ".sha256") ? File.ReadAllText(got + ".sha256") : null;
        try
        {
            Tell("Checking the package", 0.8);
            if (sum != null)
            {
                var asked = Regex.Match(sum, "^[0-9a-fA-F]{64}").Value;
                using (var f = File.OpenRead(got))
                using (var sha = SHA256.Create())
                    if (!BitConverter.ToString(sha.ComputeHash(f)).Replace("-", "").Equals(asked, StringComparison.OrdinalIgnoreCase))
                        throw new IOException("The package is damaged. Start setup again.");
            }
            Unpack(got);
        }
        finally { if (Local == null) File.Delete(got); }
        if (Game != null) File.WriteAllText(Path.Combine(To, "game-dir.txt"), Files.Clean(Game) + "\r\n", new UTF8Encoding(true));
        Tell("Done", 1);
        return true;
    }

    /// The file as bytes, or into `to` (then null if stopped).
    byte[] Fetch(string name, string to)
    {
        ServicePointManager.SecurityProtocol |= SecurityProtocolType.Tls12;
        var ask = (HttpWebRequest)WebRequest.Create(From + name);
        ask.UserAgent = "HeatwaveSetup";
        ask.ReadWriteTimeout = ask.Timeout = 60000;
        using (var answer = ask.GetResponse())
        using (var from = answer.GetResponseStream())
        using (var into = to == null ? (Stream)new MemoryStream() : File.Create(to))
        {
            long all = answer.ContentLength, done = 0;
            var part = new byte[1 << 17];
            var said = DateTime.MinValue;
            for (int n; (n = from.Read(part, 0, part.Length)) > 0;)
            {
                if (Stop) return null;
                into.Write(part, 0, n);
                done += n;
                if (to == null || (DateTime.UtcNow - said).TotalMilliseconds < 200) continue;
                said = DateTime.UtcNow;
                Tell("Downloading, " + Files.Size(done) + (all > 0 ? " of " + Files.Size(all) : ""), all > 0 ? 0.8 * done / all : 0);
            }
            if (all >= 0 && done != all) throw new IOException("The download was cut short. Start setup again.");
            return to == null ? ((MemoryStream)into).ToArray() : new byte[0];
        }
    }

    void Unpack(string zip)
    {
        using (var z = ZipFile.OpenRead(zip))
        {
            const string top = "Heatwave/";
            var names = z.Entries.Select(e => e.FullName.Replace('\\', '/')).ToArray();
            if (names.Any(n => !n.StartsWith(top)) || !names.Contains(top + "Heatwave.exe") || !names.Contains(top + "bin/larp.exe"))
                throw new IOException("That is not Heatwave's package.");
            // (Shaders an older version had and this one has not must not stay.)
            var shaders = Path.Combine(To, @"bin\shader-replace");
            if (Directory.Exists(shaders)) Directory.Delete(shaders, true);
            // (1.1 brought its source as a zip of 160 MB; it is on GitHub only now.)
            var source = Path.Combine(To, "heatwave-source.zip");
            if (File.Exists(source)) File.Delete(source);
            for (int i = 0; i < names.Length; i++)
            {
                var name = names[i].Substring(top.Length).Replace('/', '\\');
                if (name.Length == 0) continue;
                var path = Path.GetFullPath(Path.Combine(To, name));
                if (!Files.Within(path, To)) throw new IOException("That is not Heatwave's package.");
                if (name.EndsWith("\\")) { Directory.CreateDirectory(path); continue; }
                if (Kept.Contains(name.ToLowerInvariant()) && File.Exists(path)) continue;
                Directory.CreateDirectory(Path.GetDirectoryName(path));
                z.Entries[i].ExtractToFile(path, true);
                if (i % 20 == 0) Tell("Unpacking", 0.82 + 0.18 * i / names.Length);
            }
        }
    }

    /// On the desktop, or nothing if Windows does not let us.
    public void Shortcut()
    {
        try
        {
            var shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
            var link = shell.GetType().InvokeMember("CreateShortcut", BindingFlags.InvokeMethod, null, shell,
                new object[] { Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "Heatwave.lnk") });
            Action<string, string> set = (k, v) => link.GetType().InvokeMember(k, BindingFlags.SetProperty, null, link, new object[] { v });
            set("TargetPath", Path.Combine(To, "Heatwave.exe"));
            set("WorkingDirectory", To);
            link.GetType().InvokeMember("Save", BindingFlags.InvokeMethod, null, link, null);
        }
        catch (Exception) { }
    }
}

static class Setup
{
    static string After(string[] args, string name)
    {
        int i = Array.IndexOf(args, name);
        return i >= 0 && i + 1 < args.Length ? args[i + 1] : null;
    }

    [STAThread]
    static int Main(string[] args)
    {
        var beside = Path.Combine(Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location), Work.Zip);
        var work = new Work
        {
            Local = After(args, "--from") ?? (File.Exists(beside) ? beside : null),
            To = After(args, "--to") ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), @"Programs\Heatwave"),
            Game = After(args, "--game"),
        };
        var url = After(args, "--url");
        if (url != null) { work.From = url; work.Local = null; }
        if (args.Contains("--quiet"))
        {
            try { return work.Run() ? 0 : 1; }
            catch (Exception e) { File.WriteAllText(Files.Clean(work.To) + ".setup-error.txt", e.Message); return 1; }
        }
        new Application().Run(new Page(work, After(args, "--picture")).Window);
        return 0;
    }
}

sealed class Page
{
    public readonly Window Window;
    readonly Work work;
    readonly Button go;
    readonly TextBlock says;
    bool busy, done;

    public Page(Work work, string picture)
    {
        this.work = work;
        var own = Assembly.GetExecutingAssembly();
        using (var x = own.GetManifestResourceStream("Window.xaml")) Window = (Window)XamlReader.Load(x);
        using (var i = own.GetManifestResourceStream("heatwave.ico")) Window.Icon = BitmapFrame.Create(i, BitmapCreateOptions.None, BitmapCacheOption.OnLoad);
        using (var l = own.GetManifestResourceStream("logo.png")) Find<Image>("Logo").Source = BitmapFrame.Create(l, BitmapCreateOptions.None, BitmapCacheOption.OnLoad);
        go = Find<Button>("Go");
        says = Find<TextBlock>("Says");
        work.Tell = (text, part) => Window.Dispatcher.BeginInvoke(new Action(() => Say(text, part)));
        Find<DockPanel>("Bar").MouseLeftButtonDown += delegate { Window.DragMove(); };
        Find<Button>("Shut").Click += delegate { Window.Close(); };
        Window.Closing += delegate(object s, System.ComponentModel.CancelEventArgs e) { if (busy) { work.Stop = true; e.Cancel = true; } };
        Find<Button>("PickTo").Click += delegate
        {
            var f = FolderPicker.Pick(new WindowInteropHelper(Window).Handle, "Where to put Heatwave", Path.GetDirectoryName(work.To));
            if (f == null) return;
            // (In a folder with other things in it, one of its own.)
            work.To = !Work.Installed(f) && Directory.EnumerateFileSystemEntries(f).Any() ? Path.Combine(f, "Heatwave") : f;
            Look();
        };
        Find<Button>("PickGame").Click += delegate
        {
            var f = FolderPicker.Pick(new WindowInteropHelper(Window).Handle, "The folder with " + Work.Program, work.Game);
            if (f != null) { work.Game = f; Look(); }
        };
        go.Click += delegate { if (done) Start(); else Install(); };
        Look();
        if (picture != null) Window.ContentRendered += delegate
        {
            var to = new RenderTargetBitmap((int)Window.ActualWidth, (int)Window.ActualHeight, 96, 96, PixelFormats.Pbgra32);
            to.Render(Window);
            var png = new PngBitmapEncoder();
            png.Frames.Add(BitmapFrame.Create(to));
            using (var f = File.Create(picture)) png.Save(f);
            Window.Close();
        };
    }

    T Find<T>(string name) where T : class { return (T)Window.FindName(name); }

    void Say(string text, double part)
    {
        says.Text = text;
        var bar = Find<System.Windows.Shapes.Rectangle>("Part");
        bar.Width = Math.Max(0, Math.Min(1, part)) * ((FrameworkElement)bar.Parent).ActualWidth;
    }

    /// The folders as they are, and what stands in the way.
    void Look()
    {
        bool there = Work.Installed(work.To);
        if (work.Game == null && there)
            try { work.Game = File.ReadLines(Path.Combine(work.To, "game-dir.txt")).First().Trim(); } catch (Exception) { }
        Find<TextBlock>("To").Text = work.To;
        Find<TextBlock>("Game").Text = work.Game ?? "The folder with " + Work.Program + " (you can choose it later, in the launcher)";
        go.Content = there ? "Update" : "Install";
        var against = work.Against();
        go.IsEnabled = against == null;
        Say(against ?? (work.Local != null ? "Uses the package beside this program." : "Downloads about 200 MB."), 0);
    }

    void Install()
    {
        busy = true;
        go.IsEnabled = Find<Button>("PickTo").IsEnabled = Find<Button>("PickGame").IsEnabled = false;
        Say("Starting", 0);
        new Thread(() =>
        {
            string wrong = null;
            bool ended = false;
            try { ended = work.Run(); if (ended) work.Shortcut(); }
            catch (Exception e) { wrong = e.Message; }
            Window.Dispatcher.BeginInvoke(new Action(() =>
            {
                busy = false;
                if (!ended && wrong == null) { Window.Close(); return; }
                done = ended;
                go.IsEnabled = true;
                Find<Button>("PickTo").IsEnabled = Find<Button>("PickGame").IsEnabled = !done;
                go.Content = done ? "Start Heatwave" : "Try again";
                Say(done ? "Heatwave is installed. There is a shortcut on the desktop." : wrong, done ? 1 : 0);
            }));
        }) { IsBackground = true }.Start();
    }

    void Start()
    {
        Process.Start(new ProcessStartInfo(Path.Combine(work.To, "Heatwave.exe")) { WorkingDirectory = work.To });
        Window.Close();
    }
}

}
