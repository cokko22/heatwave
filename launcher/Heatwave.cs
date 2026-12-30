// Heatwave's launcher. It starts the game by the .cmd files beside it, which hold every switch, and
// changes a few settings where the game itself keeps them. Its own file is heatwave.ini: the version
// picked, and folders that lie elsewhere (read by bin\launch.ps1).
//
// Built by build.cmd with the compiler Windows has (C# 5); nothing to install.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;

[assembly: AssemblyTitle("Heatwave")]
[assembly: AssemblyProduct("Heatwave")]
[assembly: AssemblyVersion("1.6.1.0")]

namespace Heatwave
{

static class Program
{
    static string After(string[] args, string name)
    {
        int i = Array.IndexOf(args, name);
        return i >= 0 && i + 1 < args.Length ? args[i + 1] : null;
    }

    // --home <folder>: the package, when it is not where this program lies.
    // --picture <file.png> [--tab <name>]: the window as a picture, never shown (to look at a change).
    // --profile <0|1|2> with it: that profile picked first, as by its card.
    [STAThread]
    static int Main(string[] args)
    {
        if (args.Length == 2 && args[0] == "--video-memory") return Reserve.Run(args[1]);
        var picture = After(args, "--picture");
        var home = After(args, "--home") ?? Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
        bool first;
        // One window for each package.
        using (new Mutex(true, "Heatwave." + home.ToUpperInvariant().Replace('\\', '/'), out first))
        {
            if (!first && picture == null) return 0;
            var app = new Application();
            var launcher = new Launcher(home);
            if (picture != null && After(args, "--profile") != null) launcher.Profile(int.Parse(After(args, "--profile")));
            if (picture != null) launcher.Picture(picture, After(args, "--tab") ?? "Home");
            else app.Run(launcher.Window);
            return 0;
        }
    }
}

sealed partial class Launcher
{
    const string Program = "game_scarlett_master.exe";
    /// The log of a warm-up (launch.ps1 -Warm).
    const string WarmLog = "play-warmup.log";
    static readonly string[][] Versions =
    {
        // file, name, what it is on its card, log
        new[] { "series-s.cmd", "Series S", "For low-end PCs (8 GB VRAM or less)", "play-new.log" },
        new[] { "series-x.cmd", "Series X", "For PCs with more than 8 GB VRAM", "play.log" },
        new[] { "series-x-pro.cmd", "PS5 Pro", "Best picture, for 12 GB VRAM or more", "play.log" },
    };
    /// What picking a profile sets: resolution, frame rate limit (upscaler FSR, quality, both).
    static readonly string[][] Profiles = { new[] { "1920x1080", "60" }, new[] { "3840x2160", "30" }, new[] { "3840x2160", "30" } };
    /// The card's memory in GB, the largest card's; 0 when Windows does not tell.
    static readonly double CardMemory = LargestCard();
    /// A card this small is full at 4K, and with the game's own amount of streamed textures at any size.
    static readonly bool SmallCard = CardMemory > 0 && CardMemory < 10;
    /// What profile `at` sets on this PC.
    static string[] Sets(int at) { return Profiles[SmallCard ? 0 : at]; }

    static double LargestCard()
    {
        double most = 0;
        try
        {
            using (var cards = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}"))
                foreach (var name in cards.GetSubKeyNames().Where(n => n.Length == 4 && n.All(char.IsDigit)))
                    using (var card = cards.OpenSubKey(name))
                    {
                        var size = card == null ? null : card.GetValue("HardwareInformation.qwMemorySize");
                        if (size is long) most = Math.Max(most, (long)size / 1073741824.0);
                    }
        }
        catch (Exception) { }
        return most;
    }

    public readonly Window Window;
    readonly string home;
    readonly Ini own, options;
    readonly StackPanel boxes;
    Panel box;
    readonly Button play;
    readonly TextBlock says, more;
    readonly DispatcherTimer watch = new DispatcherTimer { Interval = TimeSpan.FromSeconds(2) };
    readonly DispatcherTimer fade = new DispatcherTimer { Interval = TimeSpan.FromSeconds(6) };
    string tab = "Home";
    Process started;
    DateTime startedAt;
    bool running, seen, warming;
    /// A copy going on, and whether it was told to stop.
    volatile bool copying, stop;

    public Launcher(string home)
    {
        this.home = home;
        own = new Ini(At("heatwave.ini"), false);
        options = new Ini(At("options.ini"), true);
        using (var xaml = Resource("Window.xaml")) Window = (Window)XamlReader.Load(xaml);
        using (var icon = Resource("heatwave.ico")) Window.Icon = BitmapFrame.Create(icon, BitmapCreateOptions.None, BitmapCacheOption.OnLoad);
        using (var logo = Resource("logo.png")) Find<Image>("Logo").Source = BitmapFrame.Create(logo, BitmapCreateOptions.None, BitmapCacheOption.OnLoad);
        using (var name = Resource("title.png")) Find<Image>("Title").Source = BitmapFrame.Create(name, BitmapCreateOptions.None, BitmapCacheOption.OnLoad);
        boxes = Find<StackPanel>("Boxes");
        play = Find<Button>("Play");
        says = Find<TextBlock>("Says");
        more = Find<TextBlock>("More");
        using (var art = Resource("scene.jpg")) Find<Image>("Scene").Source = BitmapFrame.Create(art, BitmapCreateOptions.None, BitmapCacheOption.OnLoad);
        foreach (RadioButton n in Find<StackPanel>("Nav").Children)
        {
            var page = (string)n.Content;
            n.Checked += delegate { Show(page); Appear(); };
        }
        Find<Button>("StopBtn").Click += delegate { StopRunningGame(); };
        WireBenchmarkModal();
        Find<Button>("Warm").Click += delegate { Start(true); };
        Find<Button>("Memory").Click += delegate { AskMemory(); };
        Find<Button>("AskNo").Click += delegate { Asked(); };
        Find<Button>("AskYes").Click += delegate { Try(SwitchMemory); };
        Window.PreviewKeyDown += (from, e) => { if (e.Key == Key.Escape && Find<Grid>("Ask").Visibility == Visibility.Visible) { Asked(); e.Handled = true; } };
        fade.Tick += delegate { fade.Stop(); if (!copying) Find<Border>("Toast").Visibility = Visibility.Collapsed; };
        MouseButtonEventHandler drag = delegate(object s, MouseButtonEventArgs e) { if (e.ButtonState == MouseButtonState.Pressed) Window.DragMove(); };
        Find<Border>("Rail").MouseLeftButtonDown += drag;
        Find<Image>("Scene").MouseLeftButtonDown += drag;
        Find<Button>("Fluxer").Click += delegate { Try(() => Process.Start("https://fluxer.gg/xhFvfB8Y")); };
        Find<Button>("Kofi").Click += delegate { Try(() => Process.Start("https://ko-fi.com/cokko22")); };
        ListenForKeys();
        // Tab moves nothing here.
        Window.PreviewKeyDown += (from, e) => { if (e.Key == Key.Tab) e.Handled = true; };
        Find<Button>("Min").Click += delegate { Window.WindowState = WindowState.Minimized; };
        Find<Button>("Max").Click += delegate { ToggleMaximize(); };
        Window.StateChanged += delegate { UpdateMaximizeIcon(); };
        Window.SourceInitialized += delegate { ApplyRoundedCorners(); };
        Find<Button>("Shut").Click += delegate { Window.Close(); };
        Window.Closing += delegate(object s, System.ComponentModel.CancelEventArgs e)
        {
            if (copying) { e.Cancel = true; Say("Still copying", "Close it when the copy is done."); }
        };
        play.Click += delegate { Start(false); };
        watch.Tick += delegate { Look(); };
        Window.Loaded += delegate { Look(); watch.Start(); };
        Window.Loaded += delegate { StartController(); };
        Show(tab);
        Idle();
    }

    void Go(string name)
    {
        foreach (RadioButton n in Find<StackPanel>("Nav").Children) if ((string)n.Content == name) n.IsChecked = true;
    }

    static Stream Resource(string name) { return Assembly.GetExecutingAssembly().GetManifestResourceStream(name); }
    T Find<T>(string name) where T : class { return (T)Window.FindName(name); }
    Style Style(string name) { return (Style)Window.FindResource(name); }
    Brush Brush(string name) { return (Brush)Window.FindResource(name); }
    string At(string name) { return Path.Combine(home, name); }

    /// What goes on: under Play, and on the other pages in the corner.
    void Say(string text, string rest)
    {
        says.Text = text;
        more.Text = rest;
        if (tab == "Home" || text == "Ready") { Find<Border>("Toast").Visibility = Visibility.Collapsed; return; }
        Find<TextBlock>("ToastText").Text = rest.Length == 0 ? text : text + "\n" + rest;
        Find<Border>("Toast").Visibility = Visibility.Visible;
        fade.Stop();
        fade.Start();
    }

    /// The bar under the buttons: a part of its width, and the state's colour.
    void Progress(double part, string dot)
    {
        var bar = Find<System.Windows.Shapes.Rectangle>("Part");
        var track = (FrameworkElement)bar.Parent;
        track.Visibility = part > 0 ? Visibility.Visible : Visibility.Hidden;
        bar.Width = Math.Max(0, Math.Min(1, part)) * (double.IsNaN(track.ActualWidth) ? 0 : track.ActualWidth);
        Find<System.Windows.Shapes.Ellipse>("Dot").Fill = new SolidColorBrush((Color)ColorConverter.ConvertFromString(dot == "Green" ? "#4EB837" : dot == "Second" ? "#8E8E8E" : "#0F65F2"));
    }

    int Picked { get { int i = Array.FindIndex(Versions, v => v[0] == own.Get("mode")); return i >= 0 && File.Exists(At(Versions[i][0])) ? i : 0; } }
    string[] Version { get { return Versions[Picked]; } }

    /// A switch the .cmd of the profile picked passes, or null.
    string FromCmd(string name)
    {
        try
        {
            var m = Regex.Match(File.ReadAllText(At(Version[0])), "[\";]" + name + "=([^;\"\\r\\n]*)");
            return m.Success ? m.Groups[1].Value.Trim() : null;
        }
        catch (IOException) { return null; }
    }

    /// What the game will use: the launcher's own choice (bin\launch.ps1 reads it), else the .cmd's switch,
    /// else the game's settings file.
    string Effective(string mine, string env, string key)
    {
        var ini = InTitle("settings.ini", true);
        return own.Get(mine) ?? FromCmd(env) ?? (ini == null ? null : ini.Get(key)) ?? "";
    }

    bool Modified
    {
        get
        {
            var ini = InTitle("settings.ini", true);
            var size = ini == null ? null : ini.Get("resolution");
            return (size != null && size != Sets(Picked)[0]) || (options.Get("frame_rate") ?? "60") != Sets(Picked)[1]
                || Effective("upscaler", "LARP_UPSCALER", "upscaler") != "fsr" || Effective("upscaler_quality", "LARP_UPSCALER_SCALE", "upscaler_mode") != "quality";
        }
    }

    /// What Play will start with, at the end of the row under the picture.
    void Facts()
    {
        var setup = Find<Grid>("Setup");
        setup.Children.Clear();
        setup.ColumnDefinitions.Clear();
        var ini = InTitle("settings.ini", true);
        var size = ini == null ? null : ini.Get("resolution");
        var scaler = Effective("upscaler", "LARP_UPSCALER", "upscaler");
        foreach (var fact in new[]
        {
            new[] { "PROFILE", Version[1] },
            new[] { "RESOLUTION", size == null || size == "default" ? "Default" : size.Substring(size.IndexOf('x') + 1) + "p" },
            new[] { "LIMIT", (options.Get("frame_rate") ?? "60") + " fps" },
            new[] { "UPSCALER", scaler == "fsr" ? "FSR " + (own.Get("fsr_version") ?? FromCmd("LARP_FSR_VERSION") ?? "4.1") : scaler == "off" ? "The game's own" : scaler.ToUpperInvariant() },
            Generation == "off" ? null : new[] { "FRAME GEN", (Generation == "xess" ? "XeSS" : Generation.ToUpperInvariant()) + (Generation == "fsr" ? "" : " " + (own.Get("frame_generation_rate") ?? "2x")) },
        }.Where(f => f != null))
        {
            // (The same room between each two.)
            if (setup.Children.Count > 0) setup.ColumnDefinitions.Add(new ColumnDefinition());
            var two = new StackPanel();
            Grid.SetColumn(two, setup.ColumnDefinitions.Count);
            setup.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            two.Children.Add(new TextBlock { Text = fact[0], FontSize = 10.5, Foreground = Brush("Muted") });
            two.Children.Add(new TextBlock { Text = fact[1], FontFamily = new FontFamily("Bahnschrift, Segoe UI"), FontSize = 15, Margin = new Thickness(0, 2, 0, 0) });
            setup.Children.Add(two);
        }
    }

    void Appear()
    {
        if (!SystemParameters.ClientAreaAnimation) return;
        Find<FrameworkElement>(tab == "Home" ? "Home" : "Sheet").BeginAnimation(UIElement.OpacityProperty, new System.Windows.Media.Animation.DoubleAnimation(0, 1, TimeSpan.FromMilliseconds(180)));
    }

    // ---- folders

    string Folder(string key, string name) { return own.Get(key) ?? At(name); }
    string Data { get { return Folder("data_dir", "data"); } }
    string Cache { get { return Folder("cache_dir", "cache"); } }
    string Logs { get { return Folder("log_dir", "logs"); } }

    string Game
    {
        get
        {
            try { return File.ReadLines(At("game-dir.txt")).First().Trim(); }
            catch (Exception) { return null; }
        }
    }

    /// The folder of the game's own files under the saves folder (settings.ini, saves), or null before its first start.
    string Title
    {
        get
        {
            try { return Directory.GetDirectories(Data).FirstOrDefault(d => File.Exists(Path.Combine(d, "settings.ini"))); }
            catch (Exception) { return null; }
        }
    }

    Ini InTitle(string file, bool comments) { return Title == null ? null : new Ini(Path.Combine(Title, file), comments); }

    [System.Runtime.InteropServices.DllImport("kernel32.dll")]
    static extern bool IsProcessorFeaturePresent(int feature);

    /// Whether the game ever ran with this cache: its first run writes the list the shaders are compiled from.
    bool Listed { get { return File.Exists(Path.Combine(Cache, @"pipelines\created-pipelines.bin")); } }

    /// What keeps the game from starting, or null.
    string Missing()
    {
        if (!IsProcessorFeaturePresent(40)) return "This PC's processor is too old: it has no AVX2";
        if (!Versions.Any(v => File.Exists(At(v[0])))) return "Heatwave.exe belongs beside series-s.cmd";
        if (Game == null || !File.Exists(Path.Combine(Game, Program))) return "Choose the game folder first, under File locations";
        // A folder on a drive that is not there must not start the game with empty saves.
        foreach (var key in new[] { "data_dir", "cache_dir", "log_dir" })
            if (own.Get(key) != null && !Directory.Exists(own.Get(key))) return "Folder not found: " + own.Get(key);
        return null;
    }

    // ---- the pages

    void Show(string name)
    {
        tab = name;
        Asked();
        bool still = !running && !copying;
        Find<Grid>("Home").Visibility = tab == "Home" ? Visibility.Visible : Visibility.Collapsed;
        Find<ScrollViewer>("Sheet").Visibility = tab == "Home" ? Visibility.Collapsed : Visibility.Visible;
        AnimateTabSwitch(tab == "Home" ? (FrameworkElement)Find<Grid>("Home") : Find<ScrollViewer>("Sheet"),
            tab == "Home" ? Find<TranslateTransform>("HomeSlide") : Find<TranslateTransform>("SheetSlide"));
        Find<Border>("Toast").Visibility = Visibility.Collapsed;
        Find<Button>("Warm").IsEnabled = still && Missing() == null;
        boxes.IsEnabled = still || tab == "File locations" || tab == "Console";
        console = null;
        asked = null;
        sift = null;
        rows.Clear();
        hints.Clear();
        boxes.Children.Clear();
        Facts();
        Memory();
        if (tab == "Home") return;
        Find<TextBlock>("SheetHead").Text = tab;
        Find<TextBlock>("SheetNote").Text = running ? "These can be changed when the game is closed." : tab == "File locations" ? "" : tab == "Console" ? "What the last start from here ran with." : "Used from the next start on.";
        if (tab == "Graphics") Graphics();
        else if (tab == "Effects") Effects();
        else if (tab == "Game settings") GameSettings();
        else if (tab == "Mods") ModsPage();
        else if (tab == "Saves") SavesPage();
        else if (tab == "Profiles") ProfilesPage();
        else if (tab == "Benchmarks") BenchmarksPage();
        else if (tab == "Updates") UpdatesPage();
        else if (tab == "Diagnostics") DiagnosticsPage();
        else if (tab == "Appearance") AppearancePage();
        else if (tab == "Keybinds") Keybinds();
        else if (tab == "Console") ConsolePage();
        else Locations();
        if (sift != null) sift();
    }

    void Box(string title)
    {
        var inside = new StackPanel();
        if (title != null) inside.Children.Add(new TextBlock { Text = title, FontFamily = new FontFamily("Bahnschrift, Segoe UI"), FontSize = 18, FontWeight = FontWeights.Bold, Margin = new Thickness(0, 0, 0, 6) });
        box = inside;
        boxes.Children.Add(new Border { Margin = new Thickness(0, 14, 0, 0), Child = inside });
    }

    /// One line of a box: a name, a word about it, and its control.
    void Row(string name, string about, FrameworkElement right)
    {
        var words = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
        words.Children.Add(new TextBlock { Text = name, FontWeight = FontWeights.SemiBold });
        if (about != null) words.Children.Add(new TextBlock { Text = about, FontSize = 12, Foreground = Brush("Muted"), Margin = new Thickness(0, 2, 0, 0), TextWrapping = TextWrapping.Wrap });
        var line = new DockPanel();
        DockPanel.SetDock(right, Dock.Right);
        right.VerticalAlignment = VerticalAlignment.Center;
        right.Margin = new Thickness(18, 0, 0, 0);
        line.Children.Add(right);
        line.Children.Add(words);
        bool first = box.Children.Count == 0 || !(box.Children[box.Children.Count - 1] is Border);
        var whole = new Border { BorderBrush = Brush("Line"), BorderThickness = new Thickness(0, first ? 0 : 1, 0, 0), Padding = new Thickness(0, 7, 0, 7), Child = line };
        box.Children.Add(whole);
        rows.Add(whole);
        hints.Add(name + " " + about);
    }

    static string[][] Pairs(params string[] of) { return of.Select(v => v.Split('|')).ToArray(); }

    /// A drop-down. values: what is kept and its name, "value|name" each; now: the one kept; set: keeps another.
    ComboBox Choices(string name, string about, string now, Action<string> set, params string[] of)
    {
        var values = Pairs(of);
        // (A value set elsewhere, in the F10 menu or by hand, is shown as it is.)
        if (!values.Any(v => v[0] == now)) values = new[] { new[] { now, now.Length == 0 ? "Default" : now } }.Concat(values).ToArray();
        var pick = new ComboBox();
        System.Windows.Automation.AutomationProperties.SetName(pick, name);
        foreach (var v in values) pick.Items.Add(v[1]);
        pick.SelectedIndex = Array.FindIndex(values, v => v[0] == now);
        pick.SelectionChanged += delegate
        {
            // (The game writes these files too.)
            if (GameRuns()) { Look(); return; }
            Try(() => set(values[pick.SelectedIndex][0]));
            Facts();
        };
        Row(name, about, pick);
        return pick;
    }

    /// A setting of one of the game's own files, which the F10 menu shows too; an empty value is the default,
    /// which is not kept. unset: what an absent key stands for.
    void Setting(string file, bool comments, string key, string name, string about, string unset, params string[] of)
    {
        var ini = InTitle(file, comments);
        if (ini == null) { Row(name, "Here after the first start of the game", new Border()); return; }
        Choices(name, about, ini.Get(key) ?? unset, v => ini.Set(key, v.Length == 0 ? null : v), of);
    }

    void Graphics()
    {
        Box("Graphics profile");
        var grid = new System.Windows.Controls.Primitives.UniformGrid { Rows = 1, Margin = new Thickness(0, 6, -12, 0) };
        for (int i = 0; i < Versions.Length; i++)
        {
            int at = i;
            if (!File.Exists(At(Versions[at][0]))) continue;
            var card = new RadioButton { Content = Versions[at][1], Tag = Versions[at][2], GroupName = "profile", Style = Style("Profile"), Margin = new Thickness(0, 0, 12, 0), IsChecked = at == Picked };
            // (Checked, not Click: the keyboard and screen readers pick it too.)
            card.Checked += delegate { Window.Dispatcher.BeginInvoke(new Action(() => { if (GameRuns()) { Look(); return; } if (at != Picked) Try(() => Profile(at)); Show(tab); Idle(); })); };
            grid.Children.Add(card);
        }
        box.Children.Add(grid);
        var back = new Button { Content = "Use them", Style = Style("Btn"), IsEnabled = Modified };
        back.Click += delegate { if (GameRuns()) { Look(); return; } Try(Recommended); Show(tab); Idle(); };
        Row("Recommended settings", "Switching profiles keeps your settings. For " + Version[1] + " on this PC: "
            + Sets(Picked)[0].Substring(Sets(Picked)[0].IndexOf('x') + 1).Replace("2160", "4K") + (Sets(Picked)[0].EndsWith("2160") ? ", " : "p, ") + Sets(Picked)[1] + " fps, FSR at Quality", back);

        if (Version[0] != "series-x-pro.cmd")
            Choices("Picture settings", "PS5 Pro: its lighting, shadows, reflections and ray tracing in this profile. Costs frames", own.Get("picture") ?? "own",
                v => own.Set("picture", v == "own" ? null : v), "own|The profile's own", "pro|PS5 Pro");

        Box("Display & upscaling");
        Setting("settings.ini", true, "resolution", "Resolution", "Size of the finished picture", "", "1280x720|720p", "1920x1080|1080p", "2560x1440|1440p", "3840x2160|4K");
        Choices("Frame rate limit", "The most the game aims for", options.Get("frame_rate") ?? "60", v => { options.Set("frame_rate", v); own.Set("world_fps", v); }, "30|30 fps", "40|40 fps", "60|60 fps", "120|120 fps", "240|240 fps");
        Setting("menu_style.ini", false, "display_mode", "Display mode", null, "borderless", "windowed|Window", "borderless|Borderless");
        var wide = new[] { "default|The game's own", "90|90\u00b0", "95|95\u00b0", "100|100\u00b0", "105|105\u00b0", "110|110\u00b0", "120|120\u00b0" };
        Choices("Field of view", "New: how much you see to the sides. Wider costs some frames", options.Get("field_of_view") ?? "default", v => options.Set("field_of_view", v), wide);
        Choices("Field of view, first person", "For the first-person view (F7 in the game)", options.Get("first_person_fov") ?? "default", v => options.Set("first_person_fov", v), wide);
        ComboBox quality = null, version = null;
        bool many = Generation == "dlss" || Generation == "mvfg" || Generation == "xess";
        var scalers = new List<string> { "off|The game's own", "fsr|FSR" };
        if (File.Exists(At(@"bin\dlss\nvngx_dlss.dll"))) scalers.Add("dlss|DLSS");
        Choices("Upscaler", "The game's own always draws at two thirds of the size and is blurrier. For the full size: FSR with quality Native" + (scalers.Count > 2 ? ". DLSS works on NVIDIA cards only" : ""), Effective("upscaler", "LARP_UPSCALER", "upscaler"),
            v =>
            {
                own.Set("upscaler", v);
                // (Every generator takes its frames from an upscaler, XeSS from FSR.)
                if (Generation != "off" && (v == "off" || Generation == "xess" && v != "fsr")) own.Set("frame_generation", "off");
                Again();
            }, scalers.ToArray());
        version = Choices("FSR version", "4.1 needs a recent AMD card; the others run on any card", own.Get("fsr_version") ?? FromCmd("LARP_FSR_VERSION") ?? "4.1",
            v => own.Set("fsr_version", v), "4.1|FSR 4.1", "3.1|FSR 3.1", "2.3|FSR 2.3");
        version.IsEnabled = Effective("upscaler", "LARP_UPSCALER", "upscaler") == "fsr";
        quality = Choices("Upscaling quality", "Lower quality gives more frames", Effective("upscaler_quality", "LARP_UPSCALER_SCALE", "upscaler_mode"),
            v => own.Set("upscaler_quality", v), "native|Native", "ultra quality|Ultra quality", "quality|Quality", "balanced|Balanced", "performance|Performance", "ultra performance|Ultra performance");
        quality.IsEnabled = Effective("upscaler", "LARP_UPSCALER", "upscaler") != "off";

        Box("Frame generation");
        bool nvidia = File.Exists(At(@"bin\dlss\nvngx_dlssg.dll")), intel = File.Exists(At(@"bin\optiscaler\OptiScaler.dll"));
        var makers = new List<string> { "off|Off" };
        if (intel) makers.Add("xess|XeSS");
        makers.Add("fsr|FSR");
        if (nvidia) makers.Add("dlss|DLSS");
        makers.Add("mvfg|MVFG");
        Choices("Frame generation", "Adds generated frames between the real ones: smoother, with a little more delay. XeSS needs the FSR upscaler" + (nvidia ? "; DLSS on NVIDIA cards" : ""), Generation,
            v => { own.Set("frame_generation", v); if (v == "xess") own.Set("upscaler", "fsr"); Again(); }, makers.ToArray());
        var rate = Choices("Frames shown", "For each frame of the game. FSR shows 2", many ? own.Get("frame_generation_rate") ?? "2x" : "2x",
            v => own.Set("frame_generation_rate", v), "2x|2x", "3x|3x", "4x|4x");
        rate.IsEnabled = many;
        if (intel)
        {
            // (XeSS runs in it, so with XeSS it is on.)
            var opti = Choices("OptiScaler", "Its own menu opens with Insert in the game. XeSS frame generation switches it on by itself",
                Generation == "xess" ? "on" : own.Get("optiscaler") ?? "off", v => own.Set("optiscaler", v), "off|Off", "on|On");
            opti.IsEnabled = Generation != "xess";
        }
    }

    /// What generates frames: the launcher's own pick, else what the game's settings file holds.
    string Generation
    {
        get
        {
            var mine = own.Get("frame_generation");
            if (mine != null) return mine;
            var ini = InTitle("settings.ini", true);
            var on = ini == null ? null : ini.Get("frame_generation");
            if (on == null || on == "off" || on == "default") return "off";
            var by = ini.Get("frame_generator");
            return by == "dlss" || by == "mvfg" ? by : "fsr";
        }
    }

    /// The page anew, once the control that changed is done with its own event.
    void Again() { Window.Dispatcher.BeginInvoke(new Action(() => Show(tab))); }

    /// Another profile: only what the game takes itself for changes. What was picked on these pages stays; the
    /// profile's own values (Sets) go where nothing was picked yet, and everywhere with Recommended().
    internal void Profile(int at)
    {
        // (What the rows show may be the old profile's .cmd's own: kept as if picked, before the .cmd changes.)
        foreach (var k in new[] { new[] { "upscaler", "LARP_UPSCALER", "upscaler" }, new[] { "upscaler_quality", "LARP_UPSCALER_SCALE", "upscaler_mode" }, new[] { "sharpening", "LARP_SHARPENING", "" }, new[] { "fsr_version", "LARP_FSR_VERSION", "" } })
        {
            var shown = own.Get(k[0]) == null ? Effective(k[0], k[1], k[2]) : "";
            if (shown.Length != 0 && shown != "default") own.Set(k[0], shown);
        }
        if (own.Get("world_fps") == null) own.Set("world_fps", options.Get("frame_rate") ?? Sets(at)[1]);
        own.Set("mode", Versions[at][0]);
        var ini = InTitle("settings.ini", true);
        var size = ini == null ? null : ini.Get("resolution");
        if (ini != null && (size == null || size == "default")) ini.Set("resolution", Sets(at)[0]);
        if (options.Get("frame_rate") == null) options.Set("frame_rate", Sets(at)[1]);
        // (No row shows this one. A number put there by hand stays.)
        var budget = options.Get("stream_budget");
        if (budget == null || budget == "default" || budget == "3000") options.Set("stream_budget", Budget(at));
    }

    /// The most streamed textures and geometry: a card of 8 GB fills up with the Series S's own amount.
    static string Budget(int at) { return at == 0 || SmallCard ? "3000" : "default"; }

    /// The picked profile's own values in place of what was picked.
    void Recommended()
    {
        var ini = InTitle("settings.ini", true);
        if (ini != null) ini.Set("resolution", Sets(Picked)[0]);
        options.Set("frame_rate", Sets(Picked)[1]);
        own.Set("world_fps", Sets(Picked)[1]);
        own.Set("upscaler", "fsr");
        own.Set("upscaler_quality", "quality");
        options.Set("stream_budget", Budget(Picked));
    }

    /// The screen effects launch.ps1 can leave out: key in heatwave.ini, name, a word about it, and whether a Series S
    /// goes without it unless picked here (a Series X and the PS5 Pro settings have them all).
    static readonly string[][] Screen =
    {
        new[] { "effect_depth_of_field", "Depth of field", "Blurs what is out of focus, near or far", "off" },
        new[] { "effect_vignette", "Vignette and dark edges", "Darkens the corners, the top and the bottom of the picture", "off" },
        new[] { "effect_aim_vignette", "Vignette when aiming or fast", "Darkens the picture more while aiming or driving fast", "off" },
        new[] { "effect_heat_haze", "Heat haze", "The air shimmers over hot ground", "off" },
        new[] { "effect_film_grain", "Film grain", "Fine noise over the picture, as on film", "on" },
        new[] { "effect_lens_flares", "Lens flares", "Reflections of bright lights in the lens", "on" },
        new[] { "effect_chromatic_aberration", "Chromatic aberration", "Coloured fringes, as of a cheap lens", "on" },
    };

    string Shown(string[] effect) { return own.Get(effect[0]) ?? (Picked == 0 ? effect[3] : "on"); }

    void Effects()
    {
        var blur = InTitle("settings.ini", true);
        Box("All at once");
        var now = Screen.Select(Shown).Distinct().ToArray();
        Choices("All effects below", "Without motion blur, which has rows of its own", now.Length == 1 ? now[0] : "mixed", v =>
        {
            if (v == "mixed") return;
            foreach (var e in Screen) own.Set(e[0], v == "profile" ? null : v);
            Again();
        }, new[] { "on|On", "off|Off", "profile|As the profile has them" }.Concat(now.Length == 1 ? new string[0] : new[] { "mixed|Mixed" }).ToArray());
        Box("Screen effects");
        foreach (var e in Screen)
        {
            var key = e[0];
            Choices(e[1], e[2], Shown(e), v => { own.Set(key, v); Again(); }, "on|On", "off|Off");
        }
        Box("Bloom");
        Choices("Strength", "The glow around lamps, signs and the sun", own.Get("bloom") ?? "1", v => own.Set("bloom", v == "1" ? null : v),
            "0|Off", "0.25|0.25", "0.5|0.5", "0.75|0.75", "1|The game's own", "1.5|1.5", "2|2");
        Box("Motion blur");
        if (blur == null) { Row("Motion blur", "Here after the first start of the game", new Border()); return; }
        Setting("settings.ini", true, "motion_blur", "Motion blur", "Smears what moves fast", "default", "default|The game's own", "on|On", "off|Off");
        Setting("settings.ini", true, "motion_blur_scale", "Strength", null, "default", "default|Default", "0.25|0.25", "0.5|0.5", "0.75|0.75", "1|1", "1.5|1.5", "2|2");
        Setting("settings.ini", true, "motion_blur_limit", "Longest smear", null, "default", "default|Default", "4|4", "8|8", "12|12", "16|16", "24|24", "32|32");
    }

    /// The tab of the F10 menu shown.
    string part = "Picture";

    /// The F10 menu's settings, tab by tab. Its Picture and Untested rows come from menu.tsv (menu.py makes it
    /// from the game's own list); resolution, frame rate and upscaler are on the Graphics page.
    void GameSettings()
    {
        var tabs = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0, 12, 0, 0) };
        foreach (var name in new[] { "Picture", "Controls", "Untested" })
        {
            var at = name;
            var t = new RadioButton { Content = at, GroupName = "part", Style = Style("Tab"), Margin = new Thickness(0, 0, 28, 0), IsChecked = at == part };
            t.Checked += delegate { part = at; Window.Dispatcher.BeginInvoke(new Action(() => Show(tab))); };
            tabs.Children.Add(t);
        }
        boxes.Children.Add(tabs);
        Search("Search settings");
        Box(null);
        if (part == "Controls") { Controls(); return; }
        using (var r = new StreamReader(Resource("menu.tsv"), Encoding.UTF8))
            for (var l = r.ReadLine(); l != null; l = r.ReadLine())
            {
                var f = l.Split('\t');
                if (f.Length < 5 || f[0] != part) continue;
                var key = f[1];
                if (key == "resolution" || key == "frame_rate" || key == "upscaler" || key == "upscaler_mode" || key == "frame_generation" || key == "frame_generator" || key.StartsWith("motion_blur")) continue;
                var values = new[] { "default|Default" }.Concat(f[4].Split('|').Select(v => v + "|" + char.ToUpperInvariant(v[0]) + v.Substring(1))).ToArray();
                // (The .cmd passes the sharpening itself: the launcher's own pick goes before it.)
                if (key == "upscaler_sharpening")
                    Choices(f[2], f[3], Effective("sharpening", "LARP_SHARPENING", key), v => own.Set("sharpening", v), values.Skip(1).ToArray());
                else
                    Setting("settings.ini", true, key, f[2], f[3], "default", values);
            }
    }

    void Controls()
    {
        var ini = new Ini(At("controls.ini"), true);
        Action<string, string, string, string[]> row = (key, name, unset, values) => Choices(name, null, ini.Get(key) ?? unset, v => ini.Set(key, v), values);
        row("enabled", "Mouse and keyboard", "0", new[] { "1|On", "0|Off" });
        row("sensitivity", "Mouse sensitivity", "1", new[] { "0.25|0.25", "0.5|0.5", "0.75|0.75", "1|1", "1.25|1.25", "1.5|1.5", "2|2", "3|3" });
        row("invert_y", "Invert mouse up and down", "0", new[] { "0|Off", "1|On" });
        row("wheel_invert", "Invert mouse wheel", "0", new[] { "0|Off", "1|On" });
        row("vehicle_auto_center", "Camera re-centres in vehicles", "1", new[] { "1|On", "auto|Auto", "0|Off" });
        box.Children.Add(new TextBlock { Text = "The keys have a page of their own: Keybinds.", FontSize = 12, Foreground = Brush("Muted"), Margin = new Thickness(0, 10, 0, 0) });
    }

    // ---- the console

    TextBox console;
    readonly StringBuilder said = new StringBuilder();

    /// What the shortcut's window would show: the settings the game started with.
    void ConsolePage()
    {
        console = new TextBox
        {
            IsReadOnly = true, Height = Math.Max(300, Window.Height - 145), Margin = new Thickness(0, 16, 0, 0), Padding = new Thickness(10),
            FontFamily = new FontFamily("Consolas"), FontSize = 12.5, Background = Brush("Panel"), BorderThickness = new Thickness(0),
            Foreground = new SolidColorBrush(Color.FromRgb(0xE2, 0xF9, 0xC9)), TextWrapping = TextWrapping.Wrap, VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            Text = said.Length == 0 ? "Press Play: the settings it starts with show here." : said.ToString(),
        };
        boxes.Children.Add(console);
    }

    void Printed(object sender, DataReceivedEventArgs e)
    {
        // (The .cmd ends with a pause, which has nothing to wait for here.)
        if (e.Data == null || e.Data.StartsWith("Press any key")) return;
        Window.Dispatcher.BeginInvoke(new Action(() =>
        {
            said.AppendLine(e.Data);
            if (console != null) { console.Text = said.ToString(); console.ScrollToEnd(); }
        }));
    }

    void Locations()
    {
        Box(null);
        Place("Game directory", Game ?? "Not chosen yet", ChangeGame, Game);
        Place("Saves", Data, () => Move("data_dir", "data", "Heatwave saves", d => Directory.GetDirectories(d).Any(t => File.Exists(Path.Combine(t, "settings.ini")))), Data);
        Place("Shader cache", Cache, () => Move("cache_dir", "cache", "Heatwave cache", d => Directory.Exists(Path.Combine(d, "pipelines"))), Cache);
        Place("Logs", Logs, () => Move("log_dir", "logs", "Heatwave logs", null), Logs);
        boxes.Children.Add(new TextBlock { Text = "Changing the saves or cache folder copies the files there. The old folder stays.", FontSize = 12, Foreground = Brush("Muted"), Margin = new Thickness(0, 10, 0, 0), TextWrapping = TextWrapping.Wrap });
    }

    void Place(string name, string path, Action change, string open)
    {
        var shown = new Border { CornerRadius = new CornerRadius(2), Background = Brush("Field"), BorderBrush = Brush("Line"), BorderThickness = new Thickness(1), Height = 36, Padding = new Thickness(11, 0, 11, 0),
            Child = new TextBlock { Text = path, ToolTip = path, VerticalAlignment = VerticalAlignment.Center, TextTrimming = TextTrimming.CharacterEllipsis } };
        var pick = new Button { Content = "Change", Style = Style("Btn"), Margin = new Thickness(8, 0, 0, 0), IsEnabled = !running && !copying };
        pick.Click += delegate { Try(change); };
        var show = new Button { Content = "Open", Style = Style("Btn"), Margin = new Thickness(8, 0, 0, 0), IsEnabled = open != null && Directory.Exists(open) };
        show.Click += delegate { Try(() => Open(open)); };
        var line = new DockPanel { Margin = new Thickness(0, 7, 0, 0) };
        DockPanel.SetDock(show, Dock.Right);
        DockPanel.SetDock(pick, Dock.Right);
        line.Children.Add(show);
        line.Children.Add(pick);
        line.Children.Add(shown);
        var all = new StackPanel();
        all.Children.Add(new TextBlock { Text = name, FontWeight = FontWeights.SemiBold });
        all.Children.Add(line);
        box.Children.Add(new Border { BorderBrush = Brush("Line"), BorderThickness = new Thickness(0, box.Children.Count == 0 ? 0 : 1, 0, 0), Padding = new Thickness(0, 12, 0, 12), Child = all });
    }

    void Try(Action act)
    {
        try { act(); }
        catch (Exception e) { Say("That did not work", e.Message); }
    }

    static void Open(string folder)
    {
        Directory.CreateDirectory(folder);
        Process.Start("explorer.exe", "\"" + folder + "\"");
    }

    string Pick(string title, string start) { return FolderPicker.Pick(new WindowInteropHelper(Window).Handle, title, start); }

    void ChangeGame()
    {
        var folder = Pick("The folder with " + Program, Game);
        if (folder == null) return;
        if (!File.Exists(Path.Combine(folder, Program))) { Say("That is not the game's folder", "There is no " + Program + " in it."); return; }
        Files.Write(At("game-dir.txt"), folder + "\r\n", new UTF8Encoding(true));
        Show(tab);
        Idle();
    }

    /// Another place for a folder: with its files copied there (known), or as it is if it holds such files already.
    void Move(string key, string name, string made, Func<string, bool> known)
    {
        var from = Folder(key, name);
        var to = Pick("Where to keep it", from);
        if (to == null || Files.Clean(to) == Files.Clean(from)) return;
        bool there = known != null && known(to);
        // (In a folder with other things in it, one of its own.)
        if (!there && Directory.EnumerateFileSystemEntries(to).Any()) to = Path.Combine(to, made);
        there = there || known != null && Directory.Exists(to) && known(to);
        if (Files.Within(to, from) || Files.Within(from, to)) { Say("Choose another folder", "One cannot lie in the other."); return; }
        if (Game != null && Files.Within(to, Game)) { Say("Choose another folder", "The game's own folder stays as it is."); return; }
        if (known == null || there || !Directory.Exists(from))
        {
            Directory.CreateDirectory(to);
            own.Set(key, to);
            Show(tab);
            Say(there ? "The files already there are used" : "Changed", to);
            return;
        }
        Copy(from, to, () => own.Set(key, to), to);
    }

    void Copy(string from, string to, Action then, string said)
    {
        copying = true;
        stop = false;
        Show(tab);
        play.Content = "Stop";
        play.Tag = "busy";
        play.IsEnabled = true;
        var clock = Stopwatch.StartNew();
        Action<long, long> tell = (done, all) =>
        {
            if (clock.ElapsedMilliseconds < 200) return;
            clock.Restart();
            Window.Dispatcher.BeginInvoke(new Action(() => { if (!copying) return; Say(all < 0 ? "Counting files" : "Copying " + 100 * done / Math.Max(1, all) + "%", Files.Size(done) + (all < 0 ? "" : " of " + Files.Size(all))); Progress(all < 0 ? 0 : done / (double)Math.Max(1, all), "Mint"); }));
        };
        Say("Copying", to);
        ThreadPool.QueueUserWorkItem(delegate
        {
            string head = "Done", rest = said;
            try { if (Files.Copy(from, to, tell, () => stop)) then(); else { head = "Stopped"; rest = "Nothing was changed."; } }
            catch (Exception e) { head = "Not copied, nothing was changed"; rest = e.Message; }
            Window.Dispatcher.BeginInvoke(new Action(() => { copying = false; Show(tab); Idle(); Say(head, rest); }));
        });
    }

    // ---- the game

    void Idle()
    {
        var missing = Missing();
        bool first = missing == null && !Listed;
        play.Content = "Play";
        play.IsEnabled = missing == null;
        play.Tag = missing == null ? null : "off";
        Progress(0, missing == null ? "Green" : "Second");
        if (first) { Say("Ready for the first start", "It compiles the most used shaders first, so it takes longer than later ones. The rest follow while you play: the first minutes can stutter. Compile shaders makes all of them before."); return; }
        Say(missing ?? "Ready", missing != null || Compiled() ? "" : "For fewer stutters, press Compile shaders once before you play.");
    }

    /// warm: only compile the shaders, and leave.
    void Start(bool warm)
    {
        if (copying) { stop = true; return; }
        if (running) return;
        var missing = Missing();
        if (missing != null) { Say(missing, ""); return; }
        var file = Version[0];
        Try(() =>
        {
            if (warm) own.Set("compiling", file);
            // The .cmd ends with a pause: with nothing to read it goes on by itself.
            started = Process.Start(new ProcessStartInfo("cmd.exe", "/d /c \"\"" + At(file) + "\"" + (warm ? " -Warm" : Compiled() ? "" : " -Quick") + "\"")
            {
                WorkingDirectory = home, UseShellExecute = false, CreateNoWindow = true, RedirectStandardInput = true,
                RedirectStandardOutput = true, RedirectStandardError = true,
            });
            said.Clear();
            started.OutputDataReceived += Printed;
            started.ErrorDataReceived += Printed;
            started.BeginOutputReadLine();
            started.BeginErrorReadLine();
            started.StandardInput.Close();
            startedAt = DateTime.UtcNow;
            seen = false;
            warming = warm;
            Running(true);
            Progress(warm ? 0 : 0.18, "Blue");
            play.Content = warm ? "Compiling" : "Starting";
            if (warm) Say("Compiling shaders", "The game stays closed. This takes a few minutes.");
            else Say("Starting", "");
        });
    }

    /// Whether a program of this package runs the game, started here or not.
    bool GameRuns()
    {
        bool found = false;
        foreach (var p in Process.GetProcesses())
            using (p)
            {
                if (found || !p.ProcessName.StartsWith("larp", StringComparison.OrdinalIgnoreCase)) continue;
                try { found = Files.Within(p.MainModule.FileName, At("bin")); } catch (Exception) { }
            }
        return found;
    }

    void Look()
    {
        if (copying) return;
        bool game = GameRuns();
        if (started != null && !started.HasExited)
        {
            if (warming) { if (game) Warmth(); return; }
            if (game && !seen) { seen = true; play.Content = "Playing"; Progress(1, "Green"); Say("The game is running", ""); Window.WindowState = WindowState.Minimized; }
            return;
        }
        if (started != null)
        {
            int code = started.ExitCode;
            bool early = code != 0 && DateTime.UtcNow - startedAt < TimeSpan.FromMinutes(1);
            started.Dispose();
            started = null;
            Running(false);
            if (warming)
            {
                warming = false;
                if (Compiled()) { Idle(); Say("The shaders are ready", "Press Play."); }
                else Say("Compiling was stopped", "What it had compiled is kept. The log is " + WarmLog + ".");
                return;
            }
            // (It stays where it is, minimized: what the player goes to next is theirs. A start that failed only
            // blinks in the taskbar.)
            if (early) { Say("The game stopped right after its start", "The newest log in the Logs folder says why (code " + code + ")."); Blink(); }
        }
        else if (game != running)
        {
            Running(game);
            if (game) Say("The game is running", "");
        }
    }

    static readonly Regex Made = new Regex(@"pipelines: (\d+) made, (\d+) waiting", RegexOptions.CultureInvariant);

    static IEnumerable<string> Lines(string file)
    {
        if (!File.Exists(file)) yield break;
        using (var r = new StreamReader(new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete)))
            for (var l = r.ReadLine(); l != null; l = r.ReadLine()) yield return l;
    }

    [System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)]
    struct Flash { public uint Size; public IntPtr Window; public uint Flags, Count, Every; }

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    static extern bool FlashWindowEx(ref Flash how);

    /// The taskbar button, three times.
    void Blink()
    {
        var how = new Flash { Window = new WindowInteropHelper(Window).Handle, Flags = 2, Count = 3 };
        how.Size = (uint)System.Runtime.InteropServices.Marshal.SizeOf(how);
        FlashWindowEx(ref how);
    }

    /// How far the warm-up is, from the line the game writes every half minute (into .err while it runs).
    void Warmth()
    {
        try
        {
            var m = Lines(Path.Combine(Logs, WarmLog + ".err")).Select(l => Made.Match(l)).LastOrDefault(x => x.Success);
            if (m == null) return;
            double made = double.Parse(m.Groups[1].Value), left = double.Parse(m.Groups[2].Value);
            Progress(made / Math.Max(1, made + left), "Blue");
            Say("Compiling shaders", string.Format(CultureInfo.InvariantCulture, "{0:N0} of {1:N0} ready", made, made + left));
        }
        catch (IOException) { }
    }

    /// Whether the last warm-up came to its end: the game says so before it leaves.
    bool Warmed()
    {
        try { return Lines(Path.Combine(Logs, WarmLog)).Any(l => l.Contains("pipelines: preload done, leaving")); }
        catch (IOException) { return false; }
    }

    /// The time stamp of the program the profile picked runs, or null. A new build has a new one.
    string Stamp()
    {
        try
        {
            var name = Regex.Match(File.ReadAllText(At(Version[0])), @"LARP_EXE=([^;""\s]+)");
            var program = new FileInfo(Path.Combine(At("bin"), name.Success ? name.Groups[1].Value : "larp.exe"));
            return program.Exists ? program.LastWriteTimeUtc.Ticks.ToString(CultureInfo.InvariantCulture) : null;
        }
        catch (IOException) { return null; }
    }

    /// Whether a run's log says that every listed shader was made: after the game got its input, none is waited for.
    static bool AllMade(IEnumerable<string> log)
    {
        return log.SkipWhile(l => !l.Contains("the title gets its input")).Any(l => l.Contains("without a host pipeline (0 being made)"));
    }

    /// Whether the shaders of the profile picked were compiled to the end for the program it runs now.
    bool Compiled()
    {
        var stamp = Stamp();
        if (stamp == null) return false;
        if (own.Get("compiled_" + Version[0]) == stamp) return true;
        // (A run of the game in which the last one was made counts too.)
        var ran = new FileInfo(Path.Combine(Logs, Version[3]));
        try
        {
            if (ran.Exists && ran.LastWriteTimeUtc.Ticks > long.Parse(stamp, CultureInfo.InvariantCulture) && AllMade(Lines(ran.FullName)))
            {
                own.Set("compiled_" + Version[0], stamp);
                return true;
            }
        }
        catch (IOException) { }
        // (Compiled while the launcher was closed: the game's own log says whether it came to its end.)
        var log = new FileInfo(Path.Combine(Logs, WarmLog));
        if (own.Get("compiling") != Version[0] || !log.Exists || log.LastWriteTimeUtc.Ticks.CompareTo(long.Parse(stamp, CultureInfo.InvariantCulture)) < 0 || !Warmed()) return false;
        own.Set("compiled_" + Version[0], stamp);
        return true;
    }

    void Running(bool now)
    {
        running = now;
        // (Nothing to compile beside a game that runs: the button goes.)
        Find<Button>("Warm").Visibility = now ? Visibility.Collapsed : Visibility.Visible;
        Find<Button>("StopBtn").Visibility = now ? Visibility.Visible : Visibility.Collapsed;
        Show(tab);
        Idle();
        if (now)
        {
            play.Content = "Playing"; play.Tag = "busy"; play.IsEnabled = false; Progress(1, "Green");
            // Park Windows' startup blue spinner cursor cleanly at the bottom-right corner once the game is in front.
            Mouse.OverrideCursor = null;
            var parkTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(2) };
            int tries = 0;
            parkTimer.Tick += delegate
            {
                tries++;
                if (!running || tries > 15) { parkTimer.Stop(); return; }
                if (IsGameForeground()) { ParkCursorOffscreen(); parkTimer.Stop(); }
            };
            parkTimer.Start();
        }
    }

    public void Picture(string file, string name)
    {
        Go(name);
        if (name == "Ask") AskMemory();
        Find<Grid>("Home").BeginAnimation(UIElement.OpacityProperty, null);
        Find<ScrollViewer>("Sheet").BeginAnimation(UIElement.OpacityProperty, null);
        Idle();
        var root = (FrameworkElement)Window.Content;
        Window.Content = null;
        var ground = new Border { Background = Window.Background, Child = root, Width = Window.Width, Height = Window.Height };
        System.Windows.Documents.TextElement.SetFontFamily(ground, Window.FontFamily);
        System.Windows.Documents.TextElement.SetForeground(ground, Window.Foreground);
        System.Windows.Documents.TextElement.SetFontSize(ground, Window.FontSize);
        ground.Resources.MergedDictionaries.Add(Window.Resources);
        ground.Measure(new Size(Window.Width, Window.Height));
        ground.Arrange(new Rect(0, 0, Window.Width, Window.Height));
        ground.UpdateLayout();
        var to = new RenderTargetBitmap((int)Window.Width * 2, (int)Window.Height * 2, 192, 192, PixelFormats.Pbgra32);
        to.Render(ground);
        var png = new PngBitmapEncoder();
        png.Frames.Add(BitmapFrame.Create(to));
        using (var f = File.Create(file)) png.Save(f);
    }
}

}
