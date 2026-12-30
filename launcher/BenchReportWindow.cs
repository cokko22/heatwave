// WingVIn-grade fullscreen Benchmark Report overlay for Heatwave.
// Compiled with Windows' .NET Framework 4 csc.exe (C# 5 compatible).
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Management;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Shapes;

namespace Heatwave
{
    sealed class BenchZoneStat
    {
        public string Name;
        public int Frames;
        public double AvgFps;
        public double Low1Fps;
        public double MaxMs;
    }

    sealed class BenchVisualData
    {
        public string Title = "Rush hour";
        public string Subtitle = "";
        public string SavedFile = "";
        public List<double> FrameMs = new List<double>();
        public List<BenchZoneStat> Zones = new List<BenchZoneStat>();
        public double MedianFps;
        public double AvgFps;
        public double Low1Fps;
        public double P5Ms;
        public double P50Ms;
        public double P95Ms;
        public double P99Ms;
        public double MaxMs;
        public int Over50;
        public int Over100;
        public int PeakVramMb;
        public int VramBudgetMb;
        public int PeakSharedMb;
        public string Resolution = "1920 x 1080";
        public string Upscaler = "fsr:native";
        public string FrameGen = "Off";
        public string ReportPath = "";
        public string CpuName = "AMD/Intel x64 Processor";
        public string GpuName = "AMD Radeon RX 9060 XT";
        public string OsKernel = "";
    }

    sealed partial class Launcher
    {
        static string ReadHardwareName(string wmiClass, string prop, string fallback)
        {
            try
            {
                using (var q = new ManagementObjectSearcher("SELECT " + prop + " FROM " + wmiClass))
                {
                    foreach (ManagementObject o in q.Get())
                    {
                        object v = o[prop];
                        if (v != null && v.ToString().Trim().Length > 0) return v.ToString().Trim();
                    }
                }
            }
            catch { }
            return fallback;
        }

        BenchVisualData BuildVisualBenchmarkData(string scenario, string fullLogPath, string advisorPath, bool stoppedEarly)
        {
            var data = new BenchVisualData
            {
                Title = ScenarioDisplayName(scenario) + (stoppedEarly ? ", stopped early" : ", complete"),
                Subtitle = "Heatwave + VISE 1.1.0  •  Measured benchmark segment",
                SavedFile = System.IO.Path.GetFileName(fullLogPath ?? ""),
                ReportPath = advisorPath ?? "",
                CpuName = ReadHardwareName("Win32_Processor", "Name", Environment.ProcessorCount + "-thread CPU"),
                GpuName = ReadHardwareName("Win32_VideoController", "Name", "Dedicated GPU"),
                OsKernel = "Windows " + Environment.OSVersion.Version.Major + " (" + Environment.OSVersion.Version.Build + ")"
            };

            var hw = ReadSimpleKv(System.IO.Path.Combine(home, "heatwave.ini"));
            var st = ReadSimpleKv(System.IO.Path.Combine(home, "data", "7952987A", "settings.ini"));
            data.Resolution = GetKv(st, "resolution", "1920x1080").Replace("x", " × ");
            data.Upscaler = GetKv(hw, "upscaler", "off") + ":" + GetKv(hw, "upscaler_quality", "native");
            string fg = GetKv(hw, "frame_generation", "off");
            data.FrameGen = fg.Equals("off", StringComparison.OrdinalIgnoreCase) ? "Off" : fg.ToUpperInvariant();

            if (!string.IsNullOrEmpty(fullLogPath))
            {
                foreach (var p in new[] { fullLogPath, fullLogPath + ".err" })
                {
                    if (!File.Exists(p)) continue;
                    try
                    {
                        using (var fs = new FileStream(p, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                        using (var sr = new StreamReader(fs))
                        {
                            string line;
                            while ((line = sr.ReadLine()) != null)
                            {
                                if (line.IndexOf("the card's own in use", StringComparison.OrdinalIgnoreCase) < 0) continue;
                                var mv = Regex.Match(line, @"in use\s+(\d+)\s+MB\s+of\s+a\s+budget\s+of\s+(\d+)\s+MB.*?shared.*?in use\s+(\d+)\s+MB");
                                if (mv.Success)
                                {
                                    int u = int.Parse(mv.Groups[1].Value);
                                    int b = int.Parse(mv.Groups[2].Value);
                                    int s = int.Parse(mv.Groups[3].Value);
                                    if (u > data.PeakVramMb) data.PeakVramMb = u;
                                    if (b > 0) data.VramBudgetMb = b;
                                    if (s > data.PeakSharedMb) data.PeakSharedMb = s;
                                }
                            }
                        }
                    }
                    catch { }
                }
            }

            string viseLog = System.IO.Path.Combine(home, "bin", "vise.log");
            if (File.Exists(viseLog))
            {
                try
                {
                    var latestZones = new Dictionary<string, BenchZoneStat>(StringComparer.OrdinalIgnoreCase);
                    var zoneOrder = new List<string>();
                    using (var fs = new FileStream(viseLog, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                    using (var sr = new StreamReader(fs))
                    {
                        string line;
                        while ((line = sr.ReadLine()) != null)
                        {
                            if (line.IndexOf("[heatwave_bench] SAMPLES", StringComparison.OrdinalIgnoreCase) >= 0)
                            {
                                var m = Regex.Match(line, @"ms=([\d.,]+)");
                                if (m.Success)
                                {
                                    foreach (var tok in m.Groups[1].Value.Split(','))
                                    {
                                        double v;
                                        if (double.TryParse(tok, NumberStyles.Float, CultureInfo.InvariantCulture, out v) && v > 1.0 && v < 400.0)
                                            data.FrameMs.Add(v);
                                    }
                                }
                            }
                            else if (line.IndexOf("[heatwave_bench] STOP ", StringComparison.OrdinalIgnoreCase) >= 0)
                            {
                                var mz = Regex.Match(line, @"name=(\S+)\s+frames=(\d+)\s+avg_fps=([\d.]+)\s+low1_fps=([\d.]+)\s+max_ms=([\d.]+)");
                                if (mz.Success)
                                {
                                    string zn = mz.Groups[1].Value;
                                    if (!latestZones.ContainsKey(zn)) zoneOrder.Add(zn);
                                    latestZones[zn] = new BenchZoneStat
                                    {
                                        Name = zn,
                                        Frames = int.Parse(mz.Groups[2].Value),
                                        AvgFps = double.Parse(mz.Groups[3].Value, CultureInfo.InvariantCulture),
                                        Low1Fps = double.Parse(mz.Groups[4].Value, CultureInfo.InvariantCulture),
                                        MaxMs = double.Parse(mz.Groups[5].Value, CultureInfo.InvariantCulture)
                                    };
                                }
                            }
                            else if (line.IndexOf("[heatwave_bench] STATS ", StringComparison.OrdinalIgnoreCase) >= 0)
                            {
                                var ms = Regex.Match(line, @"avg_fps=([\d.]+)\s+low1_fps=([\d.]+)\s+p99_ms=([\d.]+)\s+max_ms=([\d.]+)\s+hitches50=(\d+)\s+hitches100=(\d+)");
                                if (ms.Success)
                                {
                                    data.AvgFps = double.Parse(ms.Groups[1].Value, CultureInfo.InvariantCulture);
                                    data.Low1Fps = double.Parse(ms.Groups[2].Value, CultureInfo.InvariantCulture);
                                    data.P99Ms = double.Parse(ms.Groups[3].Value, CultureInfo.InvariantCulture);
                                    data.MaxMs = double.Parse(ms.Groups[4].Value, CultureInfo.InvariantCulture);
                                    data.Over50 = int.Parse(ms.Groups[5].Value);
                                    data.Over100 = int.Parse(ms.Groups[6].Value);
                                    data.MedianFps = data.AvgFps;
                                }
                            }
                        }
                    }
                    foreach (var zn in zoneOrder) data.Zones.Add(latestZones[zn]);
                }
                catch { }
            }

            if (data.FrameMs.Count >= 10)
            {
                var sorted = new List<double>(data.FrameMs);
                sorted.Sort();
                double sum = 0;
                int o50 = 0, o100 = 0;
                foreach (var ms in sorted)
                {
                    sum += ms;
                    if (ms > 50.0) o50++;
                    if (ms > 100.0) o100++;
                }
                data.P5Ms = sorted[Math.Max(0, (int)(sorted.Count * 0.05))];
                data.P50Ms = sorted[sorted.Count / 2];
                data.P95Ms = sorted[Math.Min(sorted.Count - 1, (int)(sorted.Count * 0.95))];
                data.P99Ms = sorted[Math.Min(sorted.Count - 1, (int)(sorted.Count * 0.99))];
                data.MaxMs = sorted[sorted.Count - 1];
                data.MedianFps = data.P50Ms > 0 ? 1000.0 / data.P50Ms : 0;
                data.AvgFps = sum > 0 ? 1000.0 / (sum / sorted.Count) : 0;
                data.Low1Fps = data.P99Ms > 0 ? 1000.0 / data.P99Ms : 0;
                data.Over50 = o50;
                data.Over100 = o100;
            }
            return data;
        }

        static string ScenarioDisplayName(string s)
        {
            s = (s ?? "").ToLowerInvariant();
            if (s == "tour") return "Reference tour";
            if (s == "stability") return "Stability stress";
            if (s == "free_play") return "Free play baseline";
            return "Rush hour";
        }

        const byte VK_ESCAPE = 0x1B;

        void PauseGameForReport()
        {
            if (!running) return;
            try
            {
                IntPtr gw = FindGameWindow();
                if (gw != IntPtr.Zero)
                {
                    SetForegroundWindow(gw);
                    System.Threading.Thread.Sleep(80);
                    byte scan = (byte)MapVirtualKey(VK_ESCAPE, 0);
                    if (scan == 0) scan = 0x01;
                    keybd_event(VK_ESCAPE, scan, 0, UIntPtr.Zero);
                    System.Threading.Thread.Sleep(80);
                    keybd_event(VK_ESCAPE, scan, KEYEVENTF_KEYUP, UIntPtr.Zero);
                }
            }
            catch { }
        }

        void ResumeGameFromPause()
        {
            StopBenchmarkAutomation();
            ReleaseVirtualPad();
            if (!running) return;
            try
            {
                string activeScriptPath = System.IO.Path.Combine(home, "bin", "scripts", "heatwave_bench.luau");
                if (File.Exists(activeScriptPath)) File.Delete(activeScriptPath);
            }
            catch { }
            try
            {
                IntPtr gw = FindGameWindow();
                if (gw != IntPtr.Zero)
                {
                    SetForegroundWindow(gw);
                    System.Threading.Thread.Sleep(60);
                    byte scan = (byte)MapVirtualKey(VK_ESCAPE, 0);
                    if (scan == 0) scan = 0x01;
                    keybd_event(VK_ESCAPE, scan, 0, UIntPtr.Zero);
                    System.Threading.Thread.Sleep(60);
                    keybd_event(VK_ESCAPE, scan, KEYEVENTF_KEYUP, UIntPtr.Zero);
                }
            }
            catch { }
        }

        void ShowBenchmarkReportWindow(BenchVisualData d)
        {
            var bg = new SolidColorBrush(Color.FromRgb(12, 10, 12));
            var card = new SolidColorBrush(Color.FromRgb(22, 19, 21));
            var line = new SolidColorBrush(Color.FromRgb(46, 40, 44));
            var muted = new SolidColorBrush(Color.FromRgb(152, 146, 150));
            var crimson = new SolidColorBrush(Color.FromRgb(220, 38, 70));
            var pink = new SolidColorBrush(Color.FromRgb(236, 72, 118));
            var amber = new SolidColorBrush(Color.FromRgb(245, 166, 35));

            var win = new Window
            {
                Title = "Heatwave Benchmark Report",
                WindowStyle = WindowStyle.None,
                WindowState = WindowState.Maximized,
                ResizeMode = ResizeMode.NoResize,
                Topmost = true,
                Background = bg,
                Foreground = Brushes.White,
                FontFamily = new FontFamily("Segoe UI")
            };

            var root = new Grid { Margin = new Thickness(28, 22, 28, 22) };
            root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
            root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });

            // Header
            var hdr = new DockPanel { Margin = new Thickness(0, 0, 0, 16) };
            var hdrL = new StackPanel { Orientation = Orientation.Horizontal };
            hdrL.Children.Add(new TextBlock { Text = d.Title, FontSize = 28, FontWeight = FontWeights.Bold });
            hdrL.Children.Add(new TextBlock { Text = d.Subtitle, FontSize = 13, Foreground = muted, Margin = new Thickness(16, 11, 0, 0) });
            DockPanel.SetDock(hdrL, Dock.Left);
            hdr.Children.Add(hdrL);
            hdr.Children.Add(new TextBlock { Text = d.SavedFile.Length > 0 ? "Saved  " + d.SavedFile : "", FontSize = 12, Foreground = muted, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center });
            Grid.SetRow(hdr, 0);
            root.Children.Add(hdr);

            // Hero KPI row
            var kpi = new Grid { Margin = new Thickness(0, 0, 0, 16) };
            for (int i = 0; i < 5; i++) kpi.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            AddKpiCell(kpi, 0, "MEDIAN FPS", d.MedianFps > 0 ? d.MedianFps.ToString("0.0") : "—", crimson, 38);
            AddKpiCell(kpi, 1, "AVERAGE FPS", d.AvgFps > 0 ? d.AvgFps.ToString("0.0") : "—", Brushes.White, 17);
            AddKpiCell(kpi, 2, "1% LOW FPS", d.Low1Fps > 0 ? d.Low1Fps.ToString("0.0") : "—", Brushes.White, 17);
            AddKpiCell(kpi, 3, "FRAMES OVER 50 MS", d.Over50.ToString(), Brushes.White, 17);
            AddKpiCell(kpi, 4, "FRAMES OVER 100 MS", d.Over100.ToString(), Brushes.White, 17);
            Grid.SetRow(kpi, 1);
            root.Children.Add(kpi);

            // Main body: 2 left stacked charts + right metrics/histogram/table/sysinfo
            var body = new Grid { Margin = new Thickness(0, 0, 0, 16) };
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.42, GridUnitType.Star) });
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(24) });
            body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.0, GridUnitType.Star) });

            // Left stacked charts
            var leftGrid = new Grid();
            leftGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
            leftGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(14) });
            leftGrid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });

            var ftDock = new DockPanel();
            var ftHdr = new DockPanel { Margin = new Thickness(0, 0, 0, 6) };
            ftHdr.Children.Add(new TextBlock { Text = "Frame time (ms)", FontSize = 13, FontWeight = FontWeights.Bold });
            ftHdr.Children.Add(new TextBlock { Text = "p5–p95 band  •  500 ms trailing mean", FontSize = 12, Foreground = muted, HorizontalAlignment = HorizontalAlignment.Right });
            DockPanel.SetDock(ftHdr, Dock.Top);
            ftDock.Children.Add(ftHdr);
            ftDock.Children.Add(BuildDetailedLineChart(d.FrameMs, false, crimson, Brushes.White, amber, line, muted));
            Grid.SetRow(ftDock, 0);
            leftGrid.Children.Add(ftDock);

            var smDock = new DockPanel();
            var smHdr = new DockPanel { Margin = new Thickness(0, 0, 0, 6) };
            smHdr.Children.Add(new TextBlock { Text = "Trailing mean & stability (ms)", FontSize = 13, FontWeight = FontWeights.Bold });
            smHdr.Children.Add(new TextBlock { Text = string.Format("avg {0:0.0}  •  p50 {1:0.0}  •  p95 {2:0.0}", (d.AvgFps > 0 ? 1000.0 / d.AvgFps : 0), d.P50Ms, d.P95Ms), FontSize = 12, Foreground = pink, HorizontalAlignment = HorizontalAlignment.Right });
            DockPanel.SetDock(smHdr, Dock.Top);
            smDock.Children.Add(smHdr);
            smDock.Children.Add(BuildDetailedLineChart(d.FrameMs, true, crimson, Brushes.White, amber, line, muted));
            Grid.SetRow(smDock, 2);
            leftGrid.Children.Add(smDock);

            Grid.SetColumn(leftGrid, 0);
            body.Children.Add(leftGrid);

            // Right column
            var rightStack = new StackPanel();
            var miniGrid = new Grid { Margin = new Thickness(0, 0, 0, 14) };
            for (int i = 0; i < 4; i++) miniGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            AddMiniStat(miniGrid, 0, card, line, muted, "P99 FRAME TIME", d.P99Ms > 0 ? d.P99Ms.ToString("0.0") + " ms" : "—");
            AddMiniStat(miniGrid, 1, card, line, muted, "MAX FRAME TIME", d.MaxMs > 0 ? d.MaxMs.ToString("0.0") + " ms" : "—");
            AddMiniStat(miniGrid, 2, card, line, muted, "PEAK VRAM", d.PeakVramMb > 0 ? (d.PeakVramMb / 1024.0).ToString("0.0") + " GiB" : "—");
            AddMiniStat(miniGrid, 3, card, line, muted, "RAM SPILL", d.PeakSharedMb + " MB");
            rightStack.Children.Add(miniGrid);

            // Histogram header + chart
            var histHdr = new DockPanel { Margin = new Thickness(0, 0, 0, 4) };
            histHdr.Children.Add(new TextBlock { Text = "Frame time distribution (ms)", FontSize = 13, FontWeight = FontWeights.Bold });
            histHdr.Children.Add(new TextBlock { Text = d.FrameMs.Count + " intervals", FontSize = 12, Foreground = muted, HorizontalAlignment = HorizontalAlignment.Right });
            rightStack.Children.Add(histHdr);

            var histSub = new DockPanel { Margin = new Thickness(0, 0, 0, 6) };
            var subL = new StackPanel { Orientation = Orientation.Horizontal };
            subL.Children.Add(new TextBlock { Text = string.Format("p50 {0:0.0}", d.P50Ms), FontSize = 11, Foreground = pink, Margin = new Thickness(0, 0, 10, 0) });
            subL.Children.Add(new TextBlock { Text = string.Format("p99 {0:0.0}", d.P99Ms), FontSize = 11, Foreground = amber, Margin = new Thickness(0, 0, 10, 0) });
            subL.Children.Add(new TextBlock { Text = "Outliers in amber", FontSize = 11, Foreground = muted });
            DockPanel.SetDock(subL, Dock.Left);
            histSub.Children.Add(subL);
            histSub.Children.Add(new TextBlock { Text = "Max " + d.MaxMs.ToString("0.0") + " ms", FontSize = 11, Foreground = amber, HorizontalAlignment = HorizontalAlignment.Right });
            rightStack.Children.Add(histSub);

            rightStack.Children.Add(BuildDetailedHistogram(d.FrameMs, d.P5Ms, d.P50Ms, d.P99Ms, crimson, pink, amber, line, muted));

            // Driving vs. combat table
            var dvc = d.Zones.FirstOrDefault(z => z.Name.Equals("Driving", StringComparison.OrdinalIgnoreCase) || z.Name.Equals("Escape", StringComparison.OrdinalIgnoreCase));
            var cbt = d.Zones.FirstOrDefault(z => z.Name.Equals("Combat", StringComparison.OrdinalIgnoreCase) || z.Name.Equals("C4", StringComparison.OrdinalIgnoreCase));
            var tbl = new Grid { Margin = new Thickness(0, 18, 0, 16) };
            tbl.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.6, GridUnitType.Star) });
            tbl.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            tbl.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            tbl.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            for (int r = 0; r < 3; r++) tbl.RowDefinitions.Add(new RowDefinition { Height = new GridLength(24) });
            AddTblCell(tbl, 0, 0, "Driving vs. combat", Brushes.White, true, HorizontalAlignment.Left);
            AddTblCell(tbl, 0, 1, "AVG FPS", muted, false, HorizontalAlignment.Right);
            AddTblCell(tbl, 0, 2, "1% LOW", muted, false, HorizontalAlignment.Right);
            AddTblCell(tbl, 0, 3, "WORST MS", muted, false, HorizontalAlignment.Right);
            AddTblCell(tbl, 1, 0, "Driving", muted, false, HorizontalAlignment.Left);
            AddTblCell(tbl, 1, 1, dvc != null ? dvc.AvgFps.ToString("0.0") : "—", Brushes.White, true, HorizontalAlignment.Right);
            AddTblCell(tbl, 1, 2, dvc != null ? dvc.Low1Fps.ToString("0.0") : "—", Brushes.White, true, HorizontalAlignment.Right);
            AddTblCell(tbl, 1, 3, dvc != null ? dvc.MaxMs.ToString("0.0") : "—", Brushes.White, true, HorizontalAlignment.Right);
            AddTblCell(tbl, 2, 0, "Combat", muted, false, HorizontalAlignment.Left);
            AddTblCell(tbl, 2, 1, cbt != null ? cbt.AvgFps.ToString("0.0") : "—", Brushes.White, true, HorizontalAlignment.Right);
            AddTblCell(tbl, 2, 2, cbt != null ? cbt.Low1Fps.ToString("0.0") : "—", Brushes.White, true, HorizontalAlignment.Right);
            AddTblCell(tbl, 2, 3, cbt != null ? cbt.MaxMs.ToString("0.0") : "—", Brushes.White, true, HorizontalAlignment.Right);
            rightStack.Children.Add(tbl);

            // System info & Settings side by side
            var sysGrid = new Grid();
            sysGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.3, GridUnitType.Star) });
            sysGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(16) });
            sysGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

            var si = new StackPanel();
            si.Children.Add(new TextBlock { Text = "System info", FontSize = 12, FontWeight = FontWeights.Bold, Margin = new Thickness(0, 0, 0, 4) });
            si.Children.Add(SysLine("CPU", d.CpuName, muted));
            si.Children.Add(SysLine("GPU", d.GpuName, muted));
            si.Children.Add(SysLine("Kernel", d.OsKernel, muted));
            Grid.SetColumn(si, 0);
            sysGrid.Children.Add(si);

            var sg = new StackPanel();
            sg.Children.Add(new TextBlock { Text = "Settings", FontSize = 12, FontWeight = FontWeights.Bold, Margin = new Thickness(0, 0, 0, 4) });
            sg.Children.Add(SysLine("Output", d.Resolution, muted));
            sg.Children.Add(SysLine("Upscaler", d.Upscaler, muted));
            sg.Children.Add(SysLine("Frame gen.", d.FrameGen, muted));
            Grid.SetColumn(sg, 2);
            sysGrid.Children.Add(sg);
            rightStack.Children.Add(sysGrid);

            Grid.SetColumn(rightStack, 2);
            body.Children.Add(rightStack);
            Grid.SetRow(body, 2);
            root.Children.Add(body);

            // Zone timeline strip (alternating crimson/white like WingVIn)
            var zoneGrid = new Grid { Margin = new Thickness(0, 0, 0, 18) };
            if (d.Zones.Count > 0)
            {
                for (int i = 0; i < d.Zones.Count; i++)
                {
                    zoneGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    var z = d.Zones[i];
                    var zp = new StackPanel { Margin = new Thickness(0, 0, i == d.Zones.Count - 1 ? 0 : 4, 0) };
                    zp.Children.Add(new Rectangle { Height = 4, Fill = (i % 2 == 0) ? crimson : Brushes.White });
                    zp.Children.Add(new TextBlock { Text = z.Name, FontSize = 12, FontWeight = FontWeights.SemiBold, Foreground = (i % 2 == 0) ? pink : Brushes.White, Margin = new Thickness(0, 5, 0, 0) });
                    zp.Children.Add(new TextBlock { Text = z.AvgFps.ToString("0.0") + " fps", FontSize = 11, Foreground = muted });
                    Grid.SetColumn(zp, i);
                    zoneGrid.Children.Add(zp);
                }
            }
            Grid.SetRow(zoneGrid, 3);
            root.Children.Add(zoneGrid);

            // Bottom buttons
            var btns = new DockPanel();
            var leftBtns = new StackPanel { Orientation = Orientation.Horizontal };
            var bBack = new Button { Content = "Back to game", Background = crimson, Foreground = Brushes.White, FontWeight = FontWeights.Bold, Padding = new Thickness(22, 9, 22, 9), BorderThickness = new Thickness(0), Cursor = System.Windows.Input.Cursors.Hand };
            bBack.Click += delegate { ResumeGameFromPause(); win.Close(); };
            leftBtns.Children.Add(bBack);
            var bAgain = new Button { Content = "Run again", Background = card, Foreground = Brushes.White, BorderBrush = line, BorderThickness = new Thickness(1), Padding = new Thickness(18, 9, 18, 9), Margin = new Thickness(10, 0, 0, 0), Cursor = System.Windows.Input.Cursors.Hand };
            bAgain.Click += delegate { ResumeGameFromPause(); win.Close(); if (running) StopRunningGame(); StartTimedBenchmark(); };
            leftBtns.Children.Add(bAgain);
            var bExit = new Button { Content = "Exit title", Background = card, Foreground = Brushes.White, BorderBrush = line, BorderThickness = new Thickness(1), Padding = new Thickness(18, 9, 18, 9), Margin = new Thickness(10, 0, 0, 0), Cursor = System.Windows.Input.Cursors.Hand };
            bExit.Click += delegate { ResumeGameFromPause(); win.Close(); if (running) StopRunningGame(); };
            leftBtns.Children.Add(bExit);
            if (IsDevAdvisorEnabled() && !string.IsNullOrEmpty(d.ReportPath) && File.Exists(d.ReportPath))
            {
                var bAdv = new Button { Content = "Open Dev Advisor", Background = card, Foreground = Brushes.White, BorderBrush = line, BorderThickness = new Thickness(1), Padding = new Thickness(16, 9, 16, 9), Margin = new Thickness(10, 0, 0, 0), Cursor = System.Windows.Input.Cursors.Hand };
                bAdv.Click += delegate { OpenInBrowser(d.ReportPath); };
                leftBtns.Children.Add(bAdv);
            }
            DockPanel.SetDock(leftBtns, Dock.Left);
            btns.Children.Add(leftBtns);
            btns.Children.Add(new TextBlock { Text = "Esc to return to game", FontSize = 12, Foreground = muted, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center });
            Grid.SetRow(btns, 4);
            root.Children.Add(btns);

            win.Content = root;
            win.KeyDown += delegate(object s, System.Windows.Input.KeyEventArgs e)
            {
                if (e.Key == System.Windows.Input.Key.Escape) { ResumeGameFromPause(); win.Close(); }
            };
            PauseGameForReport();
            win.Show();
        }

        static void AddTblCell(Grid g, int row, int col, string text, Brush fg, bool bold, HorizontalAlignment align)
        {
            var tb = new TextBlock { Text = text, FontSize = 12, Foreground = fg, FontWeight = bold ? FontWeights.SemiBold : FontWeights.Normal, HorizontalAlignment = align, VerticalAlignment = VerticalAlignment.Center };
            Grid.SetRow(tb, row);
            Grid.SetColumn(tb, col);
            g.Children.Add(tb);
        }

        static UIElement SysLine(string key, string val, Brush muted)
        {
            var dp = new DockPanel { Margin = new Thickness(0, 1, 0, 1) };
            var k = new TextBlock { Text = key, FontSize = 11, Foreground = muted, Width = 62 };
            DockPanel.SetDock(k, Dock.Left);
            dp.Children.Add(k);
            dp.Children.Add(new TextBlock { Text = val, FontSize = 11, FontWeight = FontWeights.SemiBold, TextTrimming = TextTrimming.CharacterEllipsis });
            return dp;
        }

        static void AddKpiCell(Grid g, int col, string label, string val, Brush valColor, double size)
        {
            var sp = new StackPanel { VerticalAlignment = VerticalAlignment.Bottom };
            sp.Children.Add(new TextBlock { Text = label, FontSize = 10, Foreground = new SolidColorBrush(Color.FromRgb(160, 152, 156)) });
            sp.Children.Add(new TextBlock { Text = val, FontSize = size, FontWeight = FontWeights.Bold, Foreground = valColor, Margin = new Thickness(0, 2, 0, 0) });
            Grid.SetColumn(sp, col);
            g.Children.Add(sp);
        }

        static void AddMiniStat(Grid g, int col, Brush bg, Brush border, Brush muted, string label, string val)
        {
            var b = new Border { Background = bg, BorderBrush = border, BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(4), Padding = new Thickness(10, 8, 10, 8), Margin = new Thickness(0, 0, col == 3 ? 0 : 6, 0) };
            var sp = new StackPanel();
            sp.Children.Add(new TextBlock { Text = label, FontSize = 10, Foreground = muted });
            sp.Children.Add(new TextBlock { Text = val, FontSize = 14, FontWeight = FontWeights.Bold, Margin = new Thickness(0, 2, 0, 0) });
            b.Child = sp;
            Grid.SetColumn(b, col);
            g.Children.Add(b);
        }

        static FrameworkElement BuildDetailedLineChart(List<double> samples, bool trailingMode, Brush crimson, Brush white, Brush amber, Brush gridLine, Brush muted)
        {
            var canvas = new Canvas { ClipToBounds = true, MinHeight = 160 };
            canvas.SizeChanged += delegate
            {
                canvas.Children.Clear();
                double w = canvas.ActualWidth, h = canvas.ActualHeight;
                if (w < 60 || h < 50) return;

                double padL = 28, padB = 18;
                double cw = w - padL, ch = h - padB;
                double minMs = 10, maxMs = 70;
                if (samples.Count >= 5)
                {
                    var s = new List<double>(samples);
                    s.Sort();
                    minMs = Math.Floor(Math.Max(0, s[(int)(s.Count * 0.02)] - 4) / 5.0) * 5.0;
                    maxMs = Math.Ceiling(Math.Min(120, Math.Max(minMs + 25, s[(int)(s.Count * 0.98)] + 6)) / 5.0) * 5.0;
                }
                double span = Math.Max(10, maxMs - minMs);

                // Grid & Y labels
                for (int i = 0; i <= 3; i++)
                {
                    double y = ch * i / 3.0;
                    canvas.Children.Add(new Line { X1 = padL, X2 = w, Y1 = y, Y2 = y, Stroke = gridLine, StrokeThickness = 1 });
                    var tb = new TextBlock { Text = (maxMs - span * i / 3.0).ToString("0"), FontSize = 10, Foreground = muted };
                    Canvas.SetLeft(tb, 2);
                    Canvas.SetTop(tb, Math.Max(0, y - 7));
                    canvas.Children.Add(tb);
                }

                // Vertical time ticks (0s .. Ns)
                double estSec = samples.Count > 0 ? samples.Count / 30.0 : 90;
                for (int i = 0; i <= 4; i++)
                {
                    double x = padL + cw * i / 4.0;
                    canvas.Children.Add(new Line { X1 = x, X2 = x, Y1 = 0, Y2 = ch, Stroke = gridLine, StrokeThickness = 0.7 });
                    var tx = new TextBlock { Text = (estSec * i / 4.0).ToString("0") + " s", FontSize = 10, Foreground = muted };
                    Canvas.SetLeft(tx, Math.Min(w - 28, x - 6));
                    Canvas.SetTop(tx, ch + 3);
                    canvas.Children.Add(tx);
                }

                if (samples.Count < 2) return;

                var poly = new Polyline { Stroke = trailingMode ? white : crimson, StrokeThickness = trailingMode ? 1.5 : 1.0 };
                var meanPoly = trailingMode ? new Polyline { Stroke = crimson, StrokeThickness = 1.4 } : null;
                int step = Math.Max(1, samples.Count / 900);
                double ema = samples[0];
                for (int i = 0; i < samples.Count; i += step)
                {
                    double x = padL + (double)i / (samples.Count - 1) * cw;
                    double v = samples[i];
                    ema = ema * 0.88 + v * 0.12;
                    double drawV = trailingMode ? v : v;
                    double y = ch - Math.Max(0, Math.Min(1, (drawV - minMs) / span)) * ch;
                    poly.Points.Add(new Point(x, y));
                    if (meanPoly != null)
                    {
                        double ym = ch - Math.Max(0, Math.Min(1, (ema - minMs) / span)) * ch;
                        meanPoly.Points.Add(new Point(x, ym));
                    }
                    if (!trailingMode && v > maxMs)
                        canvas.Children.Add(new Line { X1 = x, X2 = x, Y1 = 0, Y2 = 6, Stroke = amber, StrokeThickness = 1.4 });
                }
                canvas.Children.Add(poly);
                if (meanPoly != null) canvas.Children.Add(meanPoly);
            };
            return canvas;
        }

        static FrameworkElement BuildDetailedHistogram(List<double> samples, double p5, double p50, double p99, Brush crimson, Brush pink, Brush amber, Brush gridLine, Brush muted)
        {
            var canvas = new Canvas { Height = 200, ClipToBounds = true };
            canvas.SizeChanged += delegate
            {
                canvas.Children.Clear();
                double w = canvas.ActualWidth, h = canvas.ActualHeight;
                if (w < 60 || h < 60 || samples.Count < 5) return;
                double padB = 18;
                double ch = h - padB;
                int bins = 16;
                double lo = Math.Max(0, p5 - 4);
                double hi = Math.Max(lo + 20, Math.Min(120, p99 + 12));
                var counts = new int[bins];
                foreach (var v in samples)
                {
                    int idx = (int)((v - lo) / (hi - lo) * (bins - 1));
                    if (idx < 0) idx = 0;
                    if (idx >= bins) idx = bins - 1;
                    counts[idx]++;
                }
                int maxC = Math.Max(1, counts.Max());
                double bw = w / bins;
                for (int i = 0; i < bins; i++)
                {
                    double bh = Math.Max(2, (ch - 6) * counts[i] / maxC);
                    var r = new Rectangle
                    {
                        Width = Math.Max(2, bw - 2),
                        Height = bh,
                        Fill = (i == 0 || i == bins - 1) ? amber : crimson
                    };
                    Canvas.SetLeft(r, i * bw + 1);
                    Canvas.SetTop(r, ch - bh);
                    canvas.Children.Add(r);
                    if (i == 0 || i == 5 || i == 10 || i == bins - 1)
                    {
                        double val = lo + (hi - lo) * i / (bins - 1);
                        var tl = new TextBlock { Text = val.ToString("0"), FontSize = 10, Foreground = muted };
                        Canvas.SetLeft(tl, Math.Min(w - 20, i * bw + 1));
                        Canvas.SetTop(tl, ch + 2);
                        canvas.Children.Add(tl);
                    }
                }
                // p50 & p99 vertical marker lines
                double x50 = Math.Max(0, Math.Min(w, (p50 - lo) / (hi - lo) * w));
                double x99 = Math.Max(0, Math.Min(w, (p99 - lo) / (hi - lo) * w));
                canvas.Children.Add(new Line { X1 = x50, X2 = x50, Y1 = 0, Y2 = ch, Stroke = pink, StrokeThickness = 1.2 });
                canvas.Children.Add(new Line { X1 = x99, X2 = x99, Y1 = 0, Y2 = ch, Stroke = amber, StrokeThickness = 1.2 });
            };
            return canvas;
        }
    }
}
