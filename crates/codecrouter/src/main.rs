//! CodecRouter 命令行工具：探测、路由、规则管理、扫描、系统集成、缩略图提取、常驻进程 IPC。

use codec_core::codec::{codec_display_name, KNOWN_CODECS};
use codec_core::settings::{settings_path, AppSettings, PlayerTarget};
use codec_core::{cover, ipc, launcher, probe, scanner, shell};
use serde_json::json;
use std::path::Path;
use std::process::ExitCode;

fn print_help() {
    println!(
        r#"CodecRouter 命令行工具 (codecrouter)

用法:
  codecrouter probe <视频文件> [--json]              识别容器与视频编码
  codecrouter route <视频文件> [--dry-run] [--json]  按当前设置路由到播放器
  codecrouter rules [--json]                         列出各编码的路由规则
  codecrouter rule set <编码> <目标> [--exe 路径] [--args 模板]
                                                     修改单条规则；目标: tv | custom | system | unconfigured
  codecrouter scan [--force] [--json]                扫描已安装的播放器
  codecrouter status [--json]                        查看设置/常驻/系统集成状态
  codecrouter register | unregister                  注册 / 取消注册默认打开方式（HKCU）
  codecrouter thumb install | uninstall | status     缩略图扩展安装 / 卸载 / 状态
  codecrouter thumb extract <视频> <输出图片>        提取内嵌封面
  codecrouter autostart on | off | status            开机自启动（常驻后台）
  codecrouter ipc ping | open <视频> | show | settings | quit
                                                     与常驻进程通信
  codecrouter settings path                          打印设置文件路径"#
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" || args[0] == "help" {
        print_help();
        return ExitCode::SUCCESS;
    }
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let rest: Vec<&str> = args[1..].iter().map(|s| s.as_str()).collect();
    let result: Result<bool, String> = match args[0].as_str() {
        "probe" => cmd_probe(&rest, has("--json")),
        "route" => cmd_route(&rest, has("--dry-run"), has("--json")),
        "rules" => cmd_rules(has("--json")),
        "rule" => cmd_rule(&rest),
        "scan" => cmd_scan(has("--force"), has("--json")),
        "status" => cmd_status(has("--json")),
        "register" => shell::register_default().map(|_| {
            println!("已注册默认打开方式（ProgId: CodecRouterPlayer.Video）");
            true
        }),
        "unregister" => shell::unregister_default().map(|_| {
            println!("已取消注册默认打开方式");
            true
        }),
        "thumb" => cmd_thumb(&rest),
        "autostart" => cmd_autostart(&rest),
        "ipc" => cmd_ipc(&rest),
        "settings" => cmd_settings(&rest),
        other => Err(format!("未知命令: {}（用 --help 查看用法）", other)),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("错误: {}", e);
            ExitCode::from(2)
        }
    }
}

fn cmd_probe(args: &[&str], json_out: bool) -> Result<bool, String> {
    let file = args
        .first()
        .ok_or("用法: codecrouter probe <视频文件> [--json]")?;
    if !Path::new(file).exists() {
        return Err(format!("文件不存在: {}", file));
    }
    let r = probe::probe(file);
    if json_out {
        println!(
            "{}",
            json!({
                "container": r.container,
                "codec": r.codec,
                "codecDisplay": r.codec_display,
                "detail": r.detail,
            })
        );
    } else {
        println!("文件:     {}", file);
        println!("容器:     {}", r.container);
        println!("编码:     {} ({})", r.codec, r.codec_display);
        println!("识别依据: {}", r.detail);
    }
    Ok(r.codec != "UNKNOWN")
}

fn cmd_route(args: &[&str], dry_run: bool, json_out: bool) -> Result<bool, String> {
    let file = args
        .first()
        .ok_or("用法: codecrouter route <视频文件> [--dry-run] [--json]")?;
    if !Path::new(file).exists() {
        return Err(format!("文件不存在: {}", file));
    }
    let settings = AppSettings::load();
    let r = probe::probe(file);
    let rule = settings.rule_for(&r.codec);
    let target_label = match rule.target {
        PlayerTarget::MoviesAndTv => "电影和电视".to_string(),
        PlayerTarget::Custom => {
            let stem = Path::new(&rule.exe_path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            if stem.is_empty() {
                "自定义（未设置）".to_string()
            } else {
                stem
            }
        }
        PlayerTarget::Unconfigured => "未配置".to_string(),
        PlayerTarget::SystemDefault => "系统默认".to_string(),
    };
    if dry_run {
        if json_out {
            println!(
                "{}",
                json!({
                    "file": file,
                    "container": r.container,
                    "codec": r.codec,
                    "codecDisplay": r.codec_display,
                    "detail": r.detail,
                    "target": rule.target.label(),
                    "targetLabel": target_label,
                    "exePath": rule.exe_path,
                    "arguments": rule.arguments,
                })
            );
        } else {
            println!("文件:   {}", file);
            println!("容器:   {}", r.container);
            println!("编码:   {} ({})", r.codec, r.codec_display);
            println!("目标:   {} [{}]", target_label, rule.target.label());
            if rule.target == PlayerTarget::Custom {
                println!("程序:   {}", rule.exe_path);
                println!("参数:   {}", rule.arguments);
            }
        }
        return Ok(true);
    }
    launcher::ensure_com();
    let outcome = launcher::launch(file, &rule, Some(&settings));
    if json_out {
        println!(
            "{}",
            json!({
                "success": outcome.success,
                "message": outcome.message,
                "codec": r.codec,
                "targetLabel": target_label,
            })
        );
    } else if outcome.success {
        println!("{}", outcome.message);
    } else {
        eprintln!("打开失败: {}", outcome.message);
    }
    if outcome.success {
        let mut s = settings;
        s.add_recent(file);
        s.save();
    }
    Ok(outcome.success)
}

fn cmd_rules(json_out: bool) -> Result<bool, String> {
    let settings = AppSettings::load();
    if json_out {
        let items: Vec<_> = KNOWN_CODECS
            .iter()
            .map(|c| {
                let r = settings.rule_for(c);
                json!({
                    "codec": c,
                    "name": codec_display_name(c),
                    "target": r.target.index(),
                    "targetLabel": r.target.label(),
                    "exePath": r.exe_path,
                    "arguments": r.arguments,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&items).unwrap());
    } else {
        for c in KNOWN_CODECS {
            let r = settings.rule_for(c);
            let extra = if r.target == PlayerTarget::Custom {
                format!(" → {}  [{}]", r.exe_path, r.arguments)
            } else {
                String::new()
            };
            println!(
                "{:<8} {:<30} {}{}",
                c,
                codec_display_name(c),
                r.target.label(),
                extra
            );
        }
    }
    Ok(true)
}

fn cmd_rule(args: &[&str]) -> Result<bool, String> {
    if args.first() != Some(&"set") {
        return Err("用法: codecrouter rule set <编码> <tv|custom|system|unconfigured> [--exe 路径] [--args 模板]".into());
    }
    let codec = args.get(1).ok_or("缺少编码")?.to_uppercase();
    if !KNOWN_CODECS.contains(&codec.as_str()) {
        return Err(format!(
            "未知编码: {}（可用: {}）",
            codec,
            KNOWN_CODECS.join(", ")
        ));
    }
    let target_str = args.get(2).ok_or("缺少目标")?.to_lowercase();
    let target = match target_str.as_str() {
        "tv" | "movies" | "电影和电视" => PlayerTarget::MoviesAndTv,
        "custom" | "自定义" | "自定义播放器" => PlayerTarget::Custom,
        "system" | "default" | "系统默认" => PlayerTarget::SystemDefault,
        "unconfigured" | "none" | "未配置" => PlayerTarget::Unconfigured,
        _ => return Err(format!("未知目标: {}", target_str)),
    };
    let mut exe = String::new();
    let mut args_tpl: Option<String> = None;
    let mut i = 3;
    while i < args.len() {
        match args[i] {
            "--exe" => {
                exe = args.get(i + 1).ok_or("--exe 缺少参数")?.to_string();
                i += 2;
            }
            "--args" => {
                args_tpl = Some(args.get(i + 1).ok_or("--args 缺少参数")?.to_string());
                i += 2;
            }
            other => return Err(format!("未知参数: {}", other)),
        }
    }
    if target == PlayerTarget::Custom && exe.trim().is_empty() {
        return Err("自定义播放器需要 --exe 路径".into());
    }
    if target == PlayerTarget::Custom && !Path::new(&exe).is_file() {
        return Err(format!("播放器路径不存在: {}", exe));
    }
    let mut settings = AppSettings::load();
    let mut rule = settings.rule_for(&codec);
    rule.target = target;
    rule.exe_path = if target == PlayerTarget::Custom {
        exe
    } else {
        rule.exe_path
    };
    if let Some(a) = args_tpl {
        rule.arguments = if a.trim().is_empty() {
            "\"{file}\"".into()
        } else {
            a
        };
    }
    settings.rules.insert(codec.clone(), rule.clone());
    settings.save();
    println!(
        "已保存: {} → {} {}",
        codec,
        rule.target.label(),
        if rule.target == PlayerTarget::Custom {
            format!("({} {})", rule.exe_path, rule.arguments)
        } else {
            String::new()
        }
    );
    Ok(true)
}

fn cmd_scan(force: bool, json_out: bool) -> Result<bool, String> {
    let mut settings = AppSettings::load();
    let list = scanner::scan_cached(&mut settings, force);
    if json_out {
        let items: Vec<_> = list
            .iter()
            .map(|p| json!({"name": p.name, "exePath": p.exe_path, "isCustom": p.is_custom}))
            .collect();
        println!("{}", serde_json::to_string_pretty(&items).unwrap());
    } else {
        println!("发现 {} 个播放器:", list.len());
        for p in &list {
            println!("  {:<28} {}", p.name, p.exe_path);
        }
    }
    Ok(true)
}

fn cmd_status(json_out: bool) -> Result<bool, String> {
    let settings = AppSettings::load();
    let resident = ipc::resident_running();
    let reg = shell::is_default_registered();
    let thumb = shell::is_thumb_installed();
    let thumb_present = shell::thumb_files_present();
    let autostart = shell::autostart_enabled();
    let custom_count = settings
        .rules
        .values()
        .filter(|r| r.target == PlayerTarget::Custom && !r.exe_path.trim().is_empty())
        .count();
    if json_out {
        println!(
            "{}",
            json!({
                "settingsPath": settings_path().to_string_lossy(),
                "residentRunning": resident,
                "defaultRegistered": reg,
                "thumbInstalled": thumb,
                "thumbFilesPresent": thumb_present,
                "thumbDll": shell::thumb_dll().to_string_lossy(),
                "autostart": autostart,
                "exePath": shell::exe_path().to_string_lossy(),
                "customRuleCount": custom_count,
                "recentCount": settings.recent_files.len(),
            })
        );
    } else {
        println!("设置文件:       {}", settings_path().to_string_lossy());
        println!("当前程序:       {}", shell::exe_path().to_string_lossy());
        println!(
            "常驻进程:       {}",
            if resident { "运行中" } else { "未运行" }
        );
        println!("默认打开方式:   {}", if reg { "已注册" } else { "未注册" });
        println!(
            "缩略图扩展:     {}{}",
            if thumb { "已安装" } else { "未安装" },
            if thumb_present {
                ""
            } else {
                "（未找到 Thumb 组件）"
            }
        );
        println!(
            "开机自启动:     {}",
            if autostart { "已开启" } else { "未开启" }
        );
        println!("自定义规则数:   {}", custom_count);
        println!("最近打开记录:   {}", settings.recent_files.len());
    }
    Ok(true)
}

fn cmd_thumb(args: &[&str]) -> Result<bool, String> {
    match args.first().copied() {
        Some("install") => shell::install_thumbnails().map(|_| {
            println!("缩略图扩展已安装");
            true
        }),
        Some("uninstall") => shell::uninstall_thumbnails().map(|_| {
            println!("缩略图扩展已卸载");
            true
        }),
        Some("status") => {
            println!(
                "已安装: {}  组件存在: {}  路径: {}",
                shell::is_thumb_installed(),
                shell::thumb_files_present(),
                shell::thumb_dll().to_string_lossy()
            );
            Ok(true)
        }
        Some("extract") => {
            let video = args.get(1).ok_or("用法: codecrouter thumb extract <视频> <输出图片>")?;
            let out = args.get(2).ok_or("缺少输出路径")?;
            match cover::extract_cover(Path::new(video)) {
                Some(bytes) => {
                    std::fs::write(out, &bytes).map_err(|e| format!("写入失败: {}", e))?;
                    println!("已提取 {} 字节 → {}", bytes.len(), out);
                    Ok(true)
                }
                None => {
                    eprintln!("未找到内嵌封面");
                    Ok(false)
                }
            }
        }
        Some("debug") => {
            let ext = args.get(1).copied().unwrap_or(".mp4").to_ascii_lowercase();
            let ext = if ext.starts_with('.') { ext } else { format!(".{}", ext) };
            println!("扩展名: {}", ext);
            println!("  当前系统缩略图处理器: {:?}", shell::current_thumb_handler(&ext));
            println!("  安装时备份的处理器:   {:?}", shell::thumb_backup_for(&ext));
            println!("  已安装: {}  组件存在: {}", shell::is_thumb_installed(), shell::thumb_files_present());
            if args.iter().any(|a| *a == "--dump") {
                shell::dump_thumb_keys(&ext);
            }
            Ok(true)
        }
        _ => Err("用法: codecrouter thumb install | uninstall | status | debug [扩展名] | extract <视频> <输出>".into()),
    }
}

fn cmd_autostart(args: &[&str]) -> Result<bool, String> {
    match args.first().copied() {
        Some("on") => shell::set_autostart(true).map(|_| {
            println!("已开启开机自启动: {}", shell::autostart_command());
            true
        }),
        Some("off") => shell::set_autostart(false).map(|_| {
            println!("已关闭开机自启动");
            true
        }),
        Some("status") | None => {
            println!(
                "{}",
                if shell::autostart_enabled() {
                    "已开启"
                } else {
                    "未开启"
                }
            );
            Ok(true)
        }
        _ => Err("用法: codecrouter autostart on | off | status".into()),
    }
}

fn cmd_ipc(args: &[&str]) -> Result<bool, String> {
    match args.first().copied() {
        Some("ping") => {
            let running = ipc::resident_running();
            println!(
                "{}",
                if running {
                    "常驻进程运行中"
                } else {
                    "常驻进程未运行"
                }
            );
            Ok(running)
        }
        Some("open") => {
            let file = args.get(1).ok_or("用法: codecrouter ipc open <视频>")?;
            let ok = ipc::send_open_file(file);
            if ok {
                println!("已转发给常驻进程");
            } else {
                eprintln!("常驻进程未运行或未响应");
            }
            Ok(ok)
        }
        Some("show") => Ok(ipc::send_show_main()),
        Some("settings") => Ok(ipc::send_show_settings()),
        Some("quit") => {
            let ok = ipc::send_quit();
            if ok {
                println!("已请求常驻进程退出");
            } else {
                eprintln!("常驻进程未运行");
            }
            Ok(ok)
        }
        _ => Err("用法: codecrouter ipc ping | open <视频> | show | settings | quit".into()),
    }
}

fn cmd_settings(args: &[&str]) -> Result<bool, String> {
    match args.first().copied() {
        Some("path") | None => {
            println!("{}", settings_path().to_string_lossy());
            Ok(true)
        }
        _ => Err("用法: codecrouter settings path".into()),
    }
}
