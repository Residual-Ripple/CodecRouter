//! 按规则启动播放器：
//! - 「电影和电视」通过 COM `IApplicationActivationManager.ActivateForFile` 携带文件激活 UWP 应用；
//! - 自定义播放器直接启动进程并按 `{file}` 模板传入参数；
//! - 系统默认走 shell 关联，并做「默认即本程序」的自循环防护；
//! - 当前播放器失效时，依次回退到用户在设置中选过的其他自定义播放器。

use crate::codec::{PROG_ID, MOVIES_TV_AUMID};
use crate::settings::{AppSettings, CodecRule, PlayerTarget};
use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use windows::core::PCWSTR;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    CLSCTX_LOCAL_SERVER,
};
use windows::Win32::UI::Shell::{
    ApplicationActivationManager, IApplicationActivationManager, IShellItem, IShellItemArray,
    SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use winreg::enums::*;
use winreg::RegKey;

/// 启动结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchOutcome {
    pub success: bool,
    pub message: String,
}

impl LaunchOutcome {
    fn ok(message: impl Into<String>) -> Self {
        Self {
            success: true,
            message: message.into(),
        }
    }
    fn fail(message: impl Into<String>) -> Self {
        Self {
            success: false,
            message: message.into(),
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 确保当前线程已初始化 COM（STA）。
pub fn ensure_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    }
}

/// 按规则启动播放器。
pub fn launch(file_path: &str, rule: &CodecRule, settings: Option<&AppSettings>) -> LaunchOutcome {
    if !Path::new(file_path).is_file() {
        return LaunchOutcome::fail(format!("文件不存在: {}", file_path));
    }
    match rule.target {
        PlayerTarget::MoviesAndTv => launch_movies_and_tv(file_path, settings, true),
        PlayerTarget::Custom => {
            let custom = launch_custom(file_path, rule);
            if !custom.success {
                if let Some(s) = settings {
                    // 当前规则播放器失效 → 尝试用户在设置里选过的其他播放器
                    if let Some(alt) = try_user_configured(file_path, Some(s), Some(&rule.exe_path)) {
                        return LaunchOutcome::ok(format!("{}；{}", custom.message, alt));
                    }
                }
            }
            custom
        }
        PlayerTarget::Unconfigured => {
            if let Some(pick) = try_user_configured(file_path, settings, None) {
                return LaunchOutcome::ok(pick);
            }
            LaunchOutcome::fail("该编码尚未配置播放器")
        }
        PlayerTarget::SystemDefault => {
            // 系统默认可能就是本程序（已设为默认播放器），直接 shell 打开会无限拉起自身
            if is_self_default(file_path) {
                if let Some(alt) = try_user_configured(file_path, settings, None) {
                    return LaunchOutcome::ok(format!("系统默认即本程序，{}", alt));
                }
                let mt = launch_movies_and_tv(file_path, None, false);
                if mt.success {
                    return LaunchOutcome::ok("系统默认即本程序，已改用「电影和电视」打开");
                }
                return LaunchOutcome::fail(
                    "系统默认播放器就是本程序，且设置中没有可用的自定义播放器。请在设置中为该编码指定播放器",
                );
            }
            match shell_open(file_path) {
                Ok(()) => LaunchOutcome::ok("已交给系统默认播放器"),
                Err(msg) => {
                    if let Some(alt) = try_user_configured(file_path, settings, None) {
                        return LaunchOutcome::ok(format!("系统默认打开失败，{}", alt));
                    }
                    LaunchOutcome::fail(format!("系统默认打开失败: {}", msg))
                }
            }
        }
    }
}

/// 依次尝试用户在设置规则中已选择的自定义播放器（去重、跳过失效路径与当前已失败的路径）。
/// 只使用用户明确配置过的播放器，绝不使用仅扫描到而未被选择的播放器。
fn try_user_configured(
    file_path: &str,
    settings: Option<&AppSettings>,
    exclude_exe: Option<&str>,
) -> Option<String> {
    let settings = settings?;
    let mut tried: HashSet<String> = HashSet::new();
    if let Some(e) = exclude_exe {
        if !e.trim().is_empty() {
            tried.insert(e.to_lowercase());
        }
    }
    for r in settings.rules.values() {
        if r.target != PlayerTarget::Custom || r.exe_path.trim().is_empty() {
            continue;
        }
        if !tried.insert(r.exe_path.to_lowercase()) {
            continue;
        }
        if !Path::new(&r.exe_path).is_file() {
            continue;
        }
        let outcome = launch_custom(file_path, r);
        if outcome.success {
            return Some(format!(
                "已改用你在设置中选择的播放器: {}",
                stem(&r.exe_path)
            ));
        }
    }
    None
}

fn launch_custom(file_path: &str, rule: &CodecRule) -> LaunchOutcome {
    if rule.exe_path.trim().is_empty() {
        return LaunchOutcome::fail("未设置自定义播放器路径，请先在「设置」中指定");
    }
    if !Path::new(&rule.exe_path).is_file() {
        return LaunchOutcome::fail(format!("播放器不存在: {}", rule.exe_path));
    }
    let template = if rule.arguments.trim().is_empty() {
        "\"{file}\""
    } else {
        rule.arguments.as_str()
    };
    let args = template.replace("{file}", file_path);
    let mut cmd = Command::new(&rule.exe_path);
    cmd.raw_arg(args);
    if let Some(dir) = Path::new(&rule.exe_path).parent() {
        cmd.current_dir(dir);
    }
    match cmd.spawn() {
        Ok(_) => LaunchOutcome::ok(format!(
            "已用自定义播放器打开: {}",
            stem(&rule.exe_path)
        )),
        Err(e) => LaunchOutcome::fail(e.to_string()),
    }
}

fn launch_movies_and_tv(
    file_path: &str,
    settings: Option<&AppSettings>,
    allow_fallback: bool,
) -> LaunchOutcome {
    ensure_com();
    let result: windows::core::Result<()> = (|| {
        unsafe {
            let mgr: IApplicationActivationManager =
                CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
            let wfile = wide(file_path);
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wfile.as_ptr()), None)?;
            let array: IShellItemArray = SHCreateShellItemArrayFromShellItem(&item)?;
            let aumid = wide(MOVIES_TV_AUMID);
            let verb = wide("play");
            mgr.ActivateForFile(PCWSTR(aumid.as_ptr()), &array, PCWSTR(verb.as_ptr()))?;
            Ok(())
        }
    })();
    match result {
        Ok(()) => LaunchOutcome::ok("已用「电影和电视」打开"),
        Err(e) => {
            let reason = format!("「电影和电视」激活失败 (0x{:08X})", e.code().0 as u32);
            if allow_fallback {
                fallback_shell(file_path, &reason, settings)
            } else {
                LaunchOutcome::fail(reason)
            }
        }
    }
}

/// 判断该文件的系统默认打开方式是否指向本程序：
/// UserChoice ProgId → 我们的 ProgId，或 open 命令包含本 exe 路径。
pub fn is_self_default(file_path: &str) -> bool {
    let ext = match Path::new(file_path).extension() {
        Some(e) => format!(".{}", e.to_string_lossy().to_ascii_lowercase()),
        None => return false,
    };
    if ext.len() <= 1 {
        return false;
    }
    let mut prog_id: Option<String> = None;
    if let Ok(uc) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{}\UserChoice",
        ext
    )) {
        if let Ok(p) = uc.get_value::<String, _>("ProgId") {
            if !p.is_empty() {
                prog_id = Some(p);
            }
        }
    }
    if prog_id.is_none() {
        if let Ok(ext_key) = RegKey::predef(HKEY_CLASSES_ROOT).open_subkey(&ext) {
            if let Ok(p) = ext_key.get_value::<String, _>("") {
                if !p.is_empty() {
                    prog_id = Some(p);
                }
            }
        }
    }
    let Some(prog_id) = prog_id else {
        return false;
    };
    if prog_id == PROG_ID {
        return true;
    }
    let Ok(cmd) = RegKey::predef(HKEY_CLASSES_ROOT)
        .open_subkey(format!(r"{}\shell\open\command", prog_id))
    else {
        return false;
    };
    let Ok(command) = cmd.get_value::<String, _>("") else {
        return false;
    };
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe = exe.to_string_lossy().to_ascii_lowercase();
    let command = command.to_ascii_lowercase();
    !exe.is_empty() && command.contains(&exe)
}

fn fallback_shell(
    file_path: &str,
    reason: &str,
    settings: Option<&AppSettings>,
) -> LaunchOutcome {
    // 优先尝试用户在设置中已选择的播放器
    if let Some(alt) = try_user_configured(file_path, settings, None) {
        return LaunchOutcome::ok(format!("{}；{}", reason, alt));
    }
    // 默认打开方式若指向本程序，shell 打开会无限拉起自身，必须拦下
    if is_self_default(file_path) {
        return LaunchOutcome::fail(format!(
            "{}；系统默认即本程序，已阻止循环启动。请在设置中为该编码指定具体播放器",
            reason
        ));
    }
    match shell_open(file_path) {
        Ok(()) => LaunchOutcome::ok(format!("{}，已改用系统默认播放器", reason)),
        Err(msg) => LaunchOutcome::fail(format!("{}；系统默认也失败: {}", reason, msg)),
    }
}

/// 用系统 shell 关联打开文件（ShellExecuteW "open"）。
fn shell_open(file_path: &str) -> Result<(), String> {
    let wfile = wide(file_path);
    let wopen = wide("open");
    let r = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(wopen.as_ptr()),
            PCWSTR(wfile.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (r.0 as isize) > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW 失败 (code {})", r.0 as isize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_fails_fast() {
        let rule = CodecRule::new(PlayerTarget::Custom, r"C:\Windows\System32\notepad.exe");
        let out = launch(r"Z:\no\such\video.mkv", &rule, None);
        assert!(!out.success);
        assert!(out.message.starts_with("文件不存在: "));
    }

    #[test]
    fn custom_rule_validation_messages() {
        let dir = std::env::temp_dir().join(format!("cr-launch-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("v.mkv");
        std::fs::write(&file, b"x").unwrap();
        let f = file.to_string_lossy().to_string();

        let rule = CodecRule::new(PlayerTarget::Custom, "   ");
        let out = launch(&f, &rule, None);
        assert!(!out.success);
        assert_eq!(out.message, "未设置自定义播放器路径，请先在「设置」中指定");

        let rule = CodecRule::new(PlayerTarget::Custom, r"C:\nope\missing-player.exe");
        let out = launch(&f, &rule, None);
        assert!(!out.success);
        assert_eq!(out.message, r"播放器不存在: C:\nope\missing-player.exe");

        let rule = CodecRule::new(PlayerTarget::Unconfigured, "");
        let mut s = AppSettings::new();
        s.ensure_defaults();
        let out = launch(&f, &rule, Some(&s));
        assert!(!out.success);
        assert_eq!(out.message, "该编码尚未配置播放器");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn template_defaults() {
        // 模板为空时默认 "\"{file}\""
        let dir = std::env::temp_dir().join(format!("cr-launch-tpl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake_exe = dir.join("fake.exe");
        // 写一个不可执行的假 exe：spawn 会失败，但不影响校验逻辑分支
        std::fs::write(&fake_exe, b"not a real pe").unwrap();
        let rule = CodecRule::new(PlayerTarget::Custom, fake_exe.to_string_lossy());
        assert_eq!(rule.arguments, "\"{file}\"");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
