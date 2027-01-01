//! 系统集成（全部写 HKCU，无需管理员）：
//! - 默认打开方式：注册 ProgId + OpenWithProgids + Capabilities，然后引导用户在系统「默认应用」页确认；
//! - 视频封面缩略图：注册随包分发的 Shell 缩略图扩展（COM），安装前备份原处理器，卸载时移除覆盖即恢复原状；
//! - 开机自启动（新增）：HKCU Run 键，供常驻后台使用。

use crate::codec::{PROG_ID, THUMB_CLSID, THUMB_HANDLER_KEY, VIDEO_EXTS};
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::UI::Shell::{SHChangeNotify, ShellExecuteW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use winreg::enums::*;
use winreg::{RegKey, RegValue};

const CAPABILITIES_KEY: &str = r"Software\CodecRouterPlayer\Capabilities";
const APP_KEY: &str = r"Software\CodecRouterPlayer";
const BACKUP_KEY: &str = r"Software\CodecRouterPlayer\ThumbBackup";
const REGISTERED_APPS: &str = r"Software\RegisteredApplications";
const REGISTERED_APP_NAME: &str = "CodecRouterPlayer";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 当前 exe 完整路径。
pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

/// 图形界面主程序路径：优先取同目录下的 `CodecRouterPlayer.exe`（关联 / 自启动都应指向 GUI，
/// 而不是控制台 CLI `codecrouter.exe`），找不到时退回当前 exe。
pub fn gui_exe_path() -> PathBuf {
    let cur = exe_path();
    if let Some(dir) = cur.parent() {
        let cand = dir.join("CodecRouterPlayer.exe");
        if cand.is_file() {
            return cand;
        }
    }
    cur
}

/// `exe 同级目录\Thumb`
pub fn thumb_dir() -> PathBuf {
    gui_exe_path()
        .parent()
        .map(|p| p.join("Thumb"))
        .unwrap_or_else(|| PathBuf::from("Thumb"))
}

/// `Thumb\CodecRouterThumb.dll`
pub fn thumb_dll() -> PathBuf {
    thumb_dir().join("CodecRouterThumb.dll")
}

fn hkcu() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}

fn hkcr() -> RegKey {
    RegKey::predef(HKEY_CLASSES_ROOT)
}

// ---------- 默认打开方式 ----------

/// 注册 ProgId / OpenWithProgids / Capabilities / RegisteredApplications。
pub fn register_default() -> Result<(), String> {
    let exe = gui_exe_path().to_string_lossy().into_owned();
    let classes = hkcu()
        .create_subkey(r"Software\Classes")
        .map_err(|e| e.to_string())?
        .0;
    // ProgId
    let (prog, _) = classes.create_subkey(PROG_ID).map_err(|e| e.to_string())?;
    prog.set_value("", &"视频文件 (编码路由播放器)")
        .map_err(|e| e.to_string())?;
    let (icon, _) = prog
        .create_subkey("DefaultIcon")
        .map_err(|e| e.to_string())?;
    icon.set_value("", &format!("\"{}\",0", exe))
        .map_err(|e| e.to_string())?;
    let (cmd, _) = prog
        .create_subkey(r"shell\open\command")
        .map_err(|e| e.to_string())?;
    cmd.set_value("", &format!("\"{}\" \"%1\"", exe))
        .map_err(|e| e.to_string())?;

    for ext in VIDEO_EXTS {
        // OpenWithProgids：写入零长度 REG_BINARY
        let (ow, _) = classes
            .create_subkey(format!(r"{}\OpenWithProgids", ext))
            .map_err(|e| e.to_string())?;
        ow.set_raw_value(
            PROG_ID,
            &RegValue {
                bytes: Vec::new(),
                vtype: REG_BINARY,
            },
        )
        .map_err(|e| e.to_string())?;
        // Win11 按 ProgId 解析缩略图/属性：声明感知类型为 video
        let (ext_key, _) = classes.create_subkey(ext).map_err(|e| e.to_string())?;
        ext_key
            .set_value("PerceivedType", &"video")
            .map_err(|e| e.to_string())?;
    }

    // ProgId 下挂缩略图处理器（Win11 优先查 ProgId\shellex）
    if is_thumb_installed() {
        let (sh, _) = classes
            .create_subkey(format!(r"{}\{}", PROG_ID, THUMB_HANDLER_KEY))
            .map_err(|e| e.to_string())?;
        sh.set_value("", &THUMB_CLSID).map_err(|e| e.to_string())?;
    }

    // 应用注册，让本程序出现在「默认应用」列表中
    let app = hkcu().create_subkey(APP_KEY).map_err(|e| e.to_string())?.0;
    let (cap, _) = app
        .create_subkey("Capabilities")
        .map_err(|e| e.to_string())?;
    cap.set_value("ApplicationName", &"编码路由播放器")
        .map_err(|e| e.to_string())?;
    cap.set_value("ApplicationDescription", &"识别视频编码并按规则选择播放器")
        .map_err(|e| e.to_string())?;
    let (fa, _) = cap
        .create_subkey("FileAssociations")
        .map_err(|e| e.to_string())?;
    for ext in VIDEO_EXTS {
        fa.set_value(ext, &PROG_ID).map_err(|e| e.to_string())?;
    }
    let (reg, _) = hkcu()
        .create_subkey(REGISTERED_APPS)
        .map_err(|e| e.to_string())?;
    reg.set_value(REGISTERED_APP_NAME, &CAPABILITIES_KEY)
        .map_err(|e| e.to_string())?;

    notify_shell();
    Ok(())
}

/// 取消注册（删除 ProgId、OpenWithProgids 条目、PerceivedType、Capabilities）。
pub fn unregister_default() -> Result<(), String> {
    if let Ok(classes) = hkcu().open_subkey_with_flags(r"Software\Classes", KEY_READ | KEY_WRITE) {
        let _ = classes.delete_subkey_all(PROG_ID);
        for ext in VIDEO_EXTS {
            if let Ok(ow) = classes
                .open_subkey_with_flags(format!(r"{}\OpenWithProgids", ext), KEY_READ | KEY_WRITE)
            {
                let _ = ow.delete_value(PROG_ID);
            }
            if let Ok(ext_key) = classes.open_subkey_with_flags(ext, KEY_READ | KEY_WRITE) {
                let _ = ext_key.delete_value("PerceivedType");
            }
        }
    }
    if let Ok(reg) = hkcu().open_subkey_with_flags(REGISTERED_APPS, KEY_READ | KEY_WRITE) {
        let _ = reg.delete_value(REGISTERED_APP_NAME);
    }
    if let Ok(app) = hkcu().open_subkey_with_flags(APP_KEY, KEY_READ | KEY_WRITE) {
        let _ = app.delete_subkey_all("Capabilities");
        // 仅当没有其他数据（如缩略图备份）时删除主键
        let empty_subkeys = app.enum_keys().next().is_none();
        let empty_values = app.enum_values().next().is_none();
        if empty_subkeys && empty_values {
            drop(app);
            if let Ok(software) = hkcu().open_subkey_with_flags("Software", KEY_READ | KEY_WRITE) {
                let _ = software.delete_subkey("CodecRouterPlayer");
            }
        }
    }
    notify_shell();
    Ok(())
}

pub fn is_default_registered() -> bool {
    hkcu()
        .open_subkey(format!(r"Software\Classes\{}", PROG_ID))
        .is_ok()
}

/// 打开系统「默认应用」设置页，由用户完成最终确认。
pub fn open_default_apps_settings() -> Result<(), String> {
    let wopen = wide("open");
    let wuri = wide("ms-settings:defaultapps");
    let r = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(wopen.as_ptr()),
            PCWSTR(wuri.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (r.0 as isize) > 32 {
        Ok(())
    } else {
        Err(format!("无法打开默认应用设置页 (code {})", r.0 as isize))
    }
}

// ---------- 缩略图扩展 ----------

pub fn thumb_files_present() -> bool {
    thumb_dll().is_file()
}

pub fn is_thumb_installed() -> bool {
    let dll = thumb_dll().to_string_lossy().into_owned();
    if let Ok(k) = hkcu().open_subkey(format!(
        r"Software\Classes\CLSID\{}\InprocServer32",
        THUMB_CLSID
    )) {
        if let Ok(v) = k.get_value::<String, _>("") {
            return v == dll;
        }
    }
    false
}

pub fn install_thumbnails() -> Result<(), String> {
    let dll = thumb_dll();
    if !dll.is_file() {
        return Err("未找到缩略图组件，请确认 Thumb 文件夹与主程序在同一目录".to_string());
    }
    let dll_str = dll.to_string_lossy().into_owned();

    // 注册 COM 类
    let (clsid, _) = hkcu()
        .create_subkey(format!(
            r"Software\Classes\CLSID\{}\InprocServer32",
            THUMB_CLSID
        ))
        .map_err(|e| e.to_string())?;
    clsid.set_value("", &dll_str).map_err(|e| e.to_string())?;
    clsid
        .set_value("ThreadingModel", &"Both")
        .map_err(|e| e.to_string())?;

    let classes = hkcu()
        .open_subkey_with_flags(r"Software\Classes", KEY_READ | KEY_WRITE)
        .map_err(|e| e.to_string())?;
    for ext in VIDEO_EXTS {
        // 备份当前生效的缩略图处理器
        if let Some(original) = find_current_thumb_handler(ext) {
            let (bak, _) = hkcu()
                .create_subkey(BACKUP_KEY)
                .map_err(|e| e.to_string())?;
            bak.set_value(ext, &original).map_err(|e| e.to_string())?;
        }
        let (sh, _) = classes
            .create_subkey(format!(r"{}\{}", ext, THUMB_HANDLER_KEY))
            .map_err(|e| e.to_string())?;
        sh.set_value("", &THUMB_CLSID).map_err(|e| e.to_string())?;
    }
    // ProgId 已注册时同步挂上（Win11 优先查 ProgId\shellex）
    if is_default_registered() {
        let (sh, _) = classes
            .create_subkey(format!(r"{}\{}", PROG_ID, THUMB_HANDLER_KEY))
            .map_err(|e| e.to_string())?;
        sh.set_value("", &THUMB_CLSID).map_err(|e| e.to_string())?;
    }
    notify_shell();
    Ok(())
}

pub fn uninstall_thumbnails() -> Result<(), String> {
    if let Ok(classes) = hkcu().open_subkey_with_flags(r"Software\Classes", KEY_READ | KEY_WRITE) {
        for ext in VIDEO_EXTS {
            let _ = classes.delete_subkey_all(format!(r"{}\{}", ext, THUMB_HANDLER_KEY));
        }
        let _ = classes.delete_subkey_all(format!(r"{}\{}", PROG_ID, THUMB_HANDLER_KEY));
        let _ = classes.delete_subkey_all(format!(r"CLSID\{}", THUMB_CLSID));
    }
    if let Ok(app) = hkcu().open_subkey_with_flags(APP_KEY, KEY_READ | KEY_WRITE) {
        let _ = app.delete_subkey_all("ThumbBackup");
    }
    notify_shell();
    Ok(())
}

/// 诊断用：读取某扩展名安装时备份的原缩略图处理器 CLSID。
pub fn thumb_backup_for(ext: &str) -> Option<String> {
    hkcu()
        .open_subkey(BACKUP_KEY)
        .ok()
        .and_then(|k| k.get_value::<String, _>(ext).ok())
}

/// 诊断用：查询当前系统中某扩展名生效的缩略图处理器（包含本扩展自身的注册）。
pub fn current_thumb_handler(ext: &str) -> Option<String> {
    find_thumb_handler(ext, false)
}

/// 依次查找：.ext 直接注册 → SystemFileAssociations\.ext → ProgId → video 感知类型。
fn find_current_thumb_handler(ext: &str) -> Option<String> {
    find_thumb_handler(ext, true)
}

/// 按 `.ext\shellex` → `SystemFileAssociations\.ext` → ProgId → `SystemFileAssociations\video`
/// 顺序查找缩略图处理器；`skip_ours` 为 true 时忽略本扩展自己的注册（安装备份用）。
fn find_thumb_handler(ext: &str, skip_ours: bool) -> Option<String> {
    let root = hkcr();
    let read_default = |path: String| -> Option<String> {
        root.open_subkey(&path)
            .ok()
            .and_then(|k| k.get_value::<String, _>("").ok())
    };
    let accept = |s: &str| -> bool {
        if skip_ours {
            is_valid_clsid(s)
        } else {
            let t = s.trim();
            !t.is_empty() && is_guid(t)
        }
    };
    if let Some(direct) = read_default(format!(r"{}\{}", ext, THUMB_HANDLER_KEY)) {
        if accept(&direct) {
            return Some(direct);
        }
    }
    if let Some(sys) = read_default(format!(
        r"SystemFileAssociations\{}\{}",
        ext, THUMB_HANDLER_KEY
    )) {
        if accept(&sys) {
            return Some(sys);
        }
    }
    if let Some(prog_id) = read_default(ext.to_string()) {
        if !prog_id.is_empty() {
            if let Some(via_prog) = read_default(format!(r"{}\{}", prog_id, THUMB_HANDLER_KEY)) {
                if accept(&via_prog) {
                    return Some(via_prog);
                }
            }
        }
    }
    if let Some(video) = read_default(format!(
        r"SystemFileAssociations\video\{}",
        THUMB_HANDLER_KEY
    )) {
        if accept(&video) {
            return Some(video);
        }
    }
    None
}

fn is_valid_clsid(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && is_guid(t) && !t.eq_ignore_ascii_case(THUMB_CLSID)
}

/// 校验 `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` 或去掉花括号的 GUID 文本。
fn is_guid(s: &str) -> bool {
    let inner = s
        .strip_prefix('{')
        .and_then(|x| x.strip_suffix('}'))
        .unwrap_or(s);
    let parts: Vec<&str> = inner.split('-').collect();
    let lens = [8usize, 4, 4, 4, 12];
    if parts.len() != 5 {
        return false;
    }
    parts
        .iter()
        .zip(lens.iter())
        .all(|(p, l)| p.len() == *l && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn notify_shell() {
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

// ---------- 开机自启动（常驻后台用） ----------

/// 开机自启动命令行：`"CodecRouterPlayer.exe" --tray`
pub fn autostart_command() -> String {
    format!("\"{}\" --tray", gui_exe_path().to_string_lossy())
}

pub fn autostart_enabled() -> bool {
    hkcu()
        .open_subkey(RUN_KEY)
        .ok()
        .and_then(|k| k.get_value::<String, _>("CodecRouterPlayer").ok())
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    if enabled {
        let (run, _) = hkcu().create_subkey(RUN_KEY).map_err(|e| e.to_string())?;
        run.set_value("CodecRouterPlayer", &autostart_command())
            .map_err(|e| e.to_string())?;
    } else if let Ok(run) = hkcu().open_subkey_with_flags(RUN_KEY, KEY_READ | KEY_WRITE) {
        let _ = run.delete_value("CodecRouterPlayer");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_validation() {
        assert!(is_guid("{D3A5C9E1-4B7F-4E2A-9C6D-1F8B3A5E7C90}"));
        assert!(is_guid("d3a5c9e1-4b7f-4e2a-9c6d-1f8b3a5e7c90"));
        assert!(!is_guid("{not-a-guid}"));
        assert!(!is_guid(""));
        assert!(!is_guid("{D3A5C9E1-4B7F-4E2A-9C6D-1F8B3A5E7C9}"));
        assert!(is_valid_clsid("{11111111-2222-3333-4444-555555555555}"));
        assert!(!is_valid_clsid(THUMB_CLSID));
        assert!(!is_valid_clsid(THUMB_CLSID.to_lowercase().as_str()));
        assert!(!is_valid_clsid("   "));
    }

    #[test]
    fn thumb_paths() {
        let dll = thumb_dll();
        assert!(dll
            .to_string_lossy()
            .to_ascii_lowercase()
            .ends_with("thumb\\codecrouterthumb.dll"));
        assert_eq!(thumb_dir().file_name().unwrap(), "Thumb");
    }

    #[test]
    fn autostart_command_format() {
        let cmd = autostart_command();
        assert!(cmd.ends_with("\" --tray"));
        assert!(cmd.starts_with('"'));
    }

    #[test]
    fn gui_exe_prefers_player_exe() {
        // 测试 exe 同目录没有 CodecRouterPlayer.exe，应退回当前 exe
        let gui = gui_exe_path();
        assert!(gui.is_absolute());
        assert!(gui.to_string_lossy().to_ascii_lowercase().ends_with(".exe"));
    }
}

/// 诊断用：打印与缩略图相关的注册表位置，便于排查。
pub fn dump_thumb_keys(ext: &str) {
    let root = hkcr();
    let paths = [
        format!(r"{}\ShellEx", ext),
        format!(r"SystemFileAssociations{}\ShellEx", ext),
        format!(r"SystemFileAssociations\video\ShellEx"),
        format!(r"SystemFileAssociations\video\{}", THUMB_HANDLER_KEY),
    ];
    for p in paths {
        match root.open_subkey(&p) {
            Ok(k) => {
                println!("  [{}]", p);
                for v in k.enum_values().flatten() {
                    println!("      value {:?} = {:?}", v.0, v.1.bytes);
                }
                for sub in k.enum_keys().flatten() {
                    let val = root
                        .open_subkey(format!(r"{}\{}", p, sub))
                        .ok()
                        .and_then(|sk| sk.get_value::<String, _>("").ok());
                    println!("      sub {} = {:?}", sub, val);
                }
            }
            Err(_) => println!("  [{}] (不存在)", p),
        }
    }
}
