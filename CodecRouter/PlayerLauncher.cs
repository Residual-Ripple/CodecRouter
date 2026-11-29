using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using Microsoft.Win32;

namespace CodecRouter;

public record LaunchOutcome(bool Success, string Message);

/// <summary>
/// 按规则启动播放器：
/// - 「电影和电视」通过 COM IApplicationActivationManager.ActivateForFile 携带文件激活 UWP 应用；
/// - 自定义播放器直接启动进程并传入文件路径；
/// - 系统默认走 shell 关联。
/// </summary>
public static class PlayerLauncher
{
    private const string MoviesTvAumid = "Microsoft.ZuneVideo_8wekyb3d8bbwe!Microsoft.ZuneVideo";

    public static LaunchOutcome Launch(string filePath, CodecRule rule, AppSettings? settings = null)
    {
        if (!File.Exists(filePath))
            return new(false, "文件不存在: " + filePath);
        try
        {
            switch (rule.Target)
            {
                case PlayerTarget.MoviesAndTv:
                    return LaunchMoviesAndTv(filePath, settings);
                case PlayerTarget.Custom:
                    var custom = LaunchCustom(filePath, rule);
                    if (!custom.Success && settings != null)
                    {
                        // 当前规则播放器失效 → 尝试用户在设置里选过的其他播放器
                        var alt = TryUserConfigured(filePath, settings, rule.ExePath);
                        if (alt != null) return new LaunchOutcome(true, custom.Message + "；" + alt.Value.Message);
                    }
                    return custom;
                case PlayerTarget.Unconfigured:
                    var pick = TryUserConfigured(filePath, settings, null);
                    if (pick != null) return new(true, pick.Value.Message);
                    return new(false, "该编码尚未配置播放器");
                default:
                    // 系统默认可能就是本程序（已设为默认播放器），直接 shell 打开会无限拉起自身
                    if (IsSelfDefault(filePath))
                    {
                        var alt = TryUserConfigured(filePath, settings, null);
                        if (alt != null) return new(true, "系统默认即本程序，" + alt.Value.Message);
                        var mt = LaunchMoviesAndTv(filePath, null, allowFallback: false);
                        if (mt.Success) return new(true, "系统默认即本程序，已改用「电影和电视」打开");
                        return new(false, "系统默认播放器就是本程序，且设置中没有可用的自定义播放器。请在设置中为该编码指定播放器");
                    }
                    try
                    {
                        Process.Start(new ProcessStartInfo(filePath) { UseShellExecute = true });
                        return new(true, "已交给系统默认播放器");
                    }
                    catch (Exception ex)
                    {
                        var alt = TryUserConfigured(filePath, settings, null);
                        if (alt != null) return new(true, "系统默认打开失败，" + alt.Value.Message);
                        return new(false, "系统默认打开失败: " + ex.Message);
                    }
            }
        }
        catch (Exception ex)
        {
            return new(false, ex.Message);
        }
    }

    /// <summary>
    /// 依次尝试用户在设置规则中已选择的自定义播放器（去重、跳过失效路径与当前已失败的路径）。
    /// 只使用用户明确配置过的播放器，绝不使用仅扫描到而未被选择的播放器。
    /// </summary>
    private static (bool Success, string Message)? TryUserConfigured(
        string filePath, AppSettings? settings, string? excludeExe)
    {
        if (settings == null) return null;
        var tried = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        if (!string.IsNullOrWhiteSpace(excludeExe)) tried.Add(excludeExe);
        foreach (var r in settings.Rules.Values)
        {
            if (r.Target != PlayerTarget.Custom || string.IsNullOrWhiteSpace(r.ExePath)) continue;
            if (!tried.Add(r.ExePath)) continue;
            if (!File.Exists(r.ExePath)) continue;
            var outcome = LaunchCustom(filePath, r);
            if (outcome.Success)
                return (true, "已改用你在设置中选择的播放器: " + Path.GetFileNameWithoutExtension(r.ExePath));
        }
        return null;
    }

    private static LaunchOutcome LaunchCustom(string filePath, CodecRule rule)
    {
        if (string.IsNullOrWhiteSpace(rule.ExePath))
            return new(false, "未设置自定义播放器路径，请先在「设置」中指定");
        if (!File.Exists(rule.ExePath))
            return new(false, "播放器不存在: " + rule.ExePath);
        var args = (string.IsNullOrWhiteSpace(rule.Arguments) ? "\"{file}\"" : rule.Arguments)
            .Replace("{file}", filePath);
        Process.Start(new ProcessStartInfo(rule.ExePath, args)
        {
            UseShellExecute = false,
            WorkingDirectory = Path.GetDirectoryName(rule.ExePath) ?? ""
        });
        return new(true, "已用自定义播放器打开: " + Path.GetFileNameWithoutExtension(rule.ExePath));
    }

    private static LaunchOutcome LaunchMoviesAndTv(string filePath, AppSettings? settings, bool allowFallback = true)
    {
        try
        {
            Guid iidShellItem = typeof(IShellItem).GUID;
            SHCreateItemFromParsingName(filePath, IntPtr.Zero, ref iidShellItem, out IShellItem item);
            Guid iidArray = typeof(IShellItemArray).GUID;
            SHCreateShellItemArrayFromShellItem(item, ref iidArray, out IShellItemArray array);
            var mgr = (IApplicationActivationManager)new ApplicationActivationManager();
            int hr = mgr.ActivateForFile(MoviesTvAumid, array, "play", out _);
            Marshal.ReleaseComObject(array);
            Marshal.ReleaseComObject(item);
            if (hr == 0) return new(true, "已用「电影和电视」打开");
            return allowFallback
                ? FallbackShell(filePath, $"「电影和电视」激活失败 (0x{hr:X8})", settings)
                : new(false, $"「电影和电视」激活失败 (0x{hr:X8})");
        }
        catch (Exception ex)
        {
            return allowFallback
                ? FallbackShell(filePath, "「电影和电视」不可用: " + ex.Message, settings)
                : new(false, "「电影和电视」不可用: " + ex.Message);
        }
    }

    /// <summary>
    /// 判断该文件的系统默认打开方式是否指向本程序：
    /// UserChoice ProgId → 我们的 ProgId，或 open 命令包含本 exe 路径。
    /// </summary>
    private static bool IsSelfDefault(string filePath)
    {
        try
        {
            var ext = Path.GetExtension(filePath).ToLowerInvariant();
            string? progId = null;
            using (var uc = Registry.CurrentUser.OpenSubKey(
                $@"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoice"))
                progId = uc?.GetValue("ProgId") as string;
            if (string.IsNullOrEmpty(progId))
            using (var extKey = Registry.ClassesRoot.OpenSubKey(ext))
                progId = extKey?.GetValue(null) as string;
            if (string.IsNullOrEmpty(progId)) return false;
            if (progId == ShellIntegration.ProgId) return true;

            using var cmd = Registry.ClassesRoot.OpenSubKey($@"{progId}\shell\open\command");
            var command = cmd?.GetValue(null) as string;
            if (string.IsNullOrEmpty(command)) return false;
            var self = Environment.ProcessPath ?? "";
            return self.Length > 0 && command.Contains(self, StringComparison.OrdinalIgnoreCase);
        }
        catch
        {
            return false; // 判断不了时按非自身处理
        }
    }

    private static LaunchOutcome FallbackShell(string filePath, string reason, AppSettings? settings)
    {
        // 优先尝试用户在设置中已选择的播放器（不使用仅扫描到而未被选择的）
        var alt = TryUserConfigured(filePath, settings, null);
        if (alt != null) return new(true, reason + "；" + alt.Value.Message);
        // 默认打开方式若指向本程序，shell 打开会无限拉起自身，必须拦下
        if (IsSelfDefault(filePath))
            return new(false, reason + "；系统默认即本程序，已阻止循环启动。请在设置中为该编码指定具体播放器");
        try
        {
            Process.Start(new ProcessStartInfo(filePath) { UseShellExecute = true });
            return new(true, reason + "，已改用系统默认播放器");
        }
        catch (Exception ex)
        {
            return new(false, reason + "；系统默认也失败: " + ex.Message);
        }
    }

    // ---- COM interop ----
    [ComImport, Guid("45BA127D-10A8-46EA-8AB7-56EA9078943C")]
    private class ApplicationActivationManager { }

    [ComImport, Guid("2e941141-7f97-4756-ba1d-9decde894a3d"),
     InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IApplicationActivationManager
    {
        int ActivateApplication(string appUserModelId, string arguments, uint options, out uint processId);
        int ActivateForFile(string appUserModelId, IShellItemArray itemArray, string verb, out uint processId);
        int ActivateForProtocol(string appUserModelId, IShellItemArray itemArray, out uint processId);
    }

    [ComImport, Guid("43826d1e-e718-42ee-bc55-a1e261c37bfe"),
     InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IShellItem
    {
        void BindToHandler(IntPtr pbc, ref Guid bhid, ref Guid riid, out IntPtr ppv);
        void GetParent(out IShellItem ppsi);
        void GetDisplayName(uint sigdnName, out IntPtr ppszName);
        void GetAttributes(uint sfgaoMask, out uint psfgaoAttribs);
        void Compare(IShellItem psi, uint hint, out int piOrder);
    }

    [ComImport, Guid("b63ea76d-1f85-456f-a19c-48159efa858b"),
     InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IShellItemArray
    {
        void BindToHandler(IntPtr pbc, ref Guid rbhid, ref Guid riid, out IntPtr ppvOut);
        void GetPropertyStore(int flags, ref Guid riid, out IntPtr ppv);
        void GetPropertyDescriptionList(ref Guid keyType, ref Guid riid, out IntPtr ppv);
        void GetAttributes(uint dwAttribFlags, uint sfgaoMask, out uint psfgaoAttribs);
        void GetCount(out uint pdwNumItems);
        void GetItemAt(uint dwIndex, out IShellItem ppsi);
        void EnumItems(out IntPtr ppenumShellItems);
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
    private static extern void SHCreateItemFromParsingName(
        string pszPath, IntPtr pbc, ref Guid riid, out IShellItem ppv);

    [DllImport("shell32.dll", PreserveSig = false)]
    private static extern void SHCreateShellItemArrayFromShellItem(
        IShellItem psi, ref Guid riid, out IShellItemArray ppv);
}