//! 已安装播放器扫描：
//! 1) 注册表 App Paths（含 WOW6432Node）
//! 2) 卸载列表（DisplayName 含播放器关键词，取 DisplayIcon / InstallLocation）
//! 3) 常见安装目录兜底
//! 带 7 天缓存（缓存里失效的 exe 会被过滤）。

use crate::settings::{format_iso_utc, now_unix, AppSettings, InstalledPlayer};
use indexmap::IndexMap;
use std::path::Path;
use winreg::enums::*;
use winreg::RegKey;

/// 已知播放器主程序文件名（小写）→ 显示名。
pub const KNOWN_EXES: [(&str, &str); 29] = [
    ("vlc.exe", "VLC media player"),
    ("potplayermini64.exe", "PotPlayer 64"),
    ("potplayermini.exe", "PotPlayer"),
    ("potplayer64.exe", "PotPlayer 64"),
    ("potplayer.exe", "PotPlayer"),
    ("mpv.exe", "mpv"),
    ("mpc-hc64.exe", "MPC-HC 64"),
    ("mpc-hc.exe", "MPC-HC"),
    ("mpc-be64.exe", "MPC-BE 64"),
    ("mpc-be.exe", "MPC-BE"),
    ("kmplayer.exe", "KMPlayer"),
    ("kmplayer64.exe", "KMPlayer 64"),
    ("qqplayer.exe", "QQ影音"),
    ("smplayer.exe", "SMPlayer"),
    ("mplayer.exe", "MPlayer"),
    ("xmp.exe", "迅雷影音"),
    ("aod.exe", "爱奇艺万能联播"),
    ("baofeng.exe", "暴风影音"),
    ("5kplayer.exe", "5KPlayer"),
    ("gom.exe", "GOM Player"),
    ("gomplayer.exe", "GOM Player"),
    ("wmplayer.exe", "Windows Media Player"),
    ("mpc-qt.exe", "MPC-QT"),
    ("baka-mplayer.exe", "Baka MPlayer"),
    ("iina.exe", "IINA"),
    ("stellarplayer.exe", "恒星播放器"),
    ("splayer.exe", "射手影音"),
    ("k-litecodec.exe", "K-Lite"),
    ("mpvnet.exe", "mpv.net"),
];

const UNINSTALL_KEYWORDS: [&str; 12] = [
    "player",
    "播放器",
    "影音",
    "media player",
    "video",
    "vlc",
    "potplayer",
    "mpc",
    "kmplayer",
    "mpv",
    "解码",
    "codec",
];

/// 常见相对安装路径（相对 Program Files / Program Files(x86) / LocalAppData\Programs）。
pub const COMMON_PATHS: [(&str, &str); 20] = [
    (r"VideoLAN\VLC\vlc.exe", "VLC media player"),
    (r"DAUM\PotPlayer\PotPlayerMini64.exe", "PotPlayer 64"),
    (r"DAUM\PotPlayer\PotPlayerMini.exe", "PotPlayer"),
    (r"PotPlayer\PotPlayerMini64.exe", "PotPlayer 64"),
    (r"PotPlayer64\PotPlayerMini64.exe", "PotPlayer 64"),
    (r"MPC-HC\mpc-hc64.exe", "MPC-HC 64"),
    (r"MPC-BE\mpc-be64.exe", "MPC-BE 64"),
    (
        r"K-Lite Codec Pack\MPC-HC64\mpc-hc64.exe",
        "MPC-HC 64 (K-Lite)",
    ),
    (r"KMPlayer\KMPlayer.exe", "KMPlayer"),
    (r"KMPlayer 64X\KMPlayer64.exe", "KMPlayer 64"),
    (r"Tencent\QQPlayer\QQPlayer.exe", "QQ影音"),
    (r"SMPlayer\smplayer.exe", "SMPlayer"),
    (r"mpv\mpv.exe", "mpv"),
    (r"mpv.net\mpvnet.exe", "mpv.net"),
    (r"Windows Media Player\wmplayer.exe", "Windows Media Player"),
    (r"XMP\XMP.exe", "迅雷影音"),
    (r"Thunder Network\XMP\XMP.exe", "迅雷影音"),
    (r"Baofeng\Baofeng.exe", "暴风影音"),
    (r"5KPlayer\5KPlayer.exe", "5KPlayer"),
    (r"GOM\GOM.exe", "GOM Player"),
];

fn known_exe_name(file_name: &str) -> Option<&'static str> {
    let lower = file_name.to_ascii_lowercase();
    KNOWN_EXES
        .iter()
        .find(|(k, _)| *k == lower)
        .map(|(_, v)| *v)
}

/// 解析 DisplayIcon 之类的路径：去空白/引号，去掉 `,0` 图标索引后缀。
pub fn clean_exe_path(raw: &str) -> String {
    let mut path = raw.trim().trim_matches('"').to_string();
    if let Some(comma) = path.rfind(',') {
        if comma > 1 && path.len() - comma <= 5 {
            let idx = path[comma + 1..].trim();
            if !idx.is_empty() && idx.parse::<i64>().is_ok() {
                path = path[..comma].trim_matches('"').to_string();
            }
        }
    }
    path
}

/// 规范化绝对路径（反斜杠、去掉引号与首尾空白）。非绝对路径拼上当前目录。
pub fn full_path(path: &str) -> String {
    let p = clean_exe_path(path).replace('/', "\\");
    let pb = Path::new(&p);
    if pb.is_absolute() {
        p
    } else {
        match std::env::current_dir() {
            Ok(d) => d.join(&p).to_string_lossy().into_owned(),
            Err(_) => p,
        }
    }
}

fn add(found: &mut IndexMap<String, InstalledPlayer>, name: &str, raw_path: &str) {
    let path = clean_exe_path(raw_path);
    if !path.to_ascii_lowercase().ends_with(".exe") {
        return;
    }
    if !Path::new(&path).is_file() {
        return;
    }
    let full = full_path(&path);
    let key = full.to_lowercase();
    found.entry(key).or_insert_with(|| InstalledPlayer {
        name: name.to_string(),
        exe_path: full,
        is_custom: false,
    });
}

fn env_dir(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// 扫描系统中已安装的视频播放器（按名称忽略大小写排序）。
pub fn scan() -> Vec<InstalledPlayer> {
    let mut found: IndexMap<String, InstalledPlayer> = IndexMap::new();

    // 1) App Paths（HKLM/HKCU × 64/32 位视图）
    for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
            let base = RegKey::predef(hive);
            let Ok(app_paths) = base.open_subkey_with_flags(
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
                KEY_READ | view,
            ) else {
                continue;
            };
            for sub in app_paths.enum_keys().flatten() {
                let Some(name) = known_exe_name(&sub) else {
                    continue;
                };
                if let Ok(k) = app_paths.open_subkey_with_flags(&sub, KEY_READ | view) {
                    if let Ok(v) = k.get_value::<String, _>("") {
                        add(&mut found, name, &v);
                    }
                }
            }
        }
    }

    // 2) 卸载列表
    let uninstall_roots = [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ];
    for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for rel in uninstall_roots {
            let base = RegKey::predef(hive);
            let Ok(uninstall) = base.open_subkey_with_flags(rel, KEY_READ) else {
                continue;
            };
            for sub in uninstall.enum_keys().flatten() {
                let Ok(k) = uninstall.open_subkey(&sub) else {
                    continue;
                };
                let Ok(display) = k.get_value::<String, _>("DisplayName") else {
                    continue;
                };
                if display.trim().is_empty() {
                    continue;
                }
                let lower = display.to_lowercase();
                if !UNINSTALL_KEYWORDS.iter().any(|w| lower.contains(w)) {
                    continue;
                }
                // 排除本程序自身
                if lower.contains("codecrouter") {
                    continue;
                }
                if let Ok(icon) = k.get_value::<String, _>("DisplayIcon") {
                    add(&mut found, &display, &icon);
                }
                if let Ok(loc) = k.get_value::<String, _>("InstallLocation") {
                    if !loc.trim().is_empty() && Path::new(&loc).is_dir() {
                        if let Ok(rd) = std::fs::read_dir(&loc) {
                            for entry in rd.flatten() {
                                let p = entry.path();
                                if !p.is_file() {
                                    continue;
                                }
                                let Some(fname) = p.file_name().and_then(|s| s.to_str()) else {
                                    continue;
                                };
                                if let Some(known) = known_exe_name(fname) {
                                    add(
                                        &mut found,
                                        &format!("{} ({})", display, known),
                                        &p.to_string_lossy(),
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 3) 常见安装目录
    let local_programs = {
        let lad = env_dir("LOCALAPPDATA");
        if lad.is_empty() {
            String::new()
        } else {
            format!(r"{}\Programs", lad)
        }
    };
    let bases = [
        env_dir("ProgramFiles"),
        env_dir("ProgramFiles(x86)"),
        local_programs,
    ];
    for b in bases {
        if b.is_empty() {
            continue;
        }
        for (rel, name) in COMMON_PATHS {
            let p = Path::new(&b).join(rel);
            add(&mut found, name, &p.to_string_lossy());
        }
    }

    let mut list: Vec<InstalledPlayer> = found.into_values().collect();
    list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    list
}

/// 带缓存的扫描：7 天内直接用配置里的缓存（仍校验 exe 存在），过期或无缓存才重扫。
pub fn scan_cached(settings: &mut AppSettings, force: bool) -> Vec<InstalledPlayer> {
    if !force && settings.cache_is_fresh() {
        if let Some(cache) = &settings.player_cache {
            let alive: Vec<InstalledPlayer> = cache
                .iter()
                .filter(|p| Path::new(&p.exe_path).is_file())
                .cloned()
                .collect();
            if !alive.is_empty() {
                return alive;
            }
        }
    }
    let fresh = scan();
    settings.player_cache = Some(fresh.clone());
    settings.player_cache_time = format_iso_utc(now_unix());
    settings.save();
    fresh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_icon_paths() {
        assert_eq!(clean_exe_path(r#""C:\Apps\vlc.exe",0"#), r"C:\Apps\vlc.exe");
        assert_eq!(clean_exe_path(r"C:\Apps\vlc.exe"), r"C:\Apps\vlc.exe");
        assert_eq!(
            clean_exe_path("  C:\\Apps\\vlc.exe,123  "),
            r"C:\Apps\vlc.exe"
        );
        assert_eq!(clean_exe_path(r#""C:\a,b\vlc.exe""#), r"C:\a,b\vlc.exe");
        assert_eq!(
            clean_exe_path(r"C:\Apps\vlc.exe,abc"),
            r"C:\Apps\vlc.exe,abc"
        );
    }

    #[test]
    fn known_names() {
        assert_eq!(known_exe_name("PotPlayerMini64.EXE"), Some("PotPlayer 64"));
        assert_eq!(known_exe_name("vlc.exe"), Some("VLC media player"));
        assert_eq!(known_exe_name("notepad.exe"), None);
    }

    #[test]
    fn add_filters_and_dedups() {
        let dir = std::env::temp_dir().join(format!("cr-scan-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("fakeplayer.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        let mut found = IndexMap::new();
        add(&mut found, "Fake", &exe.to_string_lossy());
        add(
            &mut found,
            "Fake again",
            &exe.to_string_lossy().to_uppercase(),
        );
        assert_eq!(found.len(), 1);
        add(
            &mut found,
            "NotExe",
            &dir.join("readme.txt").to_string_lossy(),
        );
        assert_eq!(found.len(), 1);
        add(
            &mut found,
            "Missing",
            &dir.join("missing.exe").to_string_lossy(),
        );
        assert_eq!(found.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_returns_sorted_without_panic() {
        let list = scan();
        let mut names: Vec<String> = list.iter().map(|p| p.name.to_lowercase()).collect();
        let sorted = {
            let mut n = names.clone();
            n.sort();
            n
        };
        assert_eq!(names, sorted);
        names.clear();
        for p in &list {
            assert!(p.exe_path.to_ascii_lowercase().ends_with(".exe"));
            assert!(Path::new(&p.exe_path).is_file());
        }
    }
}
