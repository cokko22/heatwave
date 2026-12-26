using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;

namespace Heatwave {

/// The Keybinds page: the keys and mouse buttons of controls.ini, which the game reads at its start and its
/// F10 menu writes too. The actions and both layouts are in keys.tsv (from the game side's `CONTROLS` and
/// `CLASSIC_PRESET`, crates/larp-hle/src/modules/gameinput/mouse.rs).
sealed partial class Launcher
{
    sealed class Bind
    {
        public string Group, Key, Name, About, Modern, Classic;
        /// The key's name in the file and its older ones, in the order the game looks for them.
        public string[] Names;
    }

    static List<Bind> binds;
    static List<Bind> Binds()
    {
        if (binds != null) return binds;
        binds = new List<Bind>();
        using (var r = new StreamReader(Resource("keys.tsv"), Encoding.UTF8))
            for (var l = r.ReadLine(); l != null; l = r.ReadLine())
            {
                var f = l.Split('\t');
                if (f.Length < 7) continue;
                binds.Add(new Bind { Group = f[0], Key = f[1], Names = new[] { f[1] }.Concat(f[2].Split(',').Where(a => a.Length > 0)).ToArray(), Name = f[3], About = f[4], Modern = f[5], Classic = f[6] });
            }
        return binds;
    }

    // ---- keys by the names the game knows

    static readonly string[] KeyNames =
    {
        "01 Mouse1", "02 Mouse2", "04 Mouse3", "05 Mouse4", "06 Mouse5", "20 Space", "10 Shift", "11 Ctrl", "12 Alt", "09 Tab", "0D Enter", "1B Esc", "08 Backspace",
        "26 Up", "28 Down", "25 Left", "27 Right", "14 CapsLock", "2D Insert", "2E Delete", "24 Home", "23 End", "21 PageUp", "22 PageDown",
        "6A NumMultiply", "6B NumAdd", "6D NumSubtract", "6E NumDecimal", "6F NumDivide", "BD Minus", "BB Equals", "BC Comma", "BE Period", "BF Slash", "BA Semicolon",
        "DB LBracket", "DD RBracket", "DC Backslash", "C0 Grave", "DE Quote",
    };

    static string KeyName(int vk)
    {
        if (vk == 0xA0 || vk == 0xA1) vk = 0x10;
        if (vk == 0xA2 || vk == 0xA3) vk = 0x11;
        if (vk == 0xA4 || vk == 0xA5) vk = 0x12;
        if (vk >= '0' && vk <= '9' || vk >= 'A' && vk <= 'Z') return ((char)vk).ToString();
        if (vk >= 0x70 && vk <= 0x7B) return "F" + (vk - 0x6F);
        if (vk >= 0x60 && vk <= 0x69) return "Num" + (vk - 0x60);
        var known = KeyNames.FirstOrDefault(n => Convert.ToInt32(n.Substring(0, 2), 16) == vk);
        return known != null ? known.Substring(3) : "0x" + vk.ToString("X2");
    }

    /// As it reads on the page.
    static string Spoken(string value)
    {
        if (value == null || value.Equals("none", StringComparison.OrdinalIgnoreCase) || value.Equals("unbound", StringComparison.OrdinalIgnoreCase)) return "Not set";
        return string.Join(" or ", Each(value).Select(k =>
        {
            switch (k.ToLowerInvariant())
            {
                case "mouse1": return "Left mouse";
                case "mouse2": return "Right mouse";
                case "mouse3": return "Wheel click";
                case "mouse4": return "Mouse 4";
                case "mouse5": return "Mouse 5";
            }
            return k.Length > 1 && k == k.ToUpperInvariant() && !k.StartsWith("F") && !k.StartsWith("0X") ? k.Substring(0, 1) + k.Substring(1).ToLowerInvariant() : k;
        }).ToArray());
    }

    static IEnumerable<string> Each(string value)
    {
        return value.Split(',').Select(k => k.Trim()).Where(k => k.Length > 0 && !k.Equals("none", StringComparison.OrdinalIgnoreCase) && !k.Equals("unbound", StringComparison.OrdinalIgnoreCase));
    }

    // ---- the file

    Ini KeyFile { get { return new Ini(At("controls.ini"), true); } }

    static string Layout(Ini ini)
    {
        var said = (ini.Get("profile") ?? "").ToLowerInvariant();
        if (said == "default") said = "modern";
        bool any = Binds().Any(b => b.Names.Any(n => ini.Get(n) != null));
        if (said == "custom" || said == "classic") return said;
        return any ? "custom" : "modern";
    }

    static string Bound(Ini ini, string layout, Bind b)
    {
        // (In the order the game looks: its older names first, all but the last is one of those.)
        var kept = b.Names.Skip(1).Concat(b.Names.Take(1)).Select(n => ini.Get(n)).FirstOrDefault(v => v != null);
        return kept ?? (layout == "classic" ? b.Classic : b.Modern);
    }

    static void Bring(Ini ini, Bind b, string value)
    {
        foreach (var n in b.Names.Skip(1)) if (ini.Get(n) != null) ini.Set(n, null);
        ini.Set(b.Key, value);
    }

    static void SetLayout(Ini ini, string layout)
    {
        if (layout != "custom")
            foreach (var b in Binds())
            {
                foreach (var n in b.Names) if (ini.Get(n) != null) ini.Set(n, null);
                if (layout == "classic" && b.Classic != b.Modern) ini.Set(b.Key, b.Classic);
                else if (layout == "classic" && b.Classic != "none") ini.Set(b.Key, b.Classic);
            }
        ini.Set("profile", layout);
    }

    /// One action's keys changed: the layout is the player's own from then on.
    static void Rebind(Ini ini, Bind b, string value)
    {
        var layout = Layout(ini);
        if (layout == "classic")
            foreach (var o in Binds()) if (o.Names.All(n => ini.Get(n) == null) && o.Classic != o.Modern) ini.Set(o.Key, o.Classic);
        Bring(ini, b, value);
        ini.Set("profile", "custom");
    }

    /// The other actions of the same moment that one of `value`'s keys does too.
    static string[] Shared(Ini ini, string layout, Bind b, string value)
    {
        var mine = Each(value).Select(k => k.ToLowerInvariant()).ToArray();
        Func<string, string> moment = g => g == "Menus and phone" ? "On foot" : g;
        return Binds().Where(o => o != b && moment(o.Group) == moment(b.Group) && Each(Bound(ini, layout, o)).Any(k => mine.Contains(k.ToLowerInvariant()))).Select(o => o.Name).ToArray();
    }

    // ---- the page

    Bind asked;
    Button askedAt;

    void Keybinds()
    {
        asked = null;
        var ini = KeyFile;
        var layout = Layout(ini);
        Search("Search keys and actions");
        Box("Layout");
        Choices("Mouse and keyboard", "Off: the game is played with a controller", ini.Get("enabled") ?? "0", v => ini.Set("enabled", v), "1|On", "0|Off");
        Choices("Layout", "Choosing Modern or Classic puts all keys back to that layout", layout, v => { SetLayout(ini, v); Anew(); }, "modern|Modern (default)", "classic|Classic PC", "custom|My own");
        string group = null;
        foreach (var each in Binds())
        {
            var b = each;
            if (b.Group != group)
            {
                group = b.Group;
                Box(group);
                if (group == "At the wheel")
                    Choices("Own keys for driving", "Off: the keys of this part do nothing, and driving uses the keys for on foot", ini.Get("keyboard_driving") ?? "0", v => ini.Set("keyboard_driving", v), "1|On", "0|Off");
            }
            var value = Bound(ini, layout, b);
            var shared = Shared(ini, layout, b, value);
            var both = new StackPanel { Orientation = Orientation.Horizontal };
            var key = new Button { Content = Spoken(value), Style = Style("Btn"), MinWidth = 150, ToolTip = "Click, then press the new key or mouse button" };
            System.Windows.Automation.AutomationProperties.SetName(key, b.Name);
            key.Click += delegate { Ask(b, key); };
            var clear = new Button { Content = "\u00D7", Style = Style("Btn"), Width = 36, Padding = new Thickness(0), Margin = new Thickness(6, 0, 0, 0), ToolTip = "No key", IsEnabled = Each(value).Any() };
            clear.Click += delegate { Change(b, "none"); };
            both.Children.Add(key);
            both.Children.Add(clear);
            Row(b.Name, shared.Length > 0 ? "Same key as: " + string.Join(", ", shared) : b.About.Length > 0 ? b.About : null, both);
            hints[hints.Count - 1] += " " + Spoken(value);
        }
    }

    void Anew() { Window.Dispatcher.BeginInvoke(new Action(() => { if (tab == "Keybinds") { var sheet = Find<ScrollViewer>("Sheet"); var at = sheet.VerticalOffset; Show(tab); sheet.UpdateLayout(); sheet.ScrollToVerticalOffset(at); } })); }

    void Ask(Bind b, Button at)
    {
        if (askedAt != null && asked != null) askedAt.Content = Spoken(Bound(KeyFile, Layout(KeyFile), asked));
        asked = b;
        askedAt = at;
        at.Content = b.Key == "menu" ? "Press a key" : "Press a key (Esc: keep)";
    }

    void Change(Bind b, string value)
    {
        asked = null;
        if (GameRuns()) { Look(); return; }
        Try(() =>
        {
            var ini = KeyFile;
            Rebind(ini, b, value);
            var shared = Shared(ini, "custom", b, value);
            Anew();
            // (After the page is made anew, which takes the last word away.)
            if (shared.Length > 0) Window.Dispatcher.BeginInvoke(new Action(() => Say(Spoken(value) + " does two things now", "Also on: " + string.Join(", ", shared))));
        });
    }

    /// A key while one is asked for: whether it was taken.
    bool Pressed(int vk)
    {
        if (asked == null) return false;
        var b = asked;
        var name = KeyName(vk);
        if (name == "Esc" && b.Key != "menu") { asked = null; Anew(); return true; }
        // (The layer's own: its panel, its menu.)
        if (name == "F9" || name == "F10") { Say(name + " is taken", "It opens Heatwave's own " + (name == "F9" ? "panel" : "menu") + " in the game. Press another key."); return true; }
        Change(b, name);
        return true;
    }

    void ListenForKeys()
    {
        Window.PreviewKeyDown += (from, e) =>
        {
            if (asked == null || e.IsRepeat) return;
            Pressed(KeyInterop.VirtualKeyFromKey(e.Key == Key.System ? e.SystemKey : e.Key));
            e.Handled = true;
        };
        Window.PreviewMouseDown += (from, e) =>
        {
            if (asked == null) return;
            var button = e.ChangedButton;
            Pressed(button == MouseButton.Left ? 1 : button == MouseButton.Right ? 2 : button == MouseButton.Middle ? 4 : button == MouseButton.XButton1 ? 5 : 6);
            e.Handled = true;
        };
    }

    // ---- a search over the rows of a page

    TextBox search;
    string sought = "", soughtOn;
    readonly List<Border> rows = new List<Border>();
    readonly List<string> hints = new List<string>();

    /// A search field at the top of the page: the rows made after it are the ones it looks through.
    void Search(string about)
    {
        if (soughtOn != tab) { sought = ""; soughtOn = tab; }
        search = new TextBox
        {
            Text = sought, Height = 36, Margin = new Thickness(0, 16, 0, 0), Padding = new Thickness(10, 0, 10, 0), VerticalContentAlignment = VerticalAlignment.Center,
            Background = Brush("Field"), Foreground = Brushes.White, CaretBrush = Brushes.White, BorderBrush = Brush("Line"), BorderThickness = new Thickness(1),
        };
        System.Windows.Automation.AutomationProperties.SetName(search, about);
        var empty = new TextBlock { Text = about, Foreground = Brush("Muted"), IsHitTestVisible = false, Margin = new Thickness(14, 16, 0, 0), VerticalAlignment = VerticalAlignment.Center };
        var none = new TextBlock { Text = "Nothing found", Foreground = Brush("Muted"), Margin = new Thickness(0, 16, 0, 0), Visibility = Visibility.Collapsed };
        var both = new Grid();
        both.Children.Add(search);
        both.Children.Add(empty);
        boxes.Children.Add(both);
        boxes.Children.Add(none);
        Action look = delegate
        {
            var words = sought.ToLowerInvariant().Split(new[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
            empty.Visibility = sought.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
            for (int i = 0; i < rows.Count; i++)
            {
                var hint = hints[i].ToLowerInvariant();
                rows[i].Visibility = words.All(w => hint.Contains(w)) ? Visibility.Visible : Visibility.Collapsed;
            }
            // A part with none left goes with its head.
            bool any = false;
            foreach (var part in boxes.Children.OfType<Border>().Where(p => p.Child is StackPanel))
            {
                var its = ((StackPanel)part.Child).Children.OfType<Border>().Where(r => rows.Contains(r)).ToArray();
                if (its.Length == 0) continue;
                bool some = its.Any(r => r.Visibility == Visibility.Visible);
                part.Visibility = some ? Visibility.Visible : Visibility.Collapsed;
                any |= some;
            }
            none.Visibility = any ? Visibility.Collapsed : Visibility.Visible;
        };
        search.TextChanged += delegate { sought = search.Text; look(); };
        sift = look;
    }

    Action sift;
}

}
