// WingVIn-style Updates tab for Heatwave: build status, channel, auto-update, log cleanup, and rollback.
// Compiled with Windows' .NET Framework 4 csc.exe (C# 5 compatible).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Windows;
using System.Windows.Controls;

namespace Heatwave
{
    sealed partial class Launcher
    {
        static string lastUpdateStatus = "Click 'Check again' to check for new Heatwave commits/builds.";
        static string lastUpdateDetail = "";
        static bool checkingUpdate;

        string HeatwaveRepoDir()
        {
            string candidate = @"E:\PS5\repos\heatwave";
            return Directory.Exists(Path.Combine(candidate, ".git")) ? candidate : null;
        }

        string RunGit(string repoDir, string args)
        {
            try
            {
                var psi = new ProcessStartInfo("git", args)
                {
                    WorkingDirectory = repoDir,
                    UseShellExecute = false,
                    CreateNoWindow = true,
                    RedirectStandardOutput = true,
                    RedirectStandardError = true
                };
                using (var p = Process.Start(psi))
                {
                    string outText = p.StandardOutput.ReadToEnd().Trim();
                    p.WaitForExit(8000);
                    return p.ExitCode == 0 ? outText : "";
                }
            }
            catch { return ""; }
        }

        void UpdatesPage()
        {
            string repo = HeatwaveRepoDir();
            string exePath = Path.Combine(home, "Heatwave.exe");
            string builtAt = File.Exists(exePath) ? new FileInfo(exePath).LastWriteTime.ToString("yyyy-MM-dd HH:mm") : "unknown";
            string shortHash = repo != null ? RunGit(repo, "rev-parse --short HEAD") : "";
            string installedLabel = shortHash.Length > 0 ? ("Commit " + shortHash + "  •  Built " + builtAt) : ("Built " + builtAt);

            Box("Update Status");
            var checkBtn = SmallBtn(checkingUpdate ? "Checking..." : "Check again", delegate { CheckForHeatwaveUpdates(); });
            checkBtn.IsEnabled = !checkingUpdate;
            Row(lastUpdateStatus, installedLabel + (lastUpdateDetail.Length > 0 ? "  •  " + lastUpdateDetail : ""), checkBtn);

            string notes = repo != null ? RunGit(repo, "log -n 5 --format=\"%s\"") : "";
            if (notes.Length > 0)
            {
                var lines = notes.Split(new[] { '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries);
                foreach (var l in lines)
                    Row("•", l, new TextBlock { Text = "" });
            }
            else
            {
                Row("What's in this build", "WingVIn-style Updates, Benchmarks, Dev Performance Advisor, Live GitHub suggestions, and rounded UI.", new TextBlock { Text = "" });
            }

            Box("Update Preferences");
            string channel = (own.Get("update_channel") ?? "stable").Trim().ToLowerInvariant();
            Choices("Update channel", "Nightly receives more frequent updates and may include experimental changes.", channel,
                v => own.Set("update_channel", v), "stable|Stable", "nightly|Nightly");

            bool autoUpd = (own.Get("auto_update") ?? "off").Trim().ToLowerInvariant() == "on";
            var autoToggle = new Button { Style = (Style)Window.FindResource("Flip"), Tag = autoUpd ? "on" : "off", MinWidth = 70 };
            autoToggle.Content = new TextBlock { Text = autoUpd ? "On" : "Off", Foreground = Brush(autoUpd ? "Soft" : "Muted"), FontSize = 13 };
            autoToggle.Click += delegate
            {
                own.Set("auto_update", autoUpd ? "off" : "on");
                Show("Updates");
            };
            Row("Auto Update", "When Heatwave opens, check and notify for available updates.", autoToggle);

            bool notify = (own.Get("update_notifications") ?? "on").Trim().ToLowerInvariant() == "on";
            var notifyToggle = new Button { Style = (Style)Window.FindResource("Flip"), Tag = notify ? "on" : "off", MinWidth = 70 };
            notifyToggle.Content = new TextBlock { Text = notify ? "On" : "Off", Foreground = Brush(notify ? "Soft" : "Muted"), FontSize = 13 };
            notifyToggle.Click += delegate
            {
                own.Set("update_notifications", notify ? "off" : "on");
                Show("Updates");
            };
            Row("Update notifications", "Show a notice when a newer build is available.", notifyToggle);

            Box("Old Run Logs");
            string logDir = Path.Combine(home, "logs");
            var oldLogs = new List<FileInfo>();
            if (Directory.Exists(logDir))
            {
                var all = Directory.GetFiles(logDir, "*.log").Select(p => new FileInfo(p)).OrderByDescending(f => f.LastWriteTime).ToList();
                if (all.Count > 5) oldLogs.AddRange(all.Skip(5));
            }
            long oldBytes = oldLogs.Sum(f => f.Length);
            string logInfo = oldLogs.Count == 0
                ? "Nothing to remove (keeps newest 5 logs)."
                : (oldLogs.Count + " older log file(s) (" + (oldBytes / 1024) + " KB) can be removed.");
            var rmBtn = SmallBtn("Remove...", delegate
            {
                int removed = 0;
                foreach (var fi in oldLogs)
                {
                    try { fi.Delete(); removed++; } catch { }
                    string err = fi.FullName + ".err";
                    if (File.Exists(err)) { try { File.Delete(err); } catch { } }
                }
                Say("Removed " + removed + " old log file(s).");
                Show("Updates");
            });
            rmBtn.IsEnabled = oldLogs.Count > 0;
            Row("Old run logs", logInfo, rmBtn);

            Box("Roll Back to an Earlier Build");
            var backups = new List<FileInfo>();
            if (Directory.Exists(home))
            {
                foreach (var p in Directory.GetFiles(home, "Heatwave.exe.*"))
                {
                    string ext = Path.GetExtension(p).ToLowerInvariant();
                    if (ext == ".orig" || Path.GetFileName(p).StartsWith("Heatwave.exe.bak", StringComparison.OrdinalIgnoreCase))
                        backups.Add(new FileInfo(p));
                }
            }
            Row("Save current backup", "Snapshot the currently installed Heatwave.exe before updating.",
                SmallBtn("Backup now", delegate
                {
                    try
                    {
                        string dst = Path.Combine(home, "Heatwave.exe.bak-" + DateTime.Now.ToString("yyyyMMdd-HHmmss"));
                        File.Copy(exePath, dst, true);
                        Say("Saved backup: " + Path.GetFileName(dst));
                        Show("Updates");
                    }
                    catch (Exception ex) { Say("Backup failed: " + ex.Message); }
                }));

            if (backups.Count == 0)
            {
                Row("No earlier builds", "Click 'Backup now' above to keep a rollback copy.", new TextBlock { Text = "—", Foreground = Brush("Muted") });
            }
            else
            {
                foreach (var b in backups.OrderByDescending(f => f.LastWriteTime))
                {
                    string capPath = b.FullName;
                    string capName = b.Name;
                    Row(capName, b.LastWriteTime.ToString("yyyy-MM-dd HH:mm") + "  •  " + (b.Length / 1024) + " KB",
                        SmallBtn("Roll back", delegate { RollbackHeatwave(capPath, capName); }));
                }
            }
        }

        void CheckForHeatwaveUpdates()
        {
            if (checkingUpdate) return;
            checkingUpdate = true;
            lastUpdateStatus = "Checking for updates...";
            lastUpdateDetail = "";
            Show("Updates");
            string repo = HeatwaveRepoDir();
            System.Threading.ThreadPool.QueueUserWorkItem(delegate
            {
                string status = "Heatwave is up to date";
                string detail = "";
                if (repo != null)
                {
                    RunGit(repo, "fetch --quiet");
                    string behind = RunGit(repo, "rev-list --count HEAD..@{u}");
                    int n = 0;
                    if (int.TryParse(behind, out n) && n > 0)
                    {
                        status = "Update available (" + n + " new commit(s))";
                        detail = "Run git pull & rebuild in " + repo;
                    }
                    else
                    {
                        detail = "Up to date with remote";
                    }
                }
                else
                {
                    detail = "No local git repo at E:\\PS5\\repos\\heatwave";
                }
                Window.Dispatcher.BeginInvoke(new Action(delegate
                {
                    checkingUpdate = false;
                    lastUpdateStatus = status;
                    lastUpdateDetail = detail;
                    Say(status);
                    if (tab == "Updates") Show("Updates");
                }));
            });
        }

        void RollbackHeatwave(string backupPath, string label)
        {
            try
            {
                string target = Path.Combine(home, "Heatwave.exe");
                string bat = Path.Combine(Path.GetTempPath(), "hw-rollback-" + Guid.NewGuid().ToString("N") + ".cmd");
                var sb = new StringBuilder();
                sb.AppendLine("@echo off");
                sb.AppendLine("ping 127.0.0.1 -n 2 >nul");
                sb.AppendLine("copy /Y \"" + backupPath + "\" \"" + target + "\" >nul");
                sb.AppendLine("start \"\" \"" + target + "\"");
                sb.AppendLine("del \"%~f0\"");
                File.WriteAllText(bat, sb.ToString(), Encoding.ASCII);
                Process.Start(new ProcessStartInfo("cmd.exe", "/c \"" + bat + "\"") { CreateNoWindow = true, UseShellExecute = false });
                Window.Close();
            }
            catch (Exception ex) { Say("Rollback failed: " + ex.Message); }
        }
    }
}
