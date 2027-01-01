//! CodecRouterPlayer.exe —— 常驻后台的编码路由播放器（Win32 原生自绘界面）。
//!
//! 启动模式：
//! - 无参数 / `--main`：显示主窗口（若已有常驻进程则转发后退出）
//! - `--tray`：静默常驻托盘（开机自启动用）
//! - `--settings`：直接打开设置
//! - `--quit`：请求常驻进程退出
//! - 传入视频文件路径：转发给常驻进程处理（探测 → 路由 → 右下角 Toast），本进程立即退出；
//!   若没有常驻进程，则本进程成为常驻进程并处理该文件（不显示主窗口）。

#![windows_subsystem = "windows"]

mod app;
mod gfx;
mod main_window;
mod settings_window;
mod theme;
mod toast;
mod widgets;
mod win;

use app::{AppShared, Controller, Shared};
use codec_core::ipc;
use codec_core::launcher;
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::UI::WindowsAndMessaging::HICON;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, TranslateMessage, MSG, WINDOW_EX_STYLE, WINDOW_STYLE,
};

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        use std::io::Write;
        let dir = std::env::var("APPDATA").unwrap_or_default() + "\\CodecRouterPlayer";
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(format!("{}\\crash.log", dir))
        {
            let _ = writeln!(f, "[panic] {}", info);
            let _ = writeln!(f, "{}\n", std::backtrace::Backtrace::force_capture());
        }
    }));
}

fn main() {
    install_panic_hook();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    if has("--quit") {
        ipc::send_quit();
        return;
    }
    let file = args.iter().find(|a| !a.starts_with("--")).cloned();
    let tray_mode = has("--tray");
    let settings_mode = has("--settings");

    // 已有常驻进程 → 转发请求后立即退出（双击打开视频不再等待界面启动）
    if let Some(path) = &file {
        if ipc::send_open_file(path) {
            return;
        }
    } else if settings_mode {
        if ipc::send_show_settings() {
            return;
        }
    } else if !tray_mode && ipc::send_show_main() {
        return;
    }

    // 没有常驻进程：本进程成为常驻进程
    win::enable_dpi_awareness();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    }
    let shared: Shared = AppShared::new();

    // 运行时生成图标（无资源文件）
    let big = widgets::make_app_icon(32);
    let small = widgets::make_app_icon(16);
    if let Some(icon) = &big {
        shared.icon_big.set(icon.0 as isize);
    }
    if let Some(icon) = &small {
        shared.icon_small.set(icon.0 as isize);
    }

    // 常驻控制器窗口：隐藏的顶层窗口，承载托盘回调与 IPC（类名即 IPC 查找名）
    let controller = Controller::new(shared.clone());
    let Some(_controller_hwnd) = (unsafe {
        win::create_window(
            ipc::IPC_CLASS,
            "CodecRouterPlayer",
            WINDOW_EX_STYLE(0x0000_0008), // WS_EX_TOOLWINDOW
            WINDOW_STYLE(0x8000_0000),    // WS_POPUP
            0,
            0,
            0,
            0,
            None,
            controller,
        )
    }) else {
        return;
    };

    app::tray_add(&shared);

    // 处理启动动作
    if let Some(path) = file {
        app::route_file(&shared, &path, false);
    } else if settings_mode {
        app::show_settings(&shared);
    } else if !tray_mode {
        app::show_main(&shared);
    }

    // 消息循环
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    let _ = launcher::ensure_com;
    let _ = (HICON::default(), HWND::default(), Rc::new(()));
    let _ = (LPARAM(0), WPARAM(0));
}
