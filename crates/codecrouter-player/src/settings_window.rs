//! 设置窗口：左侧导航（格式规则 / 已装播放器 / 系统集成）+ 右侧可滚动内容 + 底部保存栏。
//! 规则行的文本框使用原生 EDIT 子窗口（保证中文输入法/选区/光标正常），其余全部 Direct2D 自绘。

use crate::app::Shared;
use crate::gfx::{Align, Renderer, VAlign};
use crate::theme::*;
use crate::widgets::*;
use crate::win::*;
use codec_core::codec::{codec_display_name, KNOWN_CODECS};
use codec_core::scanner;
use codec_core::settings::{CodecRule, CustomPlayer, InstalledPlayer, PlayerTarget};
use codec_core::shell;
use std::path::Path;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, EndPaint, InvalidateRect, UpdateWindow, PAINTSTRUCT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, SetForegroundWindow, SetWindowPos, ShowWindow, SWP_NOACTIVATE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_CREATE,
    WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_PAINT,
    WM_SETCURSOR, WM_SIZE,
};

const NAV_W: f32 = 176.0;
const BOTTOM_H: f32 = 64.0;
const POPUP_SELECT_MSG: u32 = WM_APP + 10;
const ID_EDIT_BASE: usize = 1000;

#[derive(Clone, PartialEq, Eq, Debug)]
enum SHit {
    Close,
    Nav(usize),
    TargetDrop(usize),
    InstalledDrop(usize),
    Browse(usize),
    AddPlayer,
    Rescan,
    RemovePlayer(usize),
    RegisterDefault,
    UnregisterDefault,
    InstallThumb,
    UninstallThumb,
    ToggleAutostart,
    Reset,
    Save,
}

struct Row {
    codec: String,
    target: PlayerTarget,
    installed_index: usize,
    edit_exe: HWND,
    edit_args: HWND,
}

struct RowGeom {
    y: f32,
    h: f32,
    target_dd: Rect,
    installed_dd: Rect,
    browse: Rect,
    exe: Rect,
    args: Rect,
}

pub struct SettingsWindow {
    pub hwnd: HWND,
    shared: Shared,
    renderer: Option<Renderer>,
    dpi: f32,
    page: usize,
    scroll: f32,
    list_scroll: f32,
    hover: Option<SHit>,
    pressed: Option<SHit>,
    hit: Vec<(SHit, Rect)>,
    rows: Vec<Row>,
    players: Vec<InstalledPlayer>,
    scan_status: String,
    reg_status: String,
    reg_enabled: bool,
    unreg_enabled: bool,
    thumb_status: String,
    install_thumb_enabled: bool,
    uninstall_thumb_enabled: bool,
    autostart: bool,
    last_w: f32,
    /// 系统是否应用了圆角（Win11）
    rounded: bool,
    last_h: f32,
}

fn row_geoms(rows: &[Row], inner_w: f32) -> Vec<RowGeom> {
    let mut y = 0.0f32;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let custom = r.target == PlayerTarget::Custom;
        let h = if custom { 122.0 } else { 52.0 };
        // 所有控件矩形相对「行顶部」定位（draw / layout_edits 时再叠加行起点）
        let browse = Rect::new(inner_w - 64.0, 6.0, 64.0, 30.0);
        let installed_dd = Rect::new(browse.x - 8.0 - 160.0, 6.0, 160.0, 30.0);
        let target_dd = Rect::new(installed_dd.x - 8.0 - 128.0, 6.0, 128.0, 30.0);
        let exe = Rect::new(0.0, 42.0, inner_w, 30.0);
        let args = Rect::new(0.0, 78.0, inner_w, 28.0);
        out.push(RowGeom {
            y,
            h,
            target_dd,
            installed_dd,
            browse,
            exe,
            args,
        });
        y += h;
    }
    out
}

fn content_x0() -> f32 {
    NAV_W + 24.0
}

fn content_w(w: f32) -> f32 {
    (w - content_x0() - 24.0 - 6.0).max(200.0)
}

fn hint_text() -> &'static str {
    "「电影和电视」仅能可靠播放 H.264 与 WMV；HEVC / AV1 / MPEG-2 需商店扩展，其余编码不支持，故默认「未配置」（打开时在右下角选择播放器）。为任一编码选定自定义播放器并保存后，所有未配置编码会自动跟随该播放器。{file} 参数会替换为视频完整路径。"
}

fn stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl SettingsWindow {
    fn new(shared: Shared) -> Self {
        Self {
            hwnd: HWND::default(),
            shared,
            renderer: None,
            dpi: 96.0,
            page: 0,
            scroll: 0.0,
            list_scroll: 0.0,
            hover: None,
            pressed: None,
            hit: Vec::new(),
            rows: Vec::new(),
            players: Vec::new(),
            scan_status: String::new(),
            reg_status: String::new(),
            reg_enabled: false,
            unreg_enabled: false,
            thumb_status: String::new(),
            install_thumb_enabled: false,
            uninstall_thumb_enabled: false,
            autostart: false,
            last_w: 0.0,
            rounded: false,
            last_h: 0.0,
        }
    }

    fn reload_players(&mut self, force: bool) {
        let mut settings = self.shared.settings.borrow_mut();
        let mut players = scanner::scan_cached(&mut settings, force);
        for c in &settings.custom_players {
            if !Path::new(&c.exe_path).is_file() {
                continue;
            }
            let full = scanner::full_path(&c.exe_path);
            players.retain(|p| !p.exe_path.eq_ignore_ascii_case(&full));
            players.push(InstalledPlayer::new(c.name.clone(), full, true));
        }
        players.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        let custom = players.iter().filter(|p| p.is_custom).count();
        self.scan_status = if custom > 0 {
            format!(
                "发现 {} 个播放器（含 {} 个手动添加）",
                players.len(),
                custom
            )
        } else {
            format!("发现 {} 个播放器", players.len())
        };
        self.players = players;
    }

    fn refresh_status(&mut self) {
        let reg = shell::is_default_registered();
        self.reg_enabled = true;
        self.reg_status = if reg {
            "状态：已注册（可在系统「默认应用」中选择本程序）".to_string()
        } else {
            "状态：未注册".to_string()
        };
        self.unreg_enabled = reg;
        let thumb = shell::is_thumb_installed();
        let present = shell::thumb_files_present();
        self.thumb_status = format!(
            "状态：{}{}若封面未刷新，请重启资源管理器或注销后重新登录。",
            if thumb {
                "已安装。"
            } else {
                "未安装。"
            },
            if present {
                ""
            } else {
                " 未找到 Thumb 组件目录。"
            }
        );
        self.install_thumb_enabled = present && !thumb;
        self.uninstall_thumb_enabled = thumb;
        self.autostart = shell::autostart_enabled();
    }

    fn snapshot_rows(&mut self) {
        let mut settings = self.shared.settings.borrow_mut();
        for r in &self.rows {
            let exe = unsafe { window_text(r.edit_exe) };
            let args = unsafe { window_text(r.edit_args) };
            let mut rule = settings.rule_for(&r.codec);
            rule.target = r.target;
            rule.exe_path = exe;
            rule.arguments = args;
            settings.rules.insert(r.codec.clone(), rule);
        }
    }

    /// 重建规则行。`snapshot=true` 时先把当前界面上的编辑内容写回设置（用于添加/移除播放器后保留编辑）。
    fn rebuild_rows(&mut self, snapshot: bool) {
        if snapshot {
            self.snapshot_rows();
        }
        for r in &self.rows {
            unsafe {
                if !r.edit_exe.0.is_null() {
                    let _ = DestroyWindow(r.edit_exe);
                }
                if !r.edit_args.0.is_null() {
                    let _ = DestroyWindow(r.edit_args);
                }
            }
        }
        self.rows.clear();
        let settings = self.shared.settings.borrow();
        let dpi = self.dpi;
        let mut rows = Vec::new();
        for (i, codec) in KNOWN_CODECS.iter().enumerate() {
            let rule = settings.rule_for(codec);
            let mut installed_index = 0usize;
            if !rule.exe_path.trim().is_empty() {
                let saved = scanner::full_path(&rule.exe_path);
                for (pi, p) in self.players.iter().enumerate() {
                    if p.exe_path.eq_ignore_ascii_case(&saved) {
                        installed_index = pi + 1;
                        break;
                    }
                }
            }
            let id_exe = ID_EDIT_BASE + i * 2;
            let id_args = ID_EDIT_BASE + i * 2 + 1;
            let edit_exe = create_edit(self.hwnd, id_exe, &rule.exe_path, dpi, 12.0);
            let edit_args = create_edit(self.hwnd, id_args, &rule.arguments, dpi, 11.0);
            unsafe {
                let _ = ShowWindow(edit_exe, SW_HIDE);
                let _ = ShowWindow(edit_args, SW_HIDE);
            }
            rows.push(Row {
                codec: codec.to_string(),
                target: rule.target,
                installed_index,
                edit_exe,
                edit_args,
            });
        }
        drop(settings);
        self.rows = rows;
        self.layout_edits();
    }

    /// 把原生 EDIT 子窗口摆放到对应行位置（按滚动偏移与页面可见性显示/隐藏）。
    fn layout_edits(&mut self) {
        if self.hwnd.0.is_null() {
            return;
        }
        let s = self.dpi / 96.0;
        let w = self.last_w;
        let h = self.last_h;
        let inner_w = content_w(w) - 36.0;
        let ix = content_x0() + 18.0;
        let geoms = row_geoms(&self.rows, inner_w);
        let view_top = TITLEBAR_H;
        let view_bottom = h - BOTTOM_H;
        for (i, r) in self.rows.iter().enumerate() {
            let g = &geoms[i];
            let custom = r.target == PlayerTarget::Custom && self.page == 0;
            let row_y = 122.0 + 14.0 + g.y - self.scroll;
            for (edit, field) in [(r.edit_exe, &g.exe), (r.edit_args, &g.args)] {
                if edit.0.is_null() {
                    continue;
                }
                let fy = row_y + field.y;
                let visible = custom && fy >= view_top && fy + field.h <= view_bottom + 2.0;
                unsafe {
                    if visible {
                        let x_px = ((ix + 2.0) * s).round() as i32;
                        let y_px = ((fy + 3.0) * s).round() as i32;
                        let w_px = ((field.w - 4.0) * s).round() as i32;
                        let h_px = ((field.h - 6.0) * s).round() as i32;
                        let _ = SetWindowPos(
                            edit,
                            None::<&HWND>,
                            x_px,
                            y_px,
                            w_px,
                            h_px,
                            SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                    } else {
                        let _ = ShowWindow(edit, SW_HIDE);
                    }
                }
            }
        }
    }

    fn total_rows_height(&self) -> f32 {
        row_geoms(&self.rows, 100.0).iter().map(|g| g.h).sum()
    }

    fn max_scroll(&self) -> f32 {
        let w = self.last_w;
        let h = self.last_h;
        let view_h = (h - TITLEBAR_H - BOTTOM_H).max(100.0);
        let ch = match self.page {
            0 => {
                let card_h = 14.0 + self.total_rows_height() + 14.0;
                122.0 + card_h + 12.0 + 46.0 + 24.0
            }
            1 => {
                let n = self.players.len().max(1) as f32;
                let list_h = (n * 52.0 + 20.0).min(392.0);
                122.0 + list_h + 12.0 + 40.0 + 24.0
            }
            _ => {
                let cw = content_w(w);
                let _ = cw;
                104.0 + 180.0 + 14.0 + 180.0 + 14.0 + 158.0 + 24.0
            }
        };
        (ch - view_h).max(0.0)
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<SHit> {
        self.hit
            .iter()
            .rev()
            .find(|(_, r)| r.contains(x, y))
            .map(|(h, _)| h.clone())
    }

    // ---------- 绘制 ----------

    fn draw(&mut self) {
        let scale = self.dpi / 96.0;
        let (pw, ph) = unsafe { client_size(self.hwnd) };
        let w = pw / scale;
        let h = ph / scale;
        self.last_w = w;
        self.last_h = h;
        self.layout_edits();
        let max_scroll = self.max_scroll();
        if self.scroll > max_scroll {
            self.scroll = max_scroll;
        }
        let mut renderer = self.renderer.take();
        if renderer.is_none() {
            renderer = Renderer::new(&self.shared.factories(), self.hwnd, self.dpi);
        }
        let Some(mut r) = renderer else {
            return;
        };
        r.begin();
        r.clear(BG);
        let mut hits: Vec<(SHit, Rect)> = Vec::new();

        // 左侧导航
        r.fill_rect(0.0, 0.0, NAV_W, h, BG_RAIL);
        r.fill_rect(NAV_W - 1.0, 0.0, 1.0, h, STROKE);
        draw_brand_mark(&mut r, Rect::new(16.0, 12.0, 20.0, 20.0), 6.0);
        r.text_line(
            Rect::new(44.0, 0.0, 120.0, TITLEBAR_H),
            "设置",
            12.5,
            W_SEMIBOLD,
            TEXT,
            Align::Left,
        );
        r.fill_rect(0.0, TITLEBAR_H - 1.0, NAV_W, 1.0, STROKE);
        let nav_items = ["格式规则", "已装播放器", "系统集成"];
        for (i, label) in nav_items.iter().enumerate() {
            let rect = Rect::new(10.0, 60.0 + i as f32 * 44.0, NAV_W - 20.0, 38.0);
            let active = self.page == i;
            let hovered = self.hover == Some(SHit::Nav(i));
            if active {
                r.fill_round(rect.x, rect.y, rect.w, rect.h, 10.0, SURFACE2);
                r.fill_round_grad(rect.x, rect.y + 11.0, 3.0, 16.0, 1.5, INDIGO, AQUA, false);
            } else if hovered {
                r.fill_round(rect.x, rect.y, rect.w, rect.h, 10.0, SURFACE);
            }
            r.text_line(
                Rect::new(rect.x + 18.0, rect.y, rect.w - 26.0, rect.h),
                label,
                13.0,
                if active { W_SEMIBOLD } else { W_REGULAR },
                if active { TEXT } else { DIM },
                Align::Left,
            );
            hits.push((SHit::Nav(i), rect));
        }

        // 标题栏（右侧内容区顶部）：关闭按钮
        r.fill_rect(NAV_W, 0.0, w - NAV_W, TITLEBAR_H, BG);
        r.fill_rect(NAV_W, TITLEBAR_H - 1.0, w - NAV_W, 1.0, STROKE);
        r.text_line(
            Rect::new(NAV_W + 24.0, 0.0, 300.0, TITLEBAR_H),
            "CodecRouter · 编码路由播放器",
            11.5,
            W_REGULAR,
            DIM,
            Align::Left,
        );
        let close_r = Rect::new(w - 8.0 - 38.0, 7.0, 38.0, 30.0);
        let close_hover = self.hover == Some(SHit::Close);
        if close_hover {
            r.fill_round(close_r.x, close_r.y, close_r.w, close_r.h, 8.0, CLOSE_HOVER);
        }
        let (ccx, ccy) = (close_r.cx(), close_r.cy());
        let cfg = if close_hover { DANGER } else { DIM };
        r.line(ccx - 4.5, ccy - 4.5, ccx + 4.5, ccy + 4.5, cfg, 1.5);
        r.line(ccx - 4.5, ccy + 4.5, ccx + 4.5, ccy - 4.5, cfg, 1.5);
        hits.push((SHit::Close, close_r));

        // 内容区裁剪（标题栏与底栏之间）
        let x0 = content_x0();
        let cw = content_w(w);
        let view_top = TITLEBAR_H;
        let view_bottom = h - BOTTOM_H;
        r.push_clip(
            NAV_W,
            view_top,
            w - NAV_W,
            (view_bottom - view_top).max(1.0),
        );

        match self.page {
            0 => self.draw_rules_page(&mut r, &mut hits, x0, cw, w, view_top, view_bottom),
            1 => self.draw_players_page(&mut r, &mut hits, x0, cw, view_top, view_bottom),
            _ => self.draw_integration_page(&mut r, &mut hits, x0, cw, view_top, view_bottom),
        }
        r.pop_clip();

        // 滚动条
        if max_scroll > 0.0 {
            let track = Rect::new(
                w - 14.0,
                view_top + 12.0,
                6.0,
                (view_bottom - view_top - 24.0).max(20.0),
            );
            r.fill_round(track.x, track.y, track.w, track.h, 3.0, argb(30, TEXT));
            let view_h = view_bottom - view_top;
            let ch = view_h + max_scroll;
            let thumb_h = (track.h * view_h / ch).max(28.0);
            let thumb_y =
                track.y + (track.h - thumb_h) * (self.scroll / max_scroll).clamp(0.0, 1.0);
            r.fill_round(track.x, thumb_y, track.w, thumb_h, 3.0, argb(130, STROKE2));
        }

        // 底栏
        let bar_y = h - BOTTOM_H;
        r.fill_rect(0.0, bar_y, w, BOTTOM_H, BG);
        r.fill_rect(0.0, bar_y, w, 1.0, STROKE);
        let save_r = Rect::new(w - 24.0 - 92.0, bar_y + 15.0, 92.0, 34.0);
        let reset_r = Rect::new(save_r.x - 10.0 - 118.0, save_r.y, 118.0, 34.0);
        let save_hover = self.hover == Some(SHit::Save);
        let save_pressed = self.pressed == Some(SHit::Save) && save_hover;
        accent_button(
            &mut r,
            save_r,
            "保存",
            13.0,
            btn_state(save_hover, save_pressed, true),
        );
        let reset_hover = self.hover == Some(SHit::Reset);
        let reset_pressed = self.pressed == Some(SHit::Reset) && reset_hover;
        flat_button(
            &mut r,
            reset_r,
            "全部恢复默认",
            12.5,
            btn_state(reset_hover, reset_pressed, true),
        );
        hits.push((SHit::Save, save_r));
        hits.push((SHit::Reset, reset_r));

        self.hit = hits;
        // 窗口外沿发丝边框（Win11 圆角 / Win10 直角）
        let maximized =
            unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(self.hwnd).as_bool() };
        if !maximized {
            let radius = if self.rounded { 8.0 } else { 0.0 };
            r.window_border(w, h, radius, WINDOW_BORDER);
        }
        if !r.end() {
            renderer = None;
            unsafe {
                let _ = InvalidateRect(self.hwnd, None, false);
            }
        } else {
            renderer = Some(r);
        }
        self.renderer = renderer;
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_rules_page(
        &self,
        r: &mut Renderer,
        hits: &mut Vec<(SHit, Rect)>,
        x0: f32,
        cw: f32,
        _w: f32,
        _view_top: f32,
        _view_bottom: f32,
    ) {
        let scroll = self.scroll;
        r.text(
            Rect::new(x0, 62.0 - scroll, cw, 28.0),
            "编码格式规则",
            18.0,
            W_SEMIBOLD,
            TEXT,
            Align::Left,
            VAlign::Middle,
            false,
            false,
        );
        r.text_line(
            Rect::new(x0, 94.0 - scroll, cw, 18.0),
            "为每种编码指定播放方式，识别后自动分流",
            12.0,
            W_REGULAR,
            DIM,
            Align::Left,
        );

        let card_y = 122.0 - scroll;
        let rows_h = self.total_rows_height();
        let card_h = 14.0 + rows_h + 14.0;
        draw_card(r, Rect::new(x0, card_y, cw, card_h), 16.0);

        let ix = x0 + 18.0;
        let inner_w = cw - 36.0;
        let geoms = row_geoms(&self.rows, inner_w);
        for (i, row) in self.rows.iter().enumerate() {
            let g = &geoms[i];
            let y = card_y + 14.0 + g.y;
            let custom = row.target == PlayerTarget::Custom;
            // 编码徽章 + 名称
            draw_codec_badge(r, Rect::new(ix, y + 8.0, 26.0, 26.0), &row.codec, 8.0);
            r.text_line(
                Rect::new(ix + 36.0, y + 6.0, (g.target_dd.x - 44.0).max(40.0), 30.0),
                codec_display_name(&row.codec),
                12.5,
                W_SEMIBOLD,
                TEXT,
                Align::Left,
            );
            // 播放方式下拉
            let t_rect = g.target_dd.offset(ix, y);
            let t_hover = self.hover == Some(SHit::TargetDrop(i));
            draw_dropdown(r, t_rect, row.target.label(), t_hover, 12.0);
            hits.push((SHit::TargetDrop(i), t_rect));
            if custom {
                // 已装播放器下拉
                let p_rect = g.installed_dd.offset(ix, y);
                let p_hover = self.hover == Some(SHit::InstalledDrop(i));
                let p_label =
                    if row.installed_index > 0 && row.installed_index <= self.players.len() {
                        self.players[row.installed_index - 1].name.clone()
                    } else {
                        "选择播放器…".to_string()
                    };
                draw_dropdown(r, p_rect, &p_label, p_hover, 11.5);
                hits.push((SHit::InstalledDrop(i), p_rect));
                // 浏览按钮
                let b_rect = g.browse.offset(ix, y);
                let b_hover = self.hover == Some(SHit::Browse(i));
                let b_pressed = self.pressed == Some(SHit::Browse(i)) && b_hover;
                flat_button(
                    r,
                    b_rect,
                    "浏览…",
                    11.5,
                    btn_state(b_hover, b_pressed, true),
                );
                hits.push((SHit::Browse(i), b_rect));
                // 路径输入框外框
                let e_rect = g.exe.offset(ix, y);
                let focused = unsafe { GetFocus() } == row.edit_exe;
                r.fill_round(e_rect.x, e_rect.y, e_rect.w, e_rect.h, 8.0, INPUT_BG);
                r.stroke_round(
                    e_rect.x,
                    e_rect.y,
                    e_rect.w,
                    e_rect.h,
                    8.0,
                    if focused { ACCENT } else { STROKE2 },
                    1.0,
                );
                // 参数输入框外框
                let a_rect = g.args.offset(ix, y);
                let focused_a = unsafe { GetFocus() } == row.edit_args;
                r.fill_round(a_rect.x, a_rect.y, a_rect.w, a_rect.h, 8.0, INPUT_BG);
                r.stroke_round(
                    a_rect.x,
                    a_rect.y,
                    a_rect.w,
                    a_rect.h,
                    8.0,
                    if focused_a { ACCENT } else { STROKE2 },
                    1.0,
                );
            }
            // 分隔线
            let sep_y = y + g.h - 6.0;
            if i + 1 < self.rows.len() {
                r.fill_rect(ix, sep_y, inner_w, 1.0, STROKE);
            }
        }

        // 提示文字
        let hint_y = card_y + card_h + 12.0;
        r.text(
            Rect::new(x0, hint_y, cw, 44.0),
            hint_text(),
            11.5,
            W_REGULAR,
            FAINT,
            Align::Left,
            VAlign::Top,
            true,
            false,
        );
    }

    fn draw_players_page(
        &self,
        r: &mut Renderer,
        hits: &mut Vec<(SHit, Rect)>,
        x0: f32,
        cw: f32,
        _view_top: f32,
        _view_bottom: f32,
    ) {
        let scroll = self.scroll;
        r.text(
            Rect::new(x0, 62.0 - scroll, cw - 210.0, 28.0),
            "已安装的播放器",
            18.0,
            W_SEMIBOLD,
            TEXT,
            Align::Left,
            VAlign::Middle,
            false,
            false,
        );
        r.text_line(
            Rect::new(x0, 94.0 - scroll, cw - 210.0, 18.0),
            &self.scan_status,
            12.0,
            W_REGULAR,
            DIM,
            Align::Left,
        );
        let add_r = Rect::new(x0 + cw - 104.0, 64.0 - scroll, 104.0, 32.0);
        let rescan_r = Rect::new(add_r.x - 10.0 - 88.0, add_r.y, 88.0, 32.0);
        let add_hover = self.hover == Some(SHit::AddPlayer);
        let add_pressed = self.pressed == Some(SHit::AddPlayer) && add_hover;
        accent_button(
            r,
            add_r,
            "添加播放器",
            12.0,
            btn_state(add_hover, add_pressed, true),
        );
        let rescan_hover = self.hover == Some(SHit::Rescan);
        let rescan_pressed = self.pressed == Some(SHit::Rescan) && rescan_hover;
        flat_button(
            r,
            rescan_r,
            "重新扫描",
            12.0,
            btn_state(rescan_hover, rescan_pressed, true),
        );
        hits.push((SHit::AddPlayer, add_r));
        hits.push((SHit::Rescan, rescan_r));

        let card_y = 122.0 - scroll;
        let n = self.players.len().max(1) as f32;
        let list_h = (n * 52.0 + 20.0).min(392.0);
        draw_card(r, Rect::new(x0, card_y, cw, list_h), 16.0);
        let ix = x0 + 10.0;
        let iw = cw - 20.0;
        let list_top = card_y + 10.0;
        let list_bottom = card_y + list_h - 10.0;
        if self.players.is_empty() {
            r.text(
                Rect::new(x0, card_y, cw, list_h),
                "未发现已安装的播放器，可点「添加播放器」手动指定 exe",
                12.0,
                W_REGULAR,
                DIM,
                Align::Center,
                VAlign::Middle,
                false,
                false,
            );
        } else {
            let content_h = self.players.len() as f32 * 52.0;
            let view_h = list_bottom - list_top;
            let max_list_scroll = (content_h - view_h).max(0.0);
            let lscroll = self.list_scroll.clamp(0.0, max_list_scroll);
            r.push_clip(ix, list_top, iw, view_h);
            for (i, p) in self.players.iter().enumerate() {
                let y = list_top + i as f32 * 52.0 - lscroll;
                if y + 52.0 < list_top || y > list_bottom {
                    continue;
                }
                let row = Rect::new(ix, y, iw, 52.0);
                r.fill_round(row.x, row.y, row.w, row.h - 4.0, 10.0, SURFACE2);
                draw_brand_mark(r, Rect::new(row.x + 10.0, row.y + 8.0, 32.0, 32.0), 8.0);
                let name_w = r.measure(&p.name, 13.0, W_SEMIBOLD);
                r.text_line(
                    Rect::new(row.x + 52.0, row.y + 5.0, name_w + 4.0, 20.0),
                    &p.name,
                    13.0,
                    W_SEMIBOLD,
                    TEXT,
                    Align::Left,
                );
                if p.is_custom {
                    let bx = row.x + 52.0 + name_w + 8.0;
                    let badge = Rect::new(bx, row.y + 8.0, 56.0, 16.0);
                    r.fill_round(badge.x, badge.y, badge.w, badge.h, 5.0, SURFACE3);
                    r.text(
                        badge,
                        "手动添加",
                        9.5,
                        W_REGULAR,
                        ACCENT,
                        Align::Center,
                        VAlign::Middle,
                        false,
                        false,
                    );
                }
                r.text_line(
                    Rect::new(row.x + 52.0, row.y + 25.0, row.w - 52.0 - 70.0, 16.0),
                    &p.exe_path,
                    10.5,
                    W_REGULAR,
                    DIM,
                    Align::Left,
                );
                if p.is_custom {
                    let rm = Rect::new(row.x + row.w - 10.0 - 52.0, row.y + 9.0, 52.0, 26.0);
                    let rm_hover = self.hover == Some(SHit::RemovePlayer(i));
                    let rm_pressed = self.pressed == Some(SHit::RemovePlayer(i)) && rm_hover;
                    flat_button(r, rm, "移除", 11.0, btn_state(rm_hover, rm_pressed, true));
                    hits.push((SHit::RemovePlayer(i), rm));
                }
            }
            r.pop_clip();
            if max_list_scroll > 0.0 {
                let track_x = x0 + cw - 12.0;
                let track_y = list_top + 2.0;
                let track_h = view_h - 4.0;
                let thumb_h = (track_h * view_h / content_h).max(24.0);
                let t = if max_list_scroll > 0.0 {
                    lscroll / max_list_scroll
                } else {
                    0.0
                };
                r.fill_round(
                    track_x,
                    track_y + (track_h - thumb_h) * t,
                    4.0,
                    thumb_h,
                    2.0,
                    argb(130, STROKE2),
                );
            }
        }
        let hint_y = card_y + list_h + 12.0;
        r.text(
            Rect::new(x0, hint_y, cw, 40.0),
            "绿色免安装播放器不会出现在扫描结果中，请点「添加播放器」手动指定 exe。在「格式规则」页每行的已装播放器下拉中可直接选用列表中的播放器。",
            11.5,
            W_REGULAR,
            FAINT,
            Align::Left,
            VAlign::Top,
            true,
            false,
        );
    }

    fn draw_integration_page(
        &self,
        r: &mut Renderer,
        hits: &mut Vec<(SHit, Rect)>,
        x0: f32,
        cw: f32,
        _view_top: f32,
        _view_bottom: f32,
    ) {
        let scroll = self.scroll;
        r.text(
            Rect::new(x0, 62.0 - scroll, cw, 28.0),
            "系统集成",
            18.0,
            W_SEMIBOLD,
            TEXT,
            Align::Left,
            VAlign::Middle,
            false,
            false,
        );
        let mut y = 104.0 - scroll;

        // 卡片 1：默认打开方式
        let c1 = Rect::new(x0, y, cw, 180.0);
        draw_card(r, c1, 16.0);
        r.text_line(
            Rect::new(x0 + 20.0, y + 16.0, cw - 40.0, 22.0),
            "默认打开方式",
            13.5,
            W_SEMIBOLD,
            TEXT,
            Align::Left,
        );
        r.text(
            Rect::new(x0 + 20.0, y + 42.0, cw - 40.0, 56.0),
            "注册后，视频文件右键「打开方式」中会出现本程序；双击视频将由后台常驻进程直接识别编码并分流，在右下角显示结果小卡片，不弹出主窗口。Windows 要求用户在系统设置中最终确认默认应用，点击注册后会自动打开「默认应用」设置页。",
            11.5,
            W_REGULAR,
            DIM,
            Align::Left,
            VAlign::Top,
            true,
            false,
        );
        let reg_r = Rect::new(x0 + 20.0, y + 102.0, 150.0, 34.0);
        let unreg_r = Rect::new(reg_r.right() + 10.0, reg_r.y, 92.0, 34.0);
        let reg_hover = self.hover == Some(SHit::RegisterDefault);
        let reg_pressed = self.pressed == Some(SHit::RegisterDefault) && reg_hover;
        accent_button(
            r,
            reg_r,
            "注册并设为默认…",
            12.0,
            btn_state(reg_hover, reg_pressed, self.reg_enabled),
        );
        let unreg_hover = self.hover == Some(SHit::UnregisterDefault);
        let unreg_pressed = self.pressed == Some(SHit::UnregisterDefault) && unreg_hover;
        flat_button(
            r,
            unreg_r,
            "取消注册",
            12.0,
            btn_state(unreg_hover, unreg_pressed, self.unreg_enabled),
        );
        hits.push((SHit::RegisterDefault, reg_r));
        if self.unreg_enabled {
            hits.push((SHit::UnregisterDefault, unreg_r));
        }
        r.text_line(
            Rect::new(x0 + 20.0, y + 146.0, cw - 40.0, 18.0),
            &self.reg_status,
            11.0,
            W_REGULAR,
            FAINT,
            Align::Left,
        );
        y += 180.0 + 14.0;

        // 卡片 2：缩略图扩展
        let c2 = Rect::new(x0, y, cw, 180.0);
        draw_card(r, c2, 16.0);
        r.text_line(
            Rect::new(x0 + 20.0, y + 16.0, cw - 40.0, 22.0),
            "资源管理器视频封面",
            13.5,
            W_SEMIBOLD,
            TEXT,
            Align::Left,
        );
        r.text(
            Rect::new(x0 + 20.0, y + 42.0, cw - 40.0, 56.0),
            "安装缩略图扩展后，资源管理器中视频优先显示内嵌封面（MP4 covr / MKV 附件）；无封面时用系统解码器抽取首帧，仍不可用则显示带编码标识的占位卡片。安装 / 卸载均只写当前用户注册表，无需管理员。",
            11.5,
            W_REGULAR,
            DIM,
            Align::Left,
            VAlign::Top,
            true,
            false,
        );
        let ins_r = Rect::new(x0 + 20.0, y + 102.0, 132.0, 34.0);
        let unins_r = Rect::new(ins_r.right() + 10.0, ins_r.y, 92.0, 34.0);
        let ins_hover = self.hover == Some(SHit::InstallThumb);
        let ins_pressed = self.pressed == Some(SHit::InstallThumb) && ins_hover;
        accent_button(
            r,
            ins_r,
            "安装封面扩展",
            12.0,
            btn_state(ins_hover, ins_pressed, self.install_thumb_enabled),
        );
        let unins_hover = self.hover == Some(SHit::UninstallThumb);
        let unins_pressed = self.pressed == Some(SHit::UninstallThumb) && unins_hover;
        flat_button(
            r,
            unins_r,
            "卸载扩展",
            12.0,
            btn_state(unins_hover, unins_pressed, self.uninstall_thumb_enabled),
        );
        if self.install_thumb_enabled {
            hits.push((SHit::InstallThumb, ins_r));
        }
        if self.uninstall_thumb_enabled {
            hits.push((SHit::UninstallThumb, unins_r));
        }
        r.text_line(
            Rect::new(x0 + 20.0, y + 146.0, cw - 40.0, 18.0),
            &self.thumb_status,
            11.0,
            W_REGULAR,
            FAINT,
            Align::Left,
        );
        y += 180.0 + 14.0;

        // 卡片 3：后台常驻与开机自启动
        let c3 = Rect::new(x0, y, cw, 158.0);
        draw_card(r, c3, 16.0);
        r.text_line(
            Rect::new(x0 + 20.0, y + 16.0, cw - 40.0, 22.0),
            "后台常驻与开机自启动",
            13.5,
            W_SEMIBOLD,
            TEXT,
            Align::Left,
        );
        r.text(
            Rect::new(x0 + 20.0, y + 42.0, cw - 40.0, 40.0),
            "常驻托盘后双击视频无需等待程序启动；关闭主窗口仅隐藏到托盘，右键托盘图标可退出。开启开机自启动后，登录 Windows 即自动在后台待命。",
            11.5,
            W_REGULAR,
            DIM,
            Align::Left,
            VAlign::Top,
            true,
            false,
        );
        let auto_r = Rect::new(x0 + 20.0, y + 94.0, 150.0, 34.0);
        let auto_hover = self.hover == Some(SHit::ToggleAutostart);
        let auto_pressed = self.pressed == Some(SHit::ToggleAutostart) && auto_hover;
        if self.autostart {
            flat_button(
                r,
                auto_r,
                "关闭开机自启动",
                12.0,
                btn_state(auto_hover, auto_pressed, true),
            );
        } else {
            accent_button(
                r,
                auto_r,
                "开启开机自启动",
                12.0,
                btn_state(auto_hover, auto_pressed, true),
            );
        }
        hits.push((SHit::ToggleAutostart, auto_r));
        r.text_line(
            Rect::new(x0 + 20.0, y + 134.0, cw - 40.0, 16.0),
            if self.autostart {
                "当前：已开启（登录后自动常驻后台）"
            } else {
                "当前：未开启"
            },
            11.0,
            W_REGULAR,
            FAINT,
            Align::Left,
        );
    }

    // ---------- 交互 ----------

    fn open_dropdown(&mut self, row_index: usize, installed: bool) {
        let inner_w = content_w(self.last_w) - 36.0;
        let geoms = row_geoms(&self.rows, inner_w);
        let Some(g) = geoms.get(row_index) else {
            return;
        };
        let field = if installed {
            g.installed_dd
        } else {
            g.target_dd
        };
        let ix = content_x0() + 18.0;
        let row_y = 122.0 + 14.0 + g.y - self.scroll;
        let client_rect = field.offset(ix, row_y);
        let s = self.dpi / 96.0;
        let mut pt = windows::Win32::Foundation::POINT {
            x: (client_rect.x * s).round() as i32,
            y: (client_rect.bottom() * s).round() as i32 + 4,
        };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut pt);
        }
        let (items, selected, ctrl_id): (Vec<String>, usize, usize) = if installed {
            let mut items = vec!["选择播放器…".to_string()];
            items.extend(self.players.iter().map(|p| p.name.clone()));
            let sel = self.rows[row_index].installed_index.min(items.len() - 1);
            (items, sel, row_index * 2 + 1)
        } else {
            let items = vec![
                "电影和电视".to_string(),
                "自定义播放器".to_string(),
                "系统默认".to_string(),
                "未配置".to_string(),
            ];
            let sel = self.rows[row_index].target.index();
            (items, sel, row_index * 2)
        };
        let min_w = (field.w * s).round() as i32;
        let popup = crate::widgets::PopupList::new(
            self.shared.clone(),
            self.hwnd,
            self.dpi,
            items,
            selected,
            ctrl_id,
            pt.x,
            pt.y,
            min_w,
        );
        popup.show();
    }

    fn handle_popup_select(&mut self, ctrl_id: usize, index: usize) {
        let row_index = ctrl_id / 2;
        let installed = ctrl_id % 2 == 1;
        if row_index >= self.rows.len() {
            return;
        }
        if installed {
            if index == 0 {
                return;
            }
            if let Some(p) = self.players.get(index - 1) {
                let exe = p.exe_path.clone();
                self.rows[row_index].installed_index = index;
                self.rows[row_index].target = PlayerTarget::Custom;
                let edit = self.rows[row_index].edit_exe;
                unsafe {
                    set_window_text(edit, &exe);
                }
            }
        } else if let Some(t) = PlayerTarget::from_index(index) {
            self.rows[row_index].target = t;
        }
        self.layout_edits();
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn click(&mut self, hit: &SHit) {
        match hit {
            SHit::Close => {
                let h = self.hwnd;
                unsafe {
                    let _ = DestroyWindow(h);
                }
            }
            SHit::Nav(i) => {
                if self.page != *i {
                    self.page = *i;
                    self.scroll = 0.0;
                    self.list_scroll = 0.0;
                    self.hover = None;
                    self.layout_edits();
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
            }
            SHit::TargetDrop(i) => self.open_dropdown(*i, false),
            SHit::InstalledDrop(i) => self.open_dropdown(*i, true),
            SHit::Browse(i) => {
                if let Some(exe) = pick_exe_file(self.hwnd, "选择播放器程序") {
                    if let Some(row) = self.rows.get_mut(*i) {
                        row.target = PlayerTarget::Custom;
                        let edit = row.edit_exe;
                        unsafe {
                            set_window_text(edit, &exe);
                        }
                    }
                    self.layout_edits();
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
            }
            SHit::AddPlayer => {
                if let Some(exe) =
                    pick_exe_file(self.hwnd, "选择播放器主程序（绿色版请直接定位到解压目录）")
                {
                    let default_name = stem(&exe);
                    let Some(name) = prompt_text(
                        &self.shared,
                        self.hwnd,
                        "添加播放器",
                        "播放器名称",
                        &default_name,
                    ) else {
                        return;
                    };
                    let name = if name.trim().is_empty() {
                        default_name
                    } else {
                        name.trim().to_string()
                    };
                    let full = scanner::full_path(&exe);
                    {
                        let mut settings = self.shared.settings.borrow_mut();
                        settings
                            .custom_players
                            .retain(|c| !c.exe_path.eq_ignore_ascii_case(&full));
                        settings.custom_players.push(CustomPlayer {
                            name,
                            exe_path: full,
                        });
                        settings.save();
                    }
                    self.reload_players(false);
                    self.rebuild_rows(true);
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
            }
            SHit::Rescan => {
                self.reload_players(true);
                self.rebuild_rows(true);
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
            }
            SHit::RemovePlayer(i) => {
                let Some(p) = self.players.get(*i).cloned() else {
                    return;
                };
                if !p.is_custom {
                    return;
                }
                {
                    let mut settings = self.shared.settings.borrow_mut();
                    settings
                        .custom_players
                        .retain(|c| !c.exe_path.eq_ignore_ascii_case(&p.exe_path));
                    settings.save();
                }
                self.reload_players(false);
                self.rebuild_rows(true);
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
            }
            SHit::RegisterDefault => {
                match shell::register_default() {
                    Ok(()) => {
                        self.refresh_status();
                        unsafe {
                            msg_info(
                                self.hwnd,
                                "注册完成！接下来系统会打开「默认应用」设置页：\n\n方式一（推荐）：在列表中找到「编码路由播放器」，点击后选择要接管的视频格式；\n方式二：按文件类型指定默认应用，将 .mp4/.mkv 等设为「编码路由播放器」。\n\n注册后双击视频将由后台常驻进程直接分流，并在右下角显示结果小卡片。",
                                "设为默认打开方式",
                            );
                        }
                        let _ = shell::open_default_apps_settings();
                    }
                    Err(e) => unsafe {
                        msg_error(self.hwnd, &format!("注册失败: {}", e), "错误");
                    },
                }
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
            }
            SHit::UnregisterDefault => {
                match shell::unregister_default() {
                    Ok(()) => self.refresh_status(),
                    Err(e) => unsafe {
                        msg_error(self.hwnd, &format!("取消注册失败: {}", e), "错误");
                    },
                }
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
            }
            SHit::InstallThumb => {
                match shell::install_thumbnails() {
                    Ok(()) => {
                        self.refresh_status();
                        unsafe {
                            msg_info(
                                self.hwnd,
                                "缩略图扩展已安装。资源管理器会优先显示内嵌封面，其次抽取视频首帧，无法解码时显示编码占位卡片。\n\n若图标没有立即变化，请重启资源管理器（任务管理器 → Windows 资源管理器 → 重新启动）。",
                                "安装成功",
                            );
                        }
                    }
                    Err(e) => unsafe {
                        msg_error(self.hwnd, &format!("安装失败: {}", e), "错误");
                    },
                }
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
            }
            SHit::UninstallThumb => {
                match shell::uninstall_thumbnails() {
                    Ok(()) => self.refresh_status(),
                    Err(e) => unsafe {
                        msg_error(self.hwnd, &format!("卸载失败: {}", e), "错误");
                    },
                }
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
            }
            SHit::ToggleAutostart => {
                let new_state = !shell::autostart_enabled();
                if let Err(e) = shell::set_autostart(new_state) {
                    unsafe {
                        msg_error(self.hwnd, &format!("设置开机自启动失败: {}", e), "错误");
                    }
                }
                self.refresh_status();
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
            }
            SHit::Reset => {
                let yes = unsafe {
                    msg_confirm(
                        self.hwnd,
                        "确定恢复默认？\n\nH.264 / WMV → 电影和电视；其余编码（电影和电视无法播放）→ 未配置，打开时再选择播放器。",
                        "恢复默认",
                    )
                };
                if yes {
                    {
                        let mut settings = self.shared.settings.borrow_mut();
                        settings.rules.clear();
                        settings.ensure_defaults();
                    }
                    self.rebuild_rows(false);
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
            }
            SHit::Save => self.save_and_close(),
        }
    }

    fn save_and_close(&mut self) {
        // 校验并写入规则
        let mut rules: Vec<(String, CodecRule)> = Vec::new();
        for row in &self.rows {
            let exe = unsafe { window_text(row.edit_exe) }.trim().to_string();
            let args = unsafe { window_text(row.edit_args) };
            if row.target == PlayerTarget::Custom && !exe.is_empty() && !Path::new(&exe).is_file() {
                unsafe {
                    msg_warn(
                        self.hwnd,
                        &format!(
                            "{} 的播放器路径不存在：\n{}",
                            codec_display_name(&row.codec),
                            exe
                        ),
                        "路径无效",
                    );
                }
                return;
            }
            rules.push((
                row.codec.clone(),
                CodecRule {
                    target: row.target,
                    exe_path: exe,
                    arguments: if args.trim().is_empty() {
                        "\"{file}\"".to_string()
                    } else {
                        args
                    },
                },
            ));
        }
        {
            let mut settings = self.shared.settings.borrow_mut();
            for (codec, rule) in rules {
                settings.rules.insert(codec, rule);
            }
            // 自动填充：用户配置了自定义播放器时，所有「未配置」的编码自动跟随该播放器
            let donor = settings
                .rules
                .values()
                .find(|r| {
                    r.target == PlayerTarget::Custom
                        && !r.exe_path.trim().is_empty()
                        && Path::new(&r.exe_path).is_file()
                })
                .cloned();
            if let Some(donor) = donor {
                let mut filled = 0;
                for r in settings.rules.values_mut() {
                    if r.target == PlayerTarget::Unconfigured {
                        r.target = PlayerTarget::Custom;
                        r.exe_path = donor.exe_path.clone();
                        r.arguments = donor.arguments.clone();
                        filled += 1;
                    }
                }
                if filled > 0 {
                    self.scan_status = format!(
                        "已自动将 {} 个未配置编码设为 {}",
                        filled,
                        stem(&donor.exe_path)
                    );
                }
            }
            settings.save();
        }
        let h = self.hwnd;
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

fn draw_dropdown(r: &mut Renderer, rect: Rect, label: &str, hover: bool, font: f32) {
    r.fill_round(rect.x, rect.y, rect.w, rect.h, 8.0, INPUT_BG);
    r.stroke_round(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        8.0,
        if hover { ACCENT } else { STROKE2 },
        1.0,
    );
    r.text_line(
        Rect::new(rect.x + 10.0, rect.y, rect.w - 34.0, rect.h),
        label,
        font,
        W_REGULAR,
        TEXT,
        Align::Left,
    );
    draw_chevron_down(
        r,
        rect.right() - 16.0,
        rect.cy(),
        8.0,
        if hover { TEXT } else { DIM },
        1.5,
    );
}

impl WindowHandler for SettingsWindow {
    fn set_hwnd(&mut self, hwnd: HWND) {
        self.hwnd = hwnd;
        let ptr = self as *mut SettingsWindow as isize;
        self.shared.settings_ptr.set(ptr);
    }
    fn hwnd(&self) -> HWND {
        self.hwnd
    }
    fn on_destroy(&mut self) {
        if self.shared.settings_ptr.get() == self as *mut SettingsWindow as isize {
            self.shared.settings_ptr.set(0);
        }
        self.renderer = None;
        // 与原版一致：关闭设置窗口时保存一次（已应用的改动），并恢复主窗口
        self.shared.settings.borrow().save();
        let main = hwnd_from_isize(self.shared.main_ptr.get());
        if hwnd_is_valid(main) {
            unsafe {
                let _ = EnableWindow(main, true);
                let _ = SetForegroundWindow(main);
                let _ = InvalidateRect(main, None, false);
            }
        }
    }

    fn handle(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let scale = self.dpi / 96.0;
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
                        (*mmi).ptMinTrackSize.y = (580.0 * s) as i32;
                    }
                }
                LRESULT(0)
            }
            WM_CREATE => {
                self.dpi = dpi_of(self.hwnd);
                self.rounded = apply_window_chrome(self.hwnd, true);
                let big = hwnd_from_isize(self.shared.icon_big.get());
                unsafe {
                    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_SETICON};
                    let _ = SendMessageW(self.hwnd, WM_SETICON, WPARAM(1), LPARAM(big.0 as isize));
                }
                self.reload_players(false);
                self.refresh_status();
                self.rebuild_rows(false);
                // 禁用主窗口（模态感）
                let main = hwnd_from_isize(self.shared.main_ptr.get());
                if hwnd_is_valid(main) {
                    unsafe {
                        let _ = EnableWindow(main, false);
                    }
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
                let rect = lparam.0 as *const RECT;
                if !rect.is_null() {
                    unsafe {
                        let rc = *rect;
                        let _ = SetWindowPos(
                            self.hwnd,
                            None::<&HWND>,
                            rc.left,
                            rc.top,
                            rc.right - rc.left,
                            rc.bottom - rc.top,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                }
                self.layout_edits();
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
                LRESULT(0)
            }
            WM_SIZE => {
                let (pw, ph) = unsafe { client_size(self.hwnd) };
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
            WM_CTLCOLOREDIT => unsafe { ctlcolor_edit(wparam, INPUT_BG, TEXT) },
            WM_COMMAND => {
                let hi = ((wparam.0 >> 16) & 0xFFFF) as u32;
                // EN_SETFOCUS = 0x0100, EN_KILLFOCUS = 0x0200：重绘输入框边框高亮
                if hi == 0x0100 || hi == 0x0200 {
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
                LRESULT(0)
            }
            POPUP_SELECT_MSG => {
                let ctrl_id = wparam.0;
                let index = lparam.0 as usize;
                self.handle_popup_select(ctrl_id, index);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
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
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / scale;
                if let Some(h) = self.hit_at(x, y) {
                    self.pressed = Some(h);
                    unsafe {
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                } else if y < TITLEBAR_H {
                    unsafe { begin_caption_drag(self.hwnd) };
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
                    if hwnd_is_valid(self.hwnd) {
                        unsafe {
                            let _ = InvalidateRect(self.hwnd, None, false);
                        }
                    }
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                match self.page {
                    1 => {
                        let view_h = (self.last_h - TITLEBAR_H - BOTTOM_H - 150.0).max(100.0);
                        let content_h = self.players.len() as f32 * 52.0;
                        let max_s = (content_h - view_h).max(0.0);
                        self.list_scroll =
                            (self.list_scroll - delta as f32 / 120.0 * 52.0).clamp(0.0, max_s);
                    }
                    _ => {
                        let max_s = self.max_scroll();
                        self.scroll = (self.scroll - delta as f32 / 120.0 * 64.0).clamp(0.0, max_s);
                        self.layout_edits();
                    }
                }
                unsafe {
                    let _ = InvalidateRect(self.hwnd, None, false);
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

// ---------- 对外接口 ----------

pub fn show(shared: &Shared) {
    if shared.settings_ptr.get() != 0 {
        // 已打开：激活即可
        let sw = unsafe { &*(shared.settings_ptr.get() as *const SettingsWindow) };
        let h = sw.hwnd;
        unsafe {
            let _ = ShowWindow(h, SW_SHOW);
            let _ = SetForegroundWindow(h);
        }
        return;
    }
    let state = SettingsWindow::new(shared.clone());
    unsafe {
        let ex = windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0x0000_0008); // WS_EX_TOOLWINDOW
        let Some(hwnd) = create_window(
            "CodecRouterPlayer.Settings",
            "设置 - 编码路由播放器",
            ex,
            frameless_style(),
            0,
            0,
            920,
            680,
            None,
            state,
        ) else {
            return;
        };
        let dpi = dpi_of(hwnd);
        let s = dpi / 96.0;
        // 居中到主窗口（若可见），否则屏幕居中
        let main = hwnd_from_isize(shared.main_ptr.get());
        let w_px = (920.0 * s) as i32;
        let h_px = (680.0 * s) as i32;
        if hwnd_is_valid(main) {
            let mut rc = RECT::default();
            let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(main, &mut rc);
            let x = rc.left + ((rc.right - rc.left) - w_px) / 2;
            let y = rc.top + ((rc.bottom - rc.top) - h_px) / 2;
            let _ = SetWindowPos(
                hwnd,
                None::<&HWND>,
                x,
                y,
                w_px,
                h_px,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        } else {
            center_on_screen(hwnd, w_px, h_px);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}
