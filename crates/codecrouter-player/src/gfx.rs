//! Direct2D + DirectWrite 渲染封装：圆角卡片、渐变、文字（含省略号/换行/对齐）与测量。

#![allow(dead_code)]

use crate::theme::*;
use std::collections::HashMap;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F,
    D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1GradientStopCollection, ID2D1HwndRenderTarget,
    ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_ALIASED, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_GAMMA_2_2, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteInlineObject, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VAlign {
    Top,
    Middle,
}

/// 进程内共享的 D2D/DWrite 工厂。
#[derive(Clone)]
pub struct Factories {
    pub d2d: ID2D1Factory,
    pub dwrite: IDWriteFactory,
}

impl Factories {
    pub fn new() -> Option<Self> {
        unsafe {
            let d2d: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            Some(Self { d2d, dwrite })
        }
    }
}

fn cf(color: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((color >> 16) & 0xFF) as f32 / 255.0,
        g: ((color >> 8) & 0xFF) as f32 / 255.0,
        b: (color & 0xFF) as f32 / 255.0,
        a: ((color >> 24) & 0xFF) as f32 / 255.0,
    }
}

fn rr(x: f32, y: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        },
        radiusX: r,
        radiusY: r,
    }
}

/// 每个窗口一个渲染器（随窗口显示/隐藏创建与释放，隐藏时不占 GPU 资源）。
pub struct Renderer {
    fac: Factories,
    rt: ID2D1HwndRenderTarget,
    pub dpi: f32,
    brushes: HashMap<u32, ID2D1SolidColorBrush>,
    formats: HashMap<u64, IDWriteTextFormat>,
    ellipsis: HashMap<u64, IDWriteInlineObject>,
    grads: HashMap<u64, ID2D1GradientStopCollection>,
}

impl Renderer {
    pub fn new(fac: &Factories, hwnd: HWND, dpi: f32) -> Option<Self> {
        unsafe {
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                // 软件光栅化：界面很小，重绘极少；不创建 D3D 设备，常驻内存与低配设备占用更低
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: dpi,
                dpiY: dpi,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: (rc.right - rc.left).max(1) as u32,
                    height: (rc.bottom - rc.top).max(1) as u32,
                },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            let rt = fac.d2d.CreateHwndRenderTarget(&props, &hprops).ok()?;
            Some(Self {
                fac: fac.clone(),
                rt,
                dpi,
                brushes: HashMap::new(),
                formats: HashMap::new(),
                ellipsis: HashMap::new(),
                grads: HashMap::new(),
            })
        }
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        let size = D2D_SIZE_U {
            width: w.max(1),
            height: h.max(1),
        };
        unsafe {
            let _ = self.rt.Resize(&size);
        }
    }

    pub fn set_dpi(&mut self, dpi: f32) {
        self.dpi = dpi;
        unsafe {
            self.rt.SetDpi(dpi, dpi);
        }
    }

    pub fn begin(&mut self) {
        unsafe {
            let _ = self.rt.BeginDraw();
        }
    }

    pub fn clear(&mut self, color: u32) {
        let c = cf(color);
        unsafe {
            let _ = self.rt.Clear(Some(&c));
        }
    }

    /// 返回 false 表示需要重建渲染目标（D2DERR_RECREATE_TARGET）。
    pub fn end(&mut self) -> bool {
        unsafe { self.rt.EndDraw(None, None).is_ok() }
    }

    /// 设备像素缩放比（96 DPI = 1.0）。
    #[inline]
    fn scale(&self) -> f32 {
        self.dpi / 96.0
    }

    /// 把 DIP 坐标吸附到设备像素网格，避免填充边缘出现半透明毛边。
    #[inline]
    fn snap(&self, v: f32) -> f32 {
        let s = self.scale();
        (v * s).round() / s
    }

    /// 吸附矩形四边到设备像素网格。
    fn snap_box(&self, x: f32, y: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
        let x0 = self.snap(x);
        let y0 = self.snap(y);
        let x1 = self.snap(x + w);
        let y1 = self.snap(y + h);
        (x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }

    /// 把线宽换算成整数设备像素（发丝线恒为 1 设备像素）。
    #[inline]
    fn snap_width(&self, width: f32) -> f32 {
        let s = self.scale();
        (width * s).round().max(1.0) / s
    }

    fn brush(&mut self, color: u32) -> Option<ID2D1SolidColorBrush> {
        if let Some(b) = self.brushes.get(&color) {
            return Some(b.clone());
        }
        let c = cf(color);
        let b = unsafe { self.rt.CreateSolidColorBrush(&c, None).ok()? };
        self.brushes.insert(color, b.clone());
        Some(b)
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        let (x, y, w, h) = self.snap_box(x, y, w, h);
        let Some(b) = self.brush(color) else {
            return;
        };
        let r = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        unsafe {
            self.rt.FillRectangle(&r, &b);
        }
    }

    pub fn fill_round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        let (x, y, w, h) = self.snap_box(x, y, w, h);
        let Some(b) = self.brush(color) else {
            return;
        };
        let rect = rr(x, y, w, h, r);
        unsafe {
            self.rt.FillRoundedRectangle(&rect, &b);
        }
    }

    pub fn stroke_round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32, width: f32) {
        let (x, y, w, h) = self.snap_box(x, y, w, h);
        let width = self.snap_width(width);
        let Some(b) = self.brush(color) else {
            return;
        };
        let rect = rr(
            x + width / 2.0,
            y + width / 2.0,
            (w - width).max(0.0),
            (h - width).max(0.0),
            (r - width / 2.0).max(0.0),
        );
        unsafe {
            self.rt.DrawRoundedRectangle(&rect, &b, width, None);
        }
    }

    pub fn fill_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, color: u32) {
        let Some(b) = self.brush(color) else {
            return;
        };
        let e = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: rx,
            radiusY: ry,
        };
        unsafe {
            self.rt.FillEllipse(&e, &b);
        }
    }

    pub fn stroke_ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, color: u32, width: f32) {
        let Some(b) = self.brush(color) else {
            return;
        };
        let e = D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: rx,
            radiusY: ry,
        };
        unsafe {
            self.rt.DrawEllipse(&e, &b, width, None);
        }
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, color: u32, width: f32) {
        let Some(b) = self.brush(color) else {
            return;
        };
        let width = self.snap_width(width);
        let (x1, y1, x2, y2) = if (y1 - y2).abs() < 0.01 {
            // 水平线：纵向对齐设备像素
            let y = self.snap(y1) + width / 2.0;
            (self.snap(x1), y, self.snap(x2), y)
        } else if (x1 - x2).abs() < 0.01 {
            let x = self.snap(x1) + width / 2.0;
            (x, self.snap(y1), x, self.snap(y2))
        } else {
            (x1, y1, x2, y2)
        };
        unsafe {
            self.rt.DrawLine(
                D2D_POINT_2F { x: x1, y: y1 },
                D2D_POINT_2F { x: x2, y: y2 },
                &b,
                width,
                None,
            );
        }
    }

    /// 窗口发丝边框：精确 1 设备像素，`radius > 0` 时画圆角（Win11 圆角窗口用），
    /// 否则画直角（Win10 方形窗口用）。
    pub fn window_border(&mut self, w: f32, h: f32, radius: f32, color: u32) {
        let s = self.scale();
        let width = 1.0 / s; // 恰好 1 个设备像素
        if radius > 0.0 {
            let Some(b) = self.brush(color) else {
                return;
            };
            // 圆角描边：路径向内缩进半个线宽，线宽 1 设备像素
            let rect = rr(
                width / 2.0,
                width / 2.0,
                w - width,
                h - width,
                (radius - width / 2.0).max(0.0),
            );
            unsafe {
                self.rt.DrawRoundedRectangle(&rect, &b, width, None);
            }
        } else {
            self.fill_rect(0.0, 0.0, w, width, color);
            self.fill_rect(0.0, h - width, w, width, color);
            self.fill_rect(0.0, 0.0, width, h, color);
            self.fill_rect(w - width, 0.0, width, h, color);
        }
    }

    pub fn push_clip(&mut self, x: f32, y: f32, w: f32, h: f32) {
        let r = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        unsafe {
            self.rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED);
        }
    }

    pub fn pop_clip(&mut self) {
        unsafe {
            self.rt.PopAxisAlignedClip();
        }
    }

    fn grad_collection(&mut self, c1: u32, c2: u32) -> Option<ID2D1GradientStopCollection> {
        let key = ((c1 as u64) << 32) | c2 as u64;
        if let Some(g) = self.grads.get(&key) {
            return Some(g.clone());
        }
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: cf(c1),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: cf(c2),
            },
        ];
        let coll = unsafe {
            self.rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .ok()?
        };
        self.grads.insert(key, coll.clone());
        Some(coll)
    }

    fn linear_brush(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        c1: u32,
        c2: u32,
        horizontal: bool,
    ) -> Option<windows::Win32::Graphics::Direct2D::ID2D1LinearGradientBrush> {
        let coll = self.grad_collection(c1, c2)?;
        let (p0, p1) = if horizontal {
            (
                D2D_POINT_2F { x, y: y + h / 2.0 },
                D2D_POINT_2F {
                    x: x + w,
                    y: y + h / 2.0,
                },
            )
        } else {
            (D2D_POINT_2F { x, y }, D2D_POINT_2F { x: x + w, y: y + h })
        };
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: p0,
            endPoint: p1,
        };
        unsafe { self.rt.CreateLinearGradientBrush(&props, None, &coll).ok() }
    }

    /// 渐变填充圆角矩形（默认左上→右下对角；horizontal=true 时从左到右）。
    pub fn fill_round_grad(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        c1: u32,
        c2: u32,
        horizontal: bool,
    ) {
        let (x, y, w, h) = self.snap_box(x, y, w, h);
        if let Some(br) = self.linear_brush(x, y, w, h, c1, c2, horizontal) {
            let rect = rr(x, y, w, h, r);
            unsafe {
                self.rt.FillRoundedRectangle(&rect, &br);
            }
        }
    }

    pub fn fill_rect_grad(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        c1: u32,
        c2: u32,
        horizontal: bool,
    ) {
        let (x, y, w, h) = self.snap_box(x, y, w, h);
        if let Some(br) = self.linear_brush(x, y, w, h, c1, c2, horizontal) {
            let rect = D2D_RECT_F {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            unsafe {
                self.rt.FillRectangle(&rect, &br);
            }
        }
    }

    pub fn stroke_round_grad(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        c1: u32,
        c2: u32,
        width: f32,
    ) {
        let (x, y, w, h) = self.snap_box(x, y, w, h);
        let width = self.snap_width(width);
        if let Some(br) = self.linear_brush(x, y, w, h, c1, c2, true) {
            let rect = rr(
                x + width / 2.0,
                y + width / 2.0,
                (w - width).max(0.0),
                (h - width).max(0.0),
                (r - width / 2.0).max(0.0),
            );
            unsafe {
                self.rt.DrawRoundedRectangle(&rect, &br, width, None);
            }
        }
    }

    // ---------- 文字 ----------

    fn fmt_key(size: f32, weight: u16, align: Align, valign: VAlign, wrap: bool) -> u64 {
        let mut k = (size * 10.0).round() as u64;
        k |= (weight as u64) << 16;
        k |= (align as u64) << 28;
        k |= (valign as u64) << 30;
        k |= (wrap as u64) << 32;
        k
    }

    fn text_format(
        &mut self,
        size: f32,
        weight: u16,
        align: Align,
        valign: VAlign,
        wrap: bool,
    ) -> Option<IDWriteTextFormat> {
        let key = Self::fmt_key(size, weight, align, valign, wrap);
        if let Some(f) = self.formats.get(&key) {
            return Some(f.clone());
        }
        let family: Vec<u16> = FONT_FAMILY
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let locale: Vec<u16> = "zh-cn".encode_utf16().chain(std::iter::once(0)).collect();
        let f = unsafe {
            self.fac
                .dwrite
                .CreateTextFormat(
                    PCWSTR(family.as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT(weight as i32),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    PCWSTR(locale.as_ptr()),
                )
                .ok()?
        };
        let ta: DWRITE_TEXT_ALIGNMENT = match align {
            Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        };
        let pa: DWRITE_PARAGRAPH_ALIGNMENT = match valign {
            VAlign::Top => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            VAlign::Middle => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        };
        unsafe {
            let _ = f.SetTextAlignment(ta);
            let _ = f.SetParagraphAlignment(pa);
            let _ = f.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            });
        }
        self.formats.insert(key, f.clone());
        Some(f)
    }

    fn ellipsis_sign(&mut self, size: f32, weight: u16) -> Option<IDWriteInlineObject> {
        let key = Self::fmt_key(size, weight, Align::Left, VAlign::Top, false);
        if let Some(s) = self.ellipsis.get(&key) {
            return Some(s.clone());
        }
        let f = self.text_format(size, weight, Align::Left, VAlign::Top, false)?;
        let sign = unsafe { self.fac.dwrite.CreateEllipsisTrimmingSign(&f).ok()? };
        self.ellipsis.insert(key, sign.clone());
        Some(sign)
    }

    /// 在矩形内绘制文字。wrap=false 且 ellipsis=true 时超宽自动显示省略号。
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        r: Rect,
        s: &str,
        size: f32,
        weight: u16,
        color: u32,
        align: Align,
        valign: VAlign,
        wrap: bool,
        ellipsis: bool,
    ) {
        if s.is_empty() || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let Some(format) = self.text_format(size, weight, align, valign, wrap) else {
            return;
        };
        let utf16: Vec<u16> = s.encode_utf16().collect();
        let Ok(layout) = (unsafe { self.fac.dwrite.CreateTextLayout(&utf16, &format, r.w, r.h) })
        else {
            return;
        };
        if !wrap && ellipsis {
            if let Some(sign) = self.ellipsis_sign(size, weight) {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                unsafe {
                    let _ = layout.SetTrimming(&trimming, &sign);
                }
            }
        }
        let Some(b) = self.brush(color) else {
            return;
        };
        unsafe {
            self.rt.DrawTextLayout(
                D2D_POINT_2F { x: r.x, y: r.y },
                &layout,
                &b,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
    }

    /// 填充多边形（用于播放三角、箭头、勾选等小图形）。
    pub fn fill_polygon(&mut self, pts: &[(f32, f32)], color: u32) {
        if pts.len() < 3 {
            return;
        }
        unsafe {
            let Ok(geo) = self.fac.d2d.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geo.Open() else {
                return;
            };
            sink.BeginFigure(
                D2D_POINT_2F {
                    x: pts[0].0,
                    y: pts[0].1,
                },
                windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_FILLED,
            );
            for (x, y) in pts.iter().skip(1) {
                sink.AddLine(D2D_POINT_2F { x: *x, y: *y });
            }
            sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_err() {
                return;
            }
            let Some(b) = self.brush(color) else {
                return;
            };
            self.rt.FillGeometry(&geo, &b, None);
        }
    }

    /// 单行文字（左对齐、垂直居中、超宽省略号）的便捷封装。
    pub fn text_line(
        &mut self,
        r: Rect,
        s: &str,
        size: f32,
        weight: u16,
        color: u32,
        align: Align,
    ) {
        self.text(
            r,
            s,
            size,
            weight,
            color,
            align,
            VAlign::Middle,
            false,
            true,
        );
    }

    /// 测量单行文字宽度（DIP）。
    pub fn measure(&mut self, s: &str, size: f32, weight: u16) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        let Some(format) = self.text_format(size, weight, Align::Left, VAlign::Top, false) else {
            return 0.0;
        };
        let utf16: Vec<u16> = s.encode_utf16().collect();
        let Ok(layout): Result<IDWriteTextLayout, _> = (unsafe {
            self.fac
                .dwrite
                .CreateTextLayout(&utf16, &format, 100000.0, 1000.0)
        }) else {
            return 0.0;
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = layout.GetMetrics(&mut m);
        }
        m.widthIncludingTrailingWhitespace
    }
}
