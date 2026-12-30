// In-place mod & plugin updater with live download % and ETA.
// Supports GitHub Releases API (ViceHook, VISE, GTA-VI-Spotify-Radio) and Gitea/Forgejo API (victorybogdy.xyz/bogdy-menu).
// Compiled with Windows' .NET Framework 4 csc.exe (C# 5 compatible).
using System;
using System.IO;
using System.IO.Compression;
using System.Net;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows;
using System.Windows.Controls;

namespace Heatwave
{
    sealed partial class Launcher
    {
        static string ModRepoUrl(string fileName)
        {
            string n = (fileName ?? "").ToLowerInvariant();
            if (n.Contains("bogdy")) return "https://victorybogdy.xyz/git/victory-bogdy/bogdy-menu";
            if (n.Contains("vicehook")) return "https://github.com/0x000NULL/vicehook/releases";
            if (n.Contains("vise-luau") || n.Contains("vise_core")) return "https://github.com/letilav0/VISE/releases";
            if (n.Contains("vi_radio")) return "https://github.com/c4k3ss/GTA-VI-Spotify-Radio/releases";
            return "";
        }

        static string ModUpdateApiUrl(string fileName, string customUrl)
        {
            string u = !string.IsNullOrWhiteSpace(customUrl) ? customUrl.Trim() : ModRepoUrl(fileName);
            if (u.Length == 0) return "";
            u = u.TrimEnd('/');
            if (u.EndsWith("/releases", StringComparison.OrdinalIgnoreCase))
                u = u.Substring(0, u.Length - 9);
            Match gh = Regex.Match(u, @"^https?://github\.com/([^/]+/[^/]+)", RegexOptions.IgnoreCase);
            if (gh.Success) return "https://api.github.com/repos/" + gh.Groups[1].Value + "/releases/latest";
            Match gt = Regex.Match(u, @"^(https?://[^/]+(?:/git)?)/([^/]+/[^/]+)", RegexOptions.IgnoreCase);
            if (gt.Success) return gt.Groups[1].Value + "/api/v1/repos/" + gt.Groups[2].Value + "/releases/latest";
            return "";
        }

        static string ExtractReleaseBodySummary(string json)
        {
            Match m = Regex.Match(json ?? "", "\"body\"\\s*:\\s*\"((?:[^\"\\\\]|\\\\.)*)\"");
            if (!m.Success) return "";
            string raw = m.Groups[1].Value
                .Replace("\\r\\n", " ")
                .Replace("\\n", " ")
                .Replace("\\r", " ")
                .Replace("\\\"", "\"")
                .Replace("\\/", "/")
                .Trim();
            raw = Regex.Replace(raw, @"\s+", " ");
            return raw.Length > 180 ? raw.Substring(0, 177) + "..." : raw;
        }

        void StartModUpdateInPlace(string targetFilePath, string fileName, Button updBtn, TextBlock statusLbl)
        {
            if (fileName.ToLowerInvariant().Contains("vise-luau") || fileName.ToLowerInvariant().Contains("vise_core"))
            {
                statusLbl.Text = "Updating full VISE bundle...";
                StartViseBundleUpdate(updBtn);
                return;
            }
            string customUrl = own.Get("mod_url_" + fileName.ToLowerInvariant()) ?? "";
            string apiUrl = ModUpdateApiUrl(fileName, customUrl);
            if (apiUrl.Length == 0)
            {
                Say("No automatic update source configured for " + fileName);
                return;
            }
            updBtn.IsEnabled = false;
            updBtn.Content = "Checking...";
            statusLbl.Text = "Checking latest release...";
            string lowerName = fileName.ToLowerInvariant();

            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    ReleaseCacheEntry info = FetchReleaseInfo(apiUrl, true);
                    string bestUrl = "";
                    string bestAssetName = "";
                    foreach (string u in info.Assets)
                    {
                        string asset = u.Substring(u.LastIndexOf('/') + 1).ToLowerInvariant();
                        if (asset == lowerName) { bestUrl = u; bestAssetName = asset; break; }
                        if (bestUrl.Length == 0 && (asset.EndsWith(".asi") || asset.EndsWith(".dll")) &&
                            (asset.Contains(Path.GetFileNameWithoutExtension(lowerName)) ||
                             (lowerName.Contains("bogdy") && asset.Contains("bogdy")) ||
                             (lowerName.Contains("vicehook") && asset.Contains("vicehook")) ||
                             (lowerName.Contains("spotify") && asset.Contains("spotify"))))
                        { bestUrl = u; bestAssetName = asset; }
                        if (bestUrl.Length == 0 && asset.EndsWith(".zip") &&
                            (((lowerName.Contains("vise") || lowerName.Contains("just-quit")) && asset.Contains("runner-bundle") && asset.Contains("windows")) ||
                             (lowerName.Contains("bogdy") && asset.Contains("bogdy")) ||
                             (lowerName.Contains("vicehook") && asset.Contains("vicehook")) ||
                             (lowerName.Contains("spotify") && (asset.Contains("spotify") || asset.Contains("radio") || asset.Contains("aux") || asset.Contains("win")))))
                        { bestUrl = u; bestAssetName = asset; }
                    }
                    // Fallback: if release has a single .zip asset, use it (common for Spotify Radio / AuxVI releases).
                    if (bestUrl.Length == 0)
                    {
                        string onlyZip = "";
                        int zipCount = 0;
                        foreach (string u in info.Assets)
                        {
                            if (u.ToLowerInvariant().EndsWith(".zip")) { onlyZip = u; zipCount++; }
                        }
                        if (zipCount == 1)
                        {
                            bestUrl = onlyZip;
                            bestAssetName = onlyZip.Substring(onlyZip.LastIndexOf('/') + 1).ToLowerInvariant();
                        }
                    }

                    string tagName = info.Tag;
                    if (bestUrl.Length == 0)
                    {
                        Window.Dispatcher.BeginInvoke(new Action(delegate
                        {
                            updBtn.IsEnabled = true;
                            updBtn.Content = "Update";
                            statusLbl.Text = "No matching asset in " + (tagName.Length > 0 ? tagName : "latest release") + " — click ↗";
                            Say("No direct download asset matched " + fileName + ". Use the ↗ button to open its page.");
                        }));
                        return;
                    }

                    string tmpFile = Path.Combine(Path.GetTempPath(), "hw-upd-" + Guid.NewGuid().ToString("N") + "-" + bestAssetName);
                    var dlReq = (HttpWebRequest)WebRequest.Create(bestUrl);
                    dlReq.UserAgent = "Heatwave-Launcher/1.0";
                    dlReq.Timeout = 20000;
                    DateTime started = DateTime.Now;

                    using (var dlResp = (HttpWebResponse)dlReq.GetResponse())
                    using (var src = dlResp.GetResponseStream())
                    using (var dst = File.Create(tmpFile))
                    {
                        long total = dlResp.ContentLength;
                        long readTotal = 0;
                        byte[] buf = new byte[16384];
                        int n;
                        DateTime lastUi = DateTime.MinValue;
                        while ((n = src.Read(buf, 0, buf.Length)) > 0)
                        {
                            dst.Write(buf, 0, n);
                            readTotal += n;
                            if ((DateTime.Now - lastUi).TotalMilliseconds >= 100 || readTotal == total)
                            {
                                lastUi = DateTime.Now;
                                double elapsed = Math.Max(0.1, (DateTime.Now - started).TotalSeconds);
                                double speed = readTotal / elapsed;
                                string msg;
                                if (total > 0)
                                {
                                    int pct = (int)Math.Min(100, Math.Round(readTotal * 100.0 / total));
                                    double eta = speed > 0 ? Math.Max(0, (total - readTotal) / speed) : 0;
                                    msg = string.Format("{0:0.0}s left", eta);
                                    int capPct = pct;
                                    string capMsg = msg;
                                    Window.Dispatcher.BeginInvoke(new Action(delegate
                                    {
                                        updBtn.Content = capPct + "%";
                                        statusLbl.Text = "Downloading · " + capMsg;
                                    }));
                                }
                                else
                                {
                                    msg = string.Format("{0:0.0} KB · {1:0.0}s", readTotal / 1024.0, elapsed);
                                    string capMsg = msg;
                                    Window.Dispatcher.BeginInvoke(new Action(delegate
                                    {
                                        updBtn.Content = "DL...";
                                        statusLbl.Text = "Downloading " + capMsg;
                                    }));
                                }
                            }
                        }
                    }

                    // Install atomically (backing up existing file to .bak)
                    if (bestAssetName.EndsWith(".zip"))
                    {
                        string extDir = Path.Combine(Path.GetTempPath(), "hw-ext-" + Guid.NewGuid().ToString("N"));
                        Directory.CreateDirectory(extDir);
                        ZipFile.ExtractToDirectory(tmpFile, extDir);
                        string found = null;
                        foreach (string f in Directory.GetFiles(extDir, "*", SearchOption.AllDirectories))
                        {
                            if (string.Equals(Path.GetFileName(f), fileName, StringComparison.OrdinalIgnoreCase))
                            { found = f; break; }
                        }
                        if (found != null)
                        {
                            if (File.Exists(targetFilePath)) File.Copy(targetFilePath, targetFilePath + ".bak", true);
                            File.Copy(found, targetFilePath, true);
                        }
                        else throw new FileNotFoundException("Not inside " + bestAssetName);
                        try { Directory.Delete(extDir, true); } catch { }
                    }
                    else
                    {
                        if (File.Exists(targetFilePath)) File.Copy(targetFilePath, targetFilePath + ".bak", true);
                        File.Copy(tmpFile, targetFilePath, true);
                    }
                    try { File.Delete(tmpFile); } catch { }

                    double doneSec = (DateTime.Now - started).TotalSeconds;
                    if (tagName.Length > 0) own.Set("mod_ver_" + lowerName, tagName);
                    Window.Dispatcher.BeginInvoke(new Action(delegate
                    {
                        updBtn.IsEnabled = false;
                        updBtn.Opacity = 0.55;
                        updBtn.Content = "Latest";
                        updBtn.ToolTip = tagName.Length > 0 ? ("Installed: " + tagName) : "Up to date";
                        statusLbl.Text = string.Format("Latest ({0} · {1:0.0}s)", tagName.Length > 0 ? tagName : "100%", doneSec);
                        Say("Updated " + fileName + " to " + (tagName.Length > 0 ? tagName : "latest") + " in " + doneSec.ToString("0.0") + "s");
                    }));
                }
                catch (Exception ex)
                {
                    Window.Dispatcher.BeginInvoke(new Action(delegate
                    {
                        updBtn.IsEnabled = true;
                        updBtn.Content = "Update";
                        string shortMsg = ex.Message.Length > 34 ? ex.Message.Substring(0, 34) + "…" : ex.Message;
                        statusLbl.Text = shortMsg + " — click ↗";
                        Say("Update failed for " + fileName + ": " + ex.Message);
                    }));
                }
            });
        }
        void InstallModFromRepo(string repoUrl, string modsDir, Button installBtn, TextBlock statusLbl, Window dlg)
        {
            string apiUrl = ModUpdateApiUrl("", repoUrl);
            if (apiUrl.Length == 0)
            {
                statusLbl.Text = "Unsupported URL format. Use https://github.com/owner/repo or a Gitea/Forgejo URL.";
                return;
            }
            installBtn.IsEnabled = false;
            installBtn.Content = "Checking...";
            statusLbl.Text = "Fetching latest release...";

            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    ServicePointManager.SecurityProtocol = SecurityProtocolType.Tls12;
                    var req = (HttpWebRequest)WebRequest.Create(apiUrl);
                    req.UserAgent = "Heatwave-Launcher/1.0";
                    req.Accept = "application/json";
                    req.Timeout = 10000;
                    string json;
                    using (var resp = (HttpWebResponse)req.GetResponse())
                    using (var sr = new StreamReader(resp.GetResponseStream()))
                        json = sr.ReadToEnd();

                    string tagName = Regex.Match(json, "\"tag_name\"\\s*:\\s*\"([^\"]+)\"").Groups[1].Value;
                    var matches = Regex.Matches(json, "\"browser_download_url\"\\s*:\\s*\"(https?://[^\"]+)\"");
                    string bestUrl = "";
                    string bestName = "";
                    foreach (Match m in matches)
                    {
                        string u = m.Groups[1].Value;
                        string a = u.Substring(u.LastIndexOf('/') + 1);
                        string al = a.ToLowerInvariant();
                        if (al.EndsWith(".asi") || al.EndsWith(".dll")) { bestUrl = u; bestName = a; break; }
                        if (bestUrl.Length == 0 && al.EndsWith(".zip")) { bestUrl = u; bestName = a; }
                    }
                    if (bestUrl.Length == 0)
                        throw new InvalidOperationException("No .asi, .dll, or .zip asset found in " + (tagName.Length > 0 ? tagName : "latest release"));

                    string tmpFile = Path.Combine(Path.GetTempPath(), "hw-newmod-" + Guid.NewGuid().ToString("N") + "-" + bestName);
                    var dlReq = (HttpWebRequest)WebRequest.Create(bestUrl);
                    dlReq.UserAgent = "Heatwave-Launcher/1.0";
                    dlReq.Timeout = 20000;
                    DateTime started = DateTime.Now;
                    using (var dlResp = (HttpWebResponse)dlReq.GetResponse())
                    using (var src = dlResp.GetResponseStream())
                    using (var dst = File.Create(tmpFile))
                    {
                        long total = dlResp.ContentLength;
                        long readTotal = 0;
                        byte[] buf = new byte[16384];
                        int n;
                        DateTime lastUi = DateTime.MinValue;
                        while ((n = src.Read(buf, 0, buf.Length)) > 0)
                        {
                            dst.Write(buf, 0, n);
                            readTotal += n;
                            if ((DateTime.Now - lastUi).TotalMilliseconds >= 100 || readTotal == total)
                            {
                                lastUi = DateTime.Now;
                                double elapsed = Math.Max(0.1, (DateTime.Now - started).TotalSeconds);
                                double speed = readTotal / elapsed;
                                if (total > 0)
                                {
                                    int pct = (int)Math.Min(100, Math.Round(readTotal * 100.0 / total));
                                    double eta = speed > 0 ? Math.Max(0, (total - readTotal) / speed) : 0;
                                    string capMsg = string.Format("Downloading {0} ({1}% · {2:0.0}s left)", bestName, pct, eta);
                                    int capPct = pct;
                                    Window.Dispatcher.BeginInvoke(new Action(delegate { installBtn.Content = capPct + "%"; statusLbl.Text = capMsg; }));
                                }
                            }
                        }
                    }

                    Directory.CreateDirectory(modsDir);
                    int installed = 0;
                    if (bestName.ToLowerInvariant().EndsWith(".zip"))
                    {
                        string extDir = Path.Combine(Path.GetTempPath(), "hw-newext-" + Guid.NewGuid().ToString("N"));
                        Directory.CreateDirectory(extDir);
                        ZipFile.ExtractToDirectory(tmpFile, extDir);
                        foreach (string f in Directory.GetFiles(extDir, "*", SearchOption.AllDirectories))
                        {
                            string fe = Path.GetExtension(f).ToLowerInvariant();
                            if (fe == ".asi" || fe == ".dll")
                            {
                                string fn = Path.GetFileName(f);
                                File.Copy(f, Path.Combine(modsDir, fn), true);
                                own.Set("mod_url_" + fn.ToLowerInvariant(), repoUrl);
                                if (tagName.Length > 0) own.Set("mod_ver_" + fn.ToLowerInvariant(), tagName);
                                installed++;
                            }
                        }
                        try { Directory.Delete(extDir, true); } catch { }
                    }
                    else
                    {
                        File.Copy(tmpFile, Path.Combine(modsDir, bestName), true);
                        own.Set("mod_url_" + bestName.ToLowerInvariant(), repoUrl);
                        if (tagName.Length > 0) own.Set("mod_ver_" + bestName.ToLowerInvariant(), tagName);
                        installed = 1;
                    }
                    try { File.Delete(tmpFile); } catch { }
                    if (installed == 0) throw new InvalidOperationException("No .asi or .dll found inside " + bestName);

                    Window.Dispatcher.BeginInvoke(new Action(delegate
                    {
                        Say("Installed " + installed + " mod(s) from " + repoUrl + (tagName.Length > 0 ? " (" + tagName + ")" : ""));
                        dlg.Close();
                        Show("Mods");
                    }));
                }
                catch (Exception ex)
                {
                    Window.Dispatcher.BeginInvoke(new Action(delegate
                    {
                        installBtn.IsEnabled = true;
                        installBtn.Content = "Install";
                        statusLbl.Text = "Error: " + ex.Message;
                    }));
                }
            });
        }

        class ReleaseCacheEntry
        {
            public DateTime At;
            public string Tag = "";
            public string Notes = "";
            public System.Collections.Generic.List<string> Assets = new System.Collections.Generic.List<string>();
        }

        static readonly System.Collections.Generic.Dictionary<string, ReleaseCacheEntry> releaseCache =
            new System.Collections.Generic.Dictionary<string, ReleaseCacheEntry>(StringComparer.OrdinalIgnoreCase);

        static ReleaseCacheEntry FetchReleaseInfo(string apiUrl, bool bypassCache)
        {
            lock (releaseCache)
            {
                ReleaseCacheEntry cached;
                if (!bypassCache && releaseCache.TryGetValue(apiUrl, out cached) && (DateTime.Now - cached.At).TotalMinutes < 10)
                    return cached;
            }
            ServicePointManager.SecurityProtocol = SecurityProtocolType.Tls12;
            var entry = new ReleaseCacheEntry { At = DateTime.Now };
            bool gotApi = false;
            try
            {
                var req = (HttpWebRequest)WebRequest.Create(apiUrl);
                req.UserAgent = "Heatwave-Launcher/1.0";
                req.Accept = "application/json";
                req.Timeout = 8000;
                using (var resp = (HttpWebResponse)req.GetResponse())
                using (var sr = new StreamReader(resp.GetResponseStream()))
                {
                    string json = sr.ReadToEnd();
                    entry.Tag = Regex.Match(json, "\"tag_name\"\\s*:\\s*\"([^\"]+)\"").Groups[1].Value;
                    entry.Notes = ExtractReleaseBodySummary(json);
                    foreach (Match m in Regex.Matches(json, "\"browser_download_url\"\\s*:\\s*\"(https?://[^\"]+)\""))
                        entry.Assets.Add(m.Groups[1].Value);
                    gotApi = true;
                }
            }
            catch (WebException)
            {
                // Fall through to GitHub web fallback (never blocked by 60/hr API rate limit)
            }

            if (!gotApi)
            {
                Match gh = Regex.Match(apiUrl, @"^https?://api\.github\.com/repos/([^/]+/[^/]+)/releases/latest", RegexOptions.IgnoreCase);
                if (!gh.Success) throw new InvalidOperationException("GitHub API unavailable or rate-limited.");
                string ownerRepo = gh.Groups[1].Value;
                string latestUrl = "https://github.com/" + ownerRepo + "/releases/latest";
                var r1 = (HttpWebRequest)WebRequest.Create(latestUrl);
                r1.UserAgent = "Heatwave-Launcher/1.0";
                r1.AllowAutoRedirect = true;
                r1.Timeout = 10000;
                using (var resp1 = (HttpWebResponse)r1.GetResponse())
                {
                    string finalPath = resp1.ResponseUri.AbsolutePath.TrimEnd('/');
                    int idx = finalPath.LastIndexOf('/');
                    if (idx >= 0) entry.Tag = finalPath.Substring(idx + 1);
                }
                if (entry.Tag.Length > 0)
                {
                    string expUrl = "https://github.com/" + ownerRepo + "/releases/expanded_assets/" + Uri.EscapeDataString(entry.Tag);
                    var r2 = (HttpWebRequest)WebRequest.Create(expUrl);
                    r2.UserAgent = "Heatwave-Launcher/1.0";
                    r2.Timeout = 10000;
                    using (var resp2 = (HttpWebResponse)r2.GetResponse())
                    using (var sr2 = new StreamReader(resp2.GetResponseStream()))
                    {
                        string html = sr2.ReadToEnd();
                        foreach (Match m in Regex.Matches(html, "href=\"(/" + Regex.Escape(ownerRepo) + "/releases/download/[^\"]+)\"", RegexOptions.IgnoreCase))
                        {
                            string full = "https://github.com" + m.Groups[1].Value;
                            if (!entry.Assets.Contains(full)) entry.Assets.Add(full);
                        }
                    }
                }
            }
            lock (releaseCache) { releaseCache[apiUrl] = entry; }
            return entry;
        }

        void StartViseBundleUpdate(Button viseBtn)
        {
            string apiUrl = "https://api.github.com/repos/letilav0/VISE/releases/latest";
            viseBtn.IsEnabled = false;
            viseBtn.Content = "Checking...";

            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    ReleaseCacheEntry info = FetchReleaseInfo(apiUrl, true);
                    string tagName = info.Tag;
                    string bundleUrl = "";
                    string bundleName = "";
                    foreach (string u in info.Assets)
                    {
                        string a = u.Substring(u.LastIndexOf('/') + 1);
                        string al = a.ToLowerInvariant();
                        if (al.Contains("runner-bundle") && al.Contains("windows") && al.EndsWith(".zip"))
                        { bundleUrl = u; bundleName = a; break; }
                    }
                    if (bundleUrl.Length == 0)
                        throw new InvalidOperationException("No Windows runner bundle found in " + tagName);

                    string tmpZip = Path.Combine(Path.GetTempPath(), "hw-vise-" + Guid.NewGuid().ToString("N") + "-" + bundleName);
                    var dlReq = (HttpWebRequest)WebRequest.Create(bundleUrl);
                    dlReq.UserAgent = "Heatwave-Launcher/1.0";
                    dlReq.Timeout = 30000;
                    DateTime started = DateTime.Now;
                    using (var dlResp = (HttpWebResponse)dlReq.GetResponse())
                    using (var src = dlResp.GetResponseStream())
                    using (var dst = File.Create(tmpZip))
                    {
                        long total = dlResp.ContentLength;
                        long readTotal = 0;
                        byte[] buf = new byte[16384];
                        int n;
                        DateTime lastUi = DateTime.MinValue;
                        while ((n = src.Read(buf, 0, buf.Length)) > 0)
                        {
                            dst.Write(buf, 0, n);
                            readTotal += n;
                            if ((DateTime.Now - lastUi).TotalMilliseconds >= 100 || readTotal == total)
                            {
                                lastUi = DateTime.Now;
                                if (total > 0)
                                {
                                    int pct = (int)Math.Min(100, Math.Round(readTotal * 100.0 / total));
                                    double elapsed = Math.Max(0.1, (DateTime.Now - started).TotalSeconds);
                                    double speed = readTotal / elapsed;
                                    double eta = speed > 0 ? Math.Max(0, (total - readTotal) / speed) : 0;
                                    string capTxt = string.Format("VISE {0}% ({1:0.0}s)", pct, eta);
                                    Window.Dispatcher.BeginInvoke(new Action(delegate { viseBtn.Content = capTxt; }));
                                }
                            }
                        }
                    }

                    string extDir = Path.Combine(Path.GetTempPath(), "hw-vise-ext-" + Guid.NewGuid().ToString("N"));
                    Directory.CreateDirectory(extDir);
                    ZipFile.ExtractToDirectory(tmpZip, extDir);
                    string binDir = Path.Combine(home, "bin");
                    string plugDir = Path.Combine(binDir, "plugins");
                    Directory.CreateDirectory(plugDir);
                    foreach (string f in Directory.GetFiles(extDir, "*", SearchOption.AllDirectories))
                    {
                        string fn = Path.GetFileName(f);
                        string fl = fn.ToLowerInvariant();
                        if (fl == "vise_core.dll" || fl == "xinput1_4.dll" || fl == "vicehook.dll")
                        {
                            string dst = Path.Combine(binDir, fn);
                            if (File.Exists(dst)) File.Copy(dst, dst + ".bak", true);
                            File.Copy(f, dst, true);
                        }
                        else if (fl == "vise-luau.asi")
                        {
                            string dst = Path.Combine(plugDir, fn);
                            if (File.Exists(dst)) File.Copy(dst, dst + ".bak", true);
                            File.Copy(f, dst, true);
                        }
                    }
                    try { Directory.Delete(extDir, true); } catch { }
                    try { File.Delete(tmpZip); } catch { }

                    if (tagName.Length > 0)
                    {
                        own.Set("vise_ver", tagName);
                        own.Set("mod_ver_vise-luau.asi", tagName);
                    }
                    double doneSec = (DateTime.Now - started).TotalSeconds;
                    Window.Dispatcher.BeginInvoke(new Action(delegate
                    {
                        viseBtn.IsEnabled = false;
                        viseBtn.Opacity = 0.55;
                        viseBtn.Content = "VISE Latest";
                        viseBtn.ToolTip = tagName.Length > 0 ? ("Installed: " + tagName) : "Up to date";
                        Say("Updated VISE runtime to " + tagName + " in " + doneSec.ToString("0.0") + "s");
                        Show("Mods");
                    }));
                }
                catch (Exception ex)
                {
                    Window.Dispatcher.BeginInvoke(new Action(delegate
                    {
                        viseBtn.IsEnabled = true;
                        viseBtn.Content = "Update VISE";
                        Say("VISE update failed: " + ex.Message);
                    }));
                }
            });
        }

        void CheckViseHasNewerRelease(string installedTag, Button viseBtn)
        {
            string apiUrl = "https://api.github.com/repos/letilav0/VISE/releases/latest";
            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    ReleaseCacheEntry info = FetchReleaseInfo(apiUrl, false);
                    string latestTag = info.Tag;
                    string notes = info.Notes;
                    Window.Dispatcher.BeginInvoke(new Action(delegate
                    {
                        if (latestTag.Length > 0 && (string.IsNullOrWhiteSpace(installedTag) || !string.Equals(latestTag, installedTag, StringComparison.OrdinalIgnoreCase)))
                        {
                            viseBtn.IsEnabled = true;
                            viseBtn.Opacity = 1.0;
                            viseBtn.Content = "Update VISE";
                            viseBtn.ToolTip = "New VISE release: " + latestTag + (notes.Length > 0 ? ("\n" + notes) : "");
                        }
                        else if (notes.Length > 0)
                        {
                            viseBtn.ToolTip = "Installed: " + installedTag + "\n" + notes;
                        }
                    }));
                }
                catch { }
            });
        }

        void RollbackModBackup(string targetFilePath, string fileName)
        {
            try
            {
                string bak = targetFilePath + ".bak";
                if (!File.Exists(bak)) { Say("No backup (.bak) found for " + fileName); return; }
                File.Copy(bak, targetFilePath, true);
                own.Set("mod_ver_" + fileName.ToLowerInvariant(), null);
                Say("Rolled back " + fileName + " to previous .bak backup.");
                Show("Mods");
            }
            catch (Exception ex) { Say("Rollback failed for " + fileName + ": " + ex.Message); }
        }

        static System.Collections.Generic.Dictionary<string, string> ParseViseLogStatuses(string viseLogPath)
        {
            var map = new System.Collections.Generic.Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            if (!File.Exists(viseLogPath)) return map;
            try
            {
                string[] lines = File.ReadAllLines(viseLogPath);
                foreach (string line in lines)
                {
                    Match m = Regex.Match(line, @"([A-Za-z0-9_\-\.]+\.(?:asi|dll))", RegexOptions.IgnoreCase);
                    if (!m.Success) continue;
                    string fn = m.Groups[1].Value;
                    string low = line.ToLowerInvariant();
                    if (low.Contains("fail") || low.Contains("error") || low.Contains("could not load") || low.Contains("exception"))
                        map[fn] = "Failed";
                    else if (low.Contains("skip") || low.Contains("disabled") || low.Contains("ignored"))
                        map[fn] = "Skipped";
                    else if (low.Contains("loaded") || low.Contains("initialized") || low.Contains("ok"))
                    {
                        if (!map.ContainsKey(fn)) map[fn] = "Loaded";
                    }
                }
            }
            catch { }
            return map;
        }

        void CheckModHasNewerRelease(string fileName, string customUrl, string installedTag, Button updBtn, TextBlock statusLbl, Button linkBtn)
        {
            string apiUrl = ModUpdateApiUrl(fileName, customUrl);
            if (apiUrl.Length == 0) return;
            ThreadPool.QueueUserWorkItem(delegate
            {
                try
                {
                    ReleaseCacheEntry info = FetchReleaseInfo(apiUrl, false);
                    string latestTag = info.Tag;
                    string notes = info.Notes;
                    Window.Dispatcher.BeginInvoke(new Action(delegate
                    {
                        string noteSuffix = notes.Length > 0 ? ("\n" + notes) : "";
                        if (linkBtn != null && notes.Length > 0)
                            linkBtn.ToolTip = "Open mod page" + (latestTag.Length > 0 ? (" (" + latestTag + ")") : "") + noteSuffix;

                        if (latestTag.Length > 0 && !string.IsNullOrWhiteSpace(installedTag) && !string.Equals(latestTag, installedTag, StringComparison.OrdinalIgnoreCase))
                        {
                            updBtn.IsEnabled = true;
                            updBtn.Opacity = 1.0;
                            updBtn.Content = "Update";
                            updBtn.ToolTip = "New release available: " + latestTag + " (installed: " + installedTag + ")" + noteSuffix;
                            statusLbl.Text = "New: " + latestTag;
                        }
                        else if (latestTag.Length > 0 && string.IsNullOrWhiteSpace(installedTag))
                        {
                            updBtn.ToolTip = "Latest release: " + latestTag + noteSuffix;
                            if (statusLbl.Text.Length == 0) statusLbl.Text = latestTag;
                        }
                        else if (notes.Length > 0)
                        {
                            updBtn.ToolTip = "Installed: " + installedTag + noteSuffix;
                        }
                    }));
                }
                catch { }
            });
        }
    }
}
