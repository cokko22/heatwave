// WingVIn-style launcher pages for Heatwave: Mods, Saves, and Benchmarks.
// Compiled with Windows' .NET Framework 4 csc.exe (C# 5 compatible).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Heatwave
{
    sealed partial class Launcher
    {
        // ---- Mods page ----

        void ModsPage()
        {
            string modsDir = Path.Combine(home, "mods");
            string pluginsDir = Path.Combine(home, "bin", "plugins");
            string viseIni = Path.Combine(home, "bin", "vise.ini");
            string viseLog = Path.Combine(home, "bin", "vise.log");

            Box("VISE Plugin Host");
            bool hasVise = File.Exists(Path.Combine(home, "bin", "vise_core.dll")) && File.Exists(Path.Combine(home, "bin", "xinput1_4.dll"));
            string viseStatus = hasVise ? "Installed (xinput1_4.dll + vise_core.dll in bin\\)" : "Not installed";
            Row("VISE runtime", viseStatus, SmallBtn("Open bin\\", delegate { OpenDir(Path.Combine(home, "bin")); }));
            if (File.Exists(viseLog))
                Row("Last VISE log", "View plugin load status from the last launch.", SmallBtn("Open vise.log", delegate { OpenFile(viseLog); }));
            if (File.Exists(viseIni))
                Row("VISE settings", "Edit frame_gen_compat, overlays, and logging.", SmallBtn("Open vise.ini", delegate { OpenFile(viseIni); }));

            Box("VISE Plugins (bin\\plugins\\)");
            ListPluginFolder(pluginsDir, "VISE plugin (.asi)");

            Box("Mods (mods\\)");
            ListPluginFolder(modsDir, "Mod / ViceHook (.asi / .dll)");

            Box("Actions");
            var act = new StackPanel { Orientation = Orientation.Horizontal };
            act.Children.Add(SmallBtn("Refresh", delegate { Show("Mods"); }));
            var bMods = SmallBtn("Open mods\\", delegate { OpenDir(modsDir); });
            bMods.Margin = new Thickness(8, 0, 0, 0);
            act.Children.Add(bMods);
            var bPlug = SmallBtn("Open bin\\plugins\\", delegate { OpenDir(pluginsDir); });
            bPlug.Margin = new Thickness(8, 0, 0, 0);
            act.Children.Add(bPlug);
            Row("Manage folders", "Drop .asi files for VISE into bin\\plugins\\, or ViceHook mods into mods\\.", act);
        }

        void ListPluginFolder(string dir, string kind)
        {
            string disabledDir = Path.Combine(dir, ".disabled");
            var entries = new List<KeyValuePair<string, bool>>(); // fullPath -> enabled

            if (Directory.Exists(dir))
            {
                foreach (var f in Directory.GetFiles(dir))
                {
                    string ext = Path.GetExtension(f).ToLowerInvariant();
                    if (ext == ".asi" || ext == ".dll")
                        entries.Add(new KeyValuePair<string, bool>(f, true));
                }
            }
            if (Directory.Exists(disabledDir))
            {
                foreach (var f in Directory.GetFiles(disabledDir))
                {
                    string ext = Path.GetExtension(f).ToLowerInvariant();
                    if (ext == ".asi" || ext == ".dll")
                        entries.Add(new KeyValuePair<string, bool>(f, false));
                }
            }

            if (entries.Count == 0)
            {
                Row("None found", "No .asi or .dll files in " + dir, new TextBlock { Text = "—", Foreground = Brush("Muted") });
                return;
            }

            foreach (var item in entries.OrderBy(e => Path.GetFileName(e.Key), StringComparer.OrdinalIgnoreCase))
            {
                string fullPath = item.Key;
                bool enabled = item.Value;
                string fileName = Path.GetFileName(fullPath);
                long kb = new FileInfo(fullPath).Length / 1024;
                string about = kind + "  •  " + kb + " KB  •  " + (enabled ? "Enabled" : "Disabled (.disabled\\)");

                var toggle = new Button { Style = (Style)Window.FindResource("Flip"), Tag = enabled ? "on" : "off", MinWidth = 70 };
                toggle.Content = new TextBlock { Text = enabled ? "On" : "Off", Foreground = Brush(enabled ? "Soft" : "Muted"), FontSize = 13 };
                toggle.Click += delegate
                {
                    try
                    {
                        if (enabled)
                        {
                            Directory.CreateDirectory(disabledDir);
                            string dest = Path.Combine(disabledDir, fileName);
                            if (File.Exists(dest)) File.Delete(dest);
                            File.Move(fullPath, dest);
                        }
                        else
                        {
                            Directory.CreateDirectory(dir);
                            string dest = Path.Combine(dir, fileName);
                            if (File.Exists(dest)) File.Delete(dest);
                            File.Move(fullPath, dest);
                        }
                        Say((enabled ? "Disabled " : "Enabled ") + fileName);
                        Show("Mods");
                    }
                    catch (Exception ex)
                    {
                        Say("Could not toggle " + fileName + ": " + ex.Message);
                    }
                };
                Row(fileName, about, toggle);
            }
        }

        // ---- Saves page ----

        static readonly string SaveSubPath = Path.Combine("7952987A", "saves", "0009000000000001", "00000000-0000-0000-0000-00007952987a");

        void SavesPage()
        {
            string hwSavesRoot = Path.Combine(home, "data", "7952987A", "saves");
            string hwProfile = Path.Combine(home, "data", SaveSubPath);

            Box("Heatwave Saves");
            if (Directory.Exists(hwProfile))
            {
                var dirs = Directory.GetDirectories(hwProfile).OrderBy(Path.GetFileName).ToArray();
                if (dirs.Length == 0)
                    Row("No containers", "Play once to create a save, or import from another port below.", new TextBlock { Text = "—", Foreground = Brush("Muted") });
                foreach (var d in dirs)
                {
                    string name = Path.GetFileName(d);
                    string shortName = name.Split('~')[0];
                    var latest = Directory.GetDirectories(d).Select(p => new DirectoryInfo(p)).OrderByDescending(p => p.LastWriteTime).FirstOrDefault();
                    string ver = latest != null ? latest.Name : "?";
                    string when = latest != null ? latest.LastWriteTime.ToString("yyyy-MM-dd HH:mm") : "unknown";
                    long bytes = latest != null ? latest.GetFiles().Sum(f => f.Length) : 0;
                    Row(shortName, "Version " + ver + "  •  " + (bytes / 1024) + " KB  •  " + when,
                        new TextBlock { Text = ver, Foreground = Brush("Soft"), FontWeight = FontWeights.SemiBold });
                }
            }
            else
            {
                Row("No saves yet", "Expected at " + hwSavesRoot, new TextBlock { Text = "Empty", Foreground = Brush("Muted") });
            }
            Row("Open saves folder", hwSavesRoot, SmallBtn("Open folder", delegate { OpenDir(hwSavesRoot); }));

            Box("Import Saves From Other Ports");
            var sources = new[]
            {
                new[] { "Coroq", Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Coroq", "data", "7952987A", "saves") },
                new[] { "WingVIn", Path.Combine(Path.GetDirectoryName(home.TrimEnd('\\', '/')), "WingVIn", "saves", "7952987A", "saves") },
                new[] { "AMER", Path.Combine(Path.GetDirectoryName(home.TrimEnd('\\', '/')), "AMER-v6.1.2-Win64", "data", "7952987A", "saves") },
                new[] { "Clancy", Path.Combine(Path.GetDirectoryName(home.TrimEnd('\\', '/')), "Clancy-2.0.1", "data", "7952987A", "saves") }
            };

            foreach (var src in sources)
            {
                string label = src[0];
                string srcRoot = src[1];
                string srcSarc = Path.Combine(srcRoot, "0009000000000001", "00000000-0000-0000-0000-00007952987a", "SARC0015~f3ad35e1a05a7da0");
                if (!Directory.Exists(srcRoot)) continue;

                string verInfo = "Found";
                if (Directory.Exists(srcSarc))
                {
                    var latest = Directory.GetDirectories(srcSarc).Select(p => new DirectoryInfo(p)).OrderByDescending(p => p.LastWriteTime).FirstOrDefault();
                    if (latest != null) verInfo = "Story save " + latest.Name + "  •  " + latest.LastWriteTime.ToString("yyyy-MM-dd HH:mm");
                }
                string capLabel = label;
                string capSrc = srcRoot;
                Row(label, verInfo, SmallBtn("Import", delegate { ImportSavesFrom(capLabel, capSrc, hwSavesRoot); }));
            }
        }

        void ImportSavesFrom(string label, string srcRoot, string dstRoot)
        {
            try
            {
                if (Directory.Exists(dstRoot))
                {
                    string bak = dstRoot + "-bak-" + DateTime.Now.ToString("yyyyMMdd-HHmmss");
                    CopyDirectory(dstRoot, bak);
                }
                CopyDirectory(srcRoot, dstRoot);
                Say("Imported saves from " + label + " (backup created).");
                Show("Saves");
            }
            catch (Exception ex)
            {
                Say("Save import failed: " + ex.Message);
            }
        }

        static void CopyDirectory(string sourceDir, string destinationDir)
        {
            Directory.CreateDirectory(destinationDir);
            foreach (var file in Directory.GetFiles(sourceDir))
            {
                string destFile = Path.Combine(destinationDir, Path.GetFileName(file));
                File.Copy(file, destFile, true);
            }
            foreach (var dir in Directory.GetDirectories(sourceDir))
            {
                string destSub = Path.Combine(destinationDir, Path.GetFileName(dir));
                CopyDirectory(dir, destSub);
            }
        }

        // ---- Benchmarks / Performance page ----

        static bool benchCancel;
        static System.Windows.Threading.DispatcherTimer benchTimer;
        static System.Windows.Threading.DispatcherTimer benchInputTimer;
        static int benchStep;

        void BenchmarksPage()
        {
            string logDir = Path.Combine(home, "logs");
            string benchDir = Path.Combine(logDir, "benchmarks");

            Box("Run & Global Defaults");
            var benchAct = new StackPanel { Orientation = Orientation.Horizontal };
            benchAct.Children.Add(SmallBtn("Run the benchmark...", delegate { OpenBenchmarkModal(); }));
            var bBenchDir = SmallBtn("Open benchmarks\\", delegate { OpenDir(benchDir); });
            bBenchDir.Margin = new Thickness(8, 0, 0, 0);
            benchAct.Children.Add(bBenchDir);
            var bLastRep = SmallBtn("Last visual report", delegate
            {
                string logDir2 = Path.Combine(home, "logs");
                var newest = Directory.Exists(logDir2)
                    ? Directory.GetFiles(logDir2, "bench-*.log").Select(p => new FileInfo(p)).OrderByDescending(f => f.LastWriteTime).FirstOrDefault()
                    : null;
                string lastLog = newest != null ? newest.FullName : "";
                string lastAdv = "";
                if (newest != null)
                {
                    string cand = Path.Combine(home, "logs", "benchmarks", "advisor-" + Path.GetFileNameWithoutExtension(newest.Name) + ".html");
                    if (!File.Exists(cand))
                        cand = Path.Combine(home, "logs", "benchmarks", "advisor-" + Path.GetFileNameWithoutExtension(newest.Name) + ".md");
                    if (File.Exists(cand)) lastAdv = cand;
                }
                ShowBenchmarkReportWindow(BuildVisualBenchmarkData(own.Get("bench_scenario") ?? "rush_hour", lastLog, lastAdv, false));
            });
            bLastRep.Margin = new Thickness(8, 0, 0, 0);
            benchAct.Children.Add(bLastRep);
            Row("Run benchmark", "Choose Route, Zones, Settings, Runs, Warm-up, and Note in one place.", benchAct);

            string bHist = (own.Get("performance_history") ?? "on").Trim().ToLowerInvariant();
            Choices("Performance history", "Append each finished benchmark result to logs\\benchmarks\\history.csv.", bHist,
                v => own.Set("performance_history", v), "on|On", "off|Off");

            string bWorldFps = (own.Get("bench_world_fps") ?? "default").Trim().ToLowerInvariant();
            Choices("Benchmark world FPS cap", "Override LARP_WORLD_FPS for benchmark runs only.", bWorldFps,
                v => own.Set("bench_world_fps", v), "default|Default", "30|30 fps", "60|60 fps");

            RenderDevAdvisorSection();

            Box("Saved Benchmark History");
            string csvPath = Path.Combine(benchDir, "history.csv");
            if (File.Exists(csvPath))
            {
                var histLines = File.ReadAllLines(csvPath).Skip(1).Reverse().Take(8).ToArray();
                if (histLines.Length == 0)
                    Row("No recorded runs", "Click 'Start benchmark' above to record your first run.", new TextBlock { Text = "—", Foreground = Brush("Muted") });
                foreach (var hl in histLines)
                {
                    var cols = hl.Split(',');
                    if (cols.Length >= 4)
                        Row(cols[0], string.Join("  •  ", cols.Skip(1)),
                            SmallBtn("Open CSV", delegate { OpenFile(csvPath); }));
                }
            }
            else
            {
                Row("No history yet", "Results will appear here after your first benchmark run.", new TextBlock { Text = "—", Foreground = Brush("Muted") });
            }

            Box("Recent Runs & Performance");

            if (!Directory.Exists(logDir))
            {
                Row("No logs yet", "Launch the game once to record performance diagnostics.", new TextBlock { Text = "—", Foreground = Brush("Muted") });
                return;
            }

            var logs = Directory.GetFiles(logDir, "*.log").Select(p => new FileInfo(p)).OrderByDescending(f => f.LastWriteTime).Take(8).ToArray();
            if (logs.Length == 0)
            {
                Row("No log files", logDir, new TextBlock { Text = "—", Foreground = Brush("Muted") });
                return;
            }

            foreach (var fi in logs)
            {
                string summary = SummarizeHeatwaveLog(fi.FullName, false);
                string capPath = fi.FullName;
                Row(fi.Name, fi.LastWriteTime.ToString("yyyy-MM-dd HH:mm") + "  •  " + (fi.Length / 1024) + " KB  •  " + summary,
                    SmallBtn("Open log", delegate { OpenFile(capPath); }));
            }

            Box("Tools");
            var act = new StackPanel { Orientation = Orientation.Horizontal };
            act.Children.Add(SmallBtn("Refresh", delegate { Show("Benchmarks"); }));
            var bOpen = SmallBtn("Open logs\\", delegate { OpenDir(logDir); });
            bOpen.Margin = new Thickness(8, 0, 0, 0);
            act.Children.Add(bOpen);
            Row("Logs directory", logDir, act);
        }

        [System.Runtime.InteropServices.DllImport("user32.dll")]
        static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);
        [System.Runtime.InteropServices.DllImport("user32.dll")]
        static extern void mouse_event(uint dwFlags, int dx, int dy, uint dwData, UIntPtr dwExtraInfo);
        [System.Runtime.InteropServices.DllImport("user32.dll")]
        static extern IntPtr GetForegroundWindow();
        [System.Runtime.InteropServices.DllImport("user32.dll")]
        static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

        const uint KEYEVENTF_KEYUP = 0x0002;
        const uint MOUSEEVENTF_MOVE = 0x0001;
        const uint MOUSEEVENTF_LEFTDOWN = 0x0002;
        const uint MOUSEEVENTF_LEFTUP = 0x0004;
        const uint MOUSEEVENTF_RIGHTDOWN = 0x0008;
        const uint MOUSEEVENTF_RIGHTUP = 0x0010;
        const byte VK_W = 0x57;
        const byte VK_A = 0x41;
        const byte VK_D = 0x44;

        [System.Runtime.InteropServices.DllImport("user32.dll")]
        static extern bool SetCursorPos(int X, int Y);
        [System.Runtime.InteropServices.DllImport("user32.dll")]
        static extern int GetSystemMetrics(int nIndex);

        static void ParkCursorOffscreen()
        {
            try
            {
                int w = GetSystemMetrics(0); // SM_CXSCREEN
                int h = GetSystemMetrics(1); // SM_CYSCREEN
                if (w > 0 && h > 0) SetCursorPos(w - 1, h - 1);
            }
            catch { }
        }

        static bool IsGameForeground()
        {
            try
            {
                IntPtr fg = GetForegroundWindow();
                if (fg == IntPtr.Zero) return false;
                uint pid;
                GetWindowThreadProcessId(fg, out pid);
                if (pid == 0) return false;
                var proc = Process.GetProcessById((int)pid);
                string n = proc.ProcessName.ToLowerInvariant();
                return n.StartsWith("larp") || n.StartsWith("game_scarlett");
            }
            catch { return false; }
        }

        static void ReleaseScenarioKeys()
        {
            try
            {
                keybd_event(VK_W, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
                keybd_event(VK_A, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
                keybd_event(VK_D, 0, KEYEVENTF_KEYUP, UIntPtr.Zero);
                mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, UIntPtr.Zero);
                mouse_event(MOUSEEVENTF_RIGHTUP, 0, 0, 0, UIntPtr.Zero);
            }
            catch { }
        }

        [System.Runtime.InteropServices.DllImport("user32.dll")]
        static extern uint MapVirtualKey(uint uCode, uint uMapType);
        [System.Runtime.InteropServices.DllImport("user32.dll")]
        static extern bool SetForegroundWindow(IntPtr hWnd);
        [System.Runtime.InteropServices.DllImport("user32.dll")]
        static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

        const byte VK_RETURN = 0x0D;
        const int SW_RESTORE = 9;
        static System.Windows.Threading.DispatcherTimer benchMenuTimer;
        static int benchMenuTicks;
        static long benchViseLogOffset;

        static long GetFileLengthSafe(string path)
        {
            try { return File.Exists(path) ? new FileInfo(path).Length : 0; }
            catch { return 0; }
        }

        static bool IsBenchActiveInLog(string viseLogPath)
        {
            try
            {
                if (!File.Exists(viseLogPath)) return false;
                using (var fs = new FileStream(viseLogPath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                {
                    if (fs.Length < benchViseLogOffset) benchViseLogOffset = 0; // log was truncated/recreated
                    fs.Seek(benchViseLogOffset, SeekOrigin.Begin);
                    using (var sr = new StreamReader(fs))
                    {
                        string line;
                        while ((line = sr.ReadLine()) != null)
                            if (line.IndexOf("[heatwave_bench] ACTIVE", StringComparison.OrdinalIgnoreCase) >= 0)
                                return true;
                    }
                }
            }
            catch { }
            return false;
        }

        static IntPtr FindGameWindow()
        {
            try
            {
                foreach (var p in Process.GetProcesses())
                {
                    string n = p.ProcessName.ToLowerInvariant();
                    if ((n.StartsWith("larp") || n.StartsWith("game_scarlett")) && p.MainWindowHandle != IntPtr.Zero)
                        return p.MainWindowHandle;
                }
            }
            catch { }
            return IntPtr.Zero;
        }

        static void SendEnterWithScanCode()
        {
            try
            {
                byte scan = (byte)MapVirtualKey(VK_RETURN, 0);
                if (scan == 0) scan = 0x1C;
                keybd_event(VK_RETURN, scan, 0, UIntPtr.Zero);
                System.Threading.Thread.Sleep(120);
                keybd_event(VK_RETURN, scan, KEYEVENTF_KEYUP, UIntPtr.Zero);
            }
            catch { }
        }

        void StartAutoEnterMenu()
        {
            if (benchMenuTimer != null) { benchMenuTimer.Stop(); benchMenuTimer = null; }
            benchMenuTicks = 0;
            string viseLog = Path.Combine(home, "bin", "vise.log");
            benchViseLogOffset = GetFileLengthSafe(viseLog);
            bool focusedOnce = false;
            benchMenuTimer = new System.Windows.Threading.DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
            benchMenuTimer.Tick += delegate
            {
                benchMenuTicks++;
                if (!running || benchCancel || benchMenuTicks > 180 || IsBenchActiveInLog(viseLog))
                {
                    if (benchMenuTimer != null) { benchMenuTimer.Stop(); benchMenuTimer = null; }
                    return;
                }
                if (!IsGameForeground())
                {
                    if (!focusedOnce)
                    {
                        IntPtr gw = FindGameWindow();
                        if (gw != IntPtr.Zero)
                        {
                            try { ShowWindow(gw, SW_RESTORE); SetForegroundWindow(gw); } catch { }
                            focusedOnce = true;
                        }
                    }
                    return;
                }
                // Send Enter with hardware scan code every ~4s until the world loads.
                if (benchMenuTicks >= 3 && (benchMenuTicks % 4 == 0))
                {
                    SendEnterWithScanCode();
                }
            };
            benchMenuTimer.Start();
        }

        static System.Windows.Threading.DispatcherTimer benchFireTimer;
        static long benchFireLogOffset;

        void StartAutoFireWatcher()
        {
            if (benchFireTimer != null) { benchFireTimer.Stop(); benchFireTimer = null; }
            string viseLog = Path.Combine(home, "bin", "vise.log");
            benchFireLogOffset = GetFileLengthSafe(viseLog);
            benchFireTimer = new System.Windows.Threading.DispatcherTimer { Interval = TimeSpan.FromMilliseconds(500) };
            benchFireTimer.Tick += delegate
            {
                if (!running || benchCancel)
                {
                    if (benchFireTimer != null) { benchFireTimer.Stop(); benchFireTimer = null; }
                    ReleaseScenarioKeys();
                    return;
                }
                if (!File.Exists(viseLog)) return;
                bool shouldFire = false;
                try
                {
                    using (var fs = new FileStream(viseLog, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                    {
                        if (fs.Length < benchFireLogOffset) benchFireLogOffset = 0;
                        if (fs.Length == benchFireLogOffset) return;
                        fs.Seek(benchFireLogOffset, SeekOrigin.Begin);
                        using (var sr = new StreamReader(fs))
                        {
                            string line;
                            while ((line = sr.ReadLine()) != null)
                                if (line.IndexOf("[heatwave_bench] FIRE", StringComparison.OrdinalIgnoreCase) >= 0)
                                    shouldFire = true;
                        }
                        benchFireLogOffset = fs.Length;
                    }
                }
                catch { return; }

                if (shouldFire && IsGameForeground())
                {
                    System.Threading.ThreadPool.QueueUserWorkItem(delegate
                    {
                        try
                        {
                            // Hold aim (RMB) and fire 4 short bursts (LMB) so the equipped gun shoots visibly.
                            mouse_event(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0, UIntPtr.Zero);
                            System.Threading.Thread.Sleep(250);
                            for (int i = 0; i < 4 && running && !benchCancel && IsGameForeground(); i++)
                            {
                                mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, UIntPtr.Zero);
                                System.Threading.Thread.Sleep(180);
                                mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, UIntPtr.Zero);
                                System.Threading.Thread.Sleep(180);
                            }
                            mouse_event(MOUSEEVENTF_RIGHTUP, 0, 0, 0, UIntPtr.Zero);
                        }
                        catch { ReleaseScenarioKeys(); }
                    });
                }
            };
            benchFireTimer.Start();
        }

        void StopBenchmarkAutomation()
        {
            if (benchTimer != null) { benchTimer.Stop(); benchTimer = null; }
            if (benchInputTimer != null) { benchInputTimer.Stop(); benchInputTimer = null; }
            if (benchMenuTimer != null) { benchMenuTimer.Stop(); benchMenuTimer = null; }
            if (benchFireTimer != null) { benchFireTimer.Stop(); benchFireTimer = null; }
            StopVirtualBenchPad();
            ReleaseScenarioKeys();
        }

        void StartScenarioInput(string scenario)
        {
            if (scenario != "auto_explore" && scenario != "stability") return;
            benchStep = 0;
            benchInputTimer = new System.Windows.Threading.DispatcherTimer { Interval = TimeSpan.FromMilliseconds(250) };
            benchInputTimer.Tick += delegate
            {
                if (!running || benchCancel || !IsGameForeground())
                {
                    ReleaseScenarioKeys();
                    return;
                }
                benchStep++;
                // Gentle continuous forward walk + smooth camera orbit to stream the world
                keybd_event(VK_W, 0, 0, UIntPtr.Zero);
                if (benchStep % 32 < 16)
                    mouse_event(MOUSEEVENTF_MOVE, 6, 0, 0, UIntPtr.Zero);
                else
                    mouse_event(MOUSEEVENTF_MOVE, -6, 0, 0, UIntPtr.Zero);
            };
            benchInputTimer.Start();
        }

        void StartTimedBenchmark()
        {
            if (running) { Say("A game is already running. Stop it first."); return; }
            benchCancel = false;
            int totalRuns = 1;
            int.TryParse((own.Get("bench_runs") ?? "1").Trim(), out totalRuns);
            if (totalRuns < 1) totalRuns = 1;
            if (totalRuns > 5) totalRuns = 5;
            bool warm = (own.Get("bench_warmup") ?? "off").Trim().ToLowerInvariant() == "on";
            RunBenchmarkStep(1, totalRuns, warm);
        }

        void RunBenchmarkStep(int runIndex, int totalRuns, bool warmFirst)
        {
            if (benchCancel) { Say("Benchmark queue cancelled."); return; }
            try
            {
                string benchDir = Path.Combine(home, "logs", "benchmarks");
                Directory.CreateDirectory(benchDir);
                string scenario = (own.Get("bench_scenario") ?? "rush_hour").Trim().ToLowerInvariant();
                bool allowFg = (own.Get("bench_allow_fg") ?? "off").Trim().ToLowerInvariant() == "on";
                if (scenario == "raw_no_fg") allowFg = false;
                bool saveHist = (own.Get("performance_history") ?? "on").Trim().ToLowerInvariant() == "on";
                int seconds = 900;
                int.TryParse((own.Get("bench_duration") ?? "900").Trim(), out seconds);
                if (scenario == "stability" && seconds < 900 && seconds != 0) seconds = 900;
                string worldFps = (own.Get("bench_world_fps") ?? "default").Trim().ToLowerInvariant();
                string cmd = own.Get("compiling") ?? "series-s.cmd";
                string launchPs1 = Path.Combine(home, "bin", "launch.ps1");
                if (!File.Exists(launchPs1)) { Say("bin\\launch.ps1 not found."); return; }

                string profileArgs = "";
                if (cmd.IndexOf("series-s", StringComparison.OrdinalIgnoreCase) >= 0) profileArgs += " -SeriesS";
                if (cmd.IndexOf("pro", StringComparison.OrdinalIgnoreCase) >= 0) profileArgs += " -Pro";

                var setParts = new List<string>();
                string settingsMode = (own.Get("bench_settings_mode") ?? "yours").Trim().ToLowerInvariant();
                if (settingsMode == "gpu")
                {
                    setParts.Add("LARP_RESOLUTION=3840x2160");
                    setParts.Add("LARP_UPSCALER=off");
                    setParts.Add("LARP_FRAME_GENERATION=off");
                    setParts.Add("LARP_FRAME_RATE=240");
                }
                else if (settingsMode == "cpu")
                {
                    setParts.Add("LARP_RESOLUTION=1280x720");
                    setParts.Add("LARP_UPSCALER=fsr");
                    setParts.Add("LARP_UPSCALER_SCALE=performance");
                    setParts.Add("LARP_FRAME_GENERATION=off");
                    setParts.Add("LARP_FRAME_RATE=240");
                }
                else if (!allowFg)
                {
                    setParts.Add("LARP_FRAME_GENERATION=off");
                }
                if (worldFps == "30" || worldFps == "60") setParts.Add("LARP_WORLD_FPS=" + worldFps);
                if (scenario == "rush_hour") { setParts.Add("LARP_CROWD_DENSITY=2"); setParts.Add("LARP_TRAFFIC_DENSITY=2"); }
                else if (scenario == "stability") { setParts.Add("LARP_CROWD_DENSITY=1.5"); setParts.Add("LARP_TRAFFIC_DENSITY=1.5"); }

                setParts.Add("LARP_D3D12_DRED=1");
                // Skip exact compute shader (IrradianceCache_GatherVBuffer_WithFar) causing reproducible
                // RDNA 4 GPU page fault (0x887A0006, op 5 command 25 of 92) during Garage warp.
                setParts.Add("LARP_SKIP_PIPELINES=b58eb3ca6ee46427");
                string benchLog = "bench-" + scenario + "-r" + runIndex + "-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + ".log";
                string runArgs = "-NoProfile -ExecutionPolicy Bypass -File \"" + launchPs1 + "\"" + profileArgs + " -Log \"" + benchLog + "\"";
                if (setParts.Count > 0) runArgs += " -Set \"" + string.Join(";", setParts) + "\"";

                string psCommand = warmFirst
                    ? "-NoProfile -ExecutionPolicy Bypass -Command \"& '" + launchPs1.Replace("'", "''") + "'" + profileArgs + " -Warm; if ($LASTEXITCODE -eq 0) { & '" + launchPs1.Replace("'", "''") + "'" + profileArgs + " -Log '" + benchLog + "'" + (setParts.Count > 0 ? " -Set '" + string.Join(";", setParts) + "'" : "") + " }\""
                    : runArgs;

                string zonesMode = (own.Get("bench_zones") ?? "full").Trim().ToLowerInvariant();
                string scriptsDir = Path.Combine(home, "bin", "scripts");
                string tmplFile = Path.Combine(scriptsDir, ".disabled", "heatwave_bench.luau");
                string activeScript = Path.Combine(scriptsDir, "heatwave_bench.luau");
                if (File.Exists(tmplFile))
                {
                    string scriptText = File.ReadAllText(tmplFile);
                    scriptText = Regex.Replace(scriptText, "(?m)^local SCENARIO = .*$", "local SCENARIO = \"" + scenario + "\"");
                    scriptText = Regex.Replace(scriptText, "(?m)^local ZONES = .*$", "local ZONES = \"" + zonesMode + "\"");
                    File.WriteAllText(activeScript, scriptText);
                }

                var psi = new ProcessStartInfo("powershell.exe", psCommand)
                {
                    WorkingDirectory = home,
                    UseShellExecute = false,
                    CreateNoWindow = true,
                    RedirectStandardInput = true,
                    RedirectStandardOutput = true,
                    RedirectStandardError = true
                };
                started = Process.Start(psi);
                said.Clear();
                started.OutputDataReceived += Printed;
                started.ErrorDataReceived += Printed;
                started.BeginOutputReadLine();
                started.BeginErrorReadLine();
                started.StandardInput.Close();
                startedAt = DateTime.UtcNow;
                seen = false;
                warming = false;
                Running(true);
                Progress(0.18, "Blue");
                string durLabel = seconds == 0 ? "unlimited" : (seconds >= 60 ? (seconds / 60) + "m" : seconds + "s");
                play.Content = "Bench " + runIndex + "/" + totalRuns;
                Say("Benchmark " + runIndex + "/" + totalRuns + " [" + scenario + "] (" + durLabel + ", FG:" + (allowFg ? "on" : "off") + ")");
                StartAutoEnterMenu();
                StartVirtualBenchPad(scenario);

                string fullLog = Path.Combine(home, "logs", benchLog);
                string csvPath = Path.Combine(benchDir, "history.csv");
                if (seconds > 0)
                {
                    string viseLogPath = Path.Combine(home, "bin", "vise.log");
                    bool worldLoaded = false;
                    int elapsedMeasured = 0;
                    benchTimer = new System.Windows.Threading.DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
                    benchTimer.Tick += delegate
                    {
                        if (!running || benchCancel)
                        {
                            StopBenchmarkAutomation();
                            return;
                        }
                        // Do not start counting the measured duration until the game world loads
                        // and heatwave_bench.luau logs [heatwave_bench] ACTIVE.
                        if (!worldLoaded)
                        {
                            if (!IsBenchActiveInLog(viseLogPath)) return;
                            worldLoaded = true;
                            Say("World loaded — measuring " + runIndex + "/" + totalRuns + " [" + scenario + "] (" + durLabel + ")");
                            play.Content = "Bench " + runIndex + "/" + totalRuns;
                        }
                        elapsedMeasured++;
                        if (elapsedMeasured < seconds) return;

                        StopBenchmarkAutomation();
                        // Do NOT force-close the game on the last run — show the WingVIn-style report window
                        // so the user can choose "Back to game", "Run again", or "Exit title".
                        string advisorPathOut = "";
                        if (saveHist)
                        {
                            try
                            {
                                if (!File.Exists(csvPath))
                                    File.WriteAllText(csvPath, "timestamp,scenario,run,duration,fg,result\r\n");
                                string result = File.Exists(fullLog) ? SummarizeHeatwaveLog(fullLog, true).Replace(",", ";") : "No log";
                                File.AppendAllText(csvPath, DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss") + "," + scenario + "," + runIndex + "/" + totalRuns + "," + durLabel + "," + (allowFg ? "on" : "off") + "," + result + "\r\n");
                                if (File.Exists(fullLog))
                                {
                                    var repDone = AnalyzeBenchmarkLog(fullLog, true);
                                    advisorPathOut = repDone.ReportPath ?? "";
                                    if (!string.IsNullOrEmpty(repDone.ReportPath))
                                    {
                                        string mdPath = System.IO.Path.ChangeExtension(repDone.ReportPath, ".md");
                                        System.Threading.ThreadPool.QueueUserWorkItem(delegate
                                        {
                                            try { File.AppendAllText(mdPath, FetchGitHubSuggestions(repDone), System.Text.Encoding.UTF8); } catch { }
                                        });
                                    }
                                }
                            }
                            catch { }
                        }
                        if (!benchCancel && runIndex < totalRuns)
                        {
                            if (running) StopRunningGame();
                            RunBenchmarkStep(runIndex + 1, totalRuns, false);
                        }
                        else
                        {
                            try
                            {
                                string activeScriptPath = Path.Combine(home, "bin", "scripts", "heatwave_bench.luau");
                                if (File.Exists(activeScriptPath)) File.Delete(activeScriptPath);
                            }
                            catch { }
                            Say("Benchmark finished (" + runIndex + "/" + totalRuns + "). Opening report...");
                            ShowBenchmarkReportWindow(BuildVisualBenchmarkData(scenario, fullLog, advisorPathOut, false));
                            if (tab == "Benchmarks") Show("Benchmarks");
                        }
                    };
                    benchTimer.Start();
                }
            }
            catch (Exception ex) { Say("Benchmark error: " + ex.Message); }
        }

        static string SummarizeHeatwaveLog(string path, bool includeLiveViseLog)
        {
            try
            {
                bool hung = false;
                string vram = null;
                string fg = null;
                foreach (var p in new[] { path, path + ".err" })
                {
                    if (!File.Exists(p)) continue;
                    using (var fs = new FileStream(p, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                    using (var sr = new StreamReader(fs))
                    {
                        string line;
                        while ((line = sr.ReadLine()) != null)
                        {
                            if (line.IndexOf("0x887A0006", StringComparison.OrdinalIgnoreCase) >= 0 || line.IndexOf("device removed", StringComparison.OrdinalIgnoreCase) >= 0)
                                hung = true;
                            if (line.IndexOf("the card's own in use", StringComparison.OrdinalIgnoreCase) >= 0)
                            {
                                var m = Regex.Match(line, @"in use (\d+) MB of a budget of (\d+) MB");
                                if (m.Success) vram = m.Groups[1].Value + "/" + m.Groups[2].Value + " MB VRAM";
                            }
                            if (fg == null && line.IndexOf("frame_generator=", StringComparison.OrdinalIgnoreCase) >= 0)
                            {
                                var m = Regex.Match(line, @"frame_generator=([a-z0-9]+)");
                                if (m.Success) fg = "FG:" + m.Groups[1].Value;
                            }
                        }
                    }
                }
                var parts = new List<string>();
                if (hung) parts.Add("GPU HUNG (0x887A0006)");
                else parts.Add("Clean / OK");
                if (fg != null) parts.Add(fg);
                if (vram != null) parts.Add(vram);
                string pkgRoot = Path.GetDirectoryName(Path.GetDirectoryName(path));
                string viseLog = pkgRoot != null ? Path.Combine(pkgRoot, "bin", "vise.log") : "";
                if (includeLiveViseLog && File.Exists(viseLog))
                {
                    try
                    {
                        string lastStats = null;
                        using (var fs = new FileStream(viseLog, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                        using (var sr = new StreamReader(fs))
                        {
                            string vl;
                            while ((vl = sr.ReadLine()) != null)
                                if (vl.IndexOf("[heatwave_bench] STATS", StringComparison.OrdinalIgnoreCase) >= 0)
                                    lastStats = vl;
                        }
                        if (lastStats != null)
                        {
                            var fm = Regex.Match(lastStats, @"avg_fps=([\d.]+)\s+low1_fps=([\d.]+)");
                            if (fm.Success) parts.Add("Avg:" + fm.Groups[1].Value + "fps 1%:" + fm.Groups[2].Value);
                        }
                    }
                    catch { }
                }
                return string.Join("  •  ", parts);
            }
            catch (Exception) { return "Could not read log"; }
        }

        // ---- Profiles & Import/Export page ----

        void ProfilesPage()
        {
            string profilesDir = Path.Combine(home, "profiles");
            Box("Built-In Presets");
            Row("Series S (8 GB Fast)", "1080p, FSR Quality, 2x FG, balanced VRAM-safe settings.",
                SmallBtn("Apply", delegate { ApplyPreset("series-s.cmd", "fsr", "quality", "fsr", "2x", "medium"); }));
            Row("Balanced (8 GB Quality)", "1080p, FSR Quality, 2x FG, medium-high picture.",
                SmallBtn("Apply", delegate { ApplyPreset("series-s.cmd", "fsr", "quality", "fsr", "2x", "high"); }));
            Row("WingVIn Match (Heavy)", "PS5 Pro-class lighting/BVH with FSR Quality (may exceed 8 GB VRAM).",
                SmallBtn("Apply", delegate { ApplyPreset("series-x-pro.cmd", "fsr", "quality", "fsr", "2x", "ultra"); }));

            Box("Saved Profiles");
            var nameBox = new TextBox { Width = 200, Height = 30, Background = Brush("Field"), Foreground = Brushes.White, BorderBrush = Brush("Line"), VerticalContentAlignment = VerticalAlignment.Center, Padding = new Thickness(8, 0, 8, 0), Text = "my-profile" };
            Row("Save current settings", "Snapshot heatwave.ini, options.ini, and settings.ini into a named profile.", WrapWithBtn(nameBox, "Save", delegate { SaveProfile(nameBox.Text); }));

            if (Directory.Exists(profilesDir))
            {
                var pDirs = Directory.GetDirectories(profilesDir).OrderBy(Path.GetFileName).ToArray();
                if (pDirs.Length == 0)
                    Row("No saved profiles", "Use 'Save current settings' above to create one.", new TextBlock { Text = "—", Foreground = Brush("Muted") });
                foreach (var pd in pDirs)
                {
                    string pname = Path.GetFileName(pd);
                    string capDir = pd;
                    string capName = pname;
                    var btns = new StackPanel { Orientation = Orientation.Horizontal };
                    btns.Children.Add(SmallBtn("Load", delegate { LoadProfile(capName, capDir); }));
                    var del = SmallBtn("Delete", delegate { DeleteProfile(capName, capDir); });
                    del.Margin = new Thickness(8, 0, 0, 0);
                    btns.Children.Add(del);
                    Row(pname, new DirectoryInfo(pd).LastWriteTime.ToString("yyyy-MM-dd HH:mm"), btns);
                }
            }

            Box("Import and Export");
            Row("Export configs (.zip)", "Exports heatwave.ini, options.ini, and settings.ini to your Desktop.",
                SmallBtn("Export", delegate { ExportConfigsZip(); }));
        }

        void ApplyPreset(string cmd, string upscaler, string quality, string fg, string rate, string bvh)
        {
            try
            {
                own.Set("compiling", cmd);
                own.Set("upscaler", upscaler);
                own.Set("upscaler_quality", quality);
                own.Set("frame_generation", fg);
                own.Set("frame_generation_rate", rate);
                string sPath = Path.Combine(home, "data", "7952987A", "settings.ini");
                if (File.Exists(sPath))
                {
                    var s = File.ReadAllText(sPath);
                    s = Regex.Replace(s, @"(?m)^bvh_quality\s*=.*$", "bvh_quality = " + bvh);
                    File.WriteAllText(sPath, s);
                }
                Say("Applied preset (" + upscaler + " " + quality + ", " + fg + " " + rate + ").");
                Show("Profiles");
            }
            catch (Exception ex) { Say("Preset error: " + ex.Message); }
        }

        void SaveProfile(string rawName)
        {
            string name = Regex.Replace((rawName ?? "").Trim(), @"[^a-zA-Z0-9_\- ]", "");
            if (name.Length == 0) { Say("Enter a valid profile name."); return; }
            try
            {
                string dir = Path.Combine(home, "profiles", name);
                Directory.CreateDirectory(dir);
                CopyIfExists(Path.Combine(home, "heatwave.ini"), Path.Combine(dir, "heatwave.ini"));
                CopyIfExists(Path.Combine(home, "options.ini"), Path.Combine(dir, "options.ini"));
                CopyIfExists(Path.Combine(home, "data", "7952987A", "settings.ini"), Path.Combine(dir, "settings.ini"));
                Say("Saved profile '" + name + "'.");
                Show("Profiles");
            }
            catch (Exception ex) { Say("Could not save profile: " + ex.Message); }
        }

        void LoadProfile(string name, string dir)
        {
            try
            {
                CopyIfExists(Path.Combine(dir, "heatwave.ini"), Path.Combine(home, "heatwave.ini"));
                CopyIfExists(Path.Combine(dir, "options.ini"), Path.Combine(home, "options.ini"));
                CopyIfExists(Path.Combine(dir, "settings.ini"), Path.Combine(home, "data", "7952987A", "settings.ini"));
                Say("Loaded profile '" + name + "'. Restart Heatwave to refresh all fields.");
            }
            catch (Exception ex) { Say("Could not load profile: " + ex.Message); }
        }

        void DeleteProfile(string name, string dir)
        {
            try
            {
                if (Directory.Exists(dir)) Directory.Delete(dir, true);
                Say("Deleted profile '" + name + "'.");
                Show("Profiles");
            }
            catch (Exception ex) { Say("Could not delete profile: " + ex.Message); }
        }

        void ExportConfigsZip()
        {
            try
            {
                string tmp = Path.Combine(Path.GetTempPath(), "hw-export-" + Guid.NewGuid().ToString("N"));
                Directory.CreateDirectory(tmp);
                CopyIfExists(Path.Combine(home, "heatwave.ini"), Path.Combine(tmp, "heatwave.ini"));
                CopyIfExists(Path.Combine(home, "options.ini"), Path.Combine(tmp, "options.ini"));
                CopyIfExists(Path.Combine(home, "data", "7952987A", "settings.ini"), Path.Combine(tmp, "settings.ini"));
                CopyIfExists(Path.Combine(home, "bin", "vise.ini"), Path.Combine(tmp, "vise.ini"));
                string dest = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),
                    "heatwave-config-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + ".zip");
                System.IO.Compression.ZipFile.CreateFromDirectory(tmp, dest);
                Directory.Delete(tmp, true);
                Say("Exported config archive to Desktop: " + Path.GetFileName(dest));
            }
            catch (Exception ex) { Say("Export failed: " + ex.Message); }
        }

        // ---- Diagnostics page ----

        void DiagnosticsPage()
        {
            Box("System & Runtime");
            Row("GPU VRAM detected", CardMemory > 0 ? CardMemory.ToString("0.0") + " GB" : "Unknown",
                new TextBlock { Text = SmallCard ? "Small (<10 GB)" : "Large", Foreground = Brush(SmallCard ? "Soft" : "Muted") });
            Row("OS Version", Environment.OSVersion.VersionString + (Environment.Is64BitOperatingSystem ? " (x64)" : ""),
                new TextBlock { Text = Environment.ProcessorCount + " threads", Foreground = Brush("Muted") });
            Row("SDL3 gamepad library", File.Exists(Path.Combine(home, "SDL3.dll")) ? "Present beside Heatwave.exe (DualSense/DS4/Switch ready)" : "Missing (XInput only)",
                new TextBlock { Text = File.Exists(Path.Combine(home, "SDL3.dll")) ? "Ready" : "Optional", Foreground = Brush("Soft") });

            string viseCore = Path.Combine(home, "bin", "vise_core.dll");
            string jq = Path.Combine(home, "bin", "plugins", "just-quit.asi");
            Row("VISE + Just Quit", File.Exists(viseCore) && File.Exists(jq) ? "Installed and active in bin\\plugins\\" : "Incomplete",
                new TextBlock { Text = File.Exists(viseCore) && File.Exists(jq) ? "OK" : "Check", Foreground = Brush("Soft") });

            Box("Save Diagnostic Report");
            Row("Bundle report (.zip)", "Packages logs, vise.log, and all INI configs to your Desktop (no game files or saves).",
                SmallBtn("Save report", delegate { SaveDiagnosticReport(); }));
        }

        void SaveDiagnosticReport()
        {
            try
            {
                string tmp = Path.Combine(Path.GetTempPath(), "hw-report-" + Guid.NewGuid().ToString("N"));
                Directory.CreateDirectory(tmp);
                CopyIfExists(Path.Combine(home, "heatwave.ini"), Path.Combine(tmp, "heatwave.ini"));
                CopyIfExists(Path.Combine(home, "options.ini"), Path.Combine(tmp, "options.ini"));
                CopyIfExists(Path.Combine(home, "data", "7952987A", "settings.ini"), Path.Combine(tmp, "settings.ini"));
                CopyIfExists(Path.Combine(home, "bin", "vise.ini"), Path.Combine(tmp, "vise.ini"));
                CopyIfExists(Path.Combine(home, "bin", "vise.log"), Path.Combine(tmp, "vise.log"));
                CopyIfExists(Path.Combine(home, "mods", "ViceHook.log"), Path.Combine(tmp, "ViceHook.log"));
                string logDir = Path.Combine(home, "logs");
                if (Directory.Exists(logDir))
                {
                    foreach (var fi in Directory.GetFiles(logDir, "*.log").Select(p => new FileInfo(p)).OrderByDescending(f => f.LastWriteTime).Take(3))
                        File.Copy(fi.FullName, Path.Combine(tmp, fi.Name), true);
                }
                string dest = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),
                    "heatwave-report-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + ".zip");
                System.IO.Compression.ZipFile.CreateFromDirectory(tmp, dest);
                Directory.Delete(tmp, true);
                Say("Saved diagnostic report to Desktop: " + Path.GetFileName(dest));
            }
            catch (Exception ex) { Say("Report failed: " + ex.Message); }
        }

        // ---- Appearance page ----

        void AppearancePage()
        {
            Box("Launcher Theme Accent");
            Row("Heatwave Blue", "Default Heatwave accent (#0F65F2).", SmallBtn("Apply", delegate { ApplyAccent("#0F65F2", "#191919", "Blue"); }));
            Row("WingVIn Crimson", "WingVIn-inspired deep wine & crimson accent.", SmallBtn("Apply", delegate { ApplyAccent("#D93848", "#1F1215", "Crimson"); }));
            Row("Emerald", "Clean emerald green accent.", SmallBtn("Apply", delegate { ApplyAccent("#2EA043", "#121A15", "Emerald"); }));
            Row("Violet", "Vice City midnight violet accent.", SmallBtn("Apply", delegate { ApplyAccent("#8B5CF6", "#17141F", "Violet"); }));
        }

        void WireBenchmarkModal()
        {
            var menuBtn = Find<Button>("PlayMenuBtn");
            var popup = Find<System.Windows.Controls.Primitives.Popup>("PlayPopup");
            if (menuBtn != null && popup != null)
                menuBtn.Click += delegate { popup.IsOpen = !popup.IsOpen; };

            var noMods = Find<Button>("MenuNoMods");
            if (noMods != null) noMods.Click += delegate
            {
                if (popup != null) popup.IsOpen = false;
                StartWithoutMods();
            };

            var mBench = Find<Button>("MenuBench");
            if (mBench != null) mBench.Click += delegate
            {
                if (popup != null) popup.IsOpen = false;
                OpenBenchmarkModal();
            };

            var bmWarm = Find<Button>("BmWarmup");
            if (bmWarm != null) bmWarm.Click += delegate { bmWarm.Tag = (bmWarm.Tag as string) == "on" ? "off" : "on"; UpdateBmEta(); };
            var bmNoPanel = Find<Button>("BmNoPanel");
            if (bmNoPanel != null) bmNoPanel.Click += delegate { bmNoPanel.Tag = (bmNoPanel.Tag as string) == "on" ? "off" : "on"; };
            var bmCancel = Find<Button>("BmCancel");
            if (bmCancel != null) bmCancel.Click += delegate { Find<Grid>("BenchModal").Visibility = Visibility.Collapsed; };
            var bmStart = Find<Button>("BmStart");
            if (bmStart != null) bmStart.Click += delegate { LaunchFromBenchmarkModal(); };
            var bmRuns = Find<ComboBox>("BmRuns");
            if (bmRuns != null) bmRuns.SelectionChanged += delegate { UpdateBmEta(); };
            var bmZones = Find<ComboBox>("BmZones");
            if (bmZones != null) bmZones.SelectionChanged += delegate { UpdateBmEta(); };
            var bmRoute = Find<ComboBox>("BmRoute");
            if (bmRoute != null) bmRoute.SelectionChanged += delegate { UpdateBmEta(); };
        }

        static void SelectComboByTag(ComboBox cb, string tag)
        {
            if (cb == null || string.IsNullOrEmpty(tag)) return;
            foreach (object obj in cb.Items)
            {
                var item = obj as ComboBoxItem;
                if (item != null && item.Tag != null && string.Equals(item.Tag.ToString(), tag, StringComparison.OrdinalIgnoreCase))
                {
                    cb.SelectedItem = item;
                    return;
                }
            }
        }

        void OpenBenchmarkModal()
        {
            SelectComboByTag(Find<ComboBox>("BmRoute"), (own.Get("bench_scenario") ?? "rush_hour").Trim());
            SelectComboByTag(Find<ComboBox>("BmZones"), (own.Get("bench_zones") ?? "full").Trim());
            SelectComboByTag(Find<ComboBox>("BmSettings"), (own.Get("bench_settings_mode") ?? "yours").Trim());
            SelectComboByTag(Find<ComboBox>("BmRuns"), (own.Get("bench_runs") ?? "1").Trim());
            var warm = Find<Button>("BmWarmup");
            if (warm != null) warm.Tag = (own.Get("bench_warmup") ?? "off").Trim().ToLowerInvariant() == "on" ? "on" : "off";
            var noPanel = Find<Button>("BmNoPanel");
            if (noPanel != null) noPanel.Tag = (own.Get("bench_no_panel") ?? "off").Trim().ToLowerInvariant() == "on" ? "on" : "off";
            var note = Find<TextBox>("BmNote");
            if (note != null) note.Text = (own.Get("bench_note") ?? "").Trim();
            UpdateBmEta();
            Find<Grid>("BenchModal").Visibility = Visibility.Visible;
        }

        static int ComputeRunSeconds(string route, string zones)
        {
            if (route == "stability") return 900; // 15 min looping Rush Hour
            if (route == "free_play") return 180; // 3 min manual baseline
            if (zones == "downtown") return 50;
            if (zones == "quick") return 95;
            return 140; // WingVIn Rush Hour 5 scenes: Garage(18) + Driving(32) + C4(16) + Combat(22) + Escape(45)
        }

        void UpdateBmEta()
        {
            var eta = Find<TextBlock>("BmEta");
            if (eta == null) return;
            var routeItem = Find<ComboBox>("BmRoute").SelectedItem as ComboBoxItem;
            var runsItem = Find<ComboBox>("BmRuns").SelectedItem as ComboBoxItem;
            var zonesItem = Find<ComboBox>("BmZones").SelectedItem as ComboBoxItem;
            string route = routeItem != null && routeItem.Tag != null ? routeItem.Tag.ToString() : "rush_hour";
            int runs = 1;
            if (runsItem != null && runsItem.Tag != null) int.TryParse(runsItem.Tag.ToString(), out runs);
            string zones = zonesItem != null && zonesItem.Tag != null ? zonesItem.Tag.ToString() : "full";
            int perRunSec = ComputeRunSeconds(route, zones);
            bool warm = (Find<Button>("BmWarmup").Tag as string) == "on";
            int perRunMin = Math.Max(1, (int)Math.Round(perRunSec / 60.0));
            int totalMin = Math.Max(1, (int)Math.Ceiling((runs * perRunSec) / 60.0)) + (warm ? 1 : 0);
            eta.Text = "About " + totalMin + " min (" + perRunMin + "m / run)";
        }

        static Window fullSplashWin;
        static System.Windows.Threading.DispatcherTimer fullSplashTimer;

        void ShowFullscreenBenchmarkSplash(string routeName, string runs, string zones, string profile)
        {
            CloseFullscreenBenchmarkSplash();
            var accent = (Brush)Window.Resources["Accent"];
            var stack = new StackPanel { HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center };
            stack.Children.Add(new TextBlock
            {
                Text = "HEATWAVE  •  BENCHMARK BEGINS",
                FontFamily = new FontFamily("Bahnschrift, Segoe UI"),
                FontSize = 16,
                FontWeight = FontWeights.Bold,
                Foreground = accent,
                HorizontalAlignment = HorizontalAlignment.Center
            });
            stack.Children.Add(new TextBlock
            {
                Text = routeName,
                FontFamily = new FontFamily("Bahnschrift, Segoe UI"),
                FontSize = 44,
                FontWeight = FontWeights.Bold,
                Foreground = Brushes.White,
                HorizontalAlignment = HorizontalAlignment.Center,
                Margin = new Thickness(0, 12, 0, 0)
            });
            stack.Children.Add(new TextBlock
            {
                Text = "Runs: " + runs + "   •   Zones: " + zones + "   •   Settings: " + profile.ToUpperInvariant(),
                FontSize = 16,
                Foreground = new SolidColorBrush(Color.FromRgb(196, 196, 196)),
                HorizontalAlignment = HorizontalAlignment.Center,
                Margin = new Thickness(0, 12, 0, 0)
            });
            var statusText = new TextBlock
            {
                Text = "Launching game now... (Press Esc to hide)",
                FontSize = 14,
                Foreground = new SolidColorBrush(Color.FromRgb(142, 142, 142)),
                HorizontalAlignment = HorizontalAlignment.Center,
                Margin = new Thickness(0, 26, 0, 0)
            };
            stack.Children.Add(statusText);
            stack.Children.Add(new ProgressBar
            {
                IsIndeterminate = true,
                Width = 380,
                Height = 5,
                Margin = new Thickness(0, 16, 0, 0),
                Background = new SolidColorBrush(Color.FromRgb(46, 46, 46)),
                Foreground = accent,
                BorderThickness = new Thickness(0)
            });

            fullSplashWin = new Window
            {
                WindowStyle = WindowStyle.None,
                WindowState = WindowState.Maximized,
                ResizeMode = ResizeMode.NoResize,
                Topmost = true,
                ShowInTaskbar = false,
                Background = new SolidColorBrush(Color.FromRgb(14, 14, 18)),
                Content = stack
            };
            fullSplashWin.KeyDown += delegate(object s, System.Windows.Input.KeyEventArgs e)
            {
                if (e.Key == System.Windows.Input.Key.Escape) CloseFullscreenBenchmarkSplash();
            };
            fullSplashWin.Show();

            // Show for 2.5 seconds then close automatically so the game window can take foreground cleanly.
            fullSplashTimer = new System.Windows.Threading.DispatcherTimer { Interval = TimeSpan.FromMilliseconds(2500) };
            fullSplashTimer.Tick += delegate { CloseFullscreenBenchmarkSplash(); };
            fullSplashTimer.Start();
        }

        static void CloseFullscreenBenchmarkSplash()
        {
            if (fullSplashTimer != null) { fullSplashTimer.Stop(); fullSplashTimer = null; }
            if (fullSplashWin != null) { try { fullSplashWin.Close(); } catch { } fullSplashWin = null; }
        }

        void LaunchFromBenchmarkModal()
        {
            var routeItem = Find<ComboBox>("BmRoute").SelectedItem as ComboBoxItem;
            var zonesItem = Find<ComboBox>("BmZones").SelectedItem as ComboBoxItem;
            var settingsItem = Find<ComboBox>("BmSettings").SelectedItem as ComboBoxItem;
            var runsItem = Find<ComboBox>("BmRuns").SelectedItem as ComboBoxItem;
            string route = routeItem != null && routeItem.Tag != null ? routeItem.Tag.ToString() : "rush_hour";
            string zones = zonesItem != null && zonesItem.Tag != null ? zonesItem.Tag.ToString() : "full";
            string profile = settingsItem != null && settingsItem.Tag != null ? settingsItem.Tag.ToString() : "yours";
            string runs = runsItem != null && runsItem.Tag != null ? runsItem.Tag.ToString() : "1";
            bool warm = (Find<Button>("BmWarmup").Tag as string) == "on";
            bool noPanel = (Find<Button>("BmNoPanel").Tag as string) == "on";
            string note = (Find<TextBox>("BmNote").Text ?? "").Trim();

            own.Set("bench_scenario", route);
            own.Set("bench_zones", zones);
            own.Set("bench_settings_mode", profile);
            own.Set("bench_runs", runs);
            own.Set("bench_warmup", warm ? "on" : "off");
            own.Set("bench_no_panel", noPanel ? "on" : "off");
            own.Set("bench_note", note.Replace(",", ";"));
            own.Set("bench_duration", ComputeRunSeconds(route, zones).ToString());
            own.Set("bench_allow_fg", profile == "yours" ? "on" : "off");

            Find<Grid>("BenchModal").Visibility = Visibility.Collapsed;
            ShowFullscreenBenchmarkSplash(routeItem != null ? routeItem.Content.ToString() : route, runs, zones, profile);
            StartTimedBenchmark();
        }

        void StartWithoutMods()
        {
            Say("Launching once without mods...");
            Start(false);
        }

        void ApplyAccent(string accentHex, string bgHex, string name)
        {
            try
            {
                Window.Resources["Accent"] = new SolidColorBrush((Color)ColorConverter.ConvertFromString(accentHex));
                Window.Resources["Blue"] = new SolidColorBrush((Color)ColorConverter.ConvertFromString(accentHex));
                Window.Resources["Bg"] = new SolidColorBrush((Color)ColorConverter.ConvertFromString(bgHex));
                Window.Background = new SolidColorBrush((Color)ColorConverter.ConvertFromString(bgHex));
                Find<Border>("Rail").Background = new SolidColorBrush((Color)ColorConverter.ConvertFromString(bgHex));
                own.Set("launcher_theme", name);
                Say("Switched theme to " + name + ".");
            }
            catch (Exception ex) { Say("Theme error: " + ex.Message); }
        }

        // ---- Helpers ----

        static void CopyIfExists(string src, string dst)
        {
            if (File.Exists(src)) File.Copy(src, dst, true);
        }

        FrameworkElement WrapWithBtn(FrameworkElement input, string btnText, Action onClick)
        {
            var sp = new StackPanel { Orientation = Orientation.Horizontal };
            sp.Children.Add(input);
            var b = SmallBtn(btnText, onClick);
            b.Margin = new Thickness(8, 0, 0, 0);
            sp.Children.Add(b);
            return sp;
        }

        [System.Runtime.InteropServices.DllImport("dwmapi.dll")]
        static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

        void AnimateTabSwitch(FrameworkElement page, TranslateTransform slide)
        {
            if (page == null) return;
            var ease = new System.Windows.Media.Animation.CubicEase { EasingMode = System.Windows.Media.Animation.EasingMode.EaseOut };
            var fadeAnim = new System.Windows.Media.Animation.DoubleAnimation(0.0, 1.0, TimeSpan.FromMilliseconds(220)) { EasingFunction = ease };
            page.BeginAnimation(UIElement.OpacityProperty, fadeAnim);
            if (slide != null)
            {
                var moveAnim = new System.Windows.Media.Animation.DoubleAnimation(12.0, 0.0, TimeSpan.FromMilliseconds(240)) { EasingFunction = ease };
                slide.BeginAnimation(TranslateTransform.YProperty, moveAnim);
            }
        }

        void ApplyRoundedCorners()
        {
            try
            {
                var hwnd = new System.Windows.Interop.WindowInteropHelper(Window).Handle;
                if (hwnd == IntPtr.Zero) return;
                // DWMWA_WINDOW_CORNER_PREFERENCE = 33, DWMWCP_ROUND = 2 (Windows 11 rounded corners)
                int pref = 2;
                DwmSetWindowAttribute(hwnd, 33, ref pref, sizeof(int));
            }
            catch { }
        }

        void ToggleMaximize()
        {
            if (Window.WindowState == WindowState.Maximized)
            {
                Window.MaxHeight = double.PositiveInfinity;
                Window.MaxWidth = double.PositiveInfinity;
                Window.WindowState = WindowState.Normal;
            }
            else
            {
                Window.MaxHeight = SystemParameters.WorkArea.Height + 14;
                Window.MaxWidth = SystemParameters.WorkArea.Width + 14;
                Window.WindowState = WindowState.Maximized;
            }
            UpdateMaximizeIcon();
        }

        void UpdateMaximizeIcon()
        {
            var btn = Find<Button>("Max");
            var icon = Find<System.Windows.Shapes.Path>("MaxIcon");
            var root = Find<Grid>("RootGrid");
            bool max = Window.WindowState == WindowState.Maximized;
            if (root != null)
                root.Margin = max ? new Thickness(7) : new Thickness(0);
            if (btn == null || icon == null) return;
            btn.ToolTip = max ? "Restore" : "Maximize";
            System.Windows.Automation.AutomationProperties.SetName(btn, max ? "Restore" : "Maximize");
            icon.Data = Geometry.Parse(max ? "M2,0 L7,0 L7,5 M0,2 L5,2 L5,7 L0,7 Z" : "M0,0 L7,0 L7,7 L0,7 Z");
        }

        void StopRunningGame()
        {
            benchCancel = true;
            StopBenchmarkAutomation();
            try
            {
                string activeScript = Path.Combine(home, "bin", "scripts", "heatwave_bench.luau");
                if (File.Exists(activeScript)) File.Delete(activeScript);
                string triggerFile = Path.Combine(home, "bin", "scripts", "bench_active.txt");
                if (File.Exists(triggerFile)) File.Delete(triggerFile);
            }
            catch { }
            try
            {
                if (started != null && !started.HasExited)
                {
                    try { started.Kill(); } catch { }
                }
                foreach (var name in new[] { "larp", "game_scarlett_master" })
                {
                    foreach (var p in Process.GetProcessesByName(name))
                    {
                        try { p.Kill(); } catch { }
                    }
                }
                Running(false);
                Say("Game stopped.");
            }
            catch (Exception ex) { Say("Could not stop game: " + ex.Message); }
        }

        void Say(string text) { Say(text, ""); }

        Button SmallBtn(string text, Action onClick)
        {
            var b = new Button { Style = (Style)Window.FindResource("Btn"), Content = text, Height = 32, MinWidth = 96, Padding = new Thickness(14, 0, 14, 0), FontSize = 13 };
            b.Click += delegate { onClick(); };
            return b;
        }

        void OpenDir(string dir)
        {
            try
            {
                Directory.CreateDirectory(dir);
                Process.Start(new ProcessStartInfo(dir) { UseShellExecute = true });
            }
            catch (Exception ex) { Say("Could not open folder: " + ex.Message); }
        }

        void OpenFile(string file)
        {
            try
            {
                if (File.Exists(file))
                    Process.Start(new ProcessStartInfo(file) { UseShellExecute = true });
            }
            catch (Exception ex) { Say("Could not open file: " + ex.Message); }
        }
    }
}
