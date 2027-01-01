//! 可复用控件绘制与系统对话框：运行时图标、按钮、卡片、芯片、文件对话框、原生 EDIT 封装、输入名称对话框。

#![allow(dead_code)]

use crate::gfx::{Align, Renderer, VAlign};
use crate::theme::*;
use crate::win::*;
use codec_core::codec::VIDEO_EXTS;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreateSolidBrush, DeleteObject, SetBkColor, SetTextColor, HBRUSH, HDC, HFONT,
    HGDIOBJ,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
    FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetMessageW, GetWindowLongPtrW, GetWindowRect, IsWindow, SendMessageW, SetForegroundWindow,
    ShowWindow, TranslateMessage, HICON, IMAGE_FLAGS, MSG, SW_SHOW, WM_CLOSE, WM_CTLCOLOREDIT,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE,
    WM_NCDESTROY, WM_PAINT, WM_SETFONT, WM_SIZE,
};

// ---------- 颜色工具 ----------

pub fn colorref(rgb: u32) -> COLORREF {
    let r = (rgb >> 16) & 0xFF;
    let g = (rgb >> 8) & 0xFF;
    let b = rgb & 0xFF;
    COLORREF(r | (g << 8) | (b << 16))
}

thread_local! {
    static EDIT_BRUSHES: RefCell<HashMap<u32, isize>> = RefCell::new(HashMap::new());
}

fn brush_for(rgb: u32) -> HBRUSH {
    EDIT_BRUSHES.with(|m| {
        let mut m = m.borrow_mut();
        let h = *m
            .entry(rgb)
            .or_insert_with(|| unsafe { CreateSolidBrush(colorref(rgb)).0 as isize });
        HBRUSH(h as *mut c_void)
    })
}

/// 处理 WM_CTLCOLOREDIT：深色输入框配色。
pub unsafe fn ctlcolor_edit(wparam: WPARAM, bg: u32, fg: u32) -> LRESULT {
    let hdc = HDC(wparam.0 as *mut c_void);
    SetTextColor(hdc, colorref(fg));
    SetBkColor(hdc, colorref(bg));
    LRESULT(brush_for(bg).0 as isize)
}

// ---------- 运行时图标（品牌标记「Prism Ring」，SDF 抗锯齿渲染） ----------

/// 生成单尺寸 ICO 字节（用于测试与旧接口兼容）。
pub fn make_icon_data(size: u32) -> Vec<u8> {
    codec_core::brand::ico_file(&[size])
}

pub fn make_app_icon(size: u32) -> Option<HICON> {
    // CreateIconFromResourceEx 需要的是 RT_ICON 资源体（BITMAPINFOHEADER 起，不含 ICO 文件头）
    let dib = codec_core::brand::icon_dib(size);
    unsafe {
        CreateIconFromResourceEx(
            &dib,
            BOOL(1),
            0x0003_0000,
            size as i32,
            size as i32,
            IMAGE_FLAGS(0),
        )
        .ok()
    }
}

// ---------- 基础图形 ----------

pub fn draw_card(r: &mut Renderer, rect: Rect, radius: f32) {
    r.fill_round(rect.x, rect.y, rect.w, rect.h, radius, SURFACE);
    r.stroke_round(rect.x, rect.y, rect.w, rect.h, radius, STROKE, 1.0);
}

/// 播放三角（白色/任意色）。
pub fn draw_play(r: &mut Renderer, cx: f32, cy: f32, h: f32, color: u32) {
    let w = h * 0.86;
    let x0 = cx - w * 0.36;
    let pts = [(x0, cy - h * 0.5), (x0, cy + h * 0.5), (x0 + w, cy)];
    r.fill_polygon(&pts, color);
}

/// 圆角播放三角：把三角形向内收缩后叠加三个圆角，视觉更柔和精致。
pub fn draw_play_round(r: &mut Renderer, cx: f32, cy: f32, h: f32, radius: f32, color: u32) {
    let w = h * 0.86;
    let x0 = cx - w * 0.36;
    let a = (x0, cy - h * 0.5);
    let b = (x0, cy + h * 0.5);
    let c = (x0 + w, cy);
    let dist = |p: (f32, f32), q: (f32, f32)| ((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt();
    let la = dist(b, c);
    let lb = dist(c, a);
    let lc = dist(a, b);
    let per = la + lb + lc;
    // 内心与内切圆半径
    let ix = (la * a.0 + lb * b.0 + lc * c.0) / per;
    let iy = (la * a.1 + lb * b.1 + lc * c.1) / per;
    let area = ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)).abs() * 0.5;
    let inr = 2.0 * area / per;
    let rad = radius.min(inr * 0.85).max(0.0);
    if rad <= 0.05 {
        r.fill_polygon(&[a, b, c], color);
        return;
    }
    let k = (inr - rad) / inr;
    let erode = |v: (f32, f32)| (ix + (v.0 - ix) * k, iy + (v.1 - iy) * k);
    let (a2, b2, c2) = (erode(a), erode(b), erode(c));
    r.fill_polygon(&[a2, b2, c2], color);
    for v in [a2, b2, c2] {
        r.fill_ellipse(v.0, v.1, rad, rad, color);
    }
}

/// 渐变圆角方块图标 + 编码短标签（如 H.265）。
pub fn draw_codec_badge(r: &mut Renderer, rect: Rect, codec: &str, radius: f32) {
    r.fill_round_grad(rect.x, rect.y, rect.w, rect.h, radius, INDIGO, AQUA, false);
    let label = codec_badge(codec);
    let size = (rect.h * 0.27).clamp(8.0, 15.0);
    r.text(
        rect,
        label,
        size,
        W_BOLD,
        ON_ACCENT,
        Align::Center,
        VAlign::Middle,
        false,
        false,
    );
}

/// 品牌标记「Prism Ring」：渐变圆角方块 + 白色圆环与圆角播放三角（与 exe 图标一致）。
pub fn draw_brand_mark(r: &mut Renderer, rect: Rect, radius: f32) {
    r.fill_round_grad(rect.x, rect.y, rect.w, rect.h, radius, INDIGO, AQUA, false);
    // 顶部柔光，让方块有一点体积感
    r.fill_round_grad(
        rect.x,
        rect.y,
        rect.w,
        rect.h * 0.55,
        radius,
        argb(26, 0xFFFFFF),
        argb(0, 0xFFFFFF),
        false,
    );
    let cx = rect.cx();
    let cy = rect.cy();
    let ring_r = rect.w * 0.305;
    let ring_w = (rect.w * 0.094).max(1.2);
    r.stroke_ellipse(cx, cy, ring_r, ring_r, 0xFFF4FBFF, ring_w);
    draw_play_round(
        r,
        cx + rect.w * 0.010,
        cy,
        rect.h * 0.264,
        rect.w * 0.018,
        0xFFFFFFFF,
    );
}

/// 渐变描边的卡片（用于 Hero 区）。
pub fn draw_hero_card(r: &mut Renderer, rect: Rect) {
    r.fill_round(rect.x, rect.y, rect.w, rect.h, 18.0, SURFACE);
    r.stroke_round_grad(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        18.0,
        argb(150, INDIGO),
        argb(110, AQUA),
        1.0,
    );
    // 左上角渐变装饰条
    r.fill_round_grad(
        rect.x + 24.0,
        rect.y + 22.0,
        34.0,
        3.0,
        1.5,
        INDIGO,
        AQUA,
        true,
    );
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BtnState {
    Normal,
    Hover,
    Pressed,
    Disabled,
}

pub fn btn_state(hover: bool, pressed: bool, enabled: bool) -> BtnState {
    if !enabled {
        BtnState::Disabled
    } else if pressed {
        BtnState::Pressed
    } else if hover {
        BtnState::Hover
    } else {
        BtnState::Normal
    }
}

/// 主按钮：森林绿渐变底 + 白色文字；悬停/按下叠一层极淡的深色蒙版，禁用态改为浅灰底。
pub fn accent_button(r: &mut Renderer, rect: Rect, label: &str, font: f32, state: BtnState) {
    if state == BtnState::Disabled {
        r.fill_round(rect.x, rect.y, rect.w, rect.h, RADIUS_BTN, SURFACE2);
        r.stroke_round(rect.x, rect.y, rect.w, rect.h, RADIUS_BTN, STROKE, 1.0);
        r.text(
            rect,
            label,
            font,
            W_SEMIBOLD,
            FAINT,
            Align::Center,
            VAlign::Middle,
            false,
            false,
        );
        return;
    }
    r.fill_round_grad(
        rect.x, rect.y, rect.w, rect.h, RADIUS_BTN, INDIGO, AQUA, true,
    );
    match state {
        BtnState::Hover => r.fill_round(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            RADIUS_BTN,
            argb(22, 0x000000),
        ),
        BtnState::Pressed => r.fill_round(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            RADIUS_BTN,
            argb(46, 0x000000),
        ),
        _ => {}
    }
    r.text(
        rect,
        label,
        font,
        W_SEMIBOLD,
        ON_ACCENT,
        Align::Center,
        VAlign::Middle,
        false,
        false,
    );
}

/// 次按钮：描边幽灵按钮。
pub fn flat_button(r: &mut Renderer, rect: Rect, label: &str, font: f32, state: BtnState) {
    let (bg, border, fg) = match state {
        BtnState::Disabled => (0u32, STROKE, FAINT),
        BtnState::Normal => (0u32, STROKE2, TEXT),
        BtnState::Hover => (SURFACE2, DIM, TEXT),
        BtnState::Pressed => (SURFACE, STROKE2, TEXT),
    };
    if bg != 0 {
        r.fill_round(rect.x, rect.y, rect.w, rect.h, RADIUS_BTN, bg);
    }
    r.stroke_round(rect.x, rect.y, rect.w, rect.h, RADIUS_BTN, border, 1.0);
    r.text(
        rect,
        label,
        font,
        W_REGULAR,
        fg,
        Align::Center,
        VAlign::Middle,
        false,
        false,
    );
}

/// 小号胶囊标签（背景 SURFACE2 + 描边），返回占用宽度。
pub fn draw_chip(r: &mut Renderer, x: f32, y: f32, text: &str, font: f32, fg: u32) -> f32 {
    let tw = r.measure(text, font, W_REGULAR);
    let w = tw + 20.0;
    let h = 24.0;
    r.fill_round(x, y, w, h, 8.0, SURFACE2);
    r.stroke_round(x, y, w, h, 8.0, STROKE, 1.0);
    r.text(
        Rect::new(x, y, w, h),
        text,
        font,
        W_REGULAR,
        fg,
        Align::Center,
        VAlign::Middle,
        false,
        false,
    );
    w
}

/// 勾选框。
pub fn draw_checkbox(r: &mut Renderer, rect: Rect, checked: bool, hover: bool) {
    if checked {
        r.fill_round_grad(rect.x, rect.y, rect.w, rect.h, 4.5, INDIGO, AQUA, true);
        let (cx, cy) = (rect.cx(), rect.cy());
        let s = rect.w * 0.24;
        r.line(
            cx - s,
            cy + s * 0.1,
            cx - s * 0.15,
            cy + s * 0.9,
            ON_ACCENT,
            1.8,
        );
        r.line(
            cx - s * 0.15,
            cy + s * 0.9,
            cx + s,
            cy - s * 0.7,
            ON_ACCENT,
            1.8,
        );
    } else {
        r.fill_round(rect.x, rect.y, rect.w, rect.h, 4.5, INPUT_BG);
        r.stroke_round(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            4.5,
            if hover { DIM } else { STROKE2 },
            1.0,
        );
    }
}

/// 下拉箭头（向下）。
pub fn draw_chevron_down(r: &mut Renderer, cx: f32, cy: f32, size: f32, color: u32, width: f32) {
    let s = size / 2.0;
    r.line(cx - s, cy - s * 0.45, cx, cy + s * 0.45, color, width);
    r.line(cx, cy + s * 0.45, cx + s, cy - s * 0.45, color, width);
}

/// 右箭头（管线连接用）。
pub fn draw_arrow_right(r: &mut Renderer, x1: f32, y: f32, x2: f32, color: u32) {
    r.line(x1, y, x2 - 4.0, y, color, 1.6);
    r.line(x2 - 4.0, y, x2 - 9.0, y - 4.5, color, 1.6);
    r.line(x2 - 4.0, y, x2 - 9.0, y + 4.5, color, 1.6);
}

/// 齿轮图标（设置）。
pub fn draw_gear(r: &mut Renderer, cx: f32, cy: f32, radius: f32, color: u32) {
    r.stroke_ellipse(cx, cy, radius * 0.55, radius * 0.55, color, 1.6);
    r.fill_ellipse(cx, cy, radius * 0.18, radius * 0.18, color);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::PI / 4.0;
        let (sa, ca) = a.sin_cos();
        r.line(
            cx + ca * radius * 0.62,
            cy + sa * radius * 0.62,
            cx + ca * radius * 0.95,
            cy + sa * radius * 0.95,
            color,
            1.8,
        );
    }
}

/// 首页/打开图标（播放圆环，与品牌标记同构）。
pub fn draw_home_icon(r: &mut Renderer, cx: f32, cy: f32, radius: f32, color: u32) {
    r.stroke_ellipse(cx, cy, radius * 0.80, radius * 0.80, color, 1.6);
    draw_play_round(
        r,
        cx + radius * 0.04,
        cy,
        radius * 0.60,
        radius * 0.09,
        color,
    );
}

/// 设置图标：三条滑杆（比齿轮更干净，小尺寸更清晰）。
pub fn draw_sliders(r: &mut Renderer, cx: f32, cy: f32, size: f32, color: u32) {
    let half = size * 0.5;
    let x0 = cx - half;
    let x1 = cx + half;
    let rows = [(-0.34f32, 0.68f32), (0.0f32, 0.34f32), (0.34f32, 0.72f32)];
    for (dy, k) in rows {
        let y = cy + dy * size;
        r.line(x0, y, x1, y, argb(150, color), 1.6);
        r.fill_ellipse(x0 + size * k, y, size * 0.17, size * 0.17, color);
    }
}

/// 文件夹图标。
pub fn draw_folder_icon(r: &mut Renderer, cx: f32, cy: f32, size: f32, color: u32) {
    let w = size;
    let h = size * 0.78;
    let x = cx - w / 2.0;
    let y = cy - h / 2.0 + size * 0.08;
    r.fill_round(x, y, w * 0.42, h * 0.26, 1.5, color);
    r.fill_round(x, y + h * 0.16, w, h * 0.84, 2.0, color);
}

/// 电源图标（退出）。
pub fn draw_power_icon(r: &mut Renderer, cx: f32, cy: f32, radius: f32, color: u32) {
    r.stroke_ellipse(cx, cy, radius * 0.72, radius * 0.72, color, 1.6);
    r.fill_rect(
        cx - radius * 0.11,
        cy - radius * 0.95,
        radius * 0.22,
        radius * 0.95,
        BG_RAIL,
    );
    r.line(cx, cy - radius * 0.95, cx, cy - radius * 0.25, color, 1.8);
}

// ---------- 原生 EDIT ----------

/// 创建深色原生 EDIT 子控件（单行）。字体像素高度按 DPI 缩放。
pub fn create_edit(parent: HWND, id: usize, text: &str, dpi: f32, font_size: f32) -> HWND {
    unsafe {
        let hmodule = GetModuleHandleW(None).unwrap_or_default();
        let hinst = HINSTANCE(hmodule.0);
        let cls = wide("EDIT");
        let txt = wide(text);
        let hwnd = CreateWindowExW(
            Default::default(),
            PCWSTR(cls.as_ptr()),
            PCWSTR(txt.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                0x4000_0000 | 0x0000_0080 | 0x0100_0000 | 0x0001_0000,
            ), // WS_CHILD | ES_AUTOHSCROLL | WS_VISIBLE | WS_TABSTOP
            0,
            0,
            10,
            10,
            parent,
            windows::Win32::UI::WindowsAndMessaging::HMENU(id as *mut c_void),
            hinst,
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return hwnd;
        }
        let family = wide(FONT_FAMILY);
        let px = -(font_size * dpi / 96.0).round() as i32;
        let hfont = CreateFontW(
            px,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            PCWSTR(family.as_ptr()),
        );
        SendMessageW(hwnd, WM_SETFONT, WPARAM(hfont.0 as usize), LPARAM(1));
        let pad = (8.0 * dpi / 96.0).round() as isize;
        SendMessageW(
            hwnd,
            0x00D3,    // EM_SETMARGINS
            WPARAM(3), // EC_LEFTMARGIN | EC_RIGHTMARGIN
            LPARAM((pad << 16) | pad),
        );
        hwnd
    }
}

pub fn destroy_font(font: HFONT) {
    if !font.0.is_null() {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
    }
}

// ---------- 文件对话框（IFileOpenDialog） ----------

fn pick_file(owner: HWND, title: &str, filters: &[(&str, &str)]) -> Option<String> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let wt = windows::core::HSTRING::from(title);
        let _ = dialog.SetTitle(PCWSTR(wt.as_ptr()));
        let bufs: Vec<(Vec<u16>, Vec<u16>)> =
            filters.iter().map(|(n, s)| (wide(n), wide(s))).collect();
        let specs: Vec<COMDLG_FILTERSPEC> = bufs
            .iter()
            .map(|(n, s)| COMDLG_FILTERSPEC {
                pszName: PCWSTR(n.as_ptr()),
                pszSpec: PCWSTR(s.as_ptr()),
            })
            .collect();
        let _ = dialog.SetFileTypes(&specs);
        let opts = windows::Win32::UI::Shell::FILEOPENDIALOGOPTIONS(
            FOS_FILEMUSTEXIST.0 | FOS_FORCEFILESYSTEM.0 | FOS_PATHMUSTEXIST.0,
        );
        let _ = dialog.SetOptions(opts);
        if dialog.Show(owner).is_err() {
            return None;
        }
        let item: IShellItem = dialog.GetResult().ok()?;
        let name: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const c_void));
        s
    }
}

/// 选择视频文件对话框。
pub fn pick_video_file(owner: HWND) -> Option<String> {
    let patterns: Vec<String> = VIDEO_EXTS.iter().map(|e| format!("*{}", e)).collect();
    let video_filter = patterns.join(";");
    pick_file(
        owner,
        "选择视频文件",
        &[("视频文件", video_filter.as_str()), ("所有文件", "*.*")],
    )
}

/// 选择播放器程序对话框。
pub fn pick_exe_file(owner: HWND, title: &str) -> Option<String> {
    pick_file(
        owner,
        title,
        &[("程序 (*.exe)", "*.exe"), ("所有文件", "*.*")],
    )
}

// ---------- 名称输入对话框 ----------

struct PromptDialog {
    hwnd: HWND,
    shared: crate::app::Shared,
    dpi: f32,
    renderer: Option<Renderer>,
    title: String,
    label: String,
    edit: HWND,
    result: Option<String>,
    done: bool,
    hover: Option<u8>,
    pressed: Option<u8>,
    mouse: (f32, f32),
    hit: Vec<(u8, Rect)>,
}

const PROMPT_W: f32 = 400.0;
const PROMPT_H: f32 = 186.0;

impl PromptDialog {
    fn layout(&mut self, w: f32, h: f32) {
        self.hit.clear();
        let ok = Rect::new(w - 20.0 - 84.0, h - 20.0 - 34.0, 84.0, 34.0);
        let cancel = Rect::new(ok.x - 10.0 - 84.0, ok.y, 84.0, 34.0);
        self.hit.push((1, ok));
        self.hit.push((0, cancel));
        if !self.edit.0.is_null() {
            let s = self.dpi / 96.0;
            let x = (20.0 * s).round() as i32;
            let y = (68.0 * s).round() as i32;
            let ew = ((w - 40.0) * s).round() as i32;
            let eh = (34.0 * s).round() as i32;
            let _ = unsafe {
                windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                    self.edit,
                    None::<&HWND>,
                    x,
                    y,
                    ew,
                    eh,
                    windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                        | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                )
            };
        }
    }

    fn draw(&mut self) {
        let (w, h) = unsafe { client_size(self.hwnd) };
        if self.renderer.is_none() {
            self.renderer = Renderer::new(&self.shared.factories(), self.hwnd, self.dpi);
        }
        self.layout(w, h);
        let Some(r) = self.renderer.as_mut() else {
            return;
        };
        r.begin();
        r.clear(SURFACE);
        // 边框
        r.stroke_round(0.5, 0.5, w - 1.0, h - 1.0, 12.0, STROKE2, 1.0);
        // 标题
        r.text(
            Rect::new(20.0, 12.0, w - 40.0, 24.0),
            &self.title,
            13.0,
            W_SEMIBOLD,
            TEXT,
            Align::Left,
            VAlign::Middle,
            false,
            true,
        );
        // 标签
        r.text(
            Rect::new(20.0, 42.0, w - 40.0, 20.0),
            &self.label,
            12.0,
            W_REGULAR,
            DIM,
            Align::Left,
            VAlign::Middle,
            false,
            true,
        );
        // 输入框外框（EDIT 子窗口覆盖内部）
        let s = self.dpi / 96.0;
        let er = Rect::new(20.0, 68.0, w - 40.0, 34.0);
        let focused =
            unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() } == self.edit;
        r.fill_round(er.x, er.y, er.w, er.h, 8.0, INPUT_BG);
        r.stroke_round(
            er.x,
            er.y,
            er.w,
            er.h,
            8.0,
            if focused { ACCENT } else { STROKE2 },
            1.0,
        );
        let _ = s;
        // 按钮
        for (id, rect) in &self.hit.clone() {
            let hover = self.hover == Some(*id);
            let pressed = self.pressed == Some(*id);
            let st = btn_state(hover, pressed, true);
            if *id == 1 {
                accent_button(r, *rect, "确定", 12.5, st);
            } else {
                flat_button(r, *rect, "取消", 12.5, st);
            }
        }
        if !r.end() {
            self.renderer = None;
        }
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<u8> {
        self.hit
            .iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|(id, _)| *id)
    }

    fn accept(&mut self) {
        let text = unsafe { window_text(self.edit) };
        let trimmed = text.trim().to_string();
        self.result = Some(if trimmed.is_empty() {
            String::new()
        } else {
            trimmed
        });
        self.done = true;
    }

    fn cancel(&mut self) {
        self.result = None;
        self.done = true;
    }
}

impl WindowHandler for PromptDialog {
    fn set_hwnd(&mut self, hwnd: HWND) {
        self.hwnd = hwnd;
    }
    fn hwnd(&self) -> HWND {
        self.hwnd
    }
    fn handle(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        unsafe {
            match msg {
                WM_NCCREATE => LRESULT(1),
                windows::Win32::UI::WindowsAndMessaging::WM_CREATE => {
                    self.dpi = dpi_of(self.hwnd);
                    let edit = create_edit(self.hwnd, 1, "", self.dpi, 12.0);
                    self.edit = edit;
                    let (w, h) = client_size(self.hwnd);
                    self.layout(w, h);
                    LRESULT(0)
                }
                WM_PAINT => {
                    let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
                    let _ = windows::Win32::Graphics::Gdi::BeginPaint(self.hwnd, &mut ps);
                    self.draw();
                    let _ = windows::Win32::Graphics::Gdi::EndPaint(self.hwnd, &ps);
                    LRESULT(0)
                }
                WM_ERASEBKGND => LRESULT(1),
                WM_SIZE => {
                    if let Some(r) = self.renderer.as_mut() {
                        let (w, h) = client_size(self.hwnd);
                        r.resize(w as u32, h as u32);
                    }
                    let (w, h) = client_size(self.hwnd);
                    self.layout(w, h);
                    LRESULT(0)
                }
                WM_MOUSEMOVE => {
                    let x = (lparam.0 & 0xFFFF) as i16 as f32;
                    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                    self.mouse = (x, y);
                    let h = self.hit_at(x, y);
                    if h != self.hover {
                        self.hover = h;
                        let _ =
                            windows::Win32::Graphics::Gdi::InvalidateRect(self.hwnd, None, false);
                    }
                    track_mouse_leave(self.hwnd);
                    LRESULT(0)
                }
                WM_MOUSELEAVE => {
                    self.hover = None;
                    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(self.hwnd, None, false);
                    LRESULT(0)
                }
                WM_LBUTTONDOWN => {
                    let x = (lparam.0 & 0xFFFF) as i16 as f32;
                    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                    let s = self.dpi / 96.0;
                    if y < 38.0 * s {
                        begin_caption_drag(self.hwnd);
                    } else {
                        self.pressed = self.hit_at(x, y);
                        let _ =
                            windows::Win32::Graphics::Gdi::InvalidateRect(self.hwnd, None, false);
                    }
                    LRESULT(0)
                }
                WM_LBUTTONUP => {
                    let x = (lparam.0 & 0xFFFF) as i16 as f32;
                    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                    if let Some(p) = self.pressed.take() {
                        if self.hit_at(x, y) == Some(p) {
                            if p == 1 {
                                self.accept();
                            } else {
                                self.cancel();
                            }
                        }
                        let _ =
                            windows::Win32::Graphics::Gdi::InvalidateRect(self.hwnd, None, false);
                    }
                    LRESULT(0)
                }
                WM_CTLCOLOREDIT => ctlcolor_edit(wparam, INPUT_BG, TEXT),
                WM_CLOSE => {
                    self.cancel();
                    LRESULT(0)
                }
                _ => DefWindowProcW(self.hwnd, msg, wparam, lparam),
            }
        }
    }
}

/// 弹出模态的名称输入框（用于「添加播放器」）。
pub fn prompt_text(
    shared: &crate::app::Shared,
    owner: HWND,
    title: &str,
    label: &str,
    default_text: &str,
) -> Option<String> {
    let dpi = if hwnd_is_valid(owner) {
        dpi_of(owner)
    } else {
        96.0
    };
    let s = dpi / 96.0;
    let w = (PROMPT_W * s).round() as i32;
    let h = (PROMPT_H * s).round() as i32;
    let state = PromptDialog {
        hwnd: HWND::default(),
        shared: shared.clone(),
        dpi,
        renderer: None,
        title: title.to_string(),
        label: label.to_string(),
        edit: HWND::default(),
        result: None,
        done: false,
        hover: None,
        pressed: None,
        mouse: (0.0, 0.0),
        hit: Vec::new(),
    };
    unsafe {
        let hwnd = create_window(
            "CodecRouterPlayer.Prompt",
            title,
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0x0000_0008), // WS_EX_TOOLWINDOW
            frameless_style(),
            0,
            0,
            w,
            h,
            None,
            state,
        );
        let Some(hwnd) = hwnd else {
            return None;
        };
        // 居中到 owner
        if hwnd_is_valid(owner) {
            let mut rc = RECT::default();
            let _ = GetWindowRect(owner, &mut rc);
            let x = rc.left + ((rc.right - rc.left) - w) / 2;
            let y = rc.top + ((rc.bottom - rc.top) - h) / 2;
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                hwnd,
                None::<&HWND>,
                x,
                y,
                0,
                0,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOSIZE
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
            );
        } else {
            center_on_screen(hwnd, w, h);
        }
        let ptr = GetWindowLongPtrW(hwnd, windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA)
            as *mut PromptDialog;
        if ptr.is_null() {
            return None;
        }
        let st = &mut *ptr;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = windows::Win32::Graphics::Gdi::UpdateWindow(hwnd);
        if !st.edit.0.is_null() {
            set_window_text(st.edit, default_text);
            SendMessageW(st.edit, 0x00B1, WPARAM(0), LPARAM(-1)); // EM_SETSEL 全选
            let _ = SetFocus(st.edit);
        }
        if hwnd_is_valid(owner) {
            let _ = EnableWindow(owner, false);
        }
        let mut msg = MSG::default();
        while !st.done && GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_KEYDOWN && msg.hwnd == st.edit {
                if msg.wParam.0 == VK_RETURN.0 as usize {
                    st.accept();
                    continue;
                }
                if msg.wParam.0 == VK_ESCAPE.0 as usize {
                    st.cancel();
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let result = st.result.clone();
        if hwnd_is_valid(owner) {
            let _ = EnableWindow(owner, true);
            let _ = SetForegroundWindow(owner);
        }
        if IsWindow(hwnd).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
        result
    }
}

// ---------- 下拉弹出列表 ----------

const POPUP_SELECT_MSG: u32 = WM_APP + 10;
const POPUP_ITEM_H: f32 = 32.0;
const POPUP_MAX_H: f32 = 328.0;

pub struct PopupList {
    hwnd: HWND,
    shared: crate::app::Shared,
    dpi: f32,
    renderer: Option<Renderer>,
    items: Vec<String>,
    selected: usize,
    hover: usize,
    owner: HWND,
    ctrl_id: usize,
    width: f32,
    height: f32,
    scroll: f32,
    x: i32,
    y: i32,
}

fn estimate_width(items: &[String], min_w: f32) -> f32 {
    let mut w = min_w;
    for it in items {
        let mut px = 0.0f32;
        for ch in it.chars() {
            px += if ch.is_ascii() { 7.2 } else { 12.5 };
        }
        w = w.max(px + 36.0);
    }
    w.max(120.0)
}

impl PopupList {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        shared: crate::app::Shared,
        owner: HWND,
        dpi: f32,
        items: Vec<String>,
        selected: usize,
        ctrl_id: usize,
        x: i32,
        y: i32,
        min_w_px: i32,
    ) -> Self {
        let s = dpi / 96.0;
        let min_w_dip = (min_w_px as f32 / s).max(80.0);
        let width = estimate_width(&items, min_w_dip);
        let height = ((items.len() as f32) * POPUP_ITEM_H + 8.0).min(POPUP_MAX_H);
        Self {
            hwnd: HWND::default(),
            shared,
            dpi,
            renderer: None,
            items,
            selected,
            hover: selected,
            owner,
            ctrl_id,
            width,
            height,
            scroll: 0.0,
            x,
            y,
        }
    }

    pub fn show(mut self) {
        let s = self.dpi / 96.0;
        let w_px = (self.width * s).round() as i32;
        let h_px = (self.height * s).round() as i32;
        // 超出屏幕底部时向上展开
        let mut y = self.y;
        unsafe {
            let rc = work_area(self.owner);
            if y + h_px > rc.bottom - 4 {
                y = (self.y - h_px - (34.0 * s) as i32 - 8).max(rc.top + 4);
            }
        }
        self.y = y;
        let ex = windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(
            0x0000_0008 | 0x0000_0080 | 0x0000_0001, // WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_WINDOWEDGE
        );
        unsafe {
            let Some(hwnd) = create_window(
                "CodecRouterPlayer.Popup",
                "",
                ex,
                windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(0x8000_0000), // WS_POPUP
                self.x,
                self.y,
                w_px,
                h_px,
                None,
                self,
            ) else {
                return;
            };
            // 圆角：Win11 用系统圆角（抗锯齿更好），Win10 退回窗口区域
            if !apply_window_chrome(hwnd, true) {
                set_round_region(hwnd, w_px, h_px, 12);
            }
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = windows::Win32::Graphics::Gdi::UpdateWindow(hwnd);
        }
    }

    fn item_at(&self, y: f32) -> Option<usize> {
        let idx = ((y - 4.0 + self.scroll) / POPUP_ITEM_H).floor();
        if idx < 0.0 {
            return None;
        }
        let i = idx as usize;
        if i < self.items.len() {
            Some(i)
        } else {
            None
        }
    }

    fn max_scroll(&self) -> f32 {
        ((self.items.len() as f32) * POPUP_ITEM_H + 8.0 - self.height).max(0.0)
    }

    fn draw(&mut self) {
        let (pw, ph) = unsafe { client_size(self.hwnd) };
        let w = pw / (self.dpi / 96.0);
        let h = ph / (self.dpi / 96.0);
        let max_scroll = self.max_scroll();
        if self.renderer.is_none() {
            self.renderer = Renderer::new(&self.shared.factories(), self.hwnd, self.dpi);
        }
        let Some(r) = self.renderer.as_mut() else {
            return;
        };
        r.begin();
        r.clear(SURFACE);
        r.stroke_round(0.5, 0.5, w - 1.0, h - 1.0, 10.0, STROKE2, 1.0);
        r.push_clip(0.0, 2.0, w, h - 4.0);
        for (i, item) in self.items.iter().enumerate() {
            let y = 4.0 + i as f32 * POPUP_ITEM_H - self.scroll;
            if y + POPUP_ITEM_H < 0.0 || y > h {
                continue;
            }
            let rect = Rect::new(4.0, y, w - 8.0, POPUP_ITEM_H);
            let active = self.hover == i || self.selected == i;
            if active {
                r.fill_round(rect.x, rect.y, rect.w, rect.h, 7.0, SURFACE2);
            }
            r.text_line(
                Rect::new(rect.x + 10.0, rect.y, rect.w - 16.0, rect.h),
                item,
                12.0,
                if self.selected == i {
                    W_SEMIBOLD
                } else {
                    W_REGULAR
                },
                if self.selected == i { ACCENT } else { TEXT },
                Align::Left,
            );
        }
        r.pop_clip();
        if max_scroll > 0.0 {
            let track_x = w - 7.0;
            let track_y = 6.0;
            let track_h = h - 12.0;
            let content_h = self.items.len() as f32 * POPUP_ITEM_H + 8.0;
            let thumb_h = (track_h * h / content_h).max(20.0);
            let t = self.scroll / max_scroll;
            r.fill_round(
                track_x,
                track_y + (track_h - thumb_h) * t,
                4.0,
                thumb_h,
                2.0,
                argb(130, STROKE2),
            );
        }
        if !r.end() {
            self.renderer = None;
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(self.hwnd, None, false);
            }
        }
    }
}

impl WindowHandler for PopupList {
    fn set_hwnd(&mut self, hwnd: HWND) {
        self.hwnd = hwnd;
    }
    fn hwnd(&self) -> HWND {
        self.hwnd
    }
    fn on_destroy(&mut self) {
        self.renderer = None;
        unsafe {
            let _ = SetForegroundWindow(self.owner);
        }
    }
    fn handle(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let scale = self.dpi / 96.0;
        match msg {
            WM_NCCREATE => LRESULT(1),
            WM_PAINT => {
                unsafe {
                    let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
                    let _ = windows::Win32::Graphics::Gdi::BeginPaint(self.hwnd, &mut ps);
                    self.draw();
                    let _ = windows::Win32::Graphics::Gdi::EndPaint(self.hwnd, &ps);
                }
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            windows::Win32::UI::WindowsAndMessaging::WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) == 0 {
                    let h = self.hwnd;
                    unsafe {
                        let _ = DestroyWindow(h);
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                if let Some(i) = self.item_at(y) {
                    if self.hover != i {
                        self.hover = i;
                        unsafe {
                            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(
                                self.hwnd, None, false,
                            );
                        }
                    }
                }
                unsafe {
                    track_mouse_leave(self.hwnd);
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                if let Some(i) = self.item_at(y) {
                    unsafe {
                        let _ = SendMessageW(
                            self.owner,
                            POPUP_SELECT_MSG,
                            WPARAM(self.ctrl_id),
                            LPARAM(i as isize),
                        );
                    }
                    let h = self.hwnd;
                    unsafe {
                        let _ = DestroyWindow(h);
                    }
                }
                LRESULT(0)
            }
            windows::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                self.scroll = (self.scroll - delta as f32 / 120.0 * POPUP_ITEM_H)
                    .clamp(0.0, self.max_scroll());
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(self.hwnd, None, false);
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let vk = wparam.0 as u16;
                match vk {
                    0x1B => {
                        let h = self.hwnd;
                        unsafe {
                            let _ = DestroyWindow(h);
                        }
                    }
                    0x26 => {
                        if self.hover > 0 {
                            self.hover -= 1;
                            self.ensure_visible();
                            unsafe {
                                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(
                                    self.hwnd, None, false,
                                );
                            }
                        }
                    }
                    0x28 => {
                        if self.hover + 1 < self.items.len() {
                            self.hover += 1;
                            self.ensure_visible();
                            unsafe {
                                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(
                                    self.hwnd, None, false,
                                );
                            }
                        }
                    }
                    0x0D => {
                        let i = self.hover;
                        if i < self.items.len() {
                            unsafe {
                                let _ = SendMessageW(
                                    self.owner,
                                    POPUP_SELECT_MSG,
                                    WPARAM(self.ctrl_id),
                                    LPARAM(i as isize),
                                );
                            }
                            let h = self.hwnd;
                            unsafe {
                                let _ = DestroyWindow(h);
                            }
                        }
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_NCDESTROY => unsafe { DefWindowProcW(self.hwnd, msg, wparam, lparam) },
            _ => unsafe { DefWindowProcW(self.hwnd, msg, wparam, lparam) },
        }
    }
}

impl PopupList {
    fn ensure_visible(&mut self) {
        let y = 4.0 + self.hover as f32 * POPUP_ITEM_H;
        if y < self.scroll + 4.0 {
            self.scroll = (y - 4.0).max(0.0);
        } else if y + POPUP_ITEM_H > self.scroll + self.height - 4.0 {
            self.scroll = (y + POPUP_ITEM_H - self.height + 4.0).min(self.max_scroll());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_generation() {
        for size in [16u32, 32, 48] {
            let data = make_icon_data(size);
            assert!(data.len() > 22 + 40);
            let icon = make_app_icon(size);
            assert!(
                icon.is_some(),
                "CreateIconFromResourceEx failed for {}",
                size
            );
            let icon = icon.unwrap();
            assert!(!icon.0.is_null());
            unsafe {
                let _ = DeleteObject(HGDIOBJ(icon.0));
            }
        }
    }

    #[test]
    fn color_helpers() {
        assert_eq!(colorref(0x112233).0, 0x332211);
    }
}
