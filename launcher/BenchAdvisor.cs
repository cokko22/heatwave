// Core-level benchmark diagnostics & developer advisor for Heatwave.
// Compiled with Windows' .NET Framework 4 csc.exe (C# 5 compatible).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Controls;

namespace Heatwave
{
    sealed class BenchReport
    {
        public string LogPath = "";
        public string ReportPath = "";
        public DateTime Timestamp;
        public bool Hung;
        public string HungDetail = "";
        public int SubmissionsAhead;
        public int ListsQueued;
        public int PeakVramUsedMb;
        public int VramBudgetMb;
        public int PeakSharedMb;
        public int OverBudgetCount;
        public int PipelineCompiles;
        public double MaxPipelineMs;
        public int TextureBudgetHits;
        public int ViseLuauHitches;
        public int MaxLuauHitchUs;
        public string WorstStop = "";
        public string LastBenchStats = "";
        public List<string> Findings = new List<string>();
        public List<string> DevActions = new List<string>();
        public List<string> OnlineQueries = new List<string>();
    }

    sealed partial class Launcher
    {
        BenchReport AnalyzeBenchmarkLog(string logPath, bool includeViseLog)
        {
            var r = new BenchReport
            {
                LogPath = logPath,
                Timestamp = File.Exists(logPath) ? new FileInfo(logPath).LastWriteTime : DateTime.Now
            };

            string settingsPath = Path.Combine(home, "data", "7952987A", "settings.ini");
            var settings = ReadSimpleKv(settingsPath);
            var options = ReadSimpleKv(Path.Combine(home, "options.ini"));
            var hwIni = ReadSimpleKv(Path.Combine(home, "heatwave.ini"));

            foreach (var p in new[] { logPath, logPath + ".err" })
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
                            if (line.IndexOf("0x887A0006", StringComparison.OrdinalIgnoreCase) >= 0 ||
                                line.IndexOf("device removed", StringComparison.OrdinalIgnoreCase) >= 0)
                            {
                                r.Hung = true;
                                var ms = Regex.Match(line, @"after\s+(\d+)\s+submissions\s+sent\s+ahead\s+of\s+(\d+)\s+lists");
                                if (ms.Success)
                                {
                                    int sub, lst;
                                    int.TryParse(ms.Groups[1].Value, out sub);
                                    int.TryParse(ms.Groups[2].Value, out lst);
                                    if (sub > r.SubmissionsAhead) r.SubmissionsAhead = sub;
                                    if (lst > r.ListsQueued) r.ListsQueued = lst;
                                }
                                r.HungDetail = "DXGI_ERROR_DEVICE_REMOVED (0x887A0006)";
                            }

                            if (line.IndexOf("the card's own in use", StringComparison.OrdinalIgnoreCase) >= 0)
                            {
                                var mv = Regex.Match(line, @"in use\s+(\d+)\s+MB\s+of\s+a\s+budget\s+of\s+(\d+)\s+MB.*?shared.*?in use\s+(\d+)\s+MB");
                                if (mv.Success)
                                {
                                    int used = int.Parse(mv.Groups[1].Value);
                                    int bud = int.Parse(mv.Groups[2].Value);
                                    int shr = int.Parse(mv.Groups[3].Value);
                                    if (used > r.PeakVramUsedMb) r.PeakVramUsedMb = used;
                                    if (bud > 0) r.VramBudgetMb = bud;
                                    if (shr > r.PeakSharedMb) r.PeakSharedMb = shr;
                                    if (bud > 0 && used > bud) r.OverBudgetCount++;
                                }
                            }

                            if (line.IndexOf("pipeline blobs: created", StringComparison.OrdinalIgnoreCase) >= 0)
                            {
                                r.PipelineCompiles++;
                                var mp = Regex.Match(line, @"in\s+([\d.]+)\s+ms");
                                if (mp.Success)
                                {
                                    double ms;
                                    if (double.TryParse(mp.Groups[1].Value, System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out ms))
                                        if (ms > r.MaxPipelineMs) r.MaxPipelineMs = ms;
                                }
                            }

                            if (line.IndexOf("texture levels: a frame's jobs had their time", StringComparison.OrdinalIgnoreCase) >= 0)
                                r.TextureBudgetHits++;
                        }
                    }
                }
                catch { }
            }

            if (includeViseLog)
            {
                string viseLog = Path.Combine(home, "bin", "vise.log");
                if (File.Exists(viseLog))
                {
                    try
                    {
                        using (var fs = new FileStream(viseLog, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                        using (var sr = new StreamReader(fs))
                        {
                            string vl;
                            while ((vl = sr.ReadLine()) != null)
                            {
                                if (vl.IndexOf("perf hitch:", StringComparison.OrdinalIgnoreCase) >= 0 &&
                                    vl.IndexOf("vise-luau", StringComparison.OrdinalIgnoreCase) >= 0)
                                {
                                    r.ViseLuauHitches++;
                                    var mh = Regex.Match(vl, @"severe\s+(\d+)us");
                                    if (mh.Success)
                                    {
                                        int us = int.Parse(mh.Groups[1].Value);
                                        if (us > r.MaxLuauHitchUs) r.MaxLuauHitchUs = us;
                                    }
                                }
                                if (vl.IndexOf("[heatwave_bench] STATS", StringComparison.OrdinalIgnoreCase) >= 0)
                                    r.LastBenchStats = vl;
                                if (vl.IndexOf("Heaviest area:", StringComparison.OrdinalIgnoreCase) >= 0)
                                {
                                    int idx = vl.IndexOf("Heaviest area:", StringComparison.OrdinalIgnoreCase);
                                    r.WorstStop = vl.Substring(idx).Trim();
                                }
                            }
                        }
                    }
                    catch { }
                }
            }

            BuildDevRecommendations(r, settings, options, hwIni);
            WriteBenchReportFile(r);
            return r;
        }

        static Dictionary<string, string> ReadSimpleKv(string path)
        {
            var dict = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            if (!File.Exists(path)) return dict;
            try
            {
                foreach (var raw in File.ReadAllLines(path))
                {
                    string line = raw.Trim();
                    if (line.Length == 0 || line.StartsWith("#") || line.StartsWith(";") || line.StartsWith("[")) continue;
                    int eq = line.IndexOf('=');
                    if (eq <= 0) continue;
                    string k = line.Substring(0, eq).Trim();
                    string v = line.Substring(eq + 1).Trim();
                    dict[k] = v;
                }
            }
            catch { }
            return dict;
        }

        static string GetKv(Dictionary<string, string> d, string k, string fallback)
        {
            string v;
            return d.TryGetValue(k, out v) ? v : fallback;
        }

        static void BuildDevRecommendations(BenchReport r, Dictionary<string, string> settings, Dictionary<string, string> options, Dictionary<string, string> hwIni)
        {
            // 1. VRAM overflow & PCIe system RAM spillover
            if (r.VramBudgetMb > 0 && r.PeakVramUsedMb > r.VramBudgetMb)
            {
                int over = r.PeakVramUsedMb - r.VramBudgetMb;
                r.Findings.Add(string.Format("CRITICAL  VRAM overflow: {0} MB used vs {1} MB budget (+{2} MB over budget, {3} over-budget samples).",
                    r.PeakVramUsedMb, r.VramBudgetMb, over, r.OverBudgetCount));
                r.DevActions.Add("Lower VRAM-heavy RT/BVH/texture keys in data\\7952987A\\settings.ini: bvh_quality=medium, rt_directional_shadows=low, rt_local_shadows=low, rt_lod_light_shadows=off, texture_quality=medium, vehicle_max_texture_quality=medium, hair_gpu_memory_budget=low.");
                r.OnlineQueries.Add("DX12 8GB VRAM spillover 0x887A0006 texture streaming budget mitigation");
            }
            else if (r.VramBudgetMb > 0 && r.PeakVramUsedMb > (int)(r.VramBudgetMb * 0.90))
            {
                r.Findings.Add(string.Format("WARN      VRAM headroom tight: {0}/{1} MB ({2}%).",
                    r.PeakVramUsedMb, r.VramBudgetMb, (int)(100.0 * r.PeakVramUsedMb / r.VramBudgetMb)));
                r.DevActions.Add("Keep stream_budget <= 2400 MB in options.ini so zone warps don't trigger DXGI eviction spikes.");
            }

            if (r.PeakSharedMb >= 512)
            {
                r.Findings.Add(string.Format("HIGH      System RAM spillover: {0} MB paged into shared GPU memory (PCIe latency spikes & 1%-low drops).", r.PeakSharedMb));
                r.DevActions.Add("Shared memory >512 MB means GPU allocations spilled over PCIe. Drop texture_detail=auto or stream_budget in options.ini before raising any visual setting.");
            }

            // 2. GPU hang / device removal (0x887A0006)
            if (r.Hung)
            {
                r.Findings.Add(string.Format("CRITICAL  {0} after {1} submissions ahead of {2} command lists.",
                    r.HungDetail, r.SubmissionsAhead, r.ListsQueued));
                if (GetKv(settings, "async_compute_enabled", "").Equals("on", StringComparison.OrdinalIgnoreCase))
                    r.DevActions.Add("Disable async_compute_enabled=off in settings.ini (reduces RDNA async-compute + VRAM-spill TDR hangs).");
                r.DevActions.Add("Re-run with LARP_D3D12_DRED=1 to capture exact faulting GPU command list breadcrumbs, and keep Warm-up lap = On.");
                r.OnlineQueries.Add("AMD RX 9060 XT RDNA4 0x887A0006 DXGI_ERROR_DEVICE_REMOVED DRED troubleshooting");
            }

            // 3. Pipeline compile & texture streaming pressure
            if (r.PipelineCompiles >= 25)
            {
                r.Findings.Add(string.Format("WARN      Mid-run shader compilation: {0} pipelines compiled on the fly (max {1:0.0} ms).",
                    r.PipelineCompiles, r.MaxPipelineMs));
                r.DevActions.Add("Run 'Compile shaders' (or enable Warm-up lap) before benchmarking so PSO creation doesn't stall frame pacing.");
            }
            if (r.TextureBudgetHits > 0)
            {
                r.Findings.Add(string.Format("INFO      Texture mip streaming throttled {0} time(s) (frame budget hit during zone streaming).", r.TextureBudgetHits));
                r.DevActions.Add("Consider lowering max_tex_upgrades_per_frame (e.g. 5 -> 3) in settings.ini to flatten zone-entry frame spikes.");
            }

            // 4. Luau script hitches
            if (r.ViseLuauHitches > 0)
            {
                r.Findings.Add(string.Format("WARN      VISE Luau script hitches: {0} severe event(s) (worst {1:0.1} ms).",
                    r.ViseLuauHitches, r.MaxLuauHitchUs / 1000.0));
                r.DevActions.Add("Cache native lookups/catalog scans outside vise.on_tick and avoid synchronous loops over entity/weapon catalogs per frame.");
            }

            // 5. Config-level hints tailored to the user's current INI state
            string upQ = GetKv(hwIni, "upscaler_quality", "");
            string wFps = GetKv(hwIni, "world_fps", "");
            string sBud = GetKv(options, "stream_budget", "");
            if (upQ.Equals("native", StringComparison.OrdinalIgnoreCase) && r.Hung)
                r.DevActions.Add("Native mode verified active (upscaler_quality=native, frame_generation=" + GetKv(hwIni, "frame_generation", "off") + "): keep Native and free VRAM via shadow/BVH/stream_budget rather than changing resolution.");
            if (wFps == "60" && r.PeakVramUsedMb > 6500)
                r.DevActions.Add("Optional CPU/VRAM headroom: world_fps=30 keeps Native resolution untouched while halving background sim spike cost.");
            int sb;
            if (int.TryParse(sBud, out sb) && sb >= 2800 && r.OverBudgetCount > 0)
                r.DevActions.Add("Lower stream_budget in options.ini from " + sb + " -> 2200 MB to eliminate over-budget paging.");

            // 6. Always include targeted GitHub research topics across the 5 core pillars
            AddUniqueQuery(r.OnlineQueries, "site:github.com DX12 frame pacing input lag Anti-Lag 2");
            AddUniqueQuery(r.OnlineQueries, "site:github.com DX12 VRAM usage reduction texture streaming");
            AddUniqueQuery(r.OnlineQueries, "site:github.com game engine CPU optimization FPS frame time");
            if (r.Findings.Count == 0)
                r.Findings.Add("OK        No critical VRAM overflow, GPU hang, or severe Luau hitch detected in this log.");
            if (r.DevActions.Count == 0)
                r.DevActions.Add("No immediate INI changes needed. Keep Warm-up lap = On for repeatable runs.");
        }

        static void AddUniqueQuery(List<string> list, string q)
        {
            if (!list.Contains(q)) list.Add(q);
        }

        static string FetchGitHubSuggestions(BenchReport r)
        {
            var sb = new StringBuilder();
            var topics = new List<KeyValuePair<string, string>>();
            if (r.VramBudgetMb > 0 && (r.PeakVramUsedMb > (int)(r.VramBudgetMb * 0.88) || r.PeakSharedMb >= 512))
                topics.Add(new KeyValuePair<string, string>("VRAM & Memory Spill", "dx12+vram+streaming+memory+budget"));
            if (r.Hung)
                topics.Add(new KeyValuePair<string, string>("GPU Hang / TDR Stability", "dx12+device+removed+0x887a0006+dred"));
            topics.Add(new KeyValuePair<string, string>("Frame Pacing & Input Lag", "dx12+frame+pacing+input+lag"));
            topics.Add(new KeyValuePair<string, string>("CPU & FPS Optimization", "gta+pc+port+fps+optimization+shaders"));

            System.Net.ServicePointManager.SecurityProtocol = System.Net.SecurityProtocolType.Tls12;
            sb.AppendLine();
            sb.AppendLine("## Live GitHub Repository Suggestions");
            int foundTotal = 0;
            foreach (var t in topics)
            {
                try
                {
                    string api = "https://api.github.com/search/repositories?q=" + t.Value + "&sort=stars&order=desc&per_page=3";
                    var req = (System.Net.HttpWebRequest)System.Net.WebRequest.Create(api);
                    req.UserAgent = "Heatwave-Dev-Advisor/1.0";
                    req.Accept = "application/vnd.github+json";
                    req.Timeout = 5000;
                    using (var resp = (System.Net.HttpWebResponse)req.GetResponse())
                    using (var sr = new StreamReader(resp.GetResponseStream()))
                    {
                        string json = sr.ReadToEnd();
                        var matches = Regex.Matches(json, "\"full_name\"\\s*:\\s*\"([^\"]+)\".*?\"html_url\"\\s*:\\s*\"(https://github\\.com/[^\"]+)\"", RegexOptions.Singleline);
                        if (matches.Count > 0)
                        {
                            sb.AppendLine("### " + t.Key);
                            foreach (Match m in matches)
                            {
                                sb.AppendLine("- [" + m.Groups[1].Value + "](" + m.Groups[2].Value + ")");
                                foundTotal++;
                            }
                        }
                    }
                }
                catch { }
            }
            if (foundTotal == 0)
                sb.AppendLine("- (GitHub API rate-limited or offline; use the search links above.)");
            return sb.ToString();
        }

        void WriteBenchReportFile(BenchReport r)
        {
            try
            {
                string benchDir = Path.Combine(home, "logs", "benchmarks");
                Directory.CreateDirectory(benchDir);
                string baseName = Path.GetFileNameWithoutExtension(r.LogPath);
                string path = Path.Combine(benchDir, "advisor-" + baseName + ".md");
                var sb = new StringBuilder();
                sb.AppendLine("# Heatwave Dev Performance Advisor Report");
                sb.AppendLine("- **Log:** `" + Path.GetFileName(r.LogPath) + "`");
                sb.AppendLine("- **Timestamp:** " + r.Timestamp.ToString("yyyy-MM-dd HH:mm:ss"));
                if (r.VramBudgetMb > 0)
                    sb.AppendLine(string.Format("- **Peak VRAM:** {0} / {1} MB (Shared RAM spill: {2} MB, Over-budget samples: {3})", r.PeakVramUsedMb, r.VramBudgetMb, r.PeakSharedMb, r.OverBudgetCount));
                sb.AppendLine(string.Format("- **GPU Status:** {0}", r.Hung ? r.HungDetail : "Clean / No hang"));
                sb.AppendLine(string.Format("- **Pipeline compiles:** {0} (max {1:0.0} ms)  |  **Texture budget hits:** {2}  |  **Luau hitches:** {3}", r.PipelineCompiles, r.MaxPipelineMs, r.TextureBudgetHits, r.ViseLuauHitches));
                if (r.LastBenchStats.Length > 0) sb.AppendLine("- **Latest VISE stats:** `" + r.LastBenchStats + "`");
                if (r.WorstStop.Length > 0) sb.AppendLine("- **" + r.WorstStop + "**");
                sb.AppendLine();
                sb.AppendLine("## Core-Level Findings");
                foreach (var f in r.Findings) sb.AppendLine("- " + f);
                sb.AppendLine();
                sb.AppendLine("## Recommended Dev Fixes");
                foreach (var a in r.DevActions) sb.AppendLine("- " + a);
                if (r.OnlineQueries.Count > 0)
                {
                    sb.AppendLine();
                    sb.AppendLine("## Online Research Links");
                    foreach (var q in r.OnlineQueries.Distinct())
                        sb.AppendLine("- https://www.google.com/search?q=" + Uri.EscapeDataString(q));
                }
                File.WriteAllText(path, sb.ToString(), Encoding.UTF8);
                r.ReportPath = WriteBenchHtmlReport(r);
            }
            catch { }
        }

        static string HtmlEsc(string s)
        {
            if (string.IsNullOrEmpty(s)) return "";
            return s.Replace("&", "&amp;").Replace("<", "&lt;").Replace(">", "&gt;").Replace("\"", "&quot;");
        }

        string WriteBenchHtmlReport(BenchReport r)
        {
            try
            {
                string benchDir = Path.Combine(home, "logs", "benchmarks");
                Directory.CreateDirectory(benchDir);
                string baseName = Path.GetFileNameWithoutExtension(r.LogPath);
                string htmlPath = Path.Combine(benchDir, "advisor-" + baseName + ".html");
                var h = new StringBuilder();
                h.AppendLine("<!DOCTYPE html><html lang='en'><head><meta charset='utf-8'><title>Heatwave Dev Performance Advisor</title>");
                h.AppendLine("<style>body{background:#0e0c0f;color:#f4f4f6;font-family:Segoe UI,system-ui,sans-serif;max-width:960px;margin:32px auto;padding:0 24px}");
                h.AppendLine("h1{margin:0 0 6px;font-size:28px}.sub{color:#9a9299;font-size:13px;margin-bottom:24px}");
                h.AppendLine(".grid{display:grid;grid-template-columns:repeat(4,1fr);gap:12px;margin-bottom:24px}");
                h.AppendLine(".card{background:#181418;border:1px solid #2e282e;border-radius:10px;padding:14px 16px}.lbl{color:#9a9299;font-size:11px;text-transform:uppercase}.val{font-size:22px;font-weight:700;margin-top:4px}");
                h.AppendLine(".ok{color:#4ade80}.bad{color:#f43f5e}.warn{color:#f5a623}");
                h.AppendLine("h2{font-size:16px;margin:24px 0 10px;border-bottom:1px solid #2e282e;padding-bottom:6px}");
                h.AppendLine("ul{margin:0;padding-left:20px;line-height:1.7}a{color:#60a5fa;text-decoration:none}a:hover{text-decoration:underline}");
                h.AppendLine("</style></head><body>");
                h.AppendLine("<h1>Heatwave Dev Performance Advisor</h1>");
                h.AppendLine("<div class='sub'>Log: " + HtmlEsc(Path.GetFileName(r.LogPath)) + " &nbsp;•&nbsp; " + r.Timestamp.ToString("yyyy-MM-dd HH:mm:ss") + "</div>");
                h.AppendLine("<div class='grid'>");
                h.AppendLine("<div class='card'><div class='lbl'>GPU Status</div><div class='val " + (r.Hung ? "bad" : "ok") + "'>" + (r.Hung ? "GPU HUNG" : "Clean") + "</div></div>");
                h.AppendLine("<div class='card'><div class='lbl'>Peak VRAM</div><div class='val'>" + (r.VramBudgetMb > 0 ? r.PeakVramUsedMb + "/" + r.VramBudgetMb + " MB" : "—") + "</div></div>");
                h.AppendLine("<div class='card'><div class='lbl'>RAM Spill</div><div class='val " + (r.PeakSharedMb >= 512 ? "warn" : "") + "'>" + r.PeakSharedMb + " MB</div></div>");
                h.AppendLine("<div class='card'><div class='lbl'>Luau Hitches</div><div class='val'>" + r.ViseLuauHitches + "</div></div>");
                h.AppendLine("</div>");
                h.AppendLine("<h2>Core-Level Findings</h2><ul>");
                foreach (var f in r.Findings) h.AppendLine("<li>" + HtmlEsc(f) + "</li>");
                h.AppendLine("</ul>");
                h.AppendLine("<h2>Recommended Dev Fixes</h2><ul>");
                foreach (var a in r.DevActions) h.AppendLine("<li>" + HtmlEsc(a) + "</li>");
                h.AppendLine("</ul>");
                h.AppendLine("<h2>Dynamic Engineering References &amp; Live Search</h2><ul>");
                var dynLinks = new List<KeyValuePair<string, string>>();
                if (r.Hung)
                {
                    dynLinks.Add(new KeyValuePair<string, string>("GitHub Issues: 0x887A0006 / DRED GPU hangs", "https://github.com/search?q=0x887a0006+dred+device+removed&type=issues"));
                    dynLinks.Add(new KeyValuePair<string, string>("AMD RDNA / vkd3d-proton compute &amp; TDR issues", "https://github.com/HansKristian-Work/vkd3d-proton/issues?q=is%3Aissue+device+lost"));
                    dynLinks.Add(new KeyValuePair<string, string>("Microsoft Docs: D3D12 DRED Breadcrumbs", "https://learn.microsoft.com/en-us/windows/win32/direct3d12/use-dred"));
                }
                if (r.PeakSharedMb >= 512 || (r.VramBudgetMb > 0 && r.PeakVramUsedMb > (int)(r.VramBudgetMb * 0.85)))
                {
                    dynLinks.Add(new KeyValuePair<string, string>("AMD D3D12MemoryAllocator (residency &amp; VRAM spill)", "https://github.com/GPUOpen-LibrariesAndSDKs/D3D12MemoryAllocator"));
                    dynLinks.Add(new KeyValuePair<string, string>("GitHub Code: DX12 VRAM streaming budget &amp; eviction", "https://github.com/search?q=DX12+VRAM+streaming+budget+eviction&type=code"));
                    dynLinks.Add(new KeyValuePair<string, string>("Microsoft Docs: DXGI QueryVideoMemoryInfo budgeting", "https://learn.microsoft.com/en-us/windows/win32/direct3d12/residency"));
                }
                if (r.TextureBudgetHits > 0 || r.PipelineCompiles > 0)
                {
                    dynLinks.Add(new KeyValuePair<string, string>("GitHub Issues: D3D12 PSO / shader compile stutter", "https://github.com/search?q=d3d12+pipeline+state+stutter+cache&type=issues"));
                    dynLinks.Add(new KeyValuePair<string, string>("Microsoft Docs: D3D12 Pipeline Library caching", "https://learn.microsoft.com/en-us/windows/win32/direct3d12/pipelines-and-shaders-with-direct3d-12"));
                }
                if (r.ViseLuauHitches > 0)
                {
                    dynLinks.Add(new KeyValuePair<string, string>("Luau Performance &amp; Allocation Guidelines", "https://luau.org/performance"));
                }
                dynLinks.Add(new KeyValuePair<string, string>("AMD FidelityFX SDK (FSR &amp; Anti-Lag 2)", "https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK"));
                dynLinks.Add(new KeyValuePair<string, string>("GitHub Issues: DX12 frame pacing &amp; Flip-model latency", "https://github.com/search?q=dx12+frame+pacing+input+lag&type=issues"));
                dynLinks.Add(new KeyValuePair<string, string>("Microsoft Docs: Swap-chain latency &amp; PresentMon", "https://github.com/GameTechDev/PresentMon"));
                foreach (var q in r.OnlineQueries.Distinct())
                    dynLinks.Add(new KeyValuePair<string, string>("Search: " + HtmlEsc(q), "https://www.google.com/search?q=" + Uri.EscapeDataString(q)));
                foreach (var kv in dynLinks)
                    h.AppendLine("<li><a href='" + kv.Value + "' target='_blank'>" + kv.Key + "</a></li>");
                h.AppendLine("</ul></body></html>");
                File.WriteAllText(htmlPath, h.ToString(), Encoding.UTF8);
                return htmlPath;
            }
            catch { return Path.Combine(home, "logs", "benchmarks", "advisor-" + Path.GetFileNameWithoutExtension(r.LogPath) + ".md"); }
        }

        static void OpenInBrowser(string path)
        {
            if (string.IsNullOrEmpty(path) || !File.Exists(path)) return;
            try { Process.Start(new ProcessStartInfo(path) { UseShellExecute = true }); } catch { }
        }

        bool IsDevAdvisorEnabled()
        {
            return (own.Get("bench_dev_advisor") ?? "off").Trim().ToLowerInvariant() == "on";
        }

        void RenderDevAdvisorSection()
        {
            Box("Developer Diagnostics");
            string cur = IsDevAdvisorEnabled() ? "on" : "off";
            Choices("Dev Advisor mode", "For port developers only: shows the Open Dev Advisor button in the benchmark report after a run finishes.", cur,
                v => own.Set("bench_dev_advisor", v), "off|Off", "on|On");
        }
    }
}
