// Live, persisted UI window theming for Heatwave launcher (backdrop, transparency, surface color, accent color).
// Compiled with Windows' .NET Framework 4 csc.exe (C# 5 compatible).
using System;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;

namespace Heatwave
{
    sealed partial class Launcher
    {
        [DllImport("user32.dll", EntryPoint = "SendMessageW")]
        static extern IntPtr SendMessageWinIcon(IntPtr hWnd, int msg, IntPtr wParam, IntPtr lParam);
        [DllImport("user32.dll", EntryPoint = "SetClassLongPtrW")]
        static extern IntPtr SetClassLongPtrWinIcon(IntPtr hWnd, int nIndex, IntPtr dwNewLong);
        [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
        static extern int SetCurrentProcessExplicitAppUserModelID(string AppID);
        string UiBackdrop { get { return (own.Get("ui_backdrop") ?? "acrylic").Trim().ToLowerInvariant(); } }
#if ALPHA
        string UiSurfaceHex { get { return (own.Get("ui_surface_color") ?? "#0D151E").Trim(); } }
        string UiAccentHex { get { return (own.Get("ui_accent_color") ?? "#22D3EE").Trim(); } }
#else
        string UiSurfaceHex { get { return (own.Get("ui_surface_color") ?? "#14171F").Trim(); } }
        string UiAccentHex { get { return (own.Get("ui_accent_color") ?? "#FF7A59").Trim(); } }
#endif
        string UiBorderStrength { get { return (own.Get("ui_border_strength") ?? "balanced").Trim().ToLowerInvariant(); } }
        string UiRailTint { get { return (own.Get("ui_rail_tint") ?? "balanced").Trim().ToLowerInvariant(); } }
        string UiFontScale { get { return (own.Get("ui_font_scale") ?? "100").Trim(); } }

        int UiOpacityPct
        {
            get
            {
                int v;
                if (int.TryParse(own.Get("ui_opacity"), out v))
                    return Math.Max(15, Math.Min(98, v));
                return 38;
            }
        }

        void ApplyLauncherTheme()
        {
            try
            {
                Color surface = ParseHexColor(UiSurfaceHex, Color.FromRgb(18, 16, 26));
                Color accent = ParseHexColor(UiAccentHex, Color.FromRgb(15, 101, 242));
                string backdrop = UiBackdrop;
                int op = UiOpacityPct;
                byte alpha = backdrop == "solid" ? (byte)255 : (byte)Math.Max(28, Math.Min(248, (int)Math.Round(op * 2.55)));
                byte panelA = backdrop == "solid" ? (byte)255 : (byte)Math.Max(22, Math.Min(220, (int)(alpha * 0.72)));
                byte fieldA = backdrop == "solid" ? (byte)255 : (byte)Math.Max(34, Math.Min(230, (int)(alpha * 0.90)));

                Window.Resources["Bg"] = new SolidColorBrush(Color.FromArgb(alpha, surface.R, surface.G, surface.B));
                Window.Resources["RootBg"] = backdrop == "acrylic"
                    ? Brushes.Transparent
                    : (backdrop == "solid"
                        ? new SolidColorBrush(surface)
                        : new SolidColorBrush(Color.FromArgb(alpha, surface.R, surface.G, surface.B)));
                Window.Resources["Warm"] = new SolidColorBrush(Color.FromArgb(alpha, surface.R, surface.G, surface.B));
                Window.Resources["Panel"] = new SolidColorBrush(Color.FromArgb(panelA, (byte)Math.Min(255, surface.R + 12), (byte)Math.Min(255, surface.G + 12), (byte)Math.Min(255, surface.B + 14)));
                Window.Resources["Field"] = new SolidColorBrush(Color.FromArgb(fieldA, (byte)Math.Min(255, surface.R + 18), (byte)Math.Min(255, surface.G + 18), (byte)Math.Min(255, surface.B + 22)));
                Window.Resources["Accent"] = new SolidColorBrush(accent);
                Window.Resources["Blue"] = new SolidColorBrush(accent);
                byte lineA = UiBorderStrength == "subtle" ? (byte)24 : (UiBorderStrength == "bright" ? (byte)78 : (byte)46);
                Window.Resources["Line"] = new SolidColorBrush(Color.FromArgb(backdrop == "solid" ? (byte)255 : lineA, 255, 255, 255));

                var rail = Find<Border>("Rail");
                if (rail != null)
                {
                    byte railA = UiRailTint == "light" ? (byte)22 : (UiRailTint == "dark" ? (byte)96 : (byte)46);
                    rail.Background = new SolidColorBrush(Color.FromArgb(backdrop == "solid" ? (byte)255 : railA, 8, 9, 14));
                    rail.BorderBrush = new SolidColorBrush(Color.FromArgb(lineA, 255, 255, 255));
                }

                int fPct;
                if (int.TryParse(UiFontScale, out fPct) && fPct >= 85 && fPct <= 125)
                    Window.FontSize = Math.Round(14.0 * (fPct / 100.0), 1);

                var helper = new WindowInteropHelper(Window);
                IntPtr hwnd = helper.Handle;
                if (hwnd != IntPtr.Zero)
                {
                    var src = HwndSource.FromHwnd(hwnd);
                    if (src != null && src.CompositionTarget != null)
                        src.CompositionTarget.BackgroundColor = backdrop == "solid" ? surface : Colors.Transparent;

                    if (backdrop == "solid")
                    {
                        int none = 1; // DWMSBT_NONE
                        DwmSetWindowAttribute(hwnd, 38, ref none, sizeof(int));
                        var acc = new AccentPolicy { AccentState = 0 };
                        int sz = Marshal.SizeOf(acc);
                        IntPtr p = Marshal.AllocHGlobal(sz);
                        try
                        {
                            Marshal.StructureToPtr(acc, p, false);
                            var data = new WindowCompositionAttributeData { Attribute = 19, Data = p, SizeOfData = sz };
                            SetWindowCompositionAttribute(hwnd, ref data);
                        }
                        finally { Marshal.FreeHGlobal(p); }
                    }
                    else if (backdrop == "mica")
                    {
                        var acc = new AccentPolicy { AccentState = 0 };
                        int sz = Marshal.SizeOf(acc);
                        IntPtr p = Marshal.AllocHGlobal(sz);
                        try
                        {
                            Marshal.StructureToPtr(acc, p, false);
                            var data = new WindowCompositionAttributeData { Attribute = 19, Data = p, SizeOfData = sz };
                            SetWindowCompositionAttribute(hwnd, ref data);
                        }
                        finally { Marshal.FreeHGlobal(p); }
                        int mica = 2; // DWMSBT_MAINWINDOW (Mica)
                        DwmSetWindowAttribute(hwnd, 38, ref mica, sizeof(int));
                    }
                    else
                    {
                        int none = 1; // DWMSBT_NONE so it does not conflict with ACCENT_ENABLE_ACRYLICBLURBEHIND
                        DwmSetWindowAttribute(hwnd, 38, ref none, sizeof(int));
                        EnableAcrylicBlur(Window, surface, alpha, false);
                    }
                }
            }
            catch { }
        }

        void ApplyThemePreset(string surfaceHex, string accentHex, string backdrop, string opacity, string border, string rail)
        {
            own.Set("ui_surface_color", surfaceHex);
            own.Set("ui_accent_color", accentHex);
            own.Set("ui_backdrop", backdrop);
            own.Set("ui_opacity", opacity);
            own.Set("ui_border_strength", border);
            own.Set("ui_rail_tint", rail);
            ApplyLauncherTheme();
            Show("Appearance");
        }

        void RenderWindowThemingSection()
        {
            Box("UI Window Theming");

            // One-click theme presets matched directly to the Heatwave SVG icon
            var presetPanel = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            var pIcon = SmallBtn("Icon Default", delegate { ApplyThemePreset("#14171F", "#FF7A59", "acrylic", "38", "balanced", "balanced"); });
            var pTurq = SmallBtn("Turquoise", delegate { ApplyThemePreset("#121820", "#3FE6CA", "acrylic", "36", "balanced", "balanced"); });
            var pViolet = SmallBtn("Violet", delegate { ApplyThemePreset("#161221", "#B93DFF", "acrylic", "38", "balanced", "balanced"); });
            var pSunset = SmallBtn("Sunset", delegate { ApplyThemePreset("#1A111B", "#FF5FA2", "acrylic", "36", "bright", "light"); });
            var pBlue = SmallBtn("Midnight", delegate { ApplyThemePreset("#0F1722", "#0F65F2", "acrylic", "42", "balanced", "dark"); });
            pTurq.Margin = new Thickness(6, 0, 0, 0);
            pViolet.Margin = new Thickness(6, 0, 0, 0);
            pSunset.Margin = new Thickness(6, 0, 0, 0);
            pBlue.Margin = new Thickness(6, 0, 0, 0);
            presetPanel.Children.Add(pIcon);
            presetPanel.Children.Add(pTurq);
            presetPanel.Children.Add(pViolet);
            presetPanel.Children.Add(pSunset);
            presetPanel.Children.Add(pBlue);
            Row("Theme presets", "Palettes matched directly to the Heatwave icon (Coral, Turquoise, Violet, Sunset).", presetPanel);

            Choices("Window backdrop", "Choose frosted Acrylic blur, subtle Mica, translucent glass, or solid.",
                UiBackdrop,
                v => { own.Set("ui_backdrop", v); ApplyLauncherTheme(); },
                "acrylic|Acrylic blur", "mica|Mica", "glass|Transparent glass", "solid|Solid");

            Choices("Window transparency (opacity)", "Controls how see-through the launcher window is.",
                UiOpacityPct.ToString(),
                v => { own.Set("ui_opacity", v); ApplyLauncherTheme(); },
                "20|20% (ultra glassy)", "38|38% (frosted)", "55|55% (balanced)", "72|72%", "95|95% (solid)");

            Choices("Glass border strength", "Controls the crispness of frosted dividers and sidebar rim.",
                UiBorderStrength,
                v => { own.Set("ui_border_strength", v); ApplyLauncherTheme(); },
                "subtle|Subtle", "balanced|Balanced", "bright|Bright rim");

            Choices("Sidebar tint", "Adjust how dark the left navigation rail feels over the glass.",
                UiRailTint,
                v => { own.Set("ui_rail_tint", v); ApplyLauncherTheme(); },
                "light|Light glass", "balanced|Balanced", "dark|Deep contrast");

            Choices("Launcher text size", "Scales UI text across tabs and settings.",
                UiFontScale,
                v => { own.Set("ui_font_scale", v); ApplyLauncherTheme(); },
                "93|Compact (93%)", "100|Default (100%)", "107|Comfortable (107%)");

            // Surface color swatches + custom hex (led by Heatwave Icon dark squircle)
            var surfPanel = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            foreach (string hx in new[] { "#14171F", "#121820", "#161221", "#1A111B", "#0F1722", "#0E0E12" })
            {
                string cap = hx;
                var b = new Button
                {
                    Width = 22, Height = 22, Margin = new Thickness(0, 0, 6, 0),
                    Background = new SolidColorBrush(ParseHexColor(cap, Color.FromRgb(18, 16, 26))),
                    BorderBrush = UiSurfaceHex.Equals(cap, StringComparison.OrdinalIgnoreCase) ? Brushes.White : new SolidColorBrush(Color.FromArgb(120, 255, 255, 255)),
                    BorderThickness = new Thickness(UiSurfaceHex.Equals(cap, StringComparison.OrdinalIgnoreCase) ? 2 : 1),
                    ToolTip = cap, Cursor = System.Windows.Input.Cursors.Hand
                };
                b.Click += delegate { own.Set("ui_surface_color", cap); ApplyLauncherTheme(); Show("Appearance"); };
                surfPanel.Children.Add(b);
            }
            var surfBox = new TextBox { Width = 78, Height = 26, Text = UiSurfaceHex, Background = new SolidColorBrush(Color.FromRgb(38, 38, 46)), Foreground = Brushes.White, BorderBrush = new SolidColorBrush(Color.FromRgb(80, 80, 92)), VerticalContentAlignment = VerticalAlignment.Center, Padding = new Thickness(6, 0, 6, 0), Margin = new Thickness(4, 0, 6, 0) };
            surfPanel.Children.Add(surfBox);
            surfPanel.Children.Add(SmallBtn("Apply", delegate
            {
                string c = surfBox.Text.Trim();
                if (!c.StartsWith("#")) c = "#" + c;
                own.Set("ui_surface_color", c);
                ApplyLauncherTheme();
                Show("Appearance");
            }));
            Row("Window surface color", "Tint the frosted background with any preset or #RRGGBB hex.", surfPanel);

            // Accent color swatches + custom hex (led by Heatwave Icon palette)
            var accPanel = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            foreach (string hx in new[] { "#FF7A59", "#3FE6CA", "#B93DFF", "#FF5FA2", "#FFD44D", "#0F65F2", "#2EA043" })
            {
                string cap = hx;
                var b = new Button
                {
                    Width = 22, Height = 22, Margin = new Thickness(0, 0, 6, 0),
                    Background = new SolidColorBrush(ParseHexColor(cap, Colors.DodgerBlue)),
                    BorderBrush = UiAccentHex.Equals(cap, StringComparison.OrdinalIgnoreCase) ? Brushes.White : new SolidColorBrush(Color.FromArgb(120, 255, 255, 255)),
                    BorderThickness = new Thickness(UiAccentHex.Equals(cap, StringComparison.OrdinalIgnoreCase) ? 2 : 1),
                    ToolTip = cap, Cursor = System.Windows.Input.Cursors.Hand
                };
                b.Click += delegate { own.Set("ui_accent_color", cap); ApplyLauncherTheme(); Show("Appearance"); };
                accPanel.Children.Add(b);
            }
            var accBox = new TextBox { Width = 78, Height = 26, Text = UiAccentHex, Background = new SolidColorBrush(Color.FromRgb(38, 38, 46)), Foreground = Brushes.White, BorderBrush = new SolidColorBrush(Color.FromRgb(80, 80, 92)), VerticalContentAlignment = VerticalAlignment.Center, Padding = new Thickness(6, 0, 6, 0), Margin = new Thickness(4, 0, 6, 0) };
            accPanel.Children.Add(accBox);
            accPanel.Children.Add(SmallBtn("Apply", delegate
            {
                string c = accBox.Text.Trim();
                if (!c.StartsWith("#")) c = "#" + c;
                own.Set("ui_accent_color", c);
                ApplyLauncherTheme();
                Show("Appearance");
            }));
            Row("Launcher accent color", "Custom accent for active tabs, toggles, and highlights.", accPanel);
        }
    }
}
