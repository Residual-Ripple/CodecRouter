//! 右下角 Toast 小卡片：路由结果 / 错误提示 / 未配置编码的紧凑播放器选择器。
//! 无激活（WS_EX_NOACTIVATE）、置顶、滑入动画、倒计时进度条；不弹出主窗口。

use crate::app::{self, Shared};
use crate::gfx::{Align, Renderer, VAlign};
use crate::theme::*;
use crate::widgets::*;
use crate::win::*;
use codec_core::probe::ProbeResult;
use codec_core::settings::InstalledPlayer;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, KillTimer, PostMessageW, SetTimer, ShowWindow,
    SW_SHOWNOACTIVATE, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_SETCURSOR,
    WM_TIMER,
};

// Toast 使用纯白浮层；描边和投影与亮色主界面统一。
const TOAST_BG: u32 = 0xFFFFFFFF;
const WM_MOUSEWHEEL_MSG: u32 = 0x020A;

struct PickerState {
    file: String,
    probe: ProbeResult,
    players: Vec<InstalledPlayer>,
    selected: usize,
    remember: bool,
    scroll: f32,
}

enum ToastKind {
    Routed {
        file_name: String,
        codec: String,
        codec_display: String,
        container: String,
        target: String,
        message: String,
    },
    Error {
        title: String,
        message: String,
        file_name: Option<String>,
    },
    Picker(PickerState),
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum ToastHit {
    Close,
    Dismiss,
    Player(usize),
    Remember,
    Open,
    Browse,
}

pub struct Toast {
    hwnd: HWND,
    shared: Shared,
    renderer: Option<Renderer>,
    dpi: f32,
    kind: ToastKind,
    hover: Option<ToastHit>,
    pressed: Option<ToastHit>,
    hit: Vec<(ToastHit, Rect)>,
    remaining_ms: i32,
    total_ms: i32,
    slide: f32,
    width: f32,
    height: f32,
    paused: bool,
    final_x: i32,
    final_y: i32,
    /// 系统是否应用了圆角（Win11）
    rounded: bool,
}

const PICKER_W: f32 = 396.0;
const ITEM_H: f32 = 46.0;
const LIST_MAX_ROWS: usize = 5;

fn picker_list_h(players: &[InstalledPlayer]) -> f32 {
    if players.is_empty() {
        46.0
    } else {
        (players.len().min(LIST_MAX_ROWS) as f32) * ITEM_H + 8.0
    }
}

impl Toast {
    fn new(shared: Shared, kind: ToastKind, width: f32, height: f32, total_ms: i32) -> Self {
        Self {
            hwnd: HWND::default(),
            shared,
            renderer: None,
            dpi: 96.0,
            kind,
            hover: None,
            pressed: None,
            hit: Vec::new(),
            remaining_ms: total_ms,
            total_ms,
            slide: 0.0,
            width,
            height,
            paused: false,
            final_x: 0,
            final_y: 0,
            rounded: false,
        }
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<ToastHit> {
        self.hit
            .iter()
            .rev()
            .find(|(_, r)| r.contains(x, y))
            .map(|(h, _)| h.clone())
    }

    fn draw(&mut self) {
        let scale = self.dpi / 96.0;
        if self.renderer.is_none() {
            self.renderer = Renderer::new(&self.shared.factories(), self.hwnd, self.dpi);
        }
        let (pw, ph) = unsafe { client_size(self.hwnd) };
        let w = pw / scale;
        let h = ph / scale;
        let Some(r) = self.renderer.as_mut() else {
            return;
        };
        r.begin();
        r.clear(BG);
        // 卡片主体：Win11 由系统裁圆角（半径 8），Win10 用窗口区域裁圆角（半径 16）
        let radius = if self.rounded { 8.0 } else { 16.0 };
        r.fill_round(0.0, 0.0, w, h, radius, TOAST_BG);
        r.stroke_round(0.0, 0.0, w, h, radius, STROKE2, 1.0);

        let mut hits: Vec<(ToastHit, Rect)> = Vec::new();
        match &self.kind {
            ToastKind::Routed {
                file_name,
                codec,
                codec_display,
                container,
                target,
                message,
            } => {
                hits.push((ToastHit::Dismiss, Rect::new(0.0, 0.0, w, h)));
                // 左侧编码徽章
                draw_codec_badge(r, Rect::new(16.0, 25.0, 48.0, 48.0), codec, 13.0);
                // 文件名
                r.text_line(
                    Rect::new(78.0, 14.0, w - 78.0 - 16.0, 20.0),
                    file_name,
                    13.0,
                    W_SEMIBOLD,
                    TEXT,
                    Align::Left,
                );
                // 编码 · 容器 → 目标
                let mut x = 78.0f32;
                let cw = r.measure(codec_display, 11.5, W_SEMIBOLD);
                r.text_line(
                    Rect::new(x, 37.0, cw + 2.0, 16.0),
                    codec_display,
                    11.5,
                    W_SEMIBOLD,
                    AQUA,
                    Align::Left,
                );
                x += cw + 4.0;
                let dot_w = r.measure("·", 11.5, W_REGULAR);
                r.text_line(
                    Rect::new(x, 37.0, dot_w + 2.0, 16.0),
                    "·",
                    11.5,
                    W_REGULAR,
                    FAINT,
                    Align::Left,
                );
                x += dot_w + 6.0;
                let cw2 = r.measure(container, 11.5, W_REGULAR);
                r.text_line(
                    Rect::new(x, 37.0, cw2 + 2.0, 16.0),
                    container,
                    11.5,
                    W_REGULAR,
                    DIM,
                    Align::Left,
                );
                x += cw2 + 8.0;
                let arrow_w = r.measure("→", 11.5, W_REGULAR);
                r.text_line(
                    Rect::new(x, 37.0, arrow_w + 2.0, 16.0),
                    "→",
                    11.5,
                    W_REGULAR,
                    ACCENT,
                    Align::Left,
                );
                x += arrow_w + 6.0;
                r.text_line(
                    Rect::new(x, 37.0, (w - 16.0 - x).max(10.0), 16.0),
                    target,
                    11.5,
                    W_SEMIBOLD,
                    TEXT,
                    Align::Left,
                );
                // 状态信息
                r.text_line(
                    Rect::new(78.0, 58.0, w - 78.0 - 16.0, 16.0),
                    message,
                    11.0,
                    W_REGULAR,
                    DIM,
                    Align::Left,
                );
            }
            ToastKind::Error {
                title,
                message,
                file_name,
            } => {
                hits.push((ToastHit::Dismiss, Rect::new(0.0, 0.0, w, h)));
                r.fill_round(16.0, 25.0, 48.0, 48.0, 13.0, argb(46, DANGER));
                r.stroke_round(16.0, 25.0, 48.0, 48.0, 13.0, argb(110, DANGER), 1.0);
                r.text(
                    Rect::new(16.0, 25.0, 48.0, 48.0),
                    "!",
                    22.0,
                    W_BOLD,
                    DANGER,
                    Align::Center,
                    VAlign::Middle,
                    false,
                    false,
                );
                r.text_line(
                    Rect::new(78.0, 14.0, w - 78.0 - 16.0, 20.0),
                    title,
                    13.0,
                    W_SEMIBOLD,
                    TEXT,
                    Align::Left,
                );
                let mut y = 36.0;
                if let Some(fname) = file_name {
                    r.text_line(
                        Rect::new(78.0, y, w - 78.0 - 16.0, 16.0),
                        fname,
                        11.0,
                        W_REGULAR,
                        DIM,
                        Align::Left,
                    );
                    y += 17.0;
                }
                r.text(
                    Rect::new(78.0, y, w - 78.0 - 16.0, h - y - 14.0),
                    message,
                    11.0,
                    W_REGULAR,
                    argb(225, DANGER),
                    Align::Left,
                    VAlign::Top,
                    true,
                    false,
                );
            }
            ToastKind::Picker(p) => {
                // 标题
                let title = format!("{} 尚未配置播放器", p.probe.codec_display);
                r.text_line(
                    Rect::new(18.0, 13.0, w - 18.0 - 42.0, 22.0),
                    &title,
                    14.0,
                    W_SEMIBOLD,
                    TEXT,
                    Align::Left,
                );
                r.text_line(
                    Rect::new(18.0, 37.0, w - 36.0, 16.0),
                    "选择一个播放器打开本次文件，不会弹出主窗口",
                    11.5,
                    W_REGULAR,
                    DIM,
                    Align::Left,
                );
                // 关闭按钮
                let close_r = Rect::new(w - 36.0, 11.0, 24.0, 24.0);
                let close_hover = self.hover == Some(ToastHit::Close);
                if close_hover {
                    r.fill_round(close_r.x, close_r.y, close_r.w, close_r.h, 7.0, SURFACE2);
                }
                let fg = if close_hover { TEXT } else { DIM };
                let (cx, cy) = (close_r.cx(), close_r.cy());
                r.line(cx - 4.0, cy - 4.0, cx + 4.0, cy + 4.0, fg, 1.4);
                r.line(cx - 4.0, cy + 4.0, cx + 4.0, cy - 4.0, fg, 1.4);
                hits.push((ToastHit::Close, close_r));

                // 列表
                let list_rect = Rect::new(10.0, 64.0, w - 20.0, picker_list_h(&p.players));
                // 列表容器：暖白底 + 细描边，避免播放器行漂浮在空白背景上。
                r.fill_round(
                    list_rect.x,
                    list_rect.y,
                    list_rect.w,
                    list_rect.h,
                    7.0,
                    INPUT_BG,
                );
                r.stroke_round(
                    list_rect.x,
                    list_rect.y,
                    list_rect.w,
                    list_rect.h,
                    7.0,
                    STROKE,
                    1.0,
                );
                if p.players.is_empty() {
                    r.text(
                        list_rect,
                        "未扫描到播放器，请点「浏览…」手动指定",
                        11.5,
                        W_REGULAR,
                        DIM,
                        Align::Center,
                        VAlign::Middle,
                        false,
                        false,
                    );
                } else {
                    r.push_clip(list_rect.x, list_rect.y, list_rect.w, list_rect.h);
                    let rows = p.players.len();
                    for (i, pl) in p.players.iter().enumerate() {
                        let y = list_rect.y + 4.0 + i as f32 * ITEM_H - p.scroll;
                        if y + ITEM_H < list_rect.y || y > list_rect.bottom() {
                            continue;
                        }
                        let item = Rect::new(list_rect.x, y, list_rect.w, ITEM_H - 4.0);
                        let selected = i == p.selected;
                        let hovered = self.hover == Some(ToastHit::Player(i));
                        // 未选中行保持干净；悬停时用极浅灰绿提示。
                        if hovered && !selected {
                            r.fill_round(item.x, item.y, item.w, item.h, 6.0, BG_RAIL);
                        }
                        // 选中行采用浅鼠尾草绿底色和森林绿边框。
                        if selected {
                            r.fill_round(item.x, item.y, item.w, item.h, 6.0, SURFACE2);
                            r.stroke_round(item.x, item.y, item.w, item.h, 6.0, ACCENT, 1.0);
                        }
                        // 播放小三角
                        draw_play(
                            r,
                            item.x + 16.0,
                            item.cy(),
                            8.5,
                            if selected { AQUA } else { FAINT },
                        );
                        r.text_line(
                            Rect::new(item.x + 30.0, item.y + 4.0, item.w - 40.0, 18.0),
                            &pl.name,
                            12.5,
                            if selected { W_SEMIBOLD } else { W_REGULAR },
                            TEXT,
                            Align::Left,
                        );
                        r.text_line(
                            Rect::new(item.x + 30.0, item.y + 21.0, item.w - 40.0, 14.0),
                            &pl.exe_path,
                            10.5,
                            W_REGULAR,
                            DIM,
                            Align::Left,
                        );
                        hits.push((ToastHit::Player(i), item));
                    }
                    // 滚动条
                    let content_h = rows as f32 * ITEM_H + 8.0;
                    if content_h > list_rect.h {
                        let track_x = w - 8.0;
                        let track_y = list_rect.y + 4.0;
                        let track_h = list_rect.h - 8.0;
                        let thumb_h = (track_h * list_rect.h / content_h).max(20.0);
                        let max_scroll = content_h - list_rect.h;
                        let t = if max_scroll > 0.0 {
                            p.scroll / max_scroll
                        } else {
                            0.0
                        };
                        let thumb_y = track_y + (track_h - thumb_h) * t.clamp(0.0, 1.0);
                        r.fill_round(track_x, thumb_y, 3.0, thumb_h, 1.5, STROKE2);
                    }
                    r.pop_clip();
                }

                // 底部操作区
                let by = 64.0 + list_rect.h + 12.0;
                let cb = Rect::new(18.0, by + 6.0, 16.0, 16.0);
                let cb_hover = self.hover == Some(ToastHit::Remember);
                draw_checkbox(r, cb, p.remember, cb_hover);
                r.text_line(
                    Rect::new(40.0, by, 110.0, 28.0),
                    "记住此选择",
                    11.5,
                    W_REGULAR,
                    if cb_hover { TEXT } else { DIM },
                    Align::Left,
                );
                hits.push((ToastHit::Remember, Rect::new(16.0, by, 140.0, 28.0)));

                let open_rect = Rect::new(w - 18.0 - 74.0, by, 74.0, 30.0);
                let browse_rect = Rect::new(open_rect.x - 8.0 - 70.0, by, 70.0, 30.0);
                let has_players = !p.players.is_empty();
                let open_hover = self.hover == Some(ToastHit::Open);
                let open_pressed = self.pressed == Some(ToastHit::Open) && open_hover;
                accent_button(
                    r,
                    open_rect,
                    "打开",
                    12.0,
                    btn_state(open_hover, open_pressed, has_players),
                );
                let browse_hover = self.hover == Some(ToastHit::Browse);
                let browse_pressed = self.pressed == Some(ToastHit::Browse) && browse_hover;
                flat_button(
                    r,
                    browse_rect,
                    "浏览…",
                    12.0,
                    btn_state(browse_hover, browse_pressed, true),
                );
                if has_players {
                    hits.push((ToastHit::Open, open_rect));
                }
                hits.push((ToastHit::Browse, browse_rect));
            }
        }

        // 底部倒计时进度条
        let track = Rect::new(16.0, h - 9.0, w - 32.0, 2.0);
        r.fill_round(track.x, track.y, track.w, track.h, 1.0, argb(30, TEXT));
        let ratio = (self.remaining_ms as f32 / self.total_ms.max(1) as f32).clamp(0.0, 1.0);
        if ratio > 0.0 {
            let fw = (track.w * ratio).max(2.0);
            let c1 = if matches!(self.kind, ToastKind::Error { .. }) {
                DANGER
            } else {
                INDIGO
            };
            let c2 = if matches!(self.kind, ToastKind::Error { .. }) {
                argb(200, DANGER)
            } else {
                AQUA
            };
            r.fill_round_grad(track.x, track.y, fw, track.h, 1.0, c1, c2, true);
        }

        self.hit = hits;
        if !r.end() {
            self.renderer = None;
            unsafe {
                let _ = InvalidateRect(self.hwnd, None, false);
            }
        }
    }

    fn position(&self) -> (i32, i32) {
        let s = self.dpi / 96.0;
        let w_px = (self.width * s) as i32;
        let h_px = (self.height * s) as i32;
        let rc = unsafe { work_area(self.hwnd) };
        let margin = (16.0 * s) as i32;
        let x = rc.right - w_px - margin;
        let y = rc.bottom - h_px - margin + ((1.0 - self.slide) * 16.0 * s) as i32;
        (x, y)
    }

    fn start_slide(&mut self) {
        unsafe {
            SetTimer(self.hwnd, 1, 15, None);
            SetTimer(self.hwnd, 2, 50, None);
        }
    }

    fn on_timer(&mut self, id: usize) {
        if id == 1 {
            self.slide = (self.slide + 0.14).min(1.0);
            if self.slide >= 1.0 {
                unsafe {
                    let _ = KillTimer(self.hwnd, 1);
                }
            }
            let (x, y) = self.position();
            self.final_x = x;
            self.final_y = y;
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                    self.hwnd,
                    None::<&HWND>,
                    x,
                    y,
                    0,
                    0,
                    windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                );
            }
        } else if id == 2 {
            if self.total_ms > 0 && self.slide >= 1.0 && !self.paused {
                self.remaining_ms -= 50;
                if self.remaining_ms <= 0 {
                    self.close_self();
                    return;
                }
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
            }
        }
    }

    fn close_self(&mut self) {
        let h = self.hwnd;
        unsafe {
            let _ = DestroyWindow(h);
        }
    }

    fn play_selected(&mut self, exe: String) {
        let (file, probe, remember) = match &self.kind {
            ToastKind::Picker(p) => (p.file.clone(), p.probe.clone(), p.remember),
            _ => return,
        };
        app::play_with_chosen(&self.shared, &file, &probe, &exe, remember);
    }

    fn click(&mut self, hit: &ToastHit) {
        match hit {
            ToastHit::Dismiss => match &self.kind {
                ToastKind::Error { .. } => {
                    self.close_self();
                    app::show_main(&self.shared);
                }
                _ => self.close_self(),
            },
            ToastHit::Close => self.close_self(),
            ToastHit::Player(i) => {
                if let ToastKind::Picker(p) = &mut self.kind {
                    p.selected = *i;
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
            }
            ToastHit::Remember => {
                if let ToastKind::Picker(p) = &mut self.kind {
                    p.remember = !p.remember;
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
            }
            ToastHit::Open => {
                let exe = match &self.kind {
                    ToastKind::Picker(p) => p.players.get(p.selected).map(|pl| pl.exe_path.clone()),
                    _ => None,
                };
                if let Some(exe) = exe {
                    self.play_selected(exe);
                }
            }
            ToastHit::Browse => {
                let owner = self.shared.owner();
                if let Some(exe) = pick_exe_file(owner, "选择播放器程序") {
                    self.play_selected(exe);
                }
            }
        }
    }

    fn scroll_list(&mut self, delta: i32) {
        if let ToastKind::Picker(p) = &mut self.kind {
            let content_h = p.players.len() as f32 * ITEM_H + 8.0;
            let list_h = picker_list_h(&p.players);
            let max_scroll = (content_h - list_h).max(0.0);
            p.scroll = (p.scroll - delta as f32 / 120.0 * ITEM_H).clamp(0.0, max_scroll);
            unsafe {
                let _ = InvalidateRect(self.hwnd, None, false);
            }
        }
    }
}

impl WindowHandler for Toast {
    fn set_hwnd(&mut self, hwnd: HWND) {
        self.hwnd = hwnd;
        self.shared.toast_hwnd.set(hwnd_to_isize(hwnd));
    }
    fn hwnd(&self) -> HWND {
        self.hwnd
    }
    fn on_destroy(&mut self) {
        if self.shared.toast_hwnd.get() == hwnd_to_isize(self.hwnd) {
            self.shared.toast_hwnd.set(0);
        }
        self.renderer = None;
    }

    fn handle(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let scale = self.dpi / 96.0;
        match msg {
            WM_NCCREATE => {
                self.dpi = dpi_of(self.hwnd);
                LRESULT(1)
            }
            windows::Win32::UI::WindowsAndMessaging::WM_CREATE => {
                self.dpi = dpi_of(self.hwnd);
                let s = self.dpi / 96.0;
                let w_px = (self.width * s) as i32;
                let h_px = (self.height * s) as i32;
                let (x, y) = self.position();
                self.final_x = x;
                self.final_y = y;
                self.rounded = apply_window_chrome(self.hwnd, true);
                if !self.rounded {
                    let r_px = (16.0 * s) as i32;
                    set_round_region(self.hwnd, w_px, h_px, r_px);
                }
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                        self.hwnd,
                        None::<&HWND>,
                        x,
                        y,
                        w_px,
                        h_px,
                        windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                            | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                    );
                }
                self.start_slide();
                LRESULT(0)
            }
            WM_TIMER => {
                self.on_timer(wparam.0);
                LRESULT(0)
            }
            WM_PAINT => {
                unsafe {
                    let mut ps = PAINTSTRUCT::default();
                    let _ = BeginPaint(self.hwnd, &mut ps);
                    self.draw();
                    let _ = EndPaint(self.hwnd, &ps);
                }
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_MOUSEMOVE => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                let h = self.hit_at(x, y);
                let was_paused = self.paused;
                self.paused = true;
                if h != self.hover {
                    self.hover = h;
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
                let _ = was_paused;
                unsafe {
                    track_mouse_leave(self.hwnd);
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                self.hover = None;
                self.paused = false;
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
                LRESULT(0)
            }
            WM_SETCURSOR => {
                if self.hover.is_some() {
                    set_hand_cursor();
                    LRESULT(1)
                } else {
                    unsafe { DefWindowProcW(self.hwnd, msg, wparam, lparam) }
                }
            }
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                if let Some(h) = self.hit_at(x, y) {
                    self.pressed = Some(h);
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                if let Some(p) = self.pressed.take() {
                    if self.hit_at(x, y) == Some(p.clone()) {
                        self.click(&p);
                    }
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONDBLCLK => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                if let Some(ToastHit::Player(i)) = self.hit_at(x, y) {
                    let exe = match &self.kind {
                        ToastKind::Picker(p) => p.players.get(i).map(|pl| pl.exe_path.clone()),
                        _ => None,
                    };
                    if let Some(exe) = exe {
                        if let ToastKind::Picker(p) = &mut self.kind {
                            p.selected = i;
                        }
                        self.play_selected(exe);
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL_MSG => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                self.scroll_list(delta);
                LRESULT(0)
            }
            WM_KEYDOWN => {
                if wparam.0 == 0x1B {
                    self.close_self();
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let h = self.hwnd;
                unsafe {
                    let _ = DestroyWindow(h);
                }
                LRESULT(0)
            }
            WM_DESTROY => LRESULT(0),
            WM_NCDESTROY => unsafe { DefWindowProcW(self.hwnd, msg, wparam, lparam) },
            _ => unsafe { DefWindowProcW(self.hwnd, msg, wparam, lparam) },
        }
    }
}

fn spawn_toast(shared: &Shared, kind: ToastKind, width: f32, height: f32, total_ms: i32) {
    // 已有 Toast：延迟关闭旧窗口（避免在其消息处理栈内销毁自身）
    let old = shared.toast_hwnd.get();
    if old != 0 {
        unsafe {
            let _ = PostMessageW(hwnd_from_isize(old), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    let state = Toast::new(shared.clone(), kind, width, height, total_ms);
    let ex = windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(
        0x0000_0008 | 0x0000_0080 | 0x0800_0000, // WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE
    );
    unsafe {
        let Some(hwnd) = create_window(
            "CodecRouterPlayer.Toast",
            "CodecRouter",
            ex,
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(0x8000_0000), // WS_POPUP
            0,
            0,
            (width * 1.0) as i32,
            (height * 1.0) as i32,
            None,
            state,
        ) else {
            return;
        };
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = windows::Win32::Graphics::Gdi::UpdateWindow(hwnd);
    }
}

/// 路由成功小卡片。
pub fn show_routed(
    shared: &Shared,
    file_name: &str,
    codec: &str,
    codec_display: &str,
    container: &str,
    target: &str,
    message: &str,
) {
    spawn_toast(
        shared,
        ToastKind::Routed {
            file_name: file_name.to_string(),
            codec: codec.to_string(),
            codec_display: codec_display.to_string(),
            container: container.to_string(),
            target: target.to_string(),
            message: message.to_string(),
        },
        384.0,
        98.0,
        3600,
    );
}

/// 错误提示小卡片。
pub fn show_error(shared: &Shared, title: &str, message: &str, file_name: Option<&str>) {
    spawn_toast(
        shared,
        ToastKind::Error {
            title: title.to_string(),
            message: message.to_string(),
            file_name: file_name.map(|s| s.to_string()),
        },
        384.0,
        106.0,
        5200,
    );
}

/// 未配置编码的紧凑选择器卡片。
pub fn show_picker(shared: &Shared, file: &str, probe: ProbeResult, players: Vec<InstalledPlayer>) {
    let list_h = picker_list_h(&players);
    let height = 64.0 + list_h + 12.0 + 30.0 + 16.0;
    spawn_toast(
        shared,
        ToastKind::Picker(PickerState {
            file: file.to_string(),
            probe,
            players,
            selected: 0,
            remember: true,
            scroll: 0.0,
        }),
        PICKER_W,
        height,
        0, // 选择器不自动消失
    );
}

/// 关闭当前 Toast（延迟销毁，安全用于 Toast 自身的消息处理栈内）。
pub fn close(shared: &Shared) {
    let h = shared.toast_hwnd.get();
    if h != 0 {
        unsafe {
            let _ = PostMessageW(hwnd_from_isize(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}
