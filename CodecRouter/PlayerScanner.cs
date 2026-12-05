using System.IO;
using Microsoft.Win32;

namespace CodecRouter;

public record InstalledPlayer(string Name, string ExePath, bool IsCustom = false);

/// <summary>
/// 扫描系统中已安装的视频播放器：
/// 1) 注册表 App Paths（含 WOW6432Node）
/// 2) 卸载列表（DisplayName 含播放器关键词，取 InstallLocation/DisplayIcon）
/// 3) 常见安装目录兜底
/// </summary>
public static class PlayerScanner
{
    // 已知播放器主程序文件名（小写）
    private static readonly Dictionary<string, string> KnownExes = new()
    {
        ["vlc.exe"] = "VLC media player",
        ["potplayermini64.exe"] = "PotPlayer 64",
        ["potplayermini.exe"] = "PotPlayer",
        ["potplayer64.exe"] = "PotPlayer 64",
        ["potplayer.exe"] = "PotPlayer",
        ["mpv.exe"] = "mpv",
        ["mpc-hc64.exe"] = "MPC-HC 64",
        ["mpc-hc.exe"] = "MPC-HC",
        ["mpc-be64.exe"] = "MPC-BE 64",
        ["mpc-be.exe"] = "MPC-BE",
        ["kmplayer.exe"] = "KMPlayer",
        ["kmplayer64.exe"] = "KMPlayer 64",
        ["qqplayer.exe"] = "QQ影音",
        ["smplayer.exe"] = "SMPlayer",
        ["mplayer.exe"] = "MPlayer",
        ["xmp.exe"] = "迅雷影音",
        ["aod.exe"] = "爱奇艺万能联播",
        ["baofeng.exe"] = "暴风影音",
        ["5kplayer.exe"] = "5KPlayer",
        ["gom.exe"] = "GOM Player",
        ["gomplayer.exe"] = "GOM Player",
        ["wmplayer.exe"] = "Windows Media Player",
        ["mpc-qt.exe"] = "MPC-QT",
        ["baka-mplayer.exe"] = "Baka MPlayer",
        ["iina.exe"] = "IINA",
        ["stellarplayer.exe"] = "恒星播放器",
        ["splayer.exe"] = "射手影音",
        ["k-litecodec.exe"] = "K-Lite",
        ["mpvnet.exe"] = "mpv.net",
    };

    private static readonly string[] UninstallKeywords =
    {
        "player", "播放器", "影音", "media player", "video", "vlc", "potplayer",
        "mpc", "kmplayer", "mpv", "解码", "codec"
    };

    // 常见相对安装路径（相对 Program Files / Program Files(x86) / LocalAppData\Programs）
    private static readonly (string Rel, string Name)[] CommonPaths =
    {
        (@"VideoLAN\VLC\vlc.exe", "VLC media player"),
        (@"DAUM\PotPlayer\PotPlayerMini64.exe", "PotPlayer 64"),
        (@"DAUM\PotPlayer\PotPlayerMini.exe", "PotPlayer"),
        (@"PotPlayer\PotPlayerMini64.exe", "PotPlayer 64"),
        (@"PotPlayer64\PotPlayerMini64.exe", "PotPlayer 64"),
        (@"MPC-HC\mpc-hc64.exe", "MPC-HC 64"),
        (@"MPC-BE\mpc-be64.exe", "MPC-BE 64"),
        (@"K-Lite Codec Pack\MPC-HC64\mpc-hc64.exe", "MPC-HC 64 (K-Lite)"),
        (@"KMPlayer\KMPlayer.exe", "KMPlayer"),
        (@"KMPlayer 64X\KMPlayer64.exe", "KMPlayer 64"),
        (@"Tencent\QQPlayer\QQPlayer.exe", "QQ影音"),
        (@"SMPlayer\smplayer.exe", "SMPlayer"),
        (@"mpv\mpv.exe", "mpv"),
        (@"mpv.net\mpvnet.exe", "mpv.net"),
        (@"Windows Media Player\wmplayer.exe", "Windows Media Player"),
        (@"XMP\XMP.exe", "迅雷影音"),
        (@"Thunder Network\XMP\XMP.exe", "迅雷影音"),
        (@"Baofeng\Baofeng.exe", "暴风影音"),
        (@"5KPlayer\5KPlayer.exe", "5KPlayer"),
        (@"GOM\GOM.exe", "GOM Player"),
    };

    /// <summary>
    /// 带缓存的扫描：7 天内直接用配置里的缓存（仍校验 exe 存在），
    /// 过期或无缓存才重扫注册表/目录。设置页「重新扫描」强制刷新。
    /// </summary>
    public static List<InstalledPlayer> ScanCached(AppSettings settings, bool force = false)
    {
        if (!force && settings.PlayerCache != null &&
            (DateTime.Now - settings.PlayerCacheTime).TotalDays < 7)
        {
            var alive = settings.PlayerCache.Where(p => File.Exists(p.ExePath)).ToList();
            if (alive.Count > 0) return alive;
        }
        var fresh = Scan();
        settings.PlayerCache = fresh;
        settings.PlayerCacheTime = DateTime.Now;
        settings.Save();
        return fresh;
    }

    public static List<InstalledPlayer> Scan()
    {
        var found = new Dictionary<string, InstalledPlayer>(StringComparer.OrdinalIgnoreCase);

        void Add(string name, string? path)
        {
            if (string.IsNullOrWhiteSpace(path)) return;
            path = path.Trim().Trim('"');
            // DisplayIcon 形如 "C:\...\app.exe,0"
            int comma = path.LastIndexOf(',');
            if (comma > 1 && path.Length - comma <= 5 && int.TryParse(path[(comma + 1)..], out _))
                path = path[..comma].Trim('"');
            if (!path.EndsWith(".exe", StringComparison.OrdinalIgnoreCase)) return;
            if (!File.Exists(path)) return;
            var full = Path.GetFullPath(path);
            if (!found.ContainsKey(full))
                found[full] = new InstalledPlayer(name, full);
        }

        // 1) App Paths
        foreach (var root in new[] { RegistryHive.LocalMachine, RegistryHive.CurrentUser })
        foreach (var view in new[] { RegistryView.Registry64, RegistryView.Registry32 })
        {
            try
            {
                using var baseKey = RegistryKey.OpenBaseKey(root, view);
                using var appPaths = baseKey.OpenSubKey(@"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths");
                if (appPaths == null) continue;
                foreach (var sub in appPaths.GetSubKeyNames())
                {
                    if (!KnownExes.TryGetValue(sub.ToLowerInvariant(), out var name)) continue;
                    using var k = appPaths.OpenSubKey(sub);
                    Add(name, k?.GetValue(null) as string);
                }
            }
            catch { /* 权限不足则跳过 */ }
        }

        // 2) 卸载列表
        string[] uninstallRoots =
        {
            @"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            @"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        };
        foreach (var root in new[] { RegistryHive.LocalMachine, RegistryHive.CurrentUser })
        foreach (var rel in uninstallRoots)
        {
            try
            {
                using var baseKey = RegistryKey.OpenBaseKey(root, RegistryView.Default);
                using var uninstall = baseKey.OpenSubKey(rel);
                if (uninstall == null) continue;
                foreach (var sub in uninstall.GetSubKeyNames())
                {
                    using var k = uninstall.OpenSubKey(sub);
                    if (k == null) continue;
                    var display = k.GetValue("DisplayName") as string;
                    if (string.IsNullOrWhiteSpace(display)) continue;
                    var lower = display.ToLowerInvariant();
                    if (!UninstallKeywords.Any(w => lower.Contains(w))) continue;
                    // 排除本程序自身与纯解码器包无主程序的情况
                    if (lower.Contains("codecrouter")) continue;

                    var icon = k.GetValue("DisplayIcon") as string;
                    Add(display, icon);
                    var loc = k.GetValue("InstallLocation") as string;
                    if (!string.IsNullOrWhiteSpace(loc) && Directory.Exists(loc))
                    {
                        try
                        {
                            foreach (var exe in Directory.EnumerateFiles(loc, "*.exe"))
                                if (KnownExes.TryGetValue(Path.GetFileName(exe).ToLowerInvariant(), out var known))
                                    Add(display + " (" + known + ")", exe);
                        }
                        catch { }
                    }
                }
            }
            catch { }
        }

        // 3) 常见目录
        var bases = new[]
        {
            Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),
            Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86),
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Programs"),
        };
        foreach (var b in bases)
        {
            if (string.IsNullOrEmpty(b)) continue;
            foreach (var (rel, name) in CommonPaths)
                Add(name, Path.Combine(b, rel));
        }

        return found.Values
            .OrderBy(p => p.Name, StringComparer.OrdinalIgnoreCase)
            .ToList();
    }
}