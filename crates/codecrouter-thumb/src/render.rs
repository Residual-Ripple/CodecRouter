//! 占位缩略图：没有内嵌封面、也无法解码出画面时，生成一张带编码标识的品牌卡片。
//! 用 Direct2D + DirectWrite 渲染到 WIC 位图，风格与主程序「Prism」一致。

use crate::bitmap::hbitmap_from_bgra;
use std::sync::OnceLock;
use windows::core::PCWSTR;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Brush, ID2D1Factory, ID2D1GradientStopCollection, ID2D1RenderTarget,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

const INDIGO: u32 = 0xFF527A43;
const AQUA: u32 = 0xFF6F965C;
const CARD_TOP: u32 = 0xFF24281F;
const CARD_BOTTOM: u32 = 0xFF13160F;
const CARD_BORDER: u32 = 0xFF3A4132;
const TEXT: u32 = 0xFFF3F4EE;
const DIM: u32 = 0xFFA0A899;

fn cf(color: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((color >> 16) & 0xFF) as f32 / 255.0,
        g: ((color >> 8) & 0xFF) as f32 / 255.0,
        b: (color & 0xFF) as f32 / 255.0,
        a: ((color >> 24) & 0xFF) as f32 / 255.0,
    }
}

/// UTF-16 + NUL 终止（DWrite 的 family / locale 参数都要求以 0 结尾）。
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 编码短标签（占位卡片主文字）。
pub fn codec_short(codec: &str) -> &'static str {
    match codec {
        "HEVC" => "HEVC",
        "H264" => "H.264",
        "AV1" => "AV1",
        "VP9" => "VP9",
        "VP8" => "VP8",
        "MPEG4" => "MPEG-4",
        "MPEG2" => "MPEG-2",
        "MPEG1" => "MPEG-1",
        "WMV" => "WMV",
        "H263" => "H.263",
        "VP6" => "VP6",
        "REAL" => "RealVideo",
        "THEORA" => "Theora",
        "SCREEN" => "Screen",
        _ => "VIDEO",
    }
}

struct Ctx<'a> {
    rt: &'a ID2D1RenderTarget,
}

impl<'a> Ctx<'a> {
    fn solid(
        &self,
        color: u32,
    ) -> Option<windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush> {
        unsafe { self.rt.CreateSolidColorBrush(&cf(color), None).ok() }
    }

    fn grad(
        &self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        c1: u32,
        c2: u32,
    ) -> Option<windows::Win32::Graphics::Direct2D::ID2D1LinearGradientBrush> {
        unsafe {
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
            let coll: ID2D1GradientStopCollection = self
                .rt
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .ok()?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: x0, y: y0 },
                endPoint: D2D_POINT_2F { x: x1, y: y1 },
            };
            self.rt.CreateLinearGradientBrush(&props, None, &coll).ok()
        }
    }

    fn stroke_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32, width: f32) {
        if let Some(b) = self.solid(color) {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: x + width / 2.0,
                    top: y + width / 2.0,
                    right: x + w - width / 2.0,
                    bottom: y + h - width / 2.0,
                },
                radiusX: (r - width / 2.0).max(0.0),
                radiusY: (r - width / 2.0).max(0.0),
            };
            unsafe {
                self.rt.DrawRoundedRectangle(&rr, &b, width, None);
            }
        }
    }

    fn fill_round_grad(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c1: u32, c2: u32) {
        if let Some(b) = self.grad(x, y, x + w, y + h, c1, c2) {
            let rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: x,
                    top: y,
                    right: x + w,
                    bottom: y + h,
                },
                radiusX: r,
                radiusY: r,
            };
            unsafe {
                self.rt.FillRoundedRectangle(&rr, &b);
            }
        }
    }

    fn stroke_ellipse_grad(&self, cx: f32, cy: f32, r: f32, c1: u32, c2: u32, width: f32) {
        if let Some(b) = self.grad(cx - r, cy - r, cx + r, cy + r, c1, c2) {
            let e = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            };
            unsafe {
                self.rt.DrawEllipse(&e, &b, width, None);
            }
        }
    }

    fn fill_triangle(&self, fac: &ID2D1Factory, pts: [(f32, f32); 3], color: u32) {
        let Some(b) = self.solid(color) else {
            return;
        };
        unsafe {
            let Ok(g) = fac.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = g.Open() else { return };
            sink.BeginFigure(
                D2D_POINT_2F {
                    x: pts[0].0,
                    y: pts[0].1,
                },
                windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_FILLED,
            );
            sink.AddLine(D2D_POINT_2F {
                x: pts[1].0,
                y: pts[1].1,
            });
            sink.AddLine(D2D_POINT_2F {
                x: pts[2].0,
                y: pts[2].1,
            });
            sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_err() {
                return;
            }
            self.rt.FillGeometry(&g, &b, None);
        }
    }
}

/// 进程级 D2D / DWrite / WIC 工厂缓存：避免重复创建，也避免共享工厂被提前释放。
struct Gfx {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    wic: IWICImagingFactory,
}

unsafe impl Send for Gfx {}
unsafe impl Sync for Gfx {}

static GFX: OnceLock<Option<Gfx>> = OnceLock::new();

fn gfx() -> Option<&'static Gfx> {
    GFX.get_or_init(|| unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()?;
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        Some(Gfx { d2d, dwrite, wic })
    })
    .as_ref()
}

/// 生成占位缩略图（S×S，预乘 ARGB）。
pub fn placeholder_bitmap(
    codec: &str,
    container: &str,
    cx: u32,
) -> Option<windows::Win32::Graphics::Gdi::HBITMAP> {
    let s = cx.clamp(16, 1024) as f32;
    unsafe {
        let g = gfx()?;
        let bmp = g
            .wic
            .CreateBitmap(cx, cx, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)
            .ok()?;
        let d2d = &g.d2d;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let rt = d2d.CreateWicBitmapRenderTarget(&bmp, &props).ok()?;
        let dw = &g.dwrite;

        rt.BeginDraw();
        rt.Clear(None);

        let c = Ctx { rt: &rt };
        let radius = s * 0.115;
        // 背景：深石墨渐变 + 发丝描边
        c.fill_round_grad(0.0, 0.0, s, s, radius, CARD_TOP, CARD_BOTTOM);
        c.stroke_round(0.0, 0.0, s, s, radius, CARD_BORDER, (s * 0.008).max(1.0));

        // 品牌环 + 播放三角
        let cy = s * 0.40;
        let ring_r = s * 0.185;
        let ring_w = (s * 0.030).max(1.5);
        c.stroke_ellipse_grad(s / 2.0, cy, ring_r, INDIGO, AQUA, ring_w);
        let tw = s * 0.145;
        let th = s * 0.165;
        let tri = [
            (s / 2.0 - tw * 0.42, cy - th * 0.55),
            (s / 2.0 - tw * 0.42, cy + th * 0.55),
            (s / 2.0 + tw * 0.58, cy),
        ];
        c.fill_triangle(d2d, tri, 0xFFFFFFFF);

        // 文字
        let family = wide("Microsoft YaHei UI");
        let locale = wide("zh-cn");
        let big = (s * 0.135).max(8.0);
        let small = (s * 0.085).max(7.0);
        draw_text(
            dw,
            &rt,
            codec,
            &family,
            &locale,
            big,
            700,
            TEXT,
            s / 2.0,
            s * 0.715,
            s * 0.9,
        );
        if s >= 84.0 {
            draw_text(
                dw,
                &rt,
                container,
                &family,
                &locale,
                small,
                400,
                DIM,
                s / 2.0,
                s * 0.845,
                s * 0.9,
            );
        }
        let _ = rt.EndDraw(None, None);

        let mut pixels = vec![0u8; (cx as usize) * (cx as usize) * 4];
        bmp.CopyPixels(std::ptr::null(), cx * 4, &mut pixels).ok()?;
        // 占位图不需要半透明：避免部分场景下被当成带透明度的图
        hbitmap_from_bgra(cx, cx, &pixels)
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_text(
    dw: &IDWriteFactory,
    rt: &ID2D1RenderTarget,
    text: &str,
    family: &[u16],
    locale: &[u16],
    size: f32,
    weight: i32,
    color: u32,
    cx: f32,
    cy: f32,
    box_w: f32,
) {
    let fmt: Result<IDWriteTextFormat, _> = dw.CreateTextFormat(
        PCWSTR(family.as_ptr()),
        None,
        DWRITE_FONT_WEIGHT(weight),
        DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_STRETCH_NORMAL,
        size,
        PCWSTR(locale.as_ptr()),
    );
    let Ok(fmt) = fmt else {
        return;
    };
    let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
    let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let layout: Result<IDWriteTextLayout, _> = dw.CreateTextLayout(&utf16, &fmt, box_w, size * 1.6);
    let Ok(layout) = layout else {
        return;
    };
    let x = cx - box_w / 2.0;
    let y = cy - size * 0.8;
    let brush = rt.CreateSolidColorBrush(&cf(color), None);
    let Ok(brush) = brush else {
        return;
    };
    let brush: ID2D1Brush = brush.into();
    rt.DrawTextLayout(
        D2D_POINT_2F { x, y },
        &layout,
        &brush,
        D2D1_DRAW_TEXT_OPTIONS_CLIP,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bright_bottom(bmp: windows::Win32::Graphics::Gdi::HBITMAP, s: i32) -> usize {
        use windows::Win32::Graphics::Gdi::{
            GetDC, GetDIBits, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
            RGBQUAD,
        };
        unsafe {
            let hdc = GetDC(None);
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: s,
                    biHeight: -s,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                bmiColors: [RGBQUAD::default(); 1],
            };
            let mut px = vec![0u8; (s * s * 4) as usize];
            let lines = GetDIBits(
                hdc,
                bmp,
                0,
                s as u32,
                Some(px.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            let _ = ReleaseDC(None, hdc);
            if lines == 0 {
                return 0;
            }
            // 文字区域：y ∈ [0.6s, 0.95s]
            let mut n = 0;
            for y in (s * 6 / 10)..(s * 95 / 100) {
                for x in 0..s {
                    let i = ((y * s + x) * 4) as usize;
                    let sum = px[i] as u32 + px[i + 1] as u32 + px[i + 2] as u32;
                    if sum > 360 {
                        n += 1;
                    }
                }
            }
            n
        }
    }

    #[test]
    fn placeholder_text_visible() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
        }
        for (codec, cont) in [
            ("HEVC", "MP4"),
            ("HEVC", "MKV"),
            ("H.264", "MP4"),
            ("AV1", "WEBM"),
            ("VIDEO", "MP4"),
        ] {
            let bmp = placeholder_bitmap(codec, cont, 256).expect("占位图生成失败");
            let n = bright_bottom(bmp, 256);
            eprintln!("{} / {} -> 文字亮像素 {}", codec, cont, n);
            assert!(n > 200, "{} / {} 占位图缺少文字（{} 像素）", codec, cont, n);
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::DeleteObject(
                    windows::Win32::Graphics::Gdi::HGDIOBJ(bmp.0),
                );
            }
        }
    }
}
