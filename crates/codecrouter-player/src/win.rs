//! Win32 窗口基础设施：无边框窗口（保留缩放/阴影/贴靠）、DPI、工作区、消息框、拖放。

#![allow(dead_code)]

use std::ffi::c_void;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, HBRUSH, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW,
    GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IsZoomed, LoadCursorW, MessageBoxW,
    RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, ShowWindow, SystemParametersInfoW, CREATESTRUCTW, CS_DBLCLKS, CS_HREDRAW,
    CS_VREDRAW, GWLP_USERDATA, HICON, HMENU, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION,
    HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IDC_ARROW, IDYES, MB_ICONERROR,
    MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_OK, MB_YESNO, MESSAGEBOX_RESULT,
    MESSAGEBOX_STYLE, NCCALCSIZE_PARAMS, SPI_GETWORKAREA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
    SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWNOACTIVATE, SW_SHOWNORMAL,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_NCCALCSIZE, WM_NCCREATE, WM_NCDESTROY, WM_NCLBUTTONDOWN,
    WNDCLASSEXW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};

pub const WM_APP: u32 = 0x8000;
/// WM_MOUSELEAVE 在 windows crate 的 Win32::UI::Controls 下，这里直接定义避免额外特性。
pub const WM_MOUSELEAVE: u32 = 0x02A3;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn hwnd_to_isize(h: HWND) -> isize {
    h.0 as isize
}

pub fn hwnd_from_isize(v: isize) -> HWND {
    HWND(v as *mut c_void)
}

pub fn hwnd_is_valid(h: HWND) -> bool {
    !h.0.is_null() && unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(h).as_bool() }
}

pub fn dpi_of(hwnd: HWND) -> f32 {
    let d = unsafe { GetDpiForWindow(hwnd) };
    if d == 0 {
        96.0
    } else {
        d as f32
    }
}

/// 进程级 DPI 感知：PerMonitorV2（Win10 1703+），失败时忽略。
pub fn enable_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// 窗口处理器 trait：每个窗口结构体实现它，WndProc 自动从 GWLP_USERDATA 取回 `&mut T`。
pub trait WindowHandler {
    fn set_hwnd(&mut self, hwnd: HWND);
    fn hwnd(&self) -> HWND;
    fn handle(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
    fn on_destroy(&mut self) {}
}

pub unsafe extern "system" fn wndproc<T: WindowHandler>(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut T;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let this = &mut *ptr;
    if msg == WM_NCCREATE {
        this.set_hwnd(hwnd);
    }
    let res = this.handle(msg, wparam, lparam);
    if msg == WM_NCDESTROY {
        this.on_destroy();
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        drop(Box::from_raw(ptr));
    }
    res
}

/// 注册窗口类并创建窗口（`state` 被 Box 后通过 lpCreateParams 传给 WndProc）。
#[allow(clippy::too_many_arguments)]
pub unsafe fn create_window<T: WindowHandler>(
    class: &str,
    title: &str,
    ex_style: WINDOW_EX_STYLE,
    style: WINDOW_STYLE,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    icon: Option<HICON>,
    state: T,
) -> Option<HWND> {
    let wclass = wide(class);
    let hmodule = GetModuleHandleW(None).ok()?;
    let hinst = HINSTANCE(hmodule.0);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(wndproc::<T>),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: icon.unwrap_or_default(),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        hbrBackground: HBRUSH::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: PCWSTR(wclass.as_ptr()),
        hIconSm: icon.unwrap_or_default(),
    };
    let _ = RegisterClassExW(&wc);
    let wtitle = wide(title);
    let raw = Box::into_raw(Box::new(state));
    match CreateWindowExW(
        ex_style,
        PCWSTR(wclass.as_ptr()),
        PCWSTR(wtitle.as_ptr()),
        style,
        x,
        y,
        w,
        h,
        None::<&HWND>,
        None::<&HMENU>,
        hinst,
        Some(raw as *const c_void),
    ) {
        Ok(hwnd) => Some(hwnd),
        Err(_) => {
            drop(Box::from_raw(raw));
            None
        }
    }
}

/// 无边框窗口样式：保留系统阴影/贴靠/缩放边框，客户区通过 WM_NCCALCSIZE 铺满。
pub fn frameless_style() -> WINDOW_STYLE {
    WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU
}

/// WM_NCCALCSIZE 处理：去掉系统标题栏，最大化时限制在工作区。
pub unsafe fn frameless_nc_calc_size(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if wparam.0 != 0 && lparam.0 != 0 {
        let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
        if IsZoomed(hwnd).as_bool() {
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(mon, &mut mi).as_bool() {
                params.rgrc[0] = mi.rcWork;
            }
        }
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, WM_NCCALCSIZE, wparam, lparam)
}

/// WM_NCHITTEST 处理：窗口边缘 7px（按 DPI 缩放）返回缩放热区，其余交给客户区。
pub unsafe fn frameless_hit_test(hwnd: HWND, lparam: LPARAM, dpi: f32) -> Option<LRESULT> {
    if IsZoomed(hwnd).as_bool() {
        return None;
    }
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    let mut rc = RECT::default();
    if GetWindowRect(hwnd, &mut rc).is_err() {
        return None;
    }
    let b = (7.0 * dpi / 96.0).round() as i32;
    let left = x < rc.left + b;
    let right = x >= rc.right - b;
    let top = y < rc.top + b;
    let bottom = y >= rc.bottom - b;
    let hit = match (left, right, top, bottom) {
        (true, _, true, _) => HTTOPLEFT,
        (_, true, true, _) => HTTOPRIGHT,
        (true, _, _, true) => HTBOTTOMLEFT,
        (_, true, _, true) => HTBOTTOMRIGHT,
        (true, _, _, _) => HTLEFT,
        (_, true, _, _) => HTRIGHT,
        (_, _, true, _) => HTTOP,
        (_, _, _, true) => HTBOTTOM,
        _ => return None,
    };
    Some(LRESULT(hit as isize))
}

/// 双击标题栏 / 点最大化按钮。
pub unsafe fn toggle_maximize(hwnd: HWND) {
    if IsZoomed(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_RESTORE);
    } else {
        let _ = ShowWindow(hwnd, SW_MAXIMIZE);
    }
}

pub unsafe fn minimize_window(hwnd: HWND) {
    let _ = ShowWindow(hwnd, SW_MINIMIZE);
}

/// 开始拖动标题栏（系统级移动循环，支持贴靠）。
pub unsafe fn begin_caption_drag(hwnd: HWND) {
    let _ = SendMessageW(
        hwnd,
        WM_NCLBUTTONDOWN,
        WPARAM(HTCAPTION as usize),
        LPARAM(0),
    );
}

/// 窗口所在显示器的工作区（屏幕坐标）。
pub unsafe fn work_area(hwnd: HWND) -> RECT {
    let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(mon, &mut mi).as_bool() {
        mi.rcWork
    } else {
        let mut rc = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rc as *mut _ as *mut c_void),
            Default::default(),
        );
        rc
    }
}

/// 把窗口居中到所在显示器工作区。
pub unsafe fn center_on_screen(hwnd: HWND, w: i32, h: i32) {
    let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(mon, &mut mi).as_bool() {
        let x = mi.rcWork.left + ((mi.rcWork.right - mi.rcWork.left) - w) / 2;
        let y = mi.rcWork.top + ((mi.rcWork.bottom - mi.rcWork.top) - h) / 2;
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

pub unsafe fn client_size(hwnd: HWND) -> (f32, f32) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    ((rc.right - rc.left) as f32, (rc.bottom - rc.top) as f32)
}

/// 请求鼠标离开通知（用于 hover 状态复位）。
pub unsafe fn track_mouse_leave(hwnd: HWND) {
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    let _ = TrackMouseEvent(&mut tme);
}

pub unsafe fn show_window(
    hwnd: HWND,
    cmd: windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD,
) {
    let _ = ShowWindow(hwnd, cmd);
}

pub unsafe fn foreground(hwnd: HWND) {
    let _ = SetForegroundWindow(hwnd);
}

// ---------- 消息框 ----------

fn hstring(s: &str) -> HSTRING {
    HSTRING::from(s)
}

pub unsafe fn msg_box(
    owner: HWND,
    text: &str,
    caption: &str,
    style: MESSAGEBOX_STYLE,
) -> MESSAGEBOX_RESULT {
    let t = hstring(text);
    let c = hstring(caption);
    MessageBoxW(owner, PCWSTR(t.as_ptr()), PCWSTR(c.as_ptr()), style)
}

pub unsafe fn msg_info(owner: HWND, text: &str, caption: &str) {
    let _ = msg_box(owner, text, caption, MB_OK | MB_ICONINFORMATION);
}

pub unsafe fn msg_error(owner: HWND, text: &str, caption: &str) {
    let _ = msg_box(owner, text, caption, MB_OK | MB_ICONERROR);
}

pub unsafe fn msg_warn(owner: HWND, text: &str, caption: &str) {
    let _ = msg_box(owner, text, caption, MB_OK | MB_ICONWARNING);
}

/// 是/否 确认框，返回是否选择「是」。
pub unsafe fn msg_confirm(owner: HWND, text: &str, caption: &str) -> bool {
    let r = msg_box(owner, text, caption, MB_YESNO | MB_ICONQUESTION);
    r == IDYES
}

// ---------- 原生 EDIT 文本读取 ----------

pub unsafe fn window_text(hwnd: HWND) -> String {
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(hwnd, &mut buf);
    String::from_utf16_lossy(&buf[..n as usize])
}

pub unsafe fn set_window_text(hwnd: HWND, text: &str) {
    let t = hstring(text);
    let _ = SetWindowTextW(hwnd, PCWSTR(t.as_ptr()));
}

/// 读取 WM_DROPFILES 的第一个文件路径。
pub unsafe fn drop_path(hdrop: HDROP) -> Option<String> {
    let len = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
    if len == 0 {
        DragFinish(hdrop);
        return None;
    }
    let mut buf = vec![0u16; len as usize + 1];
    let n = DragQueryFileW(hdrop, 0, Some(&mut buf));
    DragFinish(hdrop);
    if n == 0 {
        None
    } else {
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }
}

pub fn destroy(hwnd: HWND) {
    if hwnd_is_valid(hwnd) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

pub fn hide(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

pub fn show_normal(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    }
}

pub fn show_no_activate(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

pub fn move_window(hwnd: HWND, x: i32, y: i32, w: i32, h: i32, no_activate: bool) {
    unsafe {
        let flags = SWP_NOZORDER
            | if no_activate {
                SWP_NOACTIVATE
            } else {
                windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE
            };
        let _ = SetWindowPos(hwnd, None, x, y, w, h, flags);
    }
}

pub fn resize_only(hwnd: HWND, w: i32, h: i32) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            w,
            h,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// 应用窗口外观：亮色系统框（DWM 边框/阴影按亮色主题，避免系统菜单、滚动条变暗）
/// + 系统圆角（Win11）。返回系统是否应用了圆角；为 true 时窗口边框由自绘圆角发丝线绘制（半径 8）。
pub fn apply_window_chrome(hwnd: HWND, round: bool) -> bool {
    use windows::Win32::Graphics::Dwm::{
        DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DWMWINDOWATTRIBUTE, DWM_WINDOW_CORNER_PREFERENCE,
    };
    unsafe {
        // 亮色主题：显式写 0，避免系统按深色渲染边框/菜单
        let dark: i32 = 0;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const c_void,
            4,
        );
        // Win10 1809/1903 早期版本的属性号是 19
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(19),
            &dark as *const _ as *const c_void,
            4,
        );
        if !round {
            return false;
        }
        let pref = DWMWCP_ROUND;
        if DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const c_void,
            4,
        )
        .is_err()
        {
            return false;
        }
        let mut got = DWM_WINDOW_CORNER_PREFERENCE(0);
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &mut got as *mut _ as *mut c_void,
            4,
        )
        .is_err()
            || got.0 != DWMWCP_ROUND.0
        {
            return false;
        }
        // 去掉系统描边，由自绘发丝线统一负责
        let none = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &none as *const _ as *const c_void,
            4,
        );
        true
    }
}

/// 给无边框弹窗设置圆角窗口区域（Win10 没有系统圆角时使用）。
pub fn set_round_region(hwnd: HWND, w_px: i32, h_px: i32, radius_px: i32) {
    unsafe {
        let rgn = windows::Win32::Graphics::Gdi::CreateRoundRectRgn(
            0,
            0,
            w_px + 1,
            h_px + 1,
            radius_px,
            radius_px,
        );
        let _ = windows::Win32::Graphics::Gdi::SetWindowRgn(hwnd, rgn, true);
    }
}

/// 由 isize 还原 HICON。
pub fn hicon_from_isize(v: isize) -> HICON {
    HICON(v as *mut c_void)
}

/// 设置手型光标（悬停可点击控件时使用）。
pub fn set_hand_cursor() {
    unsafe {
        let h = windows::Win32::UI::WindowsAndMessaging::LoadCursorW(
            None,
            windows::Win32::UI::WindowsAndMessaging::IDC_HAND,
        )
        .unwrap_or_default();
        windows::Win32::UI::WindowsAndMessaging::SetCursor(h);
    }
}
