// The files the launcher reads and changes, and the folders the game uses.
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;

namespace Heatwave
{

/// A file of "key = value" lines. A change replaces its own line and leaves every other one, comments
/// included, as it is.
sealed class Ini
{
    readonly string path;
    readonly bool comments;

    /// comments: whether a ; ends a value (not in a file of paths, which may hold one).
    public Ini(string path, bool comments) { this.path = path; this.comments = comments; }

    static bool Is(string line, string key)
    {
        int i = line.IndexOf('=');
        return i > 0 && line.Substring(0, i).Trim().Equals(key, StringComparison.OrdinalIgnoreCase);
    }

    public string Get(string key)
    {
        if (!File.Exists(path)) return null;
        // (The last line of a key counts, as in the game's own reading.)
        var line = File.ReadAllLines(path).LastOrDefault(l => Is(l, key));
        if (line == null) return null;
        var value = line.Substring(line.IndexOf('=') + 1);
        if (comments) value = value.Split(';')[0];
        value = value.Trim();
        return value.Length == 0 ? null : value;
    }

    /// null takes the key out.
    public void Set(string key, string value)
    {
        var bytes = File.Exists(path) ? File.ReadAllBytes(path) : new byte[0];
        bool marked = bytes.Length >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF;
        // A file with paths is read by PowerShell too, which needs the mark to know it is UTF-8.
        // (Never one for the menu's file: the game reads its first line wrong with a mark before it.)
        var encoding = new UTF8Encoding(!Path.GetFileName(path).Equals("menu_style.ini", StringComparison.OrdinalIgnoreCase) && (marked || !comments));
        var text = marked ? Encoding.UTF8.GetString(bytes, 3, bytes.Length - 3) : Encoding.UTF8.GetString(bytes);
        var end = text.Contains("\r\n") ? "\r\n" : "\n";
        var lines = text.Replace("\r\n", "\n").Split('\n').ToList();
        if (lines[lines.Count - 1].Length == 0) lines.RemoveAt(lines.Count - 1);
        int at = lines.FindLastIndex(l => Is(l, key));
        if (value == null) lines.RemoveAll(l => Is(l, key));
        else if (at >= 0) lines[at] = key + " = " + value;
        else lines.Add(key + " = " + value);
        Files.Write(path, string.Concat(lines.Select(l => l + end)), encoding);
    }
}

static class Files
{
    /// Written beside it first and put in its place: never half a file.
    public static void Write(string path, string text, Encoding encoding)
    {
        File.WriteAllText(path + ".new", text, encoding);
        if (File.Exists(path)) File.Replace(path + ".new", path, null); else File.Move(path + ".new", path);
    }

    public static string Clean(string path) { return Path.GetFullPath(path).TrimEnd('\\'); }

    /// Whether `inner` is `outer` or lies in it.
    public static bool Within(string inner, string outer)
    {
        return (Clean(inner) + "\\").StartsWith(Clean(outer) + "\\", StringComparison.OrdinalIgnoreCase);
    }

    /// Free bytes on the drive of `path`, or -1.
    public static long Free(string path)
    {
        try { return new DriveInfo(Path.GetPathRoot(Path.GetFullPath(path))).AvailableFreeSpace; }
        catch (Exception) { return -1; }
    }

    public static string Size(long bytes)
    {
        if (bytes >= 1L << 30) return (bytes / (double)(1L << 30)).ToString("0.0", System.Globalization.CultureInfo.InvariantCulture) + " GB";
        return Math.Max(1, bytes >> 20) + " MB";
    }

    /// Copies all of `from` into the new folder `to`. It is made under another name and gets its own when
    /// everything is there, so a copy cut short is never taken for a whole one. tell(done, all) in bytes, all
    /// -1 while they are counted; stop() asks whether to give up. False if given up.
    public static bool Copy(string from, string to, Action<long, long> tell, Func<bool> stop)
    {
        var part = to + ".part-" + Guid.NewGuid().ToString("N").Substring(0, 8);
        try
        {
            var all = new List<FileInfo>();
            long bytes = 0;
            foreach (var f in new DirectoryInfo(from).EnumerateFiles("*", SearchOption.AllDirectories))
            {
                if (stop()) return false;
                all.Add(f);
                bytes += f.Length;
                if (all.Count % 500 == 0) tell(bytes, -1);
            }
            long free = Free(to);
            if (free >= 0 && free < bytes + (1L << 30))
                throw new IOException("There is not enough room: " + Size(bytes) + " are needed and " + Size(free) + " are free.");
            Directory.CreateDirectory(part);
            foreach (var d in new DirectoryInfo(from).EnumerateDirectories("*", SearchOption.AllDirectories))
                Directory.CreateDirectory(part + d.FullName.Substring(Clean(from).Length));
            long done = 0;
            for (int i = 0; i < all.Count; i++)
            {
                if (stop()) return false;
                var copy = part + all[i].FullName.Substring(Clean(from).Length);
                all[i].CopyTo(copy);
                if (new FileInfo(copy).Length != all[i].Length) throw new IOException("Not copied whole: " + all[i].FullName);
                done += all[i].Length;
                if (i % 50 == 0) tell(done, bytes);
            }
            if (Directory.Exists(to)) Directory.Delete(to);  // (Empty: anything else is refused here.)
            Directory.Move(part, to);
            return true;
        }
        finally
        {
            // What is left of a copy cut short: made above, by this call alone.
            if (Directory.Exists(part)) try { Directory.Delete(part, true); } catch (Exception) { }
        }
    }
}

/// Windows' own window to choose a folder.
static class FolderPicker
{
    [ComImport, Guid("DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7")]
    class Dialog { }

    [ComImport, Guid("42F85136-DB7E-439C-85F1-E4075D135FC8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IFileDialog
    {
        [PreserveSig] int Show(IntPtr owner);
        void SetFileTypes(uint n, IntPtr types);
        void SetFileTypeIndex(uint i);
        void GetFileTypeIndex(out uint i);
        void Advise(IntPtr events, out uint cookie);
        void Unadvise(uint cookie);
        void SetOptions(uint options);
        void GetOptions(out uint options);
        void SetDefaultFolder(IShellItem item);
        void SetFolder(IShellItem item);
        void GetFolder(out IShellItem item);
        void GetCurrentSelection(out IShellItem item);
        void SetFileName([MarshalAs(UnmanagedType.LPWStr)] string name);
        void GetFileName([MarshalAs(UnmanagedType.LPWStr)] out string name);
        void SetTitle([MarshalAs(UnmanagedType.LPWStr)] string title);
        void SetOkButtonLabel([MarshalAs(UnmanagedType.LPWStr)] string text);
        void SetFileNameLabel([MarshalAs(UnmanagedType.LPWStr)] string label);
        void GetResult(out IShellItem item);
    }

    [ComImport, Guid("43826D1E-E718-42EE-BC55-A1E261C37BFE"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IShellItem
    {
        void BindToHandler(IntPtr context, ref Guid handler, ref Guid id, out IntPtr result);
        void GetParent(out IShellItem parent);
        void GetDisplayName(uint kind, [MarshalAs(UnmanagedType.LPWStr)] out string name);
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
    static extern void SHCreateItemFromParsingName(string path, IntPtr context, ref Guid id, out IShellItem item);

    /// The folder chosen, or null.
    public static string Pick(IntPtr owner, string title, string start)
    {
        var dialog = (IFileDialog)new Dialog();
        try
        {
            uint options;
            dialog.GetOptions(out options);
            dialog.SetOptions(options | 0x20 | 0x40);  // folders only, and only of the file system
            dialog.SetTitle(title);
            if (start != null && Directory.Exists(start))
            {
                IShellItem at;
                var id = typeof(IShellItem).GUID;
                SHCreateItemFromParsingName(start, IntPtr.Zero, ref id, out at);
                dialog.SetFolder(at);
            }
            if (dialog.Show(owner) != 0) return null;
            IShellItem item;
            string path;
            dialog.GetResult(out item);
            item.GetDisplayName(0x80058000, out path);
            return path;
        }
        finally { Marshal.FinalReleaseComObject(dialog); }
    }
}

}
