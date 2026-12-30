// NoExcuse-FG (versodv/noexcuse-fg) integration for Heatwave Launcher.
// Downloads official releases directly onto the user's PC with SHA-256 verification,
// backs up stock AMD FSR FG DLL as .stock + fsr402_core.dll, disables NoExcuse's
// built-in overlay completely, and exposes all backend settings in 4 compact groups.
// Compiled with Windows' .NET Framework 4 csc.exe (C# 5 compatible).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Net;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace Heatwave
{
    sealed partial class Launcher
    {
        const string NoExcuseRepoApi = "https://api.github.com/repos/versodv/noexcuse-fg/releases/latest";
        const string NoExcuseRepoWeb = "https://github.com/versodv/noexcuse-fg/releases";
        const string NoExcuseFgDll = "amd_fidelityfx_framegeneration_dx12.dll";
        const string NoExcuseStockBak = "amd_fidelityfx_framegeneration_dx12.dll.stock";
        const string NoExcuseCoreDll = "fsr402_core.dll";
        const string NoExcuseIniName = "rdna3_mlfg.ini";

        bool noExcuseExpanded;
        bool noExcuseBusy;
        string noExcuseLatestTag = "";
        string noExcuseLastError = "";

        string FsrDir { get { return At(@"bin\fsr"); } }
        string NoExcuseIniPath { get { return Path.Combine(FsrDir, NoExcuseIniName); } }
        string NoExcuseLogPath { get { return Path.Combine(FsrDir, "rdna_mlfg.log"); } }
        string NoExcuseCsvPath { get { return Path.Combine(FsrDir, "rdna3_mlfg_pacing.csv"); } }
        bool NoExcuseInstalled
        {
            get
            {
                return File.Exists(Path.Combine(FsrDir, NoExcuseStockBak)) &&
                       File.Exists(Path.Combine(FsrDir, NoExcuseCoreDll));
            }
        }
        string NoExcuseInstalledVer { get { return (own.Get("noexcuse_fg_ver") ?? "").Trim(); } }

        // ---- rdna3_mlfg.ini reader/writer (always keeps NoExcuse overlay OFF) ----

        Dictionary<string, string> ReadNoExcuseIni()
        {
            var map = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            string p = NoExcuseIniPath;
            if (!File.Exists(p)) return map;
            try
            {
                foreach (var raw in File.ReadAllLines(p, Encoding.UTF8))
                {
                    string t = raw.Trim();
                    if (t.Length == 0 || t.StartsWith(";") || t.StartsWith("#") || t.StartsWith("[")) continue;
                    int eq = t.IndexOf('=');
                    if (eq <= 0) continue;
                    string k = t.Substring(0, eq).Trim();
                    string v = t.Substring(eq + 1).Trim();
                    map[k] = v;
                }
            }
            catch { }
            return map;
        }

        string GetNeVal(string key, string fallback)
        {
            var map = ReadNoExcuseIni();
            string v;
            return map.TryGetValue(key, out v) && v.Length > 0 ? v : fallback;
        }

        void SetNeVal(string key, string value)
        {
            try
            {
                Directory.CreateDirectory(FsrDir);
                string p = NoExcuseIniPath;
                var lines = File.Exists(p)
                    ? new List<string>(File.ReadAllLines(p, Encoding.UTF8))
                    : new List<string> { "; NoExcuse-FG config (managed by Heatwave — overlay disabled)", "[Settings]", "ConfigVersion=160" };

                // Always enforce overlay suppression on every write
                var updates = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
                {
                    { key, value },
                    { "FpsCounter", "0" },
                    { "BlockInputInMenu", "0" },
                    { "DebugPacingLines", "0" },
                    { "MenuKey", "0" },
                };

                var written = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
                bool hasSettingsSection = false;
                for (int i = 0; i < lines.Count; i++)
                {
                    string t = lines[i].Trim();
                    if (t.Equals("[Settings]", StringComparison.OrdinalIgnoreCase)) { hasSettingsSection = true; continue; }
                    if (t.StartsWith(";") || t.StartsWith("#") || t.StartsWith("[")) continue;
                    int eq = t.IndexOf('=');
                    if (eq <= 0) continue;
                    string k = t.Substring(0, eq).Trim();
                    string nv;
                    if (updates.TryGetValue(k, out nv))
                    {
                        lines[i] = k + "=" + nv;
                        written.Add(k);
                    }
                }
                if (!hasSettingsSection)
                    lines.Insert(0, "[Settings]");
                foreach (var kv in updates)
                {
                    if (!written.Contains(kv.Key))
                        lines.Add(kv.Key + "=" + kv.Value);
                }
                File.WriteAllLines(p, lines.ToArray(), new UTF8Encoding(false));
            }
            catch (Exception ex)
            {
                Say("Could not update rdna3_mlfg.ini: " + ex.Message);
            }
        }

        void EnforceNoExcuseOverlayOff()
        {
            SetNeVal("FpsCounter", "0");
        }

        // ---- Installer / Updater / Rollback ----

        static string ComputeSha256Hex(string path)
        {
            using (var sha = SHA256.Create())
            using (var fs = File.OpenRead(path))
            {
                var hash = sha.ComputeHash(fs);
                var sb = new StringBuilder(hash.Length * 2);
                for (int i = 0; i < hash.Length; i++) sb.Append(hash[i].ToString("x2"));
                return sb.ToString();
            }
        }

        void CheckNoExcuseUpdateAsync(Button statusBtn)
        {
            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    ServicePointManager.SecurityProtocol = (SecurityProtocolType)3072 | SecurityProtocolType.Tls;
                    var req = (HttpWebRequest)WebRequest.Create(NoExcuseRepoApi);
                    req.UserAgent = "Heatwave-Launcher";
                    req.Timeout = 10000;
                    using (var resp = (HttpWebResponse)req.GetResponse())
                    using (var sr = new StreamReader(resp.GetResponseStream(), Encoding.UTF8))
                    {
                        string json = sr.ReadToEnd();
                        var m = Regex.Match(json, "\"tag_name\"\\s*:\\s*\"([^\"]+)\"");
                        if (!m.Success) return;
                        string tag = m.Groups[1].Value.Trim();
                        noExcuseLatestTag = tag;
                        Window.Dispatcher.BeginInvoke(new Action(delegate
                        {
                            if (statusBtn == null) return;
                            string cur = NoExcuseInstalledVer;
                            if (!NoExcuseInstalled)
                            {
                                statusBtn.Content = "Install " + tag;
                                statusBtn.IsEnabled = true;
                            }
                            else if (!string.Equals(cur, tag, StringComparison.OrdinalIgnoreCase))
                            {
                                statusBtn.Content = "Update to " + tag;
                                statusBtn.IsEnabled = true;
                            }
                            else
                            {
                                statusBtn.Content = "Up to date (" + tag + ")";
                                statusBtn.IsEnabled = false;
                            }
                        }));
                    }
                }
                catch { }
            });
        }

        void StartNoExcuseInstallOrUpdate()
        {
            if (noExcuseBusy) return;
            if (GameRuns()) { Look(); return; }
            string targetDll = Path.Combine(FsrDir, NoExcuseFgDll);
            string stockBak = Path.Combine(FsrDir, NoExcuseStockBak);
            string coreDll = Path.Combine(FsrDir, NoExcuseCoreDll);
            if (!File.Exists(targetDll) && !File.Exists(stockBak))
            {
                Say("Stock AMD FSR FG DLL not found in bin\\fsr\\.");
                return;
            }
            noExcuseBusy = true;
            Say("Downloading latest NoExcuse-FG release from GitHub...");
            Show(tab);

            ThreadPool.QueueUserWorkItem(delegate
            {
                string tmpDir = Path.Combine(Path.GetTempPath(), "heatwave_noexcuse_" + Guid.NewGuid().ToString("N").Substring(0, 8));
                try
                {
                    ServicePointManager.SecurityProtocol = (SecurityProtocolType)3072 | SecurityProtocolType.Tls;
                    Directory.CreateDirectory(tmpDir);

                    var req = (HttpWebRequest)WebRequest.Create(NoExcuseRepoApi);
                    req.UserAgent = "Heatwave-Launcher";
                    req.Timeout = 15000;
                    string json;
                    using (var resp = (HttpWebResponse)req.GetResponse())
                    using (var sr = new StreamReader(resp.GetResponseStream(), Encoding.UTF8))
                        json = sr.ReadToEnd();

                    var mTag = Regex.Match(json, "\"tag_name\"\\s*:\\s*\"([^\"]+)\"");
                    if (!mTag.Success) throw new Exception("Could not read release tag.");
                    string tag = mTag.Groups[1].Value.Trim();

                    // Find main release zip (not optiscaler-plugin-*) and SHA256SUMS.txt directly from browser_download_url
                    string zipUrl = null, zipName = null, shaUrl = null;
                    var assetMatches = Regex.Matches(json, "\"browser_download_url\"\\s*:\\s*\"(https://[^\"]+/([^\"/]+))\"");
                    foreach (Match am in assetMatches)
                    {
                        string au = am.Groups[1].Value;
                        string an = am.Groups[2].Value;
                        if (Regex.IsMatch(an, "^noexcuse-fg-.*-release\\.zip$", RegexOptions.IgnoreCase))
                        {
                            zipName = an;
                            zipUrl = au;
                        }
                        else if (an.Equals("SHA256SUMS.txt", StringComparison.OrdinalIgnoreCase))
                        {
                            shaUrl = au;
                        }
                    }
                    if (string.IsNullOrEmpty(zipUrl)) throw new Exception("Release ZIP asset not found in " + tag);

                    string zipPath = Path.Combine(tmpDir, zipName);
                    using (var wc = new WebClient())
                    {
                        wc.Headers.Add("User-Agent", "Heatwave-Launcher");
                        wc.DownloadFile(zipUrl, zipPath);
                    }

                    // Verify SHA-256 when SHA256SUMS.txt is published
                    if (!string.IsNullOrEmpty(shaUrl))
                    {
                        string shaPath = Path.Combine(tmpDir, "SHA256SUMS.txt");
                        using (var wc = new WebClient())
                        {
                            wc.Headers.Add("User-Agent", "Heatwave-Launcher");
                            wc.DownloadFile(shaUrl, shaPath);
                        }
                        string actual = ComputeSha256Hex(zipPath);
                        string expected = null;
                        foreach (var line in File.ReadAllLines(shaPath))
                        {
                            if (line.IndexOf(zipName, StringComparison.OrdinalIgnoreCase) >= 0)
                            {
                                var parts = line.Trim().Split(new[] { ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries);
                                if (parts.Length > 0) expected = parts[0].Trim().ToLowerInvariant();
                                break;
                            }
                        }
                        if (!string.IsNullOrEmpty(expected) && !string.Equals(expected, actual, StringComparison.OrdinalIgnoreCase))
                            throw new Exception("SHA-256 checksum mismatch for " + zipName);
                    }

                    string extractDir = Path.Combine(tmpDir, "extract");
                    ZipFile.ExtractToDirectory(zipPath, extractDir);

                    string[] foundDlls = Directory.GetFiles(extractDir, NoExcuseFgDll, SearchOption.AllDirectories);
                    if (foundDlls.Length == 0) throw new Exception(NoExcuseFgDll + " not found inside release ZIP.");

                    // Safe atomic backup: preserve original stock AMD DLL once as .stock + fsr402_core.dll
                    Directory.CreateDirectory(FsrDir);
                    if (!File.Exists(stockBak) && File.Exists(targetDll))
                        File.Copy(targetDll, stockBak, false);
                    if (!File.Exists(coreDll) && File.Exists(stockBak))
                        File.Copy(stockBak, coreDll, true);

                    File.Copy(foundDlls[0], targetDll, true);

                    // Backup existing INI if present, seed defaults if absent, and force overlay OFF
                    if (File.Exists(NoExcuseIniPath))
                        File.Copy(NoExcuseIniPath, NoExcuseIniPath + ".bak", true);
                    else
                    {
                        string[] foundInis = Directory.GetFiles(extractDir, NoExcuseIniName, SearchOption.AllDirectories);
                        if (foundInis.Length > 0) File.Copy(foundInis[0], NoExcuseIniPath, true);
                    }
                    EnforceNoExcuseOverlayOff();

                    own.Set("noexcuse_fg_ver", tag);
                    noExcuseLatestTag = tag;
                    Window.Dispatcher.BeginInvoke(new Action(delegate
                    {
                        noExcuseBusy = false;
                        noExcuseLastError = "";
                        noExcuseExpanded = true;
                        Say("Installed NoExcuse-FG " + tag + " (overlay disabled). Stock FSR backed up.");
                        Show(tab);
                    }));
                }
                catch (Exception ex)
                {
                    Window.Dispatcher.BeginInvoke(new Action(delegate
                    {
                        noExcuseBusy = false;
                        noExcuseLastError = ex.Message;
                        Say("NoExcuse-FG install failed: " + ex.Message);
                        Show(tab);
                    }));
                }
                finally
                {
                    try { if (Directory.Exists(tmpDir)) Directory.Delete(tmpDir, true); } catch { }
                }
            });
        }

        void RestoreStockFsrFg()
        {
            if (GameRuns()) { Look(); return; }
            string targetDll = Path.Combine(FsrDir, NoExcuseFgDll);
            string stockBak = Path.Combine(FsrDir, NoExcuseStockBak);
            string coreDll = Path.Combine(FsrDir, NoExcuseCoreDll);
            try
            {
                if (File.Exists(stockBak))
                {
                    File.Copy(stockBak, targetDll, true);
                    File.Delete(stockBak);
                }
                if (File.Exists(coreDll)) File.Delete(coreDll);
                own.Set("noexcuse_fg_ver", null);
                noExcuseExpanded = false;
                Say("Restored stock AMD FSR Frame Generation DLL.");
                Show(tab);
            }
            catch (Exception ex)
            {
                Say("Restore failed: " + ex.Message);
            }
        }

        // ---- Organized collapsible UI inside Graphics -> Frame generation ----

        void NoExcuseFgSection()
        {
            bool installed = NoExcuseInstalled;
            string ver = NoExcuseInstalledVer;
            string status = noExcuseBusy
                ? "Downloading & verifying SHA-256..."
                : (installed
                    ? ((ver.Length > 0 ? ver : "Installed") + "  •  Overlay OFF (Heatwave F9 handles stats)")
                    : (noExcuseLastError.Length > 0
                        ? ("Install error: " + noExcuseLastError)
                        : "Not installed  •  Downloads official versodv/noexcuse-fg (SHA-256 verified, zero overlay)"));

            var bar = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            var installBtn = SmallBtn(installed ? "Check / Update" : "Install", delegate { StartNoExcuseInstallOrUpdate(); });
            installBtn.IsEnabled = !noExcuseBusy;
            bar.Children.Add(installBtn);

            if (installed)
            {
                var cfgBtn = SmallBtn(noExcuseExpanded ? "Hide settings" : "Settings", delegate { noExcuseExpanded = !noExcuseExpanded; Show(tab); });
                cfgBtn.Margin = new Thickness(8, 0, 0, 0);
                bar.Children.Add(cfgBtn);

                var restoreBtn = SmallBtn("Restore stock", delegate
                {
                    if (MessageBox.Show("Restore stock AMD FSR Frame Generation DLL and uninstall NoExcuse-FG?", "Restore stock FSR", MessageBoxButton.YesNo, MessageBoxImage.Question) == MessageBoxResult.Yes)
                        RestoreStockFsrFg();
                });
                restoreBtn.Margin = new Thickness(8, 0, 0, 0);
                bar.Children.Add(restoreBtn);
            }

            var repoBtn = SmallBtn("↗", delegate
            {
                try { Process.Start(new ProcessStartInfo(NoExcuseRepoWeb) { UseShellExecute = true }); }
                catch { }
            });
            repoBtn.MinWidth = 30;
            repoBtn.Padding = new Thickness(6, 4, 6, 4);
            repoBtn.Margin = new Thickness(8, 0, 0, 0);
            repoBtn.ToolTip = "Open versodv/noexcuse-fg releases";
            bar.Children.Add(repoBtn);

            Row("NoExcuse-FG (ML MFG)", status, bar);
            if (!noExcuseBusy && noExcuseLatestTag.Length == 0)
                CheckNoExcuseUpdateAsync(installBtn);

            if (!installed || !noExcuseExpanded) return;

            // Group 1: Multiplier & Pacing
            Box("NoExcuse-FG — Multiplier & Pacing");
            Choices("MFG mode", "Auto dynamically scales 1.0x–6.0x; fixed locks multiplier", GetNeVal("FrameGenMode", "AUTO").ToUpperInvariant(),
                v => { SetNeVal("FrameGenMode", v); if (v != "AUTO") SetNeVal("FrameGenMultiplier", v); },
                "AUTO|Auto (Dynamic)", "2|Fixed 2x", "3|Fixed 3x", "4|Fixed 4x", "5|Fixed 5x", "6|Fixed 6x");
            Choices("Adaptive fractional ratio", "Smooth 1.0x–6.0x ratio instead of integer steps", GetNeVal("DfgAdaptive", "1"),
                v => SetNeVal("DfgAdaptive", v), "1|On", "0|Off");
            Choices("Auto target FPS", "On: targets active monitor Hz / VRR ceiling", GetNeVal("DfgAuto", "1"),
                v => SetNeVal("DfgAuto", v), "1|Auto (Monitor Hz)", "0|Manual");
            Choices("Manual target FPS", "Used when Auto target FPS is Manual", GetNeVal("DfgTargetFps", "180"),
                v => SetNeVal("DfgTargetFps", v), "60|60", "120|120", "144|144", "165|165", "180|180", "240|240");
            Choices("VRR cap", "Auto syncs to Hz x 0.965; Off disables limiter for max throughput", GetNeVal("AutoVrrCap", "1"),
                v => SetNeVal("AutoVrrCap", v), "1|Auto (Hz x 0.965)", "2|Off (Uncapped)", "0|Manual Hz");
            Choices("Manual VRR Hz", "Used when VRR cap is Manual Hz", GetNeVal("ManualVrrHz", "144"),
                v => SetNeVal("ManualVrrHz", v), "60|60 Hz", "75|75 Hz", "120|120 Hz", "144|144 Hz", "165|165 Hz", "180|180 Hz", "240|240 Hz");
            Choices("Base FPS cap", "Optional real-frame cap before FG (0 = off)", GetNeVal("TargetBaseFps", "0"),
                v => SetNeVal("TargetBaseFps", v), "0|Off", "30|30", "40|40", "45|45", "60|60", "90|90", "120|120");

            // Group 2: Latency & Queue
            Box("NoExcuse-FG — Latency & Queue");
            Choices("QueueCut latency engine", "Adaptive render-queue trim (auto-yields if Anti-Lag 2 is active)", GetNeVal("QueueCut", "Auto"),
                v => SetNeVal("QueueCut", v), "Off|Off", "Auto|Auto (Balanced)", "Conservative|Conservative", "Aggressive|Aggressive");
            Choices("Tear-Free Mailbox", "Strip ALLOW_TEARING for tear-free non-VRR scanout", GetNeVal("TearFree", "0"),
                v => SetNeVal("TearFree", v), "0|Off (VRR/FreeSync)", "1|On (Mailbox)");
            Choices("Force sync pacing", "Disables async compute overlap if troubleshooting hitches", GetNeVal("ForceSyncPacing", "0"),
                v => SetNeVal("ForceSyncPacing", v), "0|Off (Async)", "1|On (Sync)");
            Choices("High-priority present queue", "Promote AMD swapchain queue to HIGH priority", GetNeVal("HighPriorityPresentQueue", "1"),
                v => SetNeVal("HighPriorityPresentQueue", v), "1|On", "0|Off");

            // Group 3: Image Quality & Artifact Guards
            Box("NoExcuse-FG — Image Quality & Guards");
            Choices("Upgrade FSR 3.1 to MLFG 4.0.2", "Preserves native HUDLess buffer while running MLFG", GetNeVal("UpgradeFsr31", "1"),
                v => SetNeVal("UpgradeFsr31", v), "1|On", "0|Off");
            Choices("HUD-Fix", "Transfer crisp HUD onto 3x–6x generated frames", GetNeVal("HudFix", "1"),
                v => SetNeVal("HudFix", v), "1|On", "0|Off");
            Choices("HUDLess buffer handling", "Auto protects against broken all-black HUDLess buffers", GetNeVal("DisableHudless", "0"),
                v => SetNeVal("DisableHudless", v), "0|Auto", "1|Force ignore", "2|Keep untouched");
            Choices("Depth-Aware MFG", "3D Z-buffer depth-cliff & parallax guard (+0.00–0.06 ms)", GetNeVal("DepthAwareMfg", "0"),
                v => SetNeVal("DepthAwareMfg", v), "0|Off", "1|On");
            Choices("Halo Guard (FgGuardMfg)", "Bidirectional foreground/head guard on fast pans (+0.12–0.49 ms)", GetNeVal("FgGuardMfg", "0"),
                v => SetNeVal("FgGuardMfg", v), "0|Off", "1|On");
            Choices("Anti-Ghost MFG", "Forward-backward flow & disocclusion snap (+0.00–0.08 ms)", GetNeVal("AntiGhostMfg", "0"),
                v => SetNeVal("AntiGhostMfg", v), "0|Off", "1|On");

            // Group 4: Hardware (RDNA 2) & Diagnostics
            Box("NoExcuse-FG — Hardware & Diagnostics");
            Choices("RDNA 2 profile", "RX 6000 shader precision/speed (ignored on RDNA 3/4)", GetNeVal("RDNA2Int8", "3"),
                v => SetNeVal("RDNA2Int8", v), "3|Fast (Default)", "2|Balanced (Hybrid INT8)", "1|Quality (Dynamic INT8)", "0|Native (FP16)");
            Choices("Neural pyramid scale", "0 = Auto (75% <=1440p, 50% at 4K on Fast)", GetNeVal("NeuralScale", "0"),
                v => SetNeVal("NeuralScale", v), "0|Auto", "100|100% (Full)", "75|75%", "50|50%");
            Choices("Force RDNA 2 backend", "Test pure SM 6.6 SW-WMMA backend on RDNA 3", GetNeVal("ForceRDNA2", "0"),
                v => SetNeVal("ForceRDNA2", v), "0|Off", "1|On");
            Choices("Allow above 4K", "Experimental support above 3840x2160", GetNeVal("AllowAbove4K", "0"),
                v => SetNeVal("AllowAbove4K", v), "0|Off", "1|On");
            Choices("GPU timestamps", "DX12 hardware query timing for MLFG", GetNeVal("GpuTimestamps", "1"),
                v => SetNeVal("GpuTimestamps", v), "1|On", "0|Off");
            Choices("Pacing stats CSV", "Log PresentMon-style stats to rdna3_mlfg_pacing.csv", GetNeVal("EnablePacingStats", "0"),
                v => SetNeVal("EnablePacingStats", v), "0|Off", "1|On");
            Choices("Disable log file", "Stop writing bin\\fsr\\rdna_mlfg.log", GetNeVal("DisableLog", "0"),
                v => SetNeVal("DisableLog", v), "0|Logging on", "1|Disabled");

            var diag = new StackPanel { Orientation = Orientation.Horizontal };
            if (File.Exists(NoExcuseLogPath))
                diag.Children.Add(SmallBtn("Open log", delegate { OpenFile(NoExcuseLogPath); }));
            if (File.Exists(NoExcuseCsvPath))
            {
                var csvBtn = SmallBtn("Open CSV", delegate { OpenFile(NoExcuseCsvPath); });
                csvBtn.Margin = new Thickness(diag.Children.Count > 0 ? 8 : 0, 0, 0, 0);
                diag.Children.Add(csvBtn);
            }
            var dirBtn = SmallBtn("Open bin\\fsr\\", delegate { OpenDir(FsrDir); });
            dirBtn.Margin = new Thickness(diag.Children.Count > 0 ? 8 : 0, 0, 0, 0);
            diag.Children.Add(dirBtn);
            Row("Diagnostics & overlay", "NoExcuse built-in overlay is permanently OFF (managed by Heatwave F9).", diag);
        }
    }
}
