//! 把 assets/app.ico 作为 Win32 图标资源（RT_GROUP_ICON / id=1）嵌入 exe，
//! 这样资源管理器、任务栏固定图标、快捷方式都能显示新图标。
//!
//! GNU 工具链用 windres 编译 .rc；MSVC 工具链用 rc.exe。找不到工具时跳过（不影响构建）。

use std::path::{Path, PathBuf};
use std::process::Command;

fn find_tool(names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for n in names {
            let p = dir.join(n);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico = manifest
        .join("..")
        .join("..")
        .join("assets")
        .join("app.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    if !ico.is_file() {
        println!("cargo:warning=缺少 assets/app.ico，跳过图标资源嵌入");
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc = out.join("app_icon.rc");
    let res = out.join("app_icon.res");
    // rc 文件里路径用正斜杠，避免转义问题
    let ico_str = ico.to_string_lossy().replace('\\', "/");
    let content = format!("1 ICON \"{}\"\n", ico_str);
    if std::fs::write(&rc, content).is_err() {
        return;
    }
    let target_is_gnu = std::env::var("CARGO_CFG_TARGET_ENV")
        .map(|v| v == "gnu")
        .unwrap_or(false);
    if target_is_gnu {
        let Some(windres) =
            find_tool(&["x86_64-w64-mingw32-windres.exe", "windres.exe", "windres"])
        else {
            println!("cargo:warning=未找到 windres，跳过图标资源嵌入");
            return;
        };
        let status = Command::new(windres)
            .args(["-O", "coff", "-F", "pe-x86-64", "-i"])
            .arg(&rc)
            .arg("-o")
            .arg(&res)
            .status();
        match status {
            Ok(s) if s.success() => {
                println!("cargo:rustc-link-arg={}", res.display());
            }
            other => {
                println!("cargo:warning=windres 编译图标资源失败: {:?}", other);
            }
        }
    } else {
        let Some(rc_exe) = find_tool(&["rc.exe", "rc"]) else {
            println!("cargo:warning=未找到 rc.exe，跳过图标资源嵌入");
            return;
        };
        let status = Command::new(rc_exe)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res)
            .arg(&rc)
            .status();
        match status {
            Ok(s) if s.success() => {
                println!("cargo:rustc-link-arg={}", res.display());
            }
            other => {
                println!("cargo:warning=rc.exe 编译图标资源失败: {:?}", other);
            }
        }
    }
    let _ = Path::new(&ico);
}
