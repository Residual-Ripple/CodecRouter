using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using Microsoft.Win32;

namespace CodecRouter;

/// <summary>
/// 系统集成（全部写 HKCU，无需管理员）：
/// - 默认打开方式：注册 ProgId + OpenWithProgids + Capabilities，然后引导用户
///   在系统「默认应用」页确认（Win10 的 UserChoice 受哈希保护，不能也不应绕过）。
/// - 视频封面缩略图：注册随包分发的 Shell 缩略图扩展（COM），
///   安装前备份原缩略图处理器，卸载时移除覆盖即恢复原状。
/// </summary>
public static class ShellIntegration
{
    public const string ProgId = "CodecRouterPlayer.Video";
    public const string ThumbClsid = "{D3A5C9E1-4B7F-4E2A-9C6D-1F8B3A5E7C90}";
    private const string ThumbHandlerKey = @"shellex\{e357fccd-a995-4576-b01f-234630154e96}";

    public static readonly string[] VideoExts =
    {
        ".mp4", ".m4v", ".mov", ".mkv", ".webm", ".avi", ".divx", ".3gp", ".3g2", ".f4v",
        ".ts", ".m2ts", ".mts", ".m2t", ".wmv", ".asf", ".flv",
        ".mpg", ".mpeg", ".vob", ".m1v", ".m2v", ".mpv", ".rm", ".rmvb", ".ogv", ".ogg"
    };

    private static string ExePath => Environment.ProcessPath
        ?? Process.GetCurrentProcess().MainModule!.FileName;

    public static string ThumbDir => Path.Combine(Path.GetDirectoryName(ExePath)!, "Thumb");
    private static string ThumbDll => Path.Combine(ThumbDir, "CodecRouterThumb.dll");

    // ---------- 默认打开方式 ----------

    public static void RegisterDefault()
    {
        var exe = ExePath;
        using (var classes = Registry.CurrentUser.CreateSubKey(@"Software\Classes"))
        {
            using (var prog = classes.CreateSubKey(ProgId))
            {
                prog.SetValue(null, "视频文件 (编码路由播放器)");
                using (var icon = prog.CreateSubKey("DefaultIcon"))
                    icon.SetValue(null, $"\"{exe}\",0");
                using (var cmd = prog.CreateSubKey(@"shell\open\command"))
                    cmd.SetValue(null, $"\"{exe}\" \"%1\"");
            }
            foreach (var ext in VideoExts)
            {
                using (var ow = classes.CreateSubKey($@"{ext}\OpenWithProgids"))
                    ow.SetValue(ProgId, new byte[0], RegistryValueKind.Binary);
                // Win11 按 ProgId 解析缩略图/属性：声明感知类型为 video，
                // 让 SystemFileAssociations\video 的系统视频缩略图链路生效
                using (var extKey = classes.CreateSubKey(ext))
                    extKey.SetValue("PerceivedType", "video");
            }
            // ProgId 下挂缩略图处理器（Win11 优先查 ProgId\shellex）
            if (IsThumbInstalled())
            using (var sh = classes.CreateSubKey($@"{ProgId}\{ThumbHandlerKey}"))
                sh.SetValue(null, ThumbClsid);
        }

        // 应用注册，让本程序出现在「默认应用」列表中
        using (var app = Registry.CurrentUser.CreateSubKey(@"Software\CodecRouterPlayer"))
        using (var cap = app.CreateSubKey("Capabilities"))
        {
            cap.SetValue("ApplicationName", "编码路由播放器");
            cap.SetValue("ApplicationDescription", "识别视频编码并按规则选择播放器");
            using (var fa = cap.CreateSubKey("FileAssociations"))
                foreach (var ext in VideoExts)
                    fa.SetValue(ext, ProgId);
        }
        using (var reg = Registry.CurrentUser.CreateSubKey(@"Software\RegisteredApplications"))
            reg.SetValue("CodecRouterPlayer", @"Software\CodecRouterPlayer\Capabilities");

        NotifyShell();
    }

    public static void UnregisterDefault()
    {
        using (var classes = Registry.CurrentUser.OpenSubKey(@"Software\Classes", true))
        {
            classes?.DeleteSubKeyTree(ProgId, false);
            foreach (var ext in VideoExts)
            {
                using var ow = classes?.OpenSubKey($@"{ext}\OpenWithProgids", true);
                ow?.DeleteValue(ProgId, false);
                using var extKey = classes?.OpenSubKey(ext, true);
                extKey?.DeleteValue("PerceivedType", false);
            }
        }
        using (var reg = Registry.CurrentUser.OpenSubKey(@"Software\RegisteredApplications", true))
            reg?.DeleteValue("CodecRouterPlayer", false);
        using (var app = Registry.CurrentUser.OpenSubKey(@"Software\CodecRouterPlayer", true))
        {
            app?.DeleteSubKeyTree("Capabilities", false);
            // 仅当没有其他数据（如缩略图备份）时删除主键
            if (app != null && app.SubKeyCount == 0 && app.ValueCount == 0)
            using (var software = Registry.CurrentUser.OpenSubKey(@"Software", true))
                software?.DeleteSubKeyTree("CodecRouterPlayer", false);
        }
        NotifyShell();
    }

    public static bool IsDefaultRegistered()
    {
        using var k = Registry.CurrentUser.OpenSubKey(@"Software\Classes\" + ProgId);
        return k != null;
    }

    /// <summary>打开系统「默认应用」设置页，由用户完成最终确认。</summary>
    public static void OpenDefaultAppsSettings()
    {
        Process.Start(new ProcessStartInfo("ms-settings:defaultapps") { UseShellExecute = true });
    }

    // ---------- 缩略图扩展 ----------

    public static bool ThumbFilesPresent => File.Exists(ThumbDll);

    public static bool IsThumbInstalled()
    {
        using var k = Registry.CurrentUser.OpenSubKey(
            @"Software\Classes\CLSID\" + ThumbClsid + @"\InprocServer32");
        return k?.GetValue(null) as string == ThumbDll;
    }

    public static void InstallThumbnails()
    {
        if (!ThumbFilesPresent)
            throw new FileNotFoundException("未找到缩略图组件，请确认 Thumb 文件夹与主程序在同一目录", ThumbDll);

        using (var clsid = Registry.CurrentUser.CreateSubKey(
            @"Software\Classes\CLSID\" + ThumbClsid + @"\InprocServer32"))
        {
            clsid.SetValue(null, ThumbDll);
            clsid.SetValue("ThreadingModel", "Both");
        }

        foreach (var ext in VideoExts)
        {
            // 备份当前生效的缩略图处理器（扩展本身 / SystemFileAssociations / ProgId / video）
            string? original = FindCurrentThumbHandler(ext);
            if (original != null)
            using (var bak = Registry.CurrentUser.CreateSubKey(
                @"Software\CodecRouterPlayer\ThumbBackup"))
                bak.SetValue(ext, original);

            using var sh = Registry.CurrentUser.CreateSubKey($@"Software\Classes\{ext}\{ThumbHandlerKey}");
            sh.SetValue(null, ThumbClsid);
        }
        // ProgId 已注册时同步挂上（Win11 优先查 ProgId\shellex）
        if (IsDefaultRegistered())
        using (var sh = Registry.CurrentUser.CreateSubKey($@"Software\Classes\{ProgId}\{ThumbHandlerKey}"))
            sh.SetValue(null, ThumbClsid);
        NotifyShell();
    }

    public static void UninstallThumbnails()
    {
        using (var classes = Registry.CurrentUser.OpenSubKey(@"Software\Classes", true))
        {
            foreach (var ext in VideoExts)
                classes?.DeleteSubKeyTree($@"{ext}\{ThumbHandlerKey}", false);
            classes?.DeleteSubKeyTree($@"{ProgId}\{ThumbHandlerKey}", false);
            classes?.DeleteSubKeyTree($@"CLSID\{ThumbClsid}", false);
        }
        using (var app = Registry.CurrentUser.OpenSubKey(@"Software\CodecRouterPlayer", true))
            app?.DeleteSubKeyTree("ThumbBackup", false);
        NotifyShell();
    }

    private static string? FindCurrentThumbHandler(string ext)
    {
        // 依次查找：.ext 直接注册 → SystemFileAssociations\.ext → ProgId → video 感知类型
        using var classesRoot = RegistryKey.OpenBaseKey(RegistryHive.ClassesRoot, RegistryView.Default);
        string? direct = classesRoot.OpenSubKey($@"{ext}\{ThumbHandlerKey}")?.GetValue(null) as string;
        if (IsValidClsid(direct)) return direct;
        string? sysAssoc = classesRoot.OpenSubKey(
            $@"SystemFileAssociations\{ext}\{ThumbHandlerKey}")?.GetValue(null) as string;
        if (IsValidClsid(sysAssoc)) return sysAssoc;
        var progId = classesRoot.OpenSubKey(ext)?.GetValue(null) as string;
        if (!string.IsNullOrEmpty(progId))
        {
            string? viaProg = classesRoot.OpenSubKey(
                $@"{progId}\{ThumbHandlerKey}")?.GetValue(null) as string;
            if (IsValidClsid(viaProg)) return viaProg;
        }
        string? video = classesRoot.OpenSubKey(
            @"SystemFileAssociations\video\" + ThumbHandlerKey)?.GetValue(null) as string;
        if (IsValidClsid(video)) return video;
        return null;
    }

    private static bool IsValidClsid(string? s) =>
        !string.IsNullOrWhiteSpace(s) && Guid.TryParse(s, out _) &&
        !string.Equals(s, ThumbClsid, StringComparison.OrdinalIgnoreCase);

    private static void NotifyShell() =>
        SHChangeNotify(0x08000000 /*SHCNE_ASSOCCHANGED*/, 0 /*SHCNF_IDLIST*/, IntPtr.Zero, IntPtr.Zero);

    [DllImport("shell32.dll")]
    private static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}