using System.IO;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace CodecRouter;

public enum PlayerTarget
{
    MoviesAndTv,   // Win10 自带「电影和电视」
    Custom,        // 用户指定的播放器
    SystemDefault, // 系统默认关联
    Unconfigured   // 未配置：打开时在主页面让用户选择播放器
}

public class CodecRule
{
    public PlayerTarget Target { get; set; } = PlayerTarget.MoviesAndTv;
    public string ExePath { get; set; } = "";
    public string Arguments { get; set; } = "\"{file}\"";
}

public class CustomPlayer
{
    public string Name { get; set; } = "";
    public string ExePath { get; set; } = "";
}

public class AppSettings
{
    public Dictionary<string, CodecRule> Rules { get; set; } = new();
    public List<string> RecentFiles { get; set; } = new();
    public List<CustomPlayer> CustomPlayers { get; set; } = new();
    public int Version { get; set; } = 2;

    /// <summary>播放器扫描缓存：避免每次打开设置/选择面板都重扫注册表。</summary>
    public List<InstalledPlayer>? PlayerCache { get; set; }
    public DateTime PlayerCacheTime { get; set; } = DateTime.MinValue;

    /// <summary>
    /// 「电影和电视」无需额外扩展即可可靠播放的编码。
    /// HEVC/AV1/MPEG-2/VP9 依赖商店扩展（未必已装），其余编码完全不支持，
    /// 因此默认一律「未配置」，由用户指定播放器。
    /// </summary>
    public static readonly HashSet<string> MoviesTvSupported = new() { "H264", "WMV" };

    public static readonly string[] KnownCodecs =
        { "HEVC", "H264", "AV1", "VP9", "VP8", "MPEG4", "MPEG2", "MPEG1", "WMV",
          "H263", "VP6", "REAL", "THEORA", "SCREEN", "UNKNOWN" };

    public static readonly Dictionary<string, string> CodecNames = new()
    {
        ["HEVC"] = "HEVC / H.265",
        ["H264"] = "H.264 / AVC",
        ["AV1"] = "AV1",
        ["VP9"] = "VP9",
        ["VP8"] = "VP8",
        ["MPEG4"] = "MPEG-4 Part 2 (Xvid/DivX)",
        ["MPEG2"] = "MPEG-2",
        ["MPEG1"] = "MPEG-1",
        ["WMV"] = "WMV / VC-1",
        ["H263"] = "H.263 (Sorenson)",
        ["VP6"] = "VP6 (Flash)",
        ["REAL"] = "RealVideo",
        ["THEORA"] = "Theora",
        ["SCREEN"] = "Screen Video",
        ["UNKNOWN"] = "未知 / 其他编码",
    };

    private static string SettingsPath => Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),
        "CodecRouterPlayer", "settings.json");

    public static AppSettings Load()
    {
        try
        {
            if (File.Exists(SettingsPath))
            {
                var s = JsonSerializer.Deserialize<AppSettings>(File.ReadAllText(SettingsPath));
                if (s != null) { s.Migrate(); s.EnsureDefaults(); return s; }
            }
        }
        catch { /* 损坏则重建 */ }
        var fresh = new AppSettings();
        fresh.EnsureDefaults();
        return fresh;
    }

    /// <summary>v1 → v2：电影和电视播不了的编码从默认 MoviesAndTv 改为未配置。</summary>
    private void Migrate()
    {
        if (Version >= 2) return;
        foreach (var (codec, rule) in Rules)
        {
            if (!MoviesTvSupported.Contains(codec) && rule.Target == PlayerTarget.MoviesAndTv)
                rule.Target = PlayerTarget.Unconfigured;
            if (rule.Target == PlayerTarget.Custom && string.IsNullOrWhiteSpace(rule.ExePath))
                rule.Target = PlayerTarget.Unconfigured;
        }
        Version = 2;
        Save();
    }

    public void EnsureDefaults()
    {
        foreach (var c in KnownCodecs)
        {
            if (!Rules.ContainsKey(c))
            {
                Rules[c] = MoviesTvSupported.Contains(c)
                    ? new CodecRule { Target = PlayerTarget.MoviesAndTv }
                    : new CodecRule { Target = PlayerTarget.Unconfigured };
            }
        }
    }

    public void Save()
    {
        var dir = Path.GetDirectoryName(SettingsPath)!;
        Directory.CreateDirectory(dir);
        File.WriteAllText(SettingsPath, JsonSerializer.Serialize(this,
            new JsonSerializerOptions { WriteIndented = true }));
    }

    public CodecRule RuleFor(string codec) =>
        Rules.TryGetValue(codec, out var r) ? r : Rules["UNKNOWN"];
}