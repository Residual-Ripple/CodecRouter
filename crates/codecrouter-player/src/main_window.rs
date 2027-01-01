//! 主窗口：左侧图标栏 + 标题/操作区 + Hero 投放/结果区（容器 → 编码 → 播放器 管线）+ 最近打开双列卡片。

use crate::app::{open_file_dialog_and_route, route_file, show_settings, Shared};
use crate::gfx::{Align, Renderer, VAlign};
use crate::theme::*;
use crate::widgets::*;
use crate::win::*;
use codec_core::probe::ProbeResult;
use codec_core::settings::{CodecRule, PlayerTarget};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, InvalidateRect, UpdateWindow, PAINTSTRUCT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::{DragAcceptFiles, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, IsZoomed, ShowWindow, SW_SHOWNORMAL, WM_CLOSE, WM_CREATE, WM_DESTROY,
    WM_DPICHANGED, WM_DROPFILES, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST,
    WM_PAINT, WM_SETCURSOR, WM_SHOWWINDOW, WM_SIZE,
};

const RAIL_W: f32 = 68.0;

#[derive(Clone, PartialEq, Eq, Debug)]
enum Hit {
    Min,
    Max,
    Close,
    RailHome,
    RailSettings,
    OpenVideo,
    Settings,
    Replay,
    Detail,
    Recent(usize),
}

struct CurrentRoute {
    path: String,
    probe: ProbeResult,
    rule: CodecRule,
}

struct Layout {
    w: f32,
    h: f32,
    hero: Rect,
    recent_card: Rect,
    recent_items: Vec<Rect>,
    btn_open: Rect,
    btn_settings: Rect,
    btn_replay: Rect,
    btn_detail: Rect,
    cap_min: Rect,
    cap_max: Rect,
    cap_close: Rect,
    rail_home: Rect,
    rail_settings: Rect,
    status_pill: Rect,
}

pub struct MainWindow {
    pub hwnd: HWND,
    shared: Shared,
    renderer: Option<Renderer>,
    dpi: f32,
    current: Option<CurrentRoute>,
    recent: Vec<(String, String)>,
    status: String,
    status_err: bool,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    hit: Vec<(Hit, Rect)>,
    drag_over: bool,
    /// 系统是否应用了圆角（Win11）；用于决定自绘窗口边框的形状
    rounded: bool,
}

fn compute_layout(w: f32, h: f32, recent_count: usize) -> Layout {
    let x0 = RAIL_W + 28.0;
    let cw = (w - x0 - 28.0).max(200.0);
    let cap_close = Rect::new(w - 8.0 - 38.0, 7.0, 38.0, 30.0);
    let cap_max = Rect::new(cap_close.x - 4.0 - 38.0, 7.0, 38.0, 30.0);
    let cap_min = Rect::new(cap_max.x - 4.0 - 38.0, 7.0, 38.0, 30.0);
    let rail_home = Rect::new(14.0, 78.0, 40.0, 40.0);
    let rail_settings = Rect::new(14.0, 126.0, 40.0, 40.0);

    let btn_open = Rect::new(w - 28.0 - 76.0 - 10.0 - 108.0, 66.0, 108.0, 34.0);
    let btn_settings = Rect::new(w - 28.0 - 76.0, 66.0, 76.0, 34.0);
    let status_pill = Rect::new(w - 28.0 - 190.0, 106.0, 190.0, 24.0);

    let hero = Rect::new(x0, 138.0, cw, (h - 138.0 - 16.0 - 236.0 - 14.0).max(180.0));
    let btn_replay = Rect::new(hero.x + 24.0, hero.bottom() - 16.0 - 34.0, 112.0, 34.0);
    let btn_detail = Rect::new(btn_replay.right() + 10.0, btn_replay.y, 92.0, 34.0);

    let recent_y = hero.bottom() + 14.0;
    let recent_h = (h - recent_y - 16.0).max(120.0);
    let recent_card = Rect::new(x0, recent_y + 28.0, cw, (recent_h - 28.0).max(80.0));
    let mut recent_items = Vec::new();
    let cols = 2usize;
    let rows = 4usize;
    let pad = 10.0f32;
    let gap = 6.0f32;
    let col_w = (recent_card.w - pad * 2.0 - gap) / cols as f32;
    let row_h = ((recent_card.h - pad * 2.0 - gap * (rows as f32 - 1.0)) / rows as f32).max(30.0);
    for i in 0..recent_count.min(8) {
        let col = i / rows;
        let row = i % rows;
        recent_items.push(Rect::new(
            recent_card.x + pad + col as f32 * (col_w + gap),
            recent_card.y + pad + row as f32 * (row_h + gap),
            col_w,
            row_h,
        ));
    }
    Layout {
        w,
        h,
        hero,
        recent_card,
        recent_items,
        btn_open,
        btn_settings,
        btn_replay,
        btn_detail,
        cap_min,
        cap_max,
        cap_close,
        rail_home,
        rail_settings,
        status_pill,
    }
}

impl MainWindow {
    fn new(shared: Shared) -> Self {
        let mut s = Self {
            hwnd: HWND::default(),
            shared,
            renderer: None,
            dpi: 96.0,
            current: None,
            recent: Vec::new(),
            status: String::new(),
            status_err: false,
            hover: None,
            pressed: None,
            hit: Vec::new(),
            drag_over: false,
            rounded: false,
        };
        s.reload_recent();
        s
    }

    fn reload_recent(&mut self) {
        let settings = self.shared.settings.borrow();
        self.recent = settings
            .recent_files
            .iter()
            .take(8)
            .map(|p| {
                let name = std::path::Path::new(p)
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.clone());
                (name, p.clone())
            })
            .collect();
    }

    fn layout(&mut self) -> Layout {
        let scale = self.dpi / 96.0;
        let (pw, ph) = unsafe { client_size(self.hwnd) };
        let w = pw / scale;
        let h = ph / scale;
        let l = compute_layout(w, h, self.recent.len());
        self.hit.clear();
        self.hit.push((Hit::Min, l.cap_min));
        self.hit.push((Hit::Max, l.cap_max));
        self.hit.push((Hit::Close, l.cap_close));
        self.hit.push((Hit::RailHome, l.rail_home));
        self.hit.push((Hit::RailSettings, l.rail_settings));
        self.hit.push((Hit::OpenVideo, l.btn_open));
        self.hit.push((Hit::Settings, l.btn_settings));
        if self.current.is_some() {
            self.hit.push((Hit::Replay, l.btn_replay));
            self.hit.push((Hit::Detail, l.btn_detail));
        }
        for (i, r) in l.recent_items.iter().enumerate() {
            self.hit.push((Hit::Recent(i), *r));
        }
        l
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hit
            .iter()
            .rev()
            .find(|(_, r)| r.contains(x, y))
            .map(|(h, _)| h.clone())
    }

    fn draw(&mut self) {
        let l = self.layout();
        let mut renderer = self.renderer.take();
        if renderer.is_none() {
            renderer = Renderer::new(&self.shared.factories(), self.hwnd, self.dpi);
        }
        let Some(mut rr) = renderer else {
            return;
        };
        let r = &mut rr;
        r.begin();
        r.clear(BG);

        // ---------- 左侧图标栏 ----------
        r.fill_rect(0.0, 0.0, RAIL_W, l.h, BG_RAIL);
        r.fill_rect(RAIL_W - 1.0, 0.0, 1.0, l.h, STROKE);
        // Logo
        draw_brand_mark(r, Rect::new(18.0, 12.0, 32.0, 32.0), 10.0);
        // 导航：首页（打开）
        let home_active = true;
        if home_active {
            r.fill_round(
                l.rail_home.x,
                l.rail_home.y,
                l.rail_home.w,
                l.rail_home.h,
                12.0,
                SURFACE2,
            );
            r.fill_round_grad(
                2.0,
                l.rail_home.y + 12.0,
                3.0,
                16.0,
                1.5,
                INDIGO,
                AQUA,
                false,
            );
        } else if self.hover == Some(Hit::RailHome) {
            r.fill_round(
                l.rail_home.x,
                l.rail_home.y,
                l.rail_home.w,
                l.rail_home.h,
                12.0,
                SURFACE,
            );
        }
        draw_home_icon(
            r,
            l.rail_home.cx(),
            l.rail_home.cy(),
            11.0,
            if home_active { TEXT } else { DIM },
        );
        // 导航：设置
        let hover_set = self.hover == Some(Hit::RailSettings);
        if hover_set {
            r.fill_round(
                l.rail_settings.x,
                l.rail_settings.y,
                l.rail_settings.w,
                l.rail_settings.h,
                12.0,
                SURFACE,
            );
        }
        draw_sliders(
            r,
            l.rail_settings.cx(),
            l.rail_settings.cy(),
            18.0,
            if hover_set { TEXT } else { DIM },
        );

        // ---------- 标题栏 ----------
        r.fill_rect(RAIL_W, 0.0, l.w - RAIL_W, TITLEBAR_H, BG);
        r.fill_rect(RAIL_W, TITLEBAR_H - 1.0, l.w - RAIL_W, 1.0, STROKE);
        r.text_line(
            Rect::new(RAIL_W + 20.0, 0.0, 110.0, TITLEBAR_H),
            "CodecRouter",
            12.5,
            W_SEMIBOLD,
            TEXT,
            Align::Left,
        );
        r.fill_rect(RAIL_W + 132.0, 15.0, 1.0, 14.0, STROKE2);
        r.text_line(
            Rect::new(RAIL_W + 144.0, 0.0, 200.0, TITLEBAR_H),
            "编码路由播放器",
            11.5,
            W_REGULAR,
            DIM,
            Align::Left,
        );
        // 标题栏按钮
        for (hit, rect, glyph) in [
            (Hit::Min, l.cap_min, 0u8),
            (Hit::Max, l.cap_max, 1u8),
            (Hit::Close, l.cap_close, 2u8),
        ] {
            let hover = self.hover == Some(hit.clone());
            let bg = if hover {
                if glyph == 2 {
                    CLOSE_HOVER
                } else {
                    SURFACE2
                }
            } else {
                0
            };
            if bg != 0 {
                r.fill_round(rect.x, rect.y, rect.w, rect.h, 8.0, bg);
            }
            // 关闭按钮悬停用警示红，其余用正文色（亮色主题下白字不可见）
            let fg = if hover {
                if glyph == 2 {
                    DANGER
                } else {
                    TEXT
                }
            } else {
                DIM
            };
            let cx = rect.cx();
            let cy = rect.cy();
            match glyph {
                0 => r.fill_rect(cx - 5.0, cy - 0.75, 10.0, 1.5, fg),
                1 => {
                    r.stroke_round(cx - 4.5, cy - 4.5, 9.0, 9.0, 1.5, fg, 1.4);
                }
                _ => {
                    r.line(cx - 4.5, cy - 4.5, cx + 4.5, cy + 4.5, fg, 1.5);
                    r.line(cx - 4.5, cy + 4.5, cx + 4.5, cy - 4.5, fg, 1.5);
                }
            }
        }

        // ---------- 头部 ----------
        let x0 = RAIL_W + 28.0;
        r.text(
            Rect::new(x0, 58.0, l.w - x0 - 28.0, 30.0),
            "把视频交给对的播放器",
            21.0,
            W_SEMIBOLD,
            TEXT,
            Align::Left,
            VAlign::Middle,
            false,
            false,
        );
        r.text_line(
            Rect::new(x0, 92.0, l.w - x0 - 300.0, 18.0),
            "拖入视频或选择文件，自动识别编码并分流到最合适的播放器",
            12.0,
            W_REGULAR,
            DIM,
            Align::Left,
        );
        // 打开视频 / 设置按钮
        let open_hover = self.hover == Some(Hit::OpenVideo);
        let open_pressed = self.pressed == Some(Hit::OpenVideo) && open_hover;
        accent_button(
            r,
            l.btn_open,
            "",
            12.5,
            btn_state(open_hover, open_pressed, true),
        );
        // 主按钮上的文件夹图标 + 文字
        draw_folder_icon(
            r,
            l.btn_open.x + 24.0,
            l.btn_open.cy() - 0.5,
            13.0,
            ON_ACCENT,
        );
        r.text(
            Rect::new(
                l.btn_open.x + 36.0,
                l.btn_open.y,
                l.btn_open.w - 44.0,
                l.btn_open.h,
            ),
            "打开视频",
            12.5,
            W_SEMIBOLD,
            ON_ACCENT,
            Align::Left,
            VAlign::Middle,
            false,
            false,
        );
        let set_hover = self.hover == Some(Hit::Settings);
        let set_pressed = self.pressed == Some(Hit::Settings) && set_hover;
        flat_button(
            r,
            l.btn_settings,
            "设置",
            12.5,
            btn_state(set_hover, set_pressed, true),
        );
        // 状态胶囊
        let (dot_color, pill_text) = if self.status.is_empty() {
            (OK, "常驻后台 · 已就绪".to_string())
        } else if self.status_err {
            (DANGER, self.status.clone())
        } else {
            (OK, self.status.clone())
        };
        let tw = r.measure(&pill_text, 11.5, W_REGULAR);
        let pw = (tw + 40.0).min(l.status_pill.w + 140.0).max(120.0);
        let pill = Rect::new(l.w - 28.0 - pw, l.status_pill.y, pw, l.status_pill.h);
        r.fill_round(pill.x, pill.y, pill.w, pill.h, 12.0, SURFACE);
        r.stroke_round(pill.x, pill.y, pill.w, pill.h, 12.0, STROKE, 1.0);
        r.fill_ellipse(pill.x + 15.0, pill.cy(), 3.5, 3.5, dot_color);
        r.text_line(
            Rect::new(pill.x + 25.0, pill.y, pill.w - 33.0, pill.h),
            &pill_text,
            11.5,
            W_REGULAR,
            if self.status_err {
                argb(230, DANGER)
            } else {
                DIM
            },
            Align::Left,
        );

        // ---------- Hero 卡片 ----------
        let hero = l.hero;
        if self.drag_over {
            r.fill_round(hero.x, hero.y, hero.w, hero.h, 18.0, SURFACE2);
            r.stroke_round_grad(hero.x, hero.y, hero.w, hero.h, 18.0, INDIGO, AQUA, 2.0);
        } else {
            draw_hero_card(r, hero);
        }

        if let Some(cur) = &self.current {
            self.draw_result(r, hero, cur);
        } else {
            self.draw_empty(r, hero);
        }

        // ---------- 最近打开 ----------
        let recent_y = hero.bottom() + 14.0;
        r.text_line(
            Rect::new(x0, recent_y, 120.0, 22.0),
            "最近打开",
            13.5,
            W_SEMIBOLD,
            TEXT,
            Align::Left,
        );
        if !self.recent.is_empty() {
            r.text_line(
                Rect::new(x0 + 72.0, recent_y, 100.0, 22.0),
                &format!("{} 项", self.recent.len()),
                11.0,
                W_REGULAR,
                FAINT,
                Align::Left,
            );
        }
        draw_card(r, l.recent_card, 16.0);
        if self.recent.is_empty() {
            r.text(
                l.recent_card,
                "还没有打开记录 · 双击托盘图标可随时打开主界面",
                11.5,
                W_REGULAR,
                FAINT,
                Align::Center,
                VAlign::Middle,
                false,
                false,
            );
        } else {
            for (i, item) in l.recent_items.iter().enumerate() {
                let (name, path) = &self.recent[i];
                let hovered = self.hover == Some(Hit::Recent(i));
                if hovered {
                    r.fill_round(item.x, item.y, item.w, item.h, 10.0, SURFACE2);
                }
                draw_play(
                    r,
                    item.x + 15.0,
                    item.cy(),
                    9.0,
                    if hovered { AQUA } else { FAINT },
                );
                r.text_line(
                    Rect::new(item.x + 28.0, item.y, item.w - 38.0, item.h),
                    name,
                    12.0,
                    W_REGULAR,
                    if hovered { TEXT } else { argb(220, TEXT) },
                    Align::Left,
                );
                let _ = path;
            }
        }

        // 窗口外沿发丝边框：Win11 圆角（半径 8，与系统圆角一致），Win10 直角
        let maximized = unsafe { IsZoomed(self.hwnd).as_bool() };
        if !maximized {
            let radius = if self.rounded { 8.0 } else { 0.0 };
            r.window_border(l.w, l.h, radius, WINDOW_BORDER);
        }

        if rr.end() {
            self.renderer = Some(rr);
        } else {
            self.renderer = None;
            unsafe {
                let _ = InvalidateRect(self.hwnd, None, false);
            }
        }
    }

    fn draw_empty(&self, r: &mut Renderer, hero: Rect) {
        let cx = hero.cx();
        let cy = hero.y + hero.h * 0.30;
        r.fill_ellipse(cx, cy, 34.0, 34.0, SURFACE2);
        r.stroke_ellipse(cx, cy, 34.0, 34.0, argb(120, INDIGO), 1.5);
        draw_play(r, cx + 2.5, cy, 22.0, AQUA);
        r.text(
            Rect::new(hero.x, hero.y + hero.h * 0.30 + 46.0, hero.w, 28.0),
            "拖入视频文件",
            18.0,
            W_SEMIBOLD,
            TEXT,
            Align::Center,
            VAlign::Middle,
            false,
            false,
        );
        r.text(
            Rect::new(hero.x, hero.y + hero.h * 0.30 + 78.0, hero.w, 20.0),
            "或点击「打开视频」，自动识别编码并分流播放",
            12.0,
            W_REGULAR,
            DIM,
            Align::Center,
            VAlign::Middle,
            false,
            false,
        );
        // 两枚提示胶囊居中
        let chips = ["H.264 / WMV → 电影和电视", "其他编码 → 你的播放器"];
        let w1 = r.measure(chips[0], 11.5, W_REGULAR) + 20.0;
        let w2 = r.measure(chips[1], 11.5, W_REGULAR) + 20.0;
        let total = w1 + w2 + 10.0;
        let y = hero.y + hero.h * 0.30 + 112.0;
        if y + 24.0 <= hero.bottom() - 10.0 {
            let x = cx - total / 2.0;
            draw_chip(r, x, y, chips[0], 11.5, DIM);
            draw_chip(r, x + w1 + 10.0, y, chips[1], 11.5, DIM);
        }
    }

    fn draw_result(&self, r: &mut Renderer, hero: Rect, cur: &CurrentRoute) {
        let file_name = std::path::Path::new(&cur.path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| cur.path.clone());
        r.text_line(
            Rect::new(hero.x + 24.0, hero.y + 16.0, hero.w - 48.0, 28.0),
            &file_name,
            17.0,
            W_SEMIBOLD,
            TEXT,
            Align::Left,
        );
        r.text_line(
            Rect::new(hero.x + 24.0, hero.y + 46.0, hero.w - 48.0, 16.0),
            &cur.path,
            11.5,
            W_REGULAR,
            DIM,
            Align::Left,
        );

        // 管线：容器 → 编码 → 播放器
        let arrow_w = 46.0f32;
        let node_w = ((hero.w - 48.0 - 2.0 * arrow_w) / 3.0).max(80.0);
        let node_h = 74.0f32;
        let ny = hero.y + 78.0;
        let labels = ["容器格式", "视频编码", "路由到"];
        let target = target_display(cur.rule.target, &cur.rule.exe_path);
        let values = [
            cur.probe.container.clone(),
            cur.probe.codec_display.clone(),
            target,
        ];
        for i in 0..3 {
            let nx = hero.x + 24.0 + i as f32 * (node_w + arrow_w);
            let nr = Rect::new(nx, ny, node_w, node_h);
            r.fill_round(nr.x, nr.y, nr.w, nr.h, 12.0, SURFACE2);
            r.stroke_round(nr.x, nr.y, nr.w, nr.h, 12.0, STROKE2, 1.0);
            // 顶部小标记
            let mark_color = if i == 1 { AQUA } else { argb(150, INDIGO) };
            r.fill_round(nr.x + 14.0, nr.y + 14.0, 3.0, 11.0, 1.5, mark_color);
            r.text_line(
                Rect::new(nr.x + 23.0, nr.y + 11.0, nr.w - 34.0, 16.0),
                labels[i],
                10.5,
                W_REGULAR,
                DIM,
                Align::Left,
            );
            r.text_line(
                Rect::new(nr.x + 14.0, nr.y + 36.0, nr.w - 28.0, 26.0),
                &values[i],
                15.0,
                W_SEMIBOLD,
                if i == 1 { AQUA } else { TEXT },
                Align::Left,
            );
            if i < 2 {
                draw_arrow_right(
                    r,
                    nr.right() + 10.0,
                    nr.cy(),
                    nr.right() + arrow_w - 10.0,
                    argb(170, ACCENT),
                );
            }
        }

        // 识别依据
        r.text_line(
            Rect::new(hero.x + 24.0, ny + node_h + 10.0, hero.w - 48.0, 16.0),
            &format!("识别依据：{}", cur.probe.detail),
            11.0,
            W_REGULAR,
            DIM,
            Align::Left,
        );

        // 按钮
        let replay_hover = self.hover == Some(Hit::Replay);
        let replay_pressed = self.pressed == Some(Hit::Replay) && replay_hover;
        let br = Rect::new(hero.x + 24.0, hero.bottom() - 16.0 - 34.0, 112.0, 34.0);
        accent_button(
            r,
            br,
            "",
            12.5,
            btn_state(replay_hover, replay_pressed, true),
        );
        draw_play(r, br.x + 22.0, br.cy(), 10.0, ON_ACCENT);
        r.text(
            Rect::new(br.x + 34.0, br.y, br.w - 42.0, br.h),
            "再次播放",
            12.5,
            W_SEMIBOLD,
            ON_ACCENT,
            Align::Left,
            VAlign::Middle,
            false,
            false,
        );
        let detail_hover = self.hover == Some(Hit::Detail);
        let detail_pressed = self.pressed == Some(Hit::Detail) && detail_hover;
        flat_button(
            r,
            Rect::new(br.right() + 10.0, br.y, 92.0, 34.0),
            "识别详情",
            12.5,
            btn_state(detail_hover, detail_pressed, true),
        );
    }

    fn click(&mut self, hit: &Hit) {
        match hit {
            Hit::Min => unsafe { minimize_window(self.hwnd) },
            Hit::Max => unsafe { toggle_maximize(self.hwnd) },
            Hit::Close => hide_to_tray(&self.shared),
            Hit::RailHome => {
                open_file_dialog_and_route(&self.shared, self.hwnd, true);
            }
            Hit::RailSettings | Hit::Settings => show_settings(&self.shared),
            Hit::OpenVideo => {
                open_file_dialog_and_route(&self.shared, self.hwnd, true);
            }
            Hit::Replay => {
                if let Some(cur) = &self.current {
                    let path = cur.path.clone();
                    route_file(&self.shared, &path, true);
                }
            }
            Hit::Detail => {
                if let Some(cur) = &self.current {
                    let rule_text = match cur.rule.target {
                        PlayerTarget::MoviesAndTv => "Win10 电影和电视".to_string(),
                        PlayerTarget::Custom => format!("自定义播放器 → {}", cur.rule.exe_path),
                        _ => "系统默认关联".to_string(),
                    };
                    let text = format!(
                        "文件：{}\n容器：{}\n编码：{}\n识别依据：{}\n\n路由规则：{}",
                        cur.path,
                        cur.probe.container,
                        cur.probe.codec_display,
                        cur.probe.detail,
                        rule_text
                    );
                    unsafe {
                        msg_info(self.hwnd, &text, "识别详情");
                    }
                }
            }
            Hit::Recent(i) => {
                if let Some((_, path)) = self.recent.get(*i).cloned() {
                    route_file(&self.shared, &path, true);
                }
            }
        }
    }
}

impl WindowHandler for MainWindow {
    fn set_hwnd(&mut self, hwnd: HWND) {
        self.hwnd = hwnd;
        let ptr = self as *mut MainWindow as isize;
        self.shared.main_ptr.set(ptr);
    }
    fn hwnd(&self) -> HWND {
        self.hwnd
    }
    fn on_destroy(&mut self) {
        if self.shared.main_ptr.get() == self as *mut MainWindow as isize {
            self.shared.main_ptr.set(0);
        }
        self.renderer = None;
    }

    fn handle(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_NCCALCSIZE => unsafe { frameless_nc_calc_size(self.hwnd, wparam, lparam) },
            WM_NCHITTEST => {
                if let Some(res) = unsafe { frameless_hit_test(self.hwnd, lparam, self.dpi) } {
                    res
                } else {
                    unsafe { DefWindowProcW(self.hwnd, msg, wparam, lparam) }
                }
            }
            WM_GETMINMAXINFO => {
                let mmi = lparam.0 as *mut windows::Win32::UI::WindowsAndMessaging::MINMAXINFO;
                if !mmi.is_null() {
                    let s = self.dpi / 96.0;
                    unsafe {
                        (*mmi).ptMinTrackSize.x = (820.0 * s) as i32;
                        (*mmi).ptMinTrackSize.y = (560.0 * s) as i32;
                    }
                }
                LRESULT(0)
            }
            WM_CREATE => {
                self.dpi = dpi_of(self.hwnd);
                self.rounded = apply_window_chrome(self.hwnd, true);
                unsafe {
                    DragAcceptFiles(self.hwnd, true);
                }
                // 设置窗口图标
                let big = hwnd_from_isize(self.shared.icon_big.get());
                let small = hwnd_from_isize(self.shared.icon_small.get());
                unsafe {
                    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_SETICON};
                    let _ = SendMessageW(self.hwnd, WM_SETICON, WPARAM(1), LPARAM(big.0 as isize));
                    let _ =
                        SendMessageW(self.hwnd, WM_SETICON, WPARAM(0), LPARAM(small.0 as isize));
                }
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let new_dpi = (wparam.0 & 0xFFFF) as f32;
                if new_dpi >= 96.0 {
                    self.dpi = new_dpi;
                }
                if let Some(r) = self.renderer.as_mut() {
                    r.set_dpi(self.dpi);
                }
                let rect = lparam.0 as *const windows::Win32::Foundation::RECT;
                if !rect.is_null() {
                    unsafe {
                        let rc = *rect;
                        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                            self.hwnd,
                            None::<&HWND>,
                            rc.left,
                            rc.top,
                            rc.right - rc.left,
                            rc.bottom - rc.top,
                            windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER
                                | windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                        );
                    }
                }
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
                LRESULT(0)
            }
            WM_SIZE => {
                let s = self.dpi / 96.0;
                let (pw, ph) = unsafe { client_size(self.hwnd) };
                let _ = s;
                if let Some(r) = self.renderer.as_mut() {
                    r.resize(pw as u32, ph as u32);
                }
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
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
            WM_SHOWWINDOW => {
                if wparam.0 == 0 {
                    // 隐藏时释放渲染目标，降低常驻占用
                    self.renderer = None;
                } else {
                    self.reload_recent();
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let s = self.dpi / 96.0;
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / s;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / s;
                let h = self.hit_at(x, y);
                if h != self.hover {
                    self.hover = h;
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
                unsafe {
                    track_mouse_leave(self.hwnd);
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                self.hover = None;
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
                let s = self.dpi / 96.0;
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / s;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / s;
                if let Some(h) = self.hit_at(x, y) {
                    self.pressed = Some(h);
                    unsafe {
                        SetCapture(self.hwnd);
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                } else if y < TITLEBAR_H {
                    unsafe { begin_caption_drag(self.hwnd) };
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let s = self.dpi / 96.0;
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / s;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / s;
                unsafe {
                    let _ = ReleaseCapture();
                }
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
                let s = self.dpi / 96.0;
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / s;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / s;
                match self.hit_at(x, y) {
                    Some(Hit::Recent(i)) => {
                        if let Some((_, path)) = self.recent.get(i).cloned() {
                            route_file(&self.shared, &path, true);
                        }
                    }
                    Some(_) => {}
                    None => {
                        if y < TITLEBAR_H {
                            unsafe { toggle_maximize(self.hwnd) };
                        }
                    }
                }
                LRESULT(0)
            }
            WM_DROPFILES => {
                let hdrop = HDROP(wparam.0 as *mut core::ffi::c_void);
                if let Some(path) = unsafe { drop_path(hdrop) } {
                    route_file(&self.shared, &path, true);
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                if wparam.0 == 0x1B {
                    hide_to_tray(&self.shared);
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                // 关闭 = 隐藏到托盘，常驻后台继续工作
                hide_to_tray(&self.shared);
                LRESULT(0)
            }
            WM_DESTROY => LRESULT(0),
            WM_NCDESTROY => unsafe { DefWindowProcW(self.hwnd, msg, wparam, lparam) },
            _ => unsafe { DefWindowProcW(self.hwnd, msg, wparam, lparam) },
        }
    }
}

// ---------- 对外接口 ----------

pub fn show(shared: &Shared) {
    let ptr = shared.main_ptr.get();
    if ptr == 0 {
        let state = MainWindow::new(shared.clone());
        unsafe {
            let big = hicon_from_isize(shared.icon_big.get());
            let small = hicon_from_isize(shared.icon_small.get());
            let ex = windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0x0004_0000); // WS_EX_APPWINDOW
            let Some(hwnd) = create_window(
                "CodecRouterPlayer.Main",
                "编码路由播放器",
                ex,
                frameless_style(),
                0,
                0,
                980,
                640,
                if big.0.is_null() { None } else { Some(big) },
                state,
            ) else {
                return;
            };
            let _ = small;
            let dpi = dpi_of(hwnd);
            let s = dpi / 96.0;
            center_on_screen(hwnd, (980.0 * s) as i32, (640.0 * s) as i32);
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            let _ = UpdateWindow(hwnd);
            let _ = foreground(hwnd);
        }
    } else {
        let mw = unsafe { &mut *(ptr as *mut MainWindow) };
        mw.reload_recent();
        unsafe {
            let _ = ShowWindow(mw.hwnd, SW_SHOWNORMAL);
            if IsZoomed(mw.hwnd).as_bool() {
                let _ = ShowWindow(mw.hwnd, SW_SHOWNORMAL);
            }
            let _ = foreground(mw.hwnd);
            let _ = InvalidateRect(mw.hwnd, None, false);
            let _ = UpdateWindow(mw.hwnd);
        }
    }
}

pub fn hide_to_tray(shared: &Shared) {
    let ptr = shared.main_ptr.get();
    if ptr != 0 {
        let mw = unsafe { &mut *(ptr as *mut MainWindow) };
        hide(mw.hwnd);
    }
}

pub fn set_status(shared: &Shared, text: &str, is_err: bool) {
    let ptr = shared.main_ptr.get();
    if ptr != 0 {
        let mw = unsafe { &mut *(ptr as *mut MainWindow) };
        mw.status = text.to_string();
        mw.status_err = is_err;
        unsafe {
            let _ = InvalidateRect(mw.hwnd, None, false);
        }
    }
}

pub fn show_result(shared: &Shared, path: &str, probe: &ProbeResult, rule: &CodecRule) {
    let ptr = shared.main_ptr.get();
    if ptr != 0 {
        let mw = unsafe { &mut *(ptr as *mut MainWindow) };
        mw.current = Some(CurrentRoute {
            path: path.to_string(),
            probe: probe.clone(),
            rule: rule.clone(),
        });
        unsafe {
            let _ = InvalidateRect(mw.hwnd, None, false);
        }
    }
}

pub fn refresh_recent(shared: &Shared) {
    let ptr = shared.main_ptr.get();
    if ptr != 0 {
        let mw = unsafe { &mut *(ptr as *mut MainWindow) };
        mw.reload_recent();
        unsafe {
            let _ = InvalidateRect(mw.hwnd, None, false);
        }
    }
}
