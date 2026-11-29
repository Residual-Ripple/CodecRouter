using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;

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

    public static LaunchOutcome Launch(string filePath, CodecRule rule)
    {
        if (!File.Exists(filePath))
            return new(false, "文件不存在: " + filePath);
        try
        {
            switch (rule.Target)
            {
                case PlayerTarget.MoviesAndTv:
                    return LaunchMoviesAndTv(filePath);
                case PlayerTarget.Custom:
                    return LaunchCustom(filePath, rule);
                default:
                    Process.Start(new ProcessStartInfo(filePath) { UseShellExecute = true });
                    return new(true, "已交给系统默认播放器");
            }
        }
        catch (Exception ex)
        {
            return new(false, ex.Message);
        }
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

    private static LaunchOutcome LaunchMoviesAndTv(string filePath)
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
            return FallbackShell(filePath, $"「电影和电视」激活失败 (0x{hr:X8})");
        }
        catch (Exception ex)
        {
            return FallbackShell(filePath, "「电影和电视」不可用: " + ex.Message);
        }
    }

    private static LaunchOutcome FallbackShell(string filePath, string reason)
    {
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