//! HBITMAP 构造与尺寸计算（32bpp 顶向下 DIB，预乘 ARGB）。

use std::ffi::c_void;
use windows::Win32::Graphics::Gdi::{
    CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
    HGDIOBJ, RGBQUAD,
};

/// 把预乘 ARGB 的 BGRA 像素（长度 w*h*4，行主序，顶向下）包装成 HBITMAP。
pub fn hbitmap_from_bgra(w: u32, h: u32, pixels: &[u8]) -> Option<HBITMAP> {
    if w == 0 || h == 0 || pixels.len() < (w as usize) * (h as usize) * 4 {
        return None;
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [RGBQUAD::default(); 1],
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let hbmp = unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if bits.is_null() {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
        }
        return None;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(
            pixels.as_ptr(),
            bits as *mut u8,
            (w as usize) * (h as usize) * 4,
        );
    }
    Some(hbmp)
}

/// 等比缩放到不超过 cx（不放大）。
pub fn fit_size(w: u32, h: u32, cx: u32) -> (u32, u32) {
    if w == 0 || h == 0 || cx == 0 {
        return (0, 0);
    }
    let scale = ((cx as f64 / w as f64).min(cx as f64 / h as f64)).min(1.0);
    let tw = ((w as f64 * scale).round() as u32).max(1);
    let th = ((h as f64 * scale).round() as u32).max(1);
    (tw, th)
}
