//! 应用共享状态、常驻控制器窗口（托盘 + IPC）、路由调度。

use crate::gfx::Factories;
use crate::theme::*;
use crate::win::{self, *};
use codec_core::codec::is_video_ext;
use codec_core::ipc;
use codec_core::launcher;
use codec_core::probe::{self, ProbeResult};
use codec_core::scanner;
use codec_core::settings::{AppSettings, CodecRule, InstalledPlayer, PlayerTarget};
use codec_core::shell;
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    NOTIFY_ICON_DATA_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW, SetForegroundWindow,
    TrackPopupMenuEx, HICON, MENU_ITEM_FLAGS, MF_CHECKED, MF_SEPARATOR, MF_STRING, TPM_BOTTOMALIGN,
    TPM_RIGHTBUTTON, WM_COMMAND, WM_DESTROY, WM_NULL,
};

pub const TRAY_CALLBACK_MSG: u32 = WM_APP + 100;
const WM_ROUTE_PENDING: u32 = WM_APP + 41;

pub struct AppShared {
    factories: RefCell<Option<Factories>>,
    pending_routes: RefCell<std::collections::VecDeque<String>>,
    pub settings: RefCell<AppSettings>,
    pub controller_hwnd: Cell<isize>,
    pub main_ptr: Cell<isize>,
    pub settings_ptr: Cell<isize>,
    pub toast_hwnd: Cell<isize>,
    pub tray_icon: RefCell<Option<HICON>>,
    pub icon_big: Cell<isize>,
    pub icon_small: Cell<isize>,
    pub quitting: Cell<bool>,
}

pub type Shared = Rc<AppShared>;

impl AppShared {
    pub fn new() -> Shared {
        Rc::new(Self {
            factories: RefCell::new(None),
            pending_routes: RefCell::new(std::collections::VecDeque::new()),
            settings: RefCell::new(AppSettings::load()),
            controller_hwnd: Cell::new(0),
            main_ptr: Cell::new(0),
            settings_ptr: Cell::new(0),
            toast_hwnd: Cell::new(0),
            tray_icon: RefCell::new(None),
            icon_big: Cell::new(0),
            icon_small: Cell::new(0),
            quitting: Cell::new(false),
        })
    }

    /// 延迟创建 D2D/DWrite 工厂：纯托盘常驻时不加载渲染相关 DLL，进一步降低占用。
    pub fn factories(&self) -> Factories {
        let mut f = self.factories.borrow_mut();
        if f.is_none() {
            *f = Factories::new();
        }
        f.clone()
            .unwrap_or_else(|| Factories::new().expect("Direct2D/DirectWrite 不可用"))
    }

    pub fn controller(&self) -> HWND {
        hwnd_from_isize(self.controller_hwnd.get())
    }

    /// 消息框/对话框的 owner：优先主窗口，其次控制器窗口。
    pub fn owner(&self) -> HWND {
        let m = hwnd_from_isize(self.main_ptr.get());
        if m.0.is_null() {
            self.controller()
        } else {
            m
        }
    }
}

// ---------- 路由调度 ----------

pub fn picker_players(shared: &Shared) -> Vec<InstalledPlayer> {
    let mut settings = shared.settings.borrow_mut();
    let mut players = scanner::scan_cached(&mut settings, false);
    for c in &settings.custom_players {
        if Path::new(&c.exe_path).is_file()
            && !players
                .iter()
                .any(|p| p.exe_path.eq_ignore_ascii_case(&c.exe_path))
        {
            players.push(InstalledPlayer::new(
                c.name.clone(),
                c.exe_path.clone(),
                true,
            ));
        }
    }
    let used: Vec<String> = settings
        .rules
        .values()
        .filter(|r| r.target == PlayerTarget::Custom && !r.exe_path.is_empty())
        .map(|r| r.exe_path.to_lowercase())
        .collect();
    players.sort_by(|a, b| {
        let ua = used.contains(&a.exe_path.to_lowercase());
        let ub = used.contains(&b.exe_path.to_lowercase());
        ub.cmp(&ua)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    players
}

/// 打开并路由一个视频文件。`from_main` 表示由主窗口发起（成功后会隐藏主窗口）。
pub fn route_file(shared: &Shared, path: &str, from_main: bool) {
    if !Path::new(path).is_file() {
        if from_main {
            crate::main_window::set_status(shared, "文件不存在", true);
        } else {
            crate::toast::show_error(shared, "文件不存在", path, None);
        }
        return;
    }
    let ext = Path::new(path)
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_ascii_lowercase()))
        .unwrap_or_default();
    if !is_video_ext(&ext) {
        let yes = unsafe {
            msg_confirm(
                shared.owner(),
                "该扩展名不在视频列表中，仍要尝试识别并播放吗？",
                "编码路由播放器",
            )
        };
        if !yes {
            return;
        }
    }
    if from_main {
        crate::main_window::set_status(shared, "正在识别编码…", false);
    }
    let probe = probe::probe(path);
    let rule = shared.settings.borrow().rule_for(&probe.codec);
    crate::main_window::show_result(shared, path, &probe, &rule);

    if rule.target == PlayerTarget::Unconfigured
        || (rule.target == PlayerTarget::Custom && rule.exe_path.trim().is_empty())
    {
        let players = picker_players(shared);
        crate::toast::show_picker(shared, path, probe, players);
        crate::main_window::set_status(shared, "该编码尚未配置播放器，请在右下角选择播放器", false);
        return;
    }
    launch_and_toast(shared, path, &probe, &rule, from_main);
}

/// 启动播放器并弹出结果 Toast。
pub fn launch_and_toast(
    shared: &Shared,
    path: &str,
    probe: &ProbeResult,
    rule: &CodecRule,
    from_main: bool,
) {
    let target = target_display(rule.target, &rule.exe_path);
    if from_main {
        crate::main_window::set_status(
            shared,
            &format!(
                "识别编码完成（{}），正在打开 {}…",
                probe.codec_display, target
            ),
            false,
        );
    }
    let outcome = {
        let settings = shared.settings.borrow().clone();
        launcher::launch(path, rule, Some(&settings))
    };
    let file_name = Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string());
    if outcome.success {
        {
            let mut s = shared.settings.borrow_mut();
            s.add_recent(path);
            s.save();
        }
        crate::main_window::refresh_recent(shared);
        crate::main_window::set_status(
            shared,
            &format!("已打开 {}（{}）", target, probe.codec_display),
            false,
        );
        crate::toast::show_routed(
            shared,
            &file_name,
            &probe.codec,
            &probe.codec_display,
            &probe.container,
            &target,
            &outcome.message,
        );
        if from_main {
            crate::main_window::hide_to_tray(shared);
        }
    } else {
        crate::toast::show_error(shared, "打开失败", &outcome.message, Some(&file_name));
        crate::main_window::set_status(shared, &format!("打开失败：{}", outcome.message), true);
    }
}

/// 用户在未配置选择器里选定播放器（或浏览指定）后调用。
pub fn play_with_chosen(
    shared: &Shared,
    file: &str,
    probe: &ProbeResult,
    exe_path: &str,
    remember: bool,
) {
    let rule = CodecRule::new(PlayerTarget::Custom, exe_path);
    if remember {
        let mut s = shared.settings.borrow_mut();
        s.rules.insert(probe.codec.clone(), rule.clone());
        s.save();
    }
    crate::toast::close(shared);
    launch_and_toast(shared, file, probe, &rule, false);
}

// ---------- 窗口入口 ----------

pub fn show_main(shared: &Shared) {
    crate::main_window::show(shared);
}

pub fn show_settings(shared: &Shared) {
    crate::settings_window::show(shared);
}

pub fn open_file_dialog_and_route(shared: &Shared, owner: HWND, from_main: bool) {
    if let Some(path) = crate::widgets::pick_video_file(owner) {
        route_file(shared, &path, from_main);
    }
}

// ---------- 托盘 ----------

fn tray_nid(hwnd: HWND, icon: HICON, tip: &str) -> NOTIFYICONDATAW {
    let mut n: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    n.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = hwnd;
    n.uID = 1;
    n.uFlags = NOTIFY_ICON_DATA_FLAGS(NIF_MESSAGE.0 | NIF_ICON.0 | NIF_TIP.0);
    n.uCallbackMessage = TRAY_CALLBACK_MSG;
    n.hIcon = icon;
    for (i, c) in tip.encode_utf16().take(127).enumerate() {
        n.szTip[i] = c;
    }
    n
}

pub fn tray_add(shared: &Shared) -> bool {
    let hwnd = shared.controller();
    let icon = hicon_from_isize(shared.icon_small.get());
    let icon = if icon.0.is_null() {
        hicon_from_isize(shared.icon_big.get())
    } else {
        icon
    };
    let nid = tray_nid(hwnd, icon, "CodecRouter 编码路由播放器");
    let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
    if ok {
        *shared.tray_icon.borrow_mut() = Some(icon);
    }
    ok
}

pub fn tray_remove(shared: &Shared) {
    if shared.tray_icon.borrow_mut().take().is_some() {
        let hwnd = shared.controller();
        let nid = tray_nid(hwnd, HICON::default(), "");
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }
}

unsafe fn show_tray_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(wide("打开主界面").as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, 2, PCWSTR(wide("打开视频…").as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, 3, PCWSTR(wide("设置…").as_ptr()));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let auto_flags = if shell::autostart_enabled() {
        MENU_ITEM_FLAGS(MF_STRING.0 | MF_CHECKED.0)
    } else {
        MF_STRING
    };
    let _ = AppendMenuW(menu, auto_flags, 4, PCWSTR(wide("开机自启动").as_ptr()));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, 5, PCWSTR(wide("退出").as_ptr()));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenuEx(
        menu,
        TPM_RIGHTBUTTON.0 | TPM_BOTTOMALIGN.0,
        pt.x,
        pt.y,
        hwnd,
        None,
    );
    let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(menu);
}

// ---------- 退出 ----------

pub fn quit(shared: &Shared) {
    if shared.quitting.replace(true) {
        return;
    }
    tray_remove(shared);
    crate::toast::close(shared);
    let sp = shared.settings_ptr.get();
    if sp != 0 {
        let sw = unsafe { &mut *(sp as *mut crate::settings_window::SettingsWindow) };
        let h = sw.hwnd;
        win::destroy(h);
    }
    let mp = shared.main_ptr.get();
    if mp != 0 {
        let mw = unsafe { &mut *(mp as *mut crate::main_window::MainWindow) };
        let h = mw.hwnd;
        win::destroy(h);
    }
    let c = shared.controller_hwnd.get();
    if c != 0 {
        win::destroy(hwnd_from_isize(c));
    }
}

// ---------- 控制器窗口（常驻、隐藏、托盘回调、IPC 接收端） ----------

pub struct Controller {
    hwnd: HWND,
    shared: Shared,
}

impl Controller {
    pub fn new(shared: Shared) -> Self {
        Self {
            hwnd: HWND::default(),
            shared,
        }
    }
}

impl WindowHandler for Controller {
    fn set_hwnd(&mut self, hwnd: HWND) {
        self.hwnd = hwnd;
        self.shared.controller_hwnd.set(hwnd_to_isize(hwnd));
    }
    fn hwnd(&self) -> HWND {
        self.hwnd
    }
    fn handle(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            windows::Win32::UI::WindowsAndMessaging::WM_COPYDATA => {
                // 立即返回（发送方尽快退出），实际路由在下一轮消息循环处理
                let path = unsafe { ipc::parse_copydata_path(lparam) };
                if let Some(p) = path {
                    self.shared.pending_routes.borrow_mut().push_back(p);
                    unsafe {
                        let _ = PostMessageW(self.hwnd, WM_ROUTE_PENDING, WPARAM(0), LPARAM(0));
                    }
                    LRESULT(1)
                } else {
                    LRESULT(0)
                }
            }
            WM_ROUTE_PENDING => {
                let path = self.shared.pending_routes.borrow_mut().pop_front();
                if let Some(p) = path {
                    route_file(&self.shared, &p, false);
                }
                LRESULT(0)
            }
            ipc::WM_IPC_SHOW_MAIN => {
                show_main(&self.shared);
                LRESULT(1)
            }
            ipc::WM_IPC_SHOW_SETTINGS => {
                show_settings(&self.shared);
                LRESULT(1)
            }
            ipc::WM_IPC_PING => LRESULT(1),
            ipc::WM_IPC_QUIT => {
                quit(&self.shared);
                LRESULT(1)
            }
            TRAY_CALLBACK_MSG => {
                let event = (lparam.0 & 0xFFFF) as u32;
                match event {
                    windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP
                    | windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDBLCLK => {
                        show_main(&self.shared);
                    }
                    windows::Win32::UI::WindowsAndMessaging::WM_RBUTTONUP
                    | windows::Win32::UI::WindowsAndMessaging::WM_CONTEXTMENU => unsafe {
                        show_tray_menu(self.hwnd);
                    },
                    _ => {}
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                let id = (wparam.0 & 0xFFFF) as u32;
                match id {
                    1 => show_main(&self.shared),
                    2 => {
                        let owner = self.hwnd;
                        open_file_dialog_and_route(&self.shared, owner, false);
                    }
                    3 => show_settings(&self.shared),
                    4 => {
                        let new_state = !shell::autostart_enabled();
                        let _ = shell::set_autostart(new_state);
                    }
                    5 => quit(&self.shared),
                    _ => {}
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                tray_remove(&self.shared);
                unsafe {
                    windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
                }
                LRESULT(0)
            }
            _ => unsafe {
                windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(
                    self.hwnd, msg, wparam, lparam,
                )
            },
        }
    }
}
