//! 常驻进程与「打开方式」启动实例之间的轻量 IPC：
//! 常驻进程创建一个隐藏的顶层窗口（类名固定），后启动的实例通过 `FindWindowW` 找到它，
//! 用 `WM_COPYDATA` 把文件路径（UTF-16）发给常驻进程后立即退出 —— 双击视频不再等待界面启动。

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_COPYDATA,
};

/// 常驻进程隐藏 IPC 窗口的类名（带 GUID 避免冲突）。
pub const IPC_CLASS: &str = "CodecRouterPlayer.IPC.{D3A5C9E1-4B7F-4E2A-9C6D-1F8B3A5E7C90}";

const WM_APP: u32 = 0x8000;
/// 打开并路由文件（WM_COPYDATA 携带 UTF-16 路径）。
pub const WM_IPC_OPEN_FILE: u32 = WM_APP + 1;
/// 显示主窗口。
pub const WM_IPC_SHOW_MAIN: u32 = WM_APP + 2;
/// 打开设置窗口。
pub const WM_IPC_SHOW_SETTINGS: u32 = WM_APP + 3;
/// 探测常驻进程是否存活。
pub const WM_IPC_PING: u32 = WM_APP + 4;
/// 退出常驻进程。
pub const WM_IPC_QUIT: u32 = WM_APP + 5;

/// WM_COPYDATA 的 dwData 标记（"CROU"）。
pub const IPC_MAGIC: usize = 0x4352_4F55;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 查找常驻进程的隐藏 IPC 窗口。
pub fn find_resident() -> Option<HWND> {
    let class = wide(IPC_CLASS);
    let hwnd = unsafe { FindWindowW(PCWSTR(class.as_ptr()), None) }.ok()?;
    if hwnd.0.is_null() {
        None
    } else {
        Some(hwnd)
    }
}

/// 常驻进程是否在运行。
pub fn resident_running() -> bool {
    match find_resident() {
        Some(hwnd) => unsafe {
            let mut result: usize = 0;
            let r = SendMessageTimeoutW(
                hwnd,
                WM_IPC_PING,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                1000,
                Some(&mut result),
            );
            r.0 != 0 && result == 1
        },
        None => false,
    }
}

fn send_no_payload(msg: u32) -> bool {
    let Some(hwnd) = find_resident() else {
        return false;
    };
    unsafe {
        let mut result: usize = 0;
        let r = SendMessageTimeoutW(
            hwnd,
            msg,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            3000,
            Some(&mut result),
        );
        r.0 != 0 && result == 1
    }
}

/// 让常驻进程打开并路由指定文件。返回 false 表示常驻进程不在或超时。
pub fn send_open_file(path: &str) -> bool {
    let Some(hwnd) = find_resident() else {
        return false;
    };
    let utf16: Vec<u16> = path.encode_utf16().collect();
    let bytes = utf16.len() * 2;
    let cds = COPYDATASTRUCT {
        dwData: IPC_MAGIC,
        cbData: bytes as u32,
        lpData: utf16.as_ptr() as *mut core::ffi::c_void,
    };
    unsafe {
        let mut result: usize = 0;
        let r = SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            3000,
            Some(&mut result),
        );
        r.0 != 0 && result == 1
    }
}

/// 请求常驻进程显示主窗口。
pub fn send_show_main() -> bool {
    send_no_payload(WM_IPC_SHOW_MAIN)
}

/// 请求常驻进程打开设置窗口。
pub fn send_show_settings() -> bool {
    send_no_payload(WM_IPC_SHOW_SETTINGS)
}

/// 请求常驻进程退出。
pub fn send_quit() -> bool {
    send_no_payload(WM_IPC_QUIT)
}

/// 从 WM_COPYDATA 的 lparam 中解析 UTF-16 路径（接收端使用）。
///
/// # Safety
/// `lparam` 必须是有效的 `COPYDATASTRUCT` 指针，且由本模块发送。
pub unsafe fn parse_copydata_path(lparam: LPARAM) -> Option<String> {
    if lparam.0 == 0 {
        return None;
    }
    let cds = &*(lparam.0 as *const COPYDATASTRUCT);
    if cds.dwData != IPC_MAGIC || cds.lpData.is_null() || cds.cbData == 0 || cds.cbData % 2 != 0 {
        return None;
    }
    let len = cds.cbData as usize / 2;
    let slice = std::slice::from_raw_parts(cds.lpData as *const u16, len);
    Some(String::from_utf16_lossy(slice))
}
