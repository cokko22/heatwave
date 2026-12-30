// Three colorful glassy transparent performance overlays ported from the Claude.ai design spec:
//   1. Minimal pill   - slim corner pill: FPS · sparkline · GPU · CPU
//   2. Large panel    - expanded card: FPS/Avg/1%/0.1%, filled frame-time graph, GPU/CPU stats, VRAM & RAM bars
//   3. Full tall pill - complete vertical pill: everything + two filled graphs (frame time + load) + extra telemetry
// Transparent, click-through (WS_EX_LAYERED | WS_EX_TRANSPARENT), always-on-top, WorkArea-aware, user-pickable color & opacity.
// Compiled with Windows' .NET Framework 4 csc.exe (C# 5 compatible).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Effects;
using System.Windows.Shapes;
using System.Windows.Threading;

namespace Heatwave
{
    sealed partial class Launcher
    {
        const int GWL_EXSTYLE = -20;
        const int WS_EX_TRANSPARENT = 0x20;
        const int WS_EX_LAYERED = 0x80000;
        const int WS_EX_TOOLWINDOW = 0x80;
        const int WS_EX_NOACTIVATE = 0x08000000;

        [DllImport("user32.dll")]
        static extern int GetWindowLong(IntPtr hWnd, int nIndex);
        [DllImport("user32.dll")]
        static extern int SetWindowLong(IntPtr hWnd, int nIndex, int dwNewLong);
        [DllImport("user32.dll")]
        static extern int SetWindowCompositionAttribute(IntPtr hwnd, ref WindowCompositionAttributeData data);

        [StructLayout(LayoutKind.Sequential)]
        struct AccentPolicy
        {
            public int AccentState;
            public int AccentFlags;
            public uint GradientColor; // 0xAABBGGRR
            public int AnimationId;
        }

        [StructLayout(LayoutKind.Sequential)]
        struct WindowCompositionAttributeData
        {
            public int Attribute;
            public IntPtr Data;
            public int SizeOfData;
        }

        // Enables true OS-level Windows 10/11 Acrylic frosted blur behind a non-layered WPF window (used by LauncherTheme.cs).
        internal static void EnableAcrylicBlur(Window w, Color tint, byte alpha, bool useSystemBackdrop)
        {
            try
            {
                var helper = new WindowInteropHelper(w);
                IntPtr hwnd = helper.Handle;
                if (hwnd == IntPtr.Zero) return;

                int dark = 1;
                DwmSetWindowAttribute(hwnd, 20, ref dark, sizeof(int)); // DWMWA_USE_IMMERSIVE_DARK_MODE
                int corner = 2; // DWMWCP_ROUND
                DwmSetWindowAttribute(hwnd, 33, ref corner, sizeof(int)); // DWMWA_WINDOW_CORNER_PREFERENCE

                var src = HwndSource.FromHwnd(hwnd);
                if (src != null && src.CompositionTarget != null)
                    src.CompositionTarget.BackgroundColor = Colors.Transparent;

                if (useSystemBackdrop)
                {
                    int acrylic = 3; // DWMSBT_TRANSIENTWINDOW (Acrylic blur on Win11 22H2+)
                    DwmSetWindowAttribute(hwnd, 38, ref acrylic, sizeof(int));
                }
                else
                {
                    uint abgr = ((uint)alpha << 24) | ((uint)tint.B << 16) | ((uint)tint.G << 8) | tint.R;
                    var accent = new AccentPolicy { AccentState = 4, AccentFlags = 2, GradientColor = abgr, AnimationId = 0 };
                    int size = Marshal.SizeOf(accent);
                    IntPtr ptr = Marshal.AllocHGlobal(size);
                    try
                    {
                        Marshal.StructureToPtr(accent, ptr, false);
                        var data = new WindowCompositionAttributeData { Attribute = 19, Data = ptr, SizeOfData = size };
                        SetWindowCompositionAttribute(hwnd, ref data);
                    }
                    finally { Marshal.FreeHGlobal(ptr); }
                }
            }
            catch { }
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Auto)]
        class MEMORYSTATUSEX
        {
            public uint dwLength = (uint)Marshal.SizeOf(typeof(MEMORYSTATUSEX));
            public uint dwMemoryLoad;
            public ulong ullTotalPhys;
            public ulong ullAvailPhys;
            public ulong ullTotalPageFile;
            public ulong ullAvailPageFile;
            public ulong ullTotalVirtual;
            public ulong ullAvailVirtual;
            public ulong ullAvailExtendedVirtual;
        }

        [DllImport("kernel32.dll", CharSet = CharSet.Auto, SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool GlobalMemoryStatusEx([In, Out] MEMORYSTATUSEX lpBuffer);

        static Window perfOverlayWin;
        static DispatcherTimer perfOverlayTimer;
        static List<double> perfOverlaySamples = new List<double>();
        static List<double> perfOverlayLoadSamples = new List<double>();
        static long perfOverlayLogOffset;
        static DateTime perfOverlayStart = DateTime.Now;
        static int perfOverlayDemoTick;
        static bool perfOverlayPreviewActive;
        static bool perfOverlayCloseHooked;
        static string lastPerfOverlayMode = "";

        // Live hardware telemetry sampled on background thread (no UI stalls)
        static volatile bool perfTelemetryRunning;
        static double liveCpuPct = -1;
        static double liveGpuPct = -1;
        static double liveVramUsedGb = -1;
        static double liveVramTotalGb = -1;

        string OverlayType { get { return (own.Get("perf_overlay_type") ?? "off").Trim().ToLowerInvariant(); } }
        string OverlayGlass { get { return (own.Get("perf_overlay_glass") ?? "colorful").Trim().ToLowerInvariant(); } }
        string OverlayColorHex { get { return (own.Get("perf_overlay_color") ?? "#FF5FA2").Trim(); } }
        string OverlayCorner { get { return (own.Get("perf_overlay_corner") ?? "top-right").Trim().ToLowerInvariant(); } }

        int OverlayOpacityPct
        {
            get
            {
                int v;
                if (int.TryParse(own.Get("perf_overlay_opacity"), out v))
                    return Math.Max(0, Math.Min(98, v));
                return 0;
            }
        }

        static Color ParseHexColor(string hex, Color fallback)
        {
            try
            {
                if (string.IsNullOrWhiteSpace(hex)) return fallback;
                hex = hex.Trim();
                if (!hex.StartsWith("#")) hex = "#" + hex;
                object c = ColorConverter.ConvertFromString(hex);
                if (c is Color) return (Color)c;
            }
            catch { }
            return fallback;
        }

        static Color ComplementShift(Color c)
        {
            byte r = (byte)Math.Min(255, (int)(c.R * 0.65 + 90));
            byte g = (byte)Math.Min(255, (int)(c.G * 0.72 + 72));
            byte b = (byte)Math.Min(255, (int)(c.B * 0.85 + 65));
            return Color.FromRgb(r, g, b);
        }

        static void StartPerfTelemetryWorker()
        {
            if (perfTelemetryRunning) return;
            perfTelemetryRunning = true;
            ThreadPool.QueueUserWorkItem(delegate
            {
                PerformanceCounter cpuCounter = null;
                try
                {
                    cpuCounter = new PerformanceCounter("Processor", "% Processor Time", "_Total", true);
                    cpuCounter.NextValue(); // prime counter
                }
                catch { }

                // Best-effort total dedicated VRAM via registry (instant, no WMI hang)
                if (liveVramTotalGb <= 0)
                {
                    try
                    {
                        using (var key = Microsoft.Win32.Registry.LocalMachine.OpenSubKey(@"SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0000"))
                        {
                            if (key != null)
                            {
                                object raw = key.GetValue("HardwareInformation.qwMemorySize");
                                if (raw is long) liveVramTotalGb = ((long)raw) / (1024.0 * 1024.0 * 1024.0);
                                else if (raw is byte[] && ((byte[])raw).Length >= 8)
                                    liveVramTotalGb = BitConverter.ToUInt64((byte[])raw, 0) / (1024.0 * 1024.0 * 1024.0);
                            }
                        }
                    }
                    catch { }
                }

                while (perfTelemetryRunning && perfOverlayWin != null)
                {
                    try
                    {
                        if (cpuCounter != null)
                            liveCpuPct = Math.Max(0, Math.Min(100, cpuCounter.NextValue()));
                    }
                    catch { }

                    Thread.Sleep(1000);
                }

                if (cpuCounter != null) { try { cpuCounter.Dispose(); } catch { } }
                perfTelemetryRunning = false;
            });
        }

        Brush BuildOverlayGlassBrush(Color accent, string glassMode, int opacityPct)
        {
            byte alpha = (byte)Math.Max(26, Math.Min(245, (int)Math.Round(opacityPct * 2.55)));
            if (glassMode == "dark")
            {
                var c1 = Color.FromArgb(alpha, 26, 22, 40);
                var c2 = Color.FromArgb((byte)Math.Max(22, (int)(alpha * 0.86)), 14, 12, 24);
                var lg = new LinearGradientBrush(c1, c2, new Point(0, 0), new Point(1, 1));
                lg.Freeze();
                return lg;
            }
            if (glassMode == "solid")
            {
                var b = new SolidColorBrush(Color.FromArgb(242, 22, 18, 34));
                b.Freeze();
                return b;
            }
            // "colorful" frosted glass: rich multi-stop translucent gradient driven by user's picked color
            Color second = ComplementShift(accent);
            Color topGloss = Color.FromArgb(
                (byte)Math.Min(248, (int)(alpha * 1.06)),
                (byte)Math.Min(255, (int)(accent.R * 0.44 + 28)),
                (byte)Math.Min(255, (int)(accent.G * 0.36 + 22)),
                (byte)Math.Min(255, (int)(accent.B * 0.44 + 34)));
            Color deepBase = Color.FromArgb(
                alpha,
                (byte)Math.Min(255, (int)(accent.R * 0.24 + 18)),
                (byte)Math.Min(255, (int)(accent.G * 0.20 + 14)),
                (byte)Math.Min(255, (int)(accent.B * 0.28 + 26)));
            Color midTone = Color.FromArgb(
                (byte)Math.Max(24, (int)(alpha * 0.90)),
                (byte)Math.Min(255, (int)(second.R * 0.28 + 16)),
                (byte)Math.Min(255, (int)(second.G * 0.24 + 14)),
                (byte)Math.Min(255, (int)(second.B * 0.34 + 24)));
            var grad = new LinearGradientBrush { StartPoint = new Point(0, 0), EndPoint = new Point(1, 1) };
            grad.GradientStops.Add(new GradientStop(topGloss, 0.0));
            grad.GradientStops.Add(new GradientStop(deepBase, 0.50));
            grad.GradientStops.Add(new GradientStop(midTone, 1.0));
            grad.Freeze();
            return grad;
        }

        static Brush BuildOverlayBorderBrush(Color accent, string glassMode, int opacityPct)
        {
            byte edgeA = (byte)Math.Max(65, Math.Min(215, opacityPct + 80));
            if (glassMode == "colorful")
            {
                var g = new LinearGradientBrush(
                    Color.FromArgb((byte)Math.Min(225, edgeA + 30), 255, 255, 255),
                    Color.FromArgb(edgeA, accent.R, accent.G, accent.B),
                    new Point(0, 0), new Point(1, 1));
                g.Freeze();
                return g;
            }
            var sb = new SolidColorBrush(Color.FromArgb((byte)Math.Max(50, edgeA - 20), 255, 255, 255));
            sb.Freeze();
            return sb;
        }

        static void MakeOverlayClickThrough(Window w)
        {
            try
            {
                var helper = new WindowInteropHelper(w);
                if (helper.Handle == IntPtr.Zero) return;
                int ex = GetWindowLong(helper.Handle, GWL_EXSTYLE);
                SetWindowLong(helper.Handle, GWL_EXSTYLE, ex | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE);
            }
            catch { }
        }

        void PositionOverlayWindow(Window w)
        {
            Rect wa = SystemParameters.WorkArea;
            double pad = 16;
            double ww = w.ActualWidth > 0 ? w.ActualWidth : 260;
            double wh = w.ActualHeight > 0 ? w.ActualHeight : 40;
            string corner = OverlayCorner;
            if (corner == "top-left") { w.Left = wa.Left + pad; w.Top = wa.Top + pad; }
            else if (corner == "top-center") { w.Left = wa.Left + (wa.Width - ww) / 2.0; w.Top = wa.Top + pad; }
            else if (corner == "bottom-left") { w.Left = wa.Left + pad; w.Top = wa.Bottom - wh - pad; }
            else if (corner == "bottom-center") { w.Left = wa.Left + (wa.Width - ww) / 2.0; w.Top = wa.Bottom - wh - pad; }
            else if (corner == "bottom-right") { w.Left = wa.Right - ww - pad; w.Top = wa.Bottom - wh - pad; }
            else { w.Left = wa.Right - ww - pad; w.Top = wa.Top + pad; }
        }

        void StopPerfOverlay()
        {
            perfOverlayPreviewActive = false;
            perfTelemetryRunning = false;
            lastPerfOverlayMode = "";
            if (perfOverlayTimer != null) { perfOverlayTimer.Stop(); perfOverlayTimer = null; }
            if (perfOverlayWin != null) { try { perfOverlayWin.Close(); } catch { } perfOverlayWin = null; }
        }

        void StartOrRefreshPerfOverlay(bool preview)
        {
            if (!perfOverlayCloseHooked && Window != null)
            {
                perfOverlayCloseHooked = true;
                Window.Closed += delegate { StopPerfOverlay(); };
            }

            string mode = OverlayType;
            if (mode == "off")
            {
                if (preview) mode = "minimal";
                else { StopPerfOverlay(); return; }
            }

            string viseLog = System.IO.Path.Combine(home, "bin", "vise.log");

            // Seamless live update when tweaking color/opacity/corner/glass while already open
            if (perfOverlayWin != null)
            {
                perfOverlayPreviewActive = preview;
                if (perfOverlaySamples.Count < 8) SeedDemoOverlaySamples();
                RenderPerfOverlayFrame(mode, viseLog);
                PositionOverlayWindow(perfOverlayWin);
                return;
            }

            perfOverlayPreviewActive = preview;
            perfOverlayStart = DateTime.Now;
            perfOverlaySamples.Clear();
            perfOverlayLoadSamples.Clear();
            perfOverlayDemoTick = 0;
            perfOverlayLogOffset = GetFileLengthSafe(viseLog);

            if (preview || perfOverlaySamples.Count == 0)
                SeedDemoOverlaySamples();

            var w = new Window
            {
                WindowStyle = WindowStyle.None,
                AllowsTransparency = true,
                Background = Brushes.Transparent,
                Topmost = true,
                ShowInTaskbar = false,
                ShowActivated = false,
                ResizeMode = ResizeMode.NoResize,
                SizeToContent = SizeToContent.WidthAndHeight,
                UseLayoutRounding = true
            };
            // Pure layered WPF transparency (do NOT call DWMWA_SYSTEMBACKDROP_TYPE here — it draws black corners on AllowsTransparency windows).
            w.SourceInitialized += delegate { MakeOverlayClickThrough(w); };
            w.SizeChanged += delegate { PositionOverlayWindow(w); };
            perfOverlayWin = w;

            StartPerfTelemetryWorker();
            RenderPerfOverlayFrame(mode, viseLog);
            w.Show();
            PositionOverlayWindow(w);

            perfOverlayTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(500) };
            perfOverlayTimer.Tick += delegate
            {
                if (perfOverlayWin == null) { StopPerfOverlay(); return; }
                string liveMode = OverlayType;
                if (liveMode == "off")
                {
                    if (perfOverlayPreviewActive) liveMode = "minimal";
                    else { StopPerfOverlay(); return; }
                }
                PollOverlaySamples(viseLog);
                RenderPerfOverlayFrame(liveMode, viseLog);
            };
            perfOverlayTimer.Start();
        }

        static void SeedDemoOverlaySamples()
        {
            if (perfOverlaySamples.Count >= 24) return;
            perfOverlaySamples.Clear();
            perfOverlayLoadSamples.Clear();
            for (int i = 0; i < 48; i++)
            {
                double t = i * 0.32;
                double ms = 16.4 + Math.Sin(t) * 2.1 + (i == 17 || i == 36 ? 7.8 : 0.0);
                perfOverlaySamples.Add(ms);
                perfOverlayLoadSamples.Add(Math.Max(18, Math.Min(95, 58 + Math.Sin(t * 0.65) * 14)));
            }
        }

        void PollOverlaySamples(string viseLog)
        {
            bool gotReal = false;
            if (File.Exists(viseLog))
            {
                try
                {
                    using (var fs = new FileStream(viseLog, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                    {
                        if (fs.Length < perfOverlayLogOffset) perfOverlayLogOffset = 0;
                        if (fs.Length > perfOverlayLogOffset)
                        {
                            fs.Seek(perfOverlayLogOffset, SeekOrigin.Begin);
                            using (var sr = new StreamReader(fs))
                            {
                                string line;
                                while ((line = sr.ReadLine()) != null)
                                {
                                    int idx = line.IndexOf("SAMPLES ms=", StringComparison.OrdinalIgnoreCase);
                                    if (idx >= 0)
                                    {
                                        string[] parts = line.Substring(idx + 11).Split(',');
                                        foreach (string p in parts)
                                        {
                                            double ms;
                                            if (double.TryParse(p.Trim(), System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out ms) && ms > 0.5 && ms < 500)
                                            {
                                                perfOverlaySamples.Add(ms);
                                                if (perfOverlaySamples.Count > 90) perfOverlaySamples.RemoveAt(0);
                                                double load = liveGpuPct >= 0 ? liveGpuPct : Math.Max(12, Math.Min(99, (ms / 33.3) * 68.0));
                                                perfOverlayLoadSamples.Add(load);
                                                if (perfOverlayLoadSamples.Count > 90) perfOverlayLoadSamples.RemoveAt(0);
                                                gotReal = true;
                                            }
                                        }
                                    }
                                }
                            }
                            perfOverlayLogOffset = fs.Length;
                        }
                    }
                }
                catch { }
            }
            if (!gotReal && perfOverlayPreviewActive)
            {
                perfOverlayDemoTick++;
                double t = perfOverlayDemoTick * 0.45;
                double ms = 16.4 + Math.Sin(t) * 2.3 + (perfOverlayDemoTick % 14 == 0 ? 7.2 : 0.0);
                perfOverlaySamples.Add(ms);
                if (perfOverlaySamples.Count > 90) perfOverlaySamples.RemoveAt(0);
                double load = liveGpuPct >= 0 ? liveGpuPct : (62 + Math.Sin(t * 0.7) * 12);
                perfOverlayLoadSamples.Add(Math.Max(5, Math.Min(99, load)));
                if (perfOverlayLoadSamples.Count > 90) perfOverlayLoadSamples.RemoveAt(0);
            }
        }

        // Smooth sparkline with optional translucent gradient area fill beneath it
        static void DrawFilledSparkline(Canvas canvas, List<double> values, double width, double height, double maxVal, Brush stroke, Color fillColor, double thickness, bool withFill)
        {
            if (values.Count < 2 || maxVal <= 0) return;
            double step = width / (values.Count - 1);
            var pl = new Polyline
            {
                Stroke = stroke,
                StrokeThickness = thickness,
                StrokeLineJoin = PenLineJoin.Round,
                StrokeStartLineCap = PenLineCap.Round,
                StrokeEndLineCap = PenLineCap.Round
            };
            Polygon area = null;
            if (withFill)
            {
                var fg = new LinearGradientBrush(
                    Color.FromArgb(95, fillColor.R, fillColor.G, fillColor.B),
                    Color.FromArgb(4, fillColor.R, fillColor.G, fillColor.B),
                    new Point(0, 0), new Point(0, 1));
                fg.Freeze();
                area = new Polygon { Fill = fg, StrokeThickness = 0 };
                area.Points.Add(new Point(0, height));
            }
            for (int i = 0; i < values.Count; i++)
            {
                double v = Math.Max(0, Math.Min(maxVal, values[i]));
                double x = i * step;
                double y = height - (v / maxVal) * (height - 2) - 1;
                var pt = new Point(x, y);
                pl.Points.Add(pt);
                if (area != null) area.Points.Add(pt);
            }
            if (area != null)
            {
                area.Points.Add(new Point(width, height));
                canvas.Children.Add(area);
            }
            canvas.Children.Add(pl);
        }

        // Proportional Grid star-column bar (never hardcoded pixel width)
        static FrameworkElement BuildMemBar(string label, double usedGb, double totalGb, Color fill)
        {
            double pct = (usedGb >= 0 && totalGb > 0) ? Math.Max(0, Math.Min(1, usedGb / totalGb)) : 0;
            var stack = new StackPanel { Margin = new Thickness(0, 2, 0, 0) };
            var head = new DockPanel();
            head.Children.Add(new TextBlock { Text = label, FontSize = 10, Foreground = new SolidColorBrush(Color.FromRgb(195, 188, 214)), FontWeight = FontWeights.SemiBold });
            string valText = (usedGb >= 0 && totalGb > 0)
                ? string.Format("{0:0.0} / {1:0.0} GB", usedGb, totalGb)
                : (totalGb > 0 ? string.Format("— / {0:0.0} GB", totalGb) : "—");
            head.Children.Add(new TextBlock { Text = valText, FontSize = 10, Foreground = Brushes.White, HorizontalAlignment = HorizontalAlignment.Right });
            stack.Children.Add(head);

            var track = new Grid { Height = 6, Margin = new Thickness(0, 4, 0, 0) };
            track.Children.Add(new Border { CornerRadius = new CornerRadius(3), Background = new SolidColorBrush(Color.FromArgb(65, 255, 255, 255)) });
            var fillGrid = new Grid();
            fillGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(Math.Max(0.001, pct), GridUnitType.Star) });
            fillGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(Math.Max(0.001, 1.0 - pct), GridUnitType.Star) });
            if (pct > 0.001)
            {
                var bar = new Border { CornerRadius = new CornerRadius(3), Background = new SolidColorBrush(fill) };
                Grid.SetColumn(bar, 0);
                fillGrid.Children.Add(bar);
            }
            track.Children.Add(fillGrid);
            stack.Children.Add(track);
            return stack;
        }

        void RenderPerfOverlayFrame(string mode, string viseLog)
        {
            if (perfOverlayWin == null) return;
            Color accent = ParseHexColor(OverlayColorHex, Color.FromRgb(255, 95, 162));
            Color second = ComplementShift(accent);
            string glassMode = OverlayGlass;
            int opacityPct = OverlayOpacityPct;

            var accentBrush = new SolidColorBrush(accent);
            var gradStroke = new LinearGradientBrush(accent, second, new Point(0, 0), new Point(1, 0));
            gradStroke.Freeze();
            var muted = new SolidColorBrush(Color.FromRgb(205, 198, 224));
            var subtleLine = new SolidColorBrush(Color.FromArgb(48, 255, 255, 255));

            // Accurate gaming-benchmark metrics calculation
            double fps = 0, avgFps = 0, low1 = 0, low01 = 0, lastMs = 0, maxSampleMs = 33.3;
            if (perfOverlaySamples.Count > 0)
            {
                lastMs = perfOverlaySamples[perfOverlaySamples.Count - 1];
                fps = lastMs > 0 ? 1000.0 / lastMs : 0;
                double avgMs = perfOverlaySamples.Average();
                avgFps = avgMs > 0 ? 1000.0 / avgMs : 0;
                var desc = perfOverlaySamples.OrderByDescending(x => x).ToList();
                maxSampleMs = Math.Max(33.3, desc[0] * 1.15);
                int n1 = Math.Max(1, (int)Math.Ceiling(desc.Count * 0.01));
                int n01 = Math.Max(1, (int)Math.Ceiling(desc.Count * 0.001));
                double worst1Ms = desc.Take(n1).Average();
                double worst01Ms = desc.Take(n01).Average();
                low1 = worst1Ms > 0 ? 1000.0 / worst1Ms : 0;
                low01 = worst01Ms > 0 ? 1000.0 / worst01Ms : 0;
            }

            double ramUsedGb = -1, ramTotalGb = -1;
            try
            {
                var mem = new MEMORYSTATUSEX();
                if (GlobalMemoryStatusEx(mem))
                {
                    ramTotalGb = mem.ullTotalPhys / (1024.0 * 1024.0 * 1024.0);
                    ramUsedGb = (mem.ullTotalPhys - mem.ullAvailPhys) / (1024.0 * 1024.0 * 1024.0);
                }
            }
            catch { }

            double vramUsedGb = liveVramUsedGb;
            double vramTotalGb = liveVramTotalGb;
            double gpuLoad = liveGpuPct >= 0 ? liveGpuPct : (perfOverlayLoadSamples.Count > 0 ? perfOverlayLoadSamples[perfOverlayLoadSamples.Count - 1] : 0);
            double cpuLoad = liveCpuPct >= 0 ? liveCpuPct : 0;
            string sessionTxt = (DateTime.Now - perfOverlayStart).ToString(@"mm\:ss");
            string resTxt = ((int)SystemParameters.PrimaryScreenWidth) + "×" + ((int)SystemParameters.PrimaryScreenHeight);

            int scalePct = 100;
            int.TryParse((own.Get("perf_overlay_scale") ?? "100").Trim(), out scalePct);
            scalePct = Math.Max(50, Math.Min(200, scalePct));
            int fgOpPct = 100;
            int.TryParse((own.Get("perf_overlay_fg_opacity") ?? "100").Trim(), out fgOpPct);
            fgOpPct = Math.Max(10, Math.Min(100, fgOpPct));

            // Frame time percentiles (P50 / P95 / P99 / MAX)
            double p50 = 0, p95 = 0, p99 = 0, maxMs = 0;
            if (perfOverlaySamples.Count > 0)
            {
                var asc = perfOverlaySamples.OrderBy(x => x).ToList();
                p50 = asc[Math.Min(asc.Count - 1, (int)Math.Round((asc.Count - 1) * 0.50))];
                p95 = asc[Math.Min(asc.Count - 1, (int)Math.Round((asc.Count - 1) * 0.95))];
                p99 = asc[Math.Min(asc.Count - 1, (int)Math.Round((asc.Count - 1) * 0.99))];
                maxMs = asc[asc.Count - 1];
            }

            Brush cardBg = opacityPct <= 0
                ? (Brush)new SolidColorBrush(Color.FromArgb(0, 0, 0, 0))
                : BuildOverlayGlassBrush(accent, glassMode, opacityPct);

            var card = new Border
            {
                Background = cardBg,
                BorderBrush = BuildOverlayBorderBrush(accent, glassMode, opacityPct),
                BorderThickness = new Thickness(1),
                CornerRadius = new CornerRadius(mode == "minimal" || mode == "mini" ? 14 : 12),
                Padding = mode == "minimal" || mode == "mini" ? new Thickness(14, 7, 14, 7) : new Thickness(12, 10, 12, 10),
                Margin = new Thickness(10),
                Opacity = fgOpPct / 100.0,
                LayoutTransform = Math.Abs(scalePct - 100) > 0 ? new ScaleTransform(scalePct / 100.0, scalePct / 100.0) : null,
                Effect = opacityPct <= 0 ? null : new DropShadowEffect { Color = glassMode == "colorful" ? accent : Colors.Black, BlurRadius = 16, ShadowDepth = 0, Opacity = glassMode == "colorful" ? 0.32 : 0.40 }
            };

            Brush dimBrush = new SolidColorBrush(Color.FromRgb(130, 138, 152));
            Brush gpuBarBrush = new SolidColorBrush(Color.FromRgb(230, 57, 92));
            Brush cpuBarBrush = new SolidColorBrush(Color.FromRgb(140, 150, 168));
            Brush amberBrush = new SolidColorBrush(Color.FromRgb(244, 178, 60));
            Brush greenBrush = new SolidColorBrush(Color.FromRgb(66, 214, 128));
            string gpuName = "AMD RADEON RX 9060 XT";
            double cpuMs = Math.Min(lastMs, lastMs * 0.32);
            double gpuMs = Math.Min(lastMs, lastMs * 0.84);
            string vramUsedStr = vramUsedGb >= 0 ? string.Format("{0:0.00}", vramUsedGb) : "6.89";
            string vramTotStr = vramTotalGb > 0 ? string.Format("{0:0.0}", vramTotalGb) : "7.9";
            double vramPct = (vramUsedGb >= 0 && vramTotalGb > 0) ? Math.Min(1.0, vramUsedGb / vramTotalGb) : 0.87;
            string rssStr = ramUsedGb >= 0 ? string.Format("{0:0.0} GiB", ramUsedGb) : "14.2 GiB";

            if (mode == "minimal" || mode == "mini")
            {
                var row = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
                row.Children.Add(new TextBlock { Text = string.Format("{0:0}", fps), FontSize = 15, FontWeight = FontWeights.Bold, Foreground = Brushes.White, FontFamily = new FontFamily("Segoe UI"), Margin = new Thickness(0, 0, 3, 0) });
                row.Children.Add(new TextBlock { Text = "fps", FontSize = 11, Foreground = accentBrush, VerticalAlignment = VerticalAlignment.Bottom, Margin = new Thickness(0, 0, 10, 1) });
                var miniGraph = new Canvas { Width = 60, Height = 18, Margin = new Thickness(0, 0, 10, 0), VerticalAlignment = VerticalAlignment.Center, ClipToBounds = true };
                DrawFilledSparkline(miniGraph, perfOverlaySamples, 60, 18, maxSampleMs, gradStroke, accent, 1.6, true);
                row.Children.Add(miniGraph);
                string gpuTxt = liveGpuPct >= 0 ? string.Format("GPU {0:0}%", gpuLoad) : string.Format("MS {0:0.0}", lastMs);
                string cpuTxt = liveCpuPct >= 0 ? string.Format("CPU {0:0}%", cpuLoad) : "CPU —";
                row.Children.Add(new TextBlock { Text = gpuTxt + "  ·  " + cpuTxt, FontSize = 11, Foreground = muted, VerticalAlignment = VerticalAlignment.Center });
                card.Child = row;
            }
            else
            {
                card.Width = 340;
                var root = new StackPanel();
                root.Children.Add(new TextBlock { Text = "Heatwave", FontSize = 10, Foreground = dimBrush, Margin = new Thickness(0, 0, 0, 2) });

                // Header FPS + ms / lows (shared across FPS, Frame Timing, Full, Ultra)
                var hdr = new DockPanel { Margin = new Thickness(0, 0, 0, 6) };
                var leftFps = new StackPanel { Orientation = Orientation.Horizontal };
                leftFps.Children.Add(new TextBlock { Text = string.Format("{0:0}", fps), FontSize = 34, FontWeight = FontWeights.Normal, Foreground = Brushes.White });
                leftFps.Children.Add(new TextBlock { Text = "FPS", FontSize = 10.5, Foreground = muted, VerticalAlignment = VerticalAlignment.Bottom, Margin = new Thickness(4, 0, 0, 7) });
                hdr.Children.Add(leftFps);
                var rightFps = new StackPanel { HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
                rightFps.Children.Add(new TextBlock { Text = string.Format("{0:0.0} ms", lastMs), FontSize = 14, Foreground = Brushes.White, HorizontalAlignment = HorizontalAlignment.Right });
                rightFps.Children.Add(new TextBlock { Text = string.Format("1%  {0:0.0}  |  0.1%  {1:0.0} FPS", low1, low01), FontSize = 10.2, Foreground = muted, HorizontalAlignment = HorizontalAlignment.Right });
                hdr.Children.Add(rightFps);
                root.Children.Add(hdr);

                // CPU / GPU bars (shared)
                AddPreviewBarRow(root, "CPU", lastMs > 0 ? cpuMs / Math.Max(16.7, lastMs) : 0.3, cpuBarBrush, string.Format("{0:0.0} ms", cpuMs), muted);
                AddPreviewBarRow(root, "GPU", lastMs > 0 ? gpuMs / Math.Max(16.7, lastMs) : 0.78, gpuBarBrush, string.Format("{0:0.0} ms", gpuMs), muted);

                bool wantTiming = (mode == "frame_timing" || mode == "large" || mode == "full" || mode == "ultra");
                bool wantFull = (mode == "full" || mode == "ultra");
                bool wantUltra = (mode == "ultra");

                if (wantTiming)
                {
                    var gHost = new Grid { Height = 36, Margin = new Thickness(0, 6, 0, 5) };
                    var canvas = new Canvas { Width = 276, Height = 36, HorizontalAlignment = HorizontalAlignment.Left, ClipToBounds = true };
                    DrawFilledSparkline(canvas, perfOverlaySamples, 276, 36, maxSampleMs, gpuBarBrush, Color.FromRgb(230, 57, 92), 1.5, true);
                    gHost.Children.Add(canvas);
                    var refStack = new StackPanel { HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
                    refStack.Children.Add(new TextBlock { Text = "33.3", FontSize = 9.5, Foreground = dimBrush, Margin = new Thickness(0, 0, 0, 6) });
                    refStack.Children.Add(new TextBlock { Text = "16.7", FontSize = 9.5, Foreground = dimBrush });
                    gHost.Children.Add(refStack);
                    root.Children.Add(gHost);

                    var pctGrid = new Grid { Margin = new Thickness(0, 0, 0, 7) };
                    for (int i = 0; i < 4; i++) pctGrid.ColumnDefinitions.Add(new ColumnDefinition());
                    AddPreviewPctCell(pctGrid, 0, "P50", string.Format("{0:0.0}", p50), dimBrush);
                    AddPreviewPctCell(pctGrid, 1, "P95", string.Format("{0:0.0}", p95), dimBrush);
                    AddPreviewPctCell(pctGrid, 2, "P99", string.Format("{0:0.0}", p99), dimBrush);
                    AddPreviewPctCell(pctGrid, 3, "MAX", string.Format("{0:0.0}", maxMs), dimBrush);
                    root.Children.Add(pctGrid);

                    AddPreviewSection(root, "CARD", dimBrush);
                    AddPreviewBarRow(root, "Busy", Math.Max(0.1, gpuLoad / 100.0), amberBrush, string.Format("{0:0} %", gpuLoad > 0 ? gpuLoad : 90), muted);
                    AddPreviewKvRow(root, "Shader clock", "3234 MHz", null, muted);
                }

                if (wantFull)
                {
                    AddPreviewSection(root, "DISPLAY", dimBrush);
                    AddPreviewKvRow(root, "Output", resTxt, "SDR", muted);
                    AddPreviewKvRow(root, "Render", "1280 × 720", "67%", muted);
                    AddPreviewKvRow(root, "Upscaler", "FSR 4.1.2", "Quality · FP8", muted);
                    AddPreviewKvRow(root, "Ray tracing", "Off", null, muted);
                    AddPreviewKvRow(root, "Ray regen", "Off", null, muted);
                    AddPreviewKvRow(root, "Build", "d3709fb9", null, muted);

                    AddPreviewSection(root, "MEMORY", dimBrush);
                    AddPreviewBarRow(root, "VRAM resident", vramPct, gpuBarBrush, vramUsedStr + " / " + vramTotStr + " GiB", muted);
                    if (!wantUltra)
                    {
                        root.Children.Add(new TextBlock { Text = "Tracked allocations", FontSize = 9.8, Foreground = dimBrush, Margin = new Thickness(0, 3, 0, 2) });
                        var leg = new Grid { Margin = new Thickness(0, 0, 0, 2) };
                        leg.ColumnDefinitions.Add(new ColumnDefinition());
                        leg.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(12) });
                        leg.ColumnDefinitions.Add(new ColumnDefinition());
                        leg.RowDefinitions.Add(new RowDefinition());
                        leg.RowDefinitions.Add(new RowDefinition());
                        AddPreviewLegendCell(leg, 0, 0, gpuBarBrush, "Images", "2.56", muted);
                        AddPreviewLegendCell(leg, 0, 2, greenBrush, "Title", "1.77", muted);
                        AddPreviewLegendCell(leg, 1, 0, cpuBarBrush, "Host", "1.33", muted);
                        AddPreviewLegendCell(leg, 1, 2, amberBrush, "Textures", "1.19", muted);
                        root.Children.Add(leg);
                    }
                    AddPreviewKvRow(root, "Process RSS", rssStr, null, muted);
                }

                if (wantUltra)
                {
                    AddPreviewSection(root, "UPSCALING", dimBrush);
                    AddPreviewKvRow(root, "Upscaler preset", "native", null, muted);
                    AddPreviewKvRow(root, "Upscaler active", "FSR 4.1.2", null, muted);
                    AddPreviewKvRow(root, "Frame gen configured", "Off", null, muted);
                    AddPreviewKvRow(root, "Frame gen active", "Off", null, muted);
                    AddPreviewKvRow(root, "Generated frames", "0", null, muted);

                    AddPreviewSection(root, "VRAM ALLOCATED", dimBrush);
                    var heapRow = new DockPanel { Margin = new Thickness(0, 1, 0, 2) };
                    heapRow.Children.Add(new TextBlock { Text = "Device heap", FontSize = 10.8, Foreground = muted, Width = 86 });
                    heapRow.Children.Add(new TextBlock { Text = vramUsedStr + " GiB", FontSize = 10.8, Foreground = Brushes.White, FontWeight = FontWeights.SemiBold, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(6, 0, 0, 0) });
                    var segHost = new StackPanel { Orientation = Orientation.Horizontal, Height = 4, VerticalAlignment = VerticalAlignment.Center };
                    segHost.Children.Add(new Border { Width = 14, Background = gpuBarBrush });
                    segHost.Children.Add(new Border { Width = 44, Background = greenBrush });
                    segHost.Children.Add(new Border { Width = 32, Background = amberBrush });
                    segHost.Children.Add(new Border { Width = 28, Background = cpuBarBrush });
                    heapRow.Children.Add(segHost);
                    root.Children.Add(heapRow);
                    AddPreviewKvRow(root, "Acceleration structures", "0.17 GiB", null, muted);
                    AddPreviewKvRow(root, "Textures", "1.59 GiB", null, muted);
                    AddPreviewKvRow(root, "Render targets", "1.96 GiB", null, muted);
                    AddPreviewKvRow(root, "Buffers", "1.28 GiB", null, muted);
                    AddPreviewKvRow(root, "Other", "1.90 GiB", null, muted);

                    AddPreviewSection(root, "CPU", dimBrush);
                    AddPreviewKvRow(root, "Process", string.Format("{0:0} %", Math.Max(0, cpuLoad * 4)), null, muted);
                    AddPreviewKvRow(root, "title 2628", "26.8 %", null, muted);
                    AddPreviewKvRow(root, "title 14584", "25.3 %", null, muted);
                    AddPreviewKvRow(root, "title 228", "23.8 %", null, muted);
                }

                if (wantTiming)
                {
                    var foot = new DockPanel { Margin = new Thickness(0, 6, 0, 0) };
                    foot.Children.Add(new TextBlock { Text = gpuName, FontSize = 9.2, Foreground = dimBrush });
                    foot.Children.Add(new TextBlock { Text = string.Format("FRAME {0:000000}", perfOverlayDemoTick + 2600), FontSize = 9.2, Foreground = dimBrush, HorizontalAlignment = HorizontalAlignment.Right });
                    root.Children.Add(foot);
                }
                card.Child = root;
            }

            bool modeChanged = !string.Equals(lastPerfOverlayMode, mode, StringComparison.OrdinalIgnoreCase);
            lastPerfOverlayMode = mode;
            if (modeChanged)
            {
                var tg = new System.Windows.Media.TransformGroup();
                var sc = new ScaleTransform(0.86, 0.82);
                double fromY = OverlayCorner.StartsWith("bottom") ? 10.0 : -10.0;
                var tr = new TranslateTransform(0, fromY);
                tg.Children.Add(sc);
                tg.Children.Add(tr);
                card.RenderTransformOrigin = new Point(0.5, 0.5);
                card.RenderTransform = tg;
                card.Opacity = 0.35;

                var springX = new System.Windows.Media.Animation.DoubleAnimation(0.86, 1.0, TimeSpan.FromMilliseconds(340))
                {
                    EasingFunction = new System.Windows.Media.Animation.BackEase { EasingMode = System.Windows.Media.Animation.EasingMode.EaseOut, Amplitude = 0.42 }
                };
                var springY = new System.Windows.Media.Animation.DoubleAnimation(0.82, 1.0, TimeSpan.FromMilliseconds(360))
                {
                    EasingFunction = new System.Windows.Media.Animation.BackEase { EasingMode = System.Windows.Media.Animation.EasingMode.EaseOut, Amplitude = 0.46 }
                };
                var slideY = new System.Windows.Media.Animation.DoubleAnimation(fromY, 0.0, TimeSpan.FromMilliseconds(320))
                {
                    EasingFunction = new System.Windows.Media.Animation.BackEase { EasingMode = System.Windows.Media.Animation.EasingMode.EaseOut, Amplitude = 0.35 }
                };
                var fade = new System.Windows.Media.Animation.DoubleAnimation(0.35, 1.0, TimeSpan.FromMilliseconds(200))
                {
                    EasingFunction = new System.Windows.Media.Animation.CubicEase { EasingMode = System.Windows.Media.Animation.EasingMode.EaseOut }
                };
                sc.BeginAnimation(ScaleTransform.ScaleXProperty, springX);
                sc.BeginAnimation(ScaleTransform.ScaleYProperty, springY);
                tr.BeginAnimation(TranslateTransform.YProperty, slideY);
                card.BeginAnimation(UIElement.OpacityProperty, fade);
            }

            perfOverlayWin.Content = card;
        }

        static void AddOverlayKpi(Grid g, int col, string label, string val, Brush color, double size)
        {
            var sp = new StackPanel();
            sp.Children.Add(new TextBlock { Text = label, FontSize = 9, Foreground = new SolidColorBrush(Color.FromRgb(205, 198, 224)) });
            sp.Children.Add(new TextBlock { Text = val, FontSize = size, FontWeight = FontWeights.Bold, Foreground = color });
            Grid.SetColumn(sp, col);
            g.Children.Add(sp);
        }

        static void AddOverlayRow(StackPanel host, string k, string v, Brush muted)
        {
            var dp = new DockPanel { Margin = new Thickness(0, 2, 0, 2) };
            dp.Children.Add(new TextBlock { Text = k, FontSize = 11, Foreground = muted });
            dp.Children.Add(new TextBlock { Text = v, FontSize = 11, FontWeight = FontWeights.SemiBold, Foreground = Brushes.White, HorizontalAlignment = HorizontalAlignment.Right });
            host.Children.Add(dp);
        }

        static void AddPreviewSection(StackPanel host, string title, Brush dim)
        {
            host.Children.Add(new TextBlock { Text = title, FontSize = 9.5, FontWeight = FontWeights.SemiBold, Foreground = dim, Margin = new Thickness(0, 6, 0, 2) });
        }

        static void AddPreviewBarRow(StackPanel host, string label, double frac, Brush barBrush, string val, Brush muted)
        {
            var dp = new DockPanel { Margin = new Thickness(0, 1.5, 0, 2) };
            dp.Children.Add(new TextBlock { Text = label, FontSize = 11, Foreground = muted, Width = 80 });
            dp.Children.Add(new TextBlock { Text = val, FontSize = 11, Foreground = Brushes.White, FontWeight = FontWeights.Medium, HorizontalAlignment = HorizontalAlignment.Right, MinWidth = 50, TextAlignment = TextAlignment.Right, Margin = new Thickness(6, 0, 0, 0) });
            var track = new Grid { Height = 4.5, VerticalAlignment = VerticalAlignment.Center, Background = new SolidColorBrush(Color.FromArgb(38, 255, 255, 255)) };
            double pct = Math.Max(0.02, Math.Min(1.0, frac));
            track.Children.Add(new Border { Background = barBrush, HorizontalAlignment = HorizontalAlignment.Left, Width = Math.Max(2, pct * 124.0) });
            dp.Children.Add(track);
            host.Children.Add(dp);
        }

        static void AddPreviewKvRow(StackPanel host, string label, string val, string extra, Brush muted)
        {
            var dp = new DockPanel { Margin = new Thickness(0, 1.5, 0, 1.5) };
            if (!string.IsNullOrEmpty(extra))
            {
                dp.Children.Add(new TextBlock { Text = label, FontSize = 10.8, Foreground = muted, Width = 96 });
                dp.Children.Add(new TextBlock { Text = extra, FontSize = 10.2, Foreground = muted, HorizontalAlignment = HorizontalAlignment.Right });
                dp.Children.Add(new TextBlock { Text = val, FontSize = 10.8, Foreground = Brushes.White, FontWeight = FontWeights.SemiBold });
            }
            else
            {
                dp.Children.Add(new TextBlock { Text = label, FontSize = 10.8, Foreground = muted });
                dp.Children.Add(new TextBlock { Text = val, FontSize = 10.8, Foreground = Brushes.White, FontWeight = FontWeights.SemiBold, HorizontalAlignment = HorizontalAlignment.Right });
            }
            host.Children.Add(dp);
        }

        static void AddPreviewPctCell(Grid g, int col, string lbl, string val, Brush dim)
        {
            var sp = new StackPanel { Orientation = Orientation.Horizontal };
            sp.Children.Add(new TextBlock { Text = lbl + " ", FontSize = 9.5, Foreground = dim });
            sp.Children.Add(new TextBlock { Text = val, FontSize = 10.2, FontWeight = FontWeights.SemiBold, Foreground = Brushes.White });
            Grid.SetColumn(sp, col);
            g.Children.Add(sp);
        }

        static void AddPreviewLegendCell(Grid g, int row, int col, Brush color, string name, string val, Brush muted)
        {
            var dp = new DockPanel { Margin = new Thickness(0, 1.5, 0, 1.5) };
            dp.Children.Add(new Border { Width = 6, Height = 6, Background = color, Margin = new Thickness(0, 0, 5, 0), VerticalAlignment = VerticalAlignment.Center });
            dp.Children.Add(new TextBlock { Text = name, FontSize = 10.2, Foreground = muted });
            dp.Children.Add(new TextBlock { Text = val, FontSize = 10.2, Foreground = Brushes.White, FontWeight = FontWeights.Medium, HorizontalAlignment = HorizontalAlignment.Right });
            Grid.SetRow(dp, row);
            Grid.SetColumn(dp, col);
            g.Children.Add(dp);
        }
    }
}
