//! Media Foundation 首帧抽取：没有内嵌封面的视频用系统解码器解出画面作为缩略图。
//!
//! 覆盖 Windows 自带解码器的常见格式（H.264 / VP9 / WMV / MPEG-4 Part 2 / MPEG-2 等），
//! 取前若干帧中画面信息量最大的一帧，避免片头黑场；解码器缺失时安静返回 None。

use crate::bitmap::fit_size;
use std::sync::Once;
use windows::core::PCWSTR;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaType, IMFSample, IMFSourceReader, MFCreateAttributes, MFCreateMediaType,
    MFCreateSourceReaderFromURL, MFMediaType_Video, MFStartup, MFVideoFormat_NV12,
    MFVideoFormat_RGB32, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_MT_VIDEO_ROTATION, MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

static MF_INIT: Once = Once::new();

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn ensure_mf() -> bool {
    let mut ok = false;
    MF_INIT.call_once(|| {
        unsafe {
            // 调用线程可能已按 STA 初始化 COM，这里失败也无妨（MF 在 STA 下同样可用）
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            ok = MFStartup(MF_VERSION, 0).is_ok();
        }
    });
    ok
}

/// 解码结果：目标尺寸的 BGRA（不透明）。
pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

/// 从视频文件抽取一帧，缩放到不超过 cx 的尺寸。
pub fn extract_frame(path: &str, cx: u32) -> Option<Frame> {
    if !ensure_mf() {
        return None;
    }
    unsafe { extract_inner(path, cx) }
}

unsafe fn extract_inner(path: &str, cx: u32) -> Option<Frame> {
    let mut attrs: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut attrs, 4).ok()?;
    let attrs = attrs?;
    let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);

    let wpath = wide(path);
    let reader: IMFSourceReader =
        MFCreateSourceReaderFromURL(PCWSTR(wpath.as_ptr()), &attrs).ok()?;
    let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

    // 先请求 NV12（几乎所有解码器的原生输出），失败再试 RGB32
    let mut ok = false;
    for subtype in [&MFVideoFormat_NV12, &MFVideoFormat_RGB32] {
        let Ok(mt) = MFCreateMediaType() else {
            continue;
        };
        if mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).is_err() {
            continue;
        }
        if mt.SetGUID(&MF_MT_SUBTYPE, subtype).is_err() {
            continue;
        }
        if reader.SetCurrentMediaType(stream, None, &mt).is_ok() {
            ok = true;
            break;
        }
    }
    if !ok {
        return None;
    }

    let cur: IMFMediaType = reader.GetCurrentMediaType(stream).ok()?;
    let sub = cur.GetGUID(&MF_MT_SUBTYPE).ok()?;
    let fs = cur.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
    let width = (fs >> 32) as u32;
    let height = (fs & 0xFFFF_FFFF) as u32;
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return None;
    }
    let stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(width) as i32;
    let rotation = cur.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0) % 360;
    // 竖拍视频：宽高交换后再按旋转方向缩放，保证输出方向正确
    let (dw, dh) = if rotation == 90 || rotation == 270 {
        (height, width)
    } else {
        (width, height)
    };
    let (tw, th) = fit_size(dw, dh, cx);

    let mut best: Option<(f64, Frame)> = None;
    // 取前 12 帧，挑亮度方差最大的一帧（跳过黑场/片头渐入）
    for _ in 0..12 {
        let mut flags = 0u32;
        let mut sample: Option<IMFSample> = None;
        if reader
            .ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))
            .is_err()
        {
            break;
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        let Some(sample) = sample else { continue };
        let Ok(buf) = sample.ConvertToContiguousBuffer() else {
            continue;
        };
        let mut ptr: *mut u8 = std::ptr::null_mut();
        let mut len: u32 = 0;
        if buf.Lock(&mut ptr, None, Some(&mut len)).is_err() || ptr.is_null() || len == 0 {
            let _ = buf.Unlock();
            continue;
        }
        let data = std::slice::from_raw_parts(ptr, len as usize);
        // 先按原始方向缩小到 (sw, sh)，再按旋转角旋转到目标尺寸
        let (sw, sh) = if rotation == 90 || rotation == 270 {
            (th, tw)
        } else {
            (tw, th)
        };
        let frame = if sub == MFVideoFormat_NV12 {
            downscale_nv12(data, width, height, stride, sw, sh)
        } else if sub == MFVideoFormat_RGB32 {
            downscale_rgb32(data, width, height, stride, sw, sh)
        } else {
            None
        };
        let _ = buf.Unlock();
        let frame = frame.map(|f| rotate_frame(f, rotation));
        let Some(frame) = frame else { continue };
        let score = luma_variance(&frame);
        let better = best.as_ref().map(|(s, _)| score > *s).unwrap_or(true);
        if better {
            best = Some((score, frame));
        }
        // 画面已经很"有内容"时提前结束，减少解码开销
        if score > 400.0 {
            break;
        }
    }
    best.map(|(_, f)| f)
}

fn clamp_u8(v: f32) -> u8 {
    if v < 0.0 {
        0
    } else if v > 255.0 {
        255
    } else {
        v as u8
    }
}

fn yuv_to_bgra(y: f32, u: f32, v: f32) -> [u8; 4] {
    let y = y.max(0.0);
    let u = u - 128.0;
    let v = v - 128.0;
    let r = y + 1.402 * v;
    let g = y - 0.344_136 * u - 0.714_136 * v;
    let b = y + 1.772 * u;
    [clamp_u8(b), clamp_u8(g), clamp_u8(r), 255]
}

/// NV12（Y 平面 + 交错 UV 平面）区域平均缩放到 tw×th，并转 BGRA。
fn downscale_nv12(data: &[u8], w: u32, h: u32, stride: i32, tw: u32, th: u32) -> Option<Frame> {
    let stride = stride.unsigned_abs() as usize;
    if stride < w as usize {
        return None;
    }
    let bottom_up = stride_raw_is_bottom_up(stride, w);
    let _ = bottom_up;
    let y_size = stride * h as usize;
    let uv_size = stride * (h as usize / 2);
    if data.len() < y_size + uv_size {
        return None;
    }
    let (y_plane, uv_plane) = data.split_at(y_size);
    let uv_stride = stride;
    let mut out = vec![0u8; (tw as usize) * (th as usize) * 4];
    for ty in 0..th as usize {
        let sy0 = ty * h as usize / th as usize;
        let sy1 = ((ty + 1) * h as usize / th as usize)
            .max(sy0 + 1)
            .min(h as usize);
        for tx in 0..tw as usize {
            let sx0 = tx * w as usize / tw as usize;
            let sx1 = ((tx + 1) * w as usize / tw as usize)
                .max(sx0 + 1)
                .min(w as usize);
            let mut ysum = 0u32;
            let mut n = 0u32;
            for sy in sy0..sy1 {
                let row = &y_plane[sy * stride + sx0..sy * stride + sx1];
                ysum += row.iter().map(|&v| v as u32).sum::<u32>();
                n += row.len() as u32;
            }
            let y = ysum as f32 / n.max(1) as f32;
            // 色度按 2x2 子采样取平均
            let (cy0, cy1) = (
                sy0 / 2,
                ((sy1 + 1) / 2).max(sy0 / 2 + 1).min(h as usize / 2),
            );
            let (cx0, cx1) = (
                sx0 / 2,
                ((sx1 + 1) / 2).max(sx0 / 2 + 1).min(w as usize / 2),
            );
            let mut usum = 0u32;
            let mut vsum = 0u32;
            let mut cn = 0u32;
            for cy in cy0..cy1 {
                let base = cy * uv_stride;
                for cx in cx0..cx1 {
                    let i = base + cx * 2;
                    if i + 1 < uv_plane.len() {
                        usum += uv_plane[i] as u32;
                        vsum += uv_plane[i + 1] as u32;
                        cn += 1;
                    }
                }
            }
            let u = usum as f32 / cn.max(1) as f32;
            let v = vsum as f32 / cn.max(1) as f32;
            let px = yuv_to_bgra(y, u, v);
            let o = (ty * tw as usize + tx) * 4;
            out[o..o + 4].copy_from_slice(&px);
        }
    }
    Some(Frame {
        w: tw,
        h: th,
        bgra: out,
    })
}

/// 判断 MF 的 stride 语义：MF 中正 stride 通常表示自下而上（bottom-up）。
/// 这里根据实际缓冲区布局无法直接判断，统一按「正 stride = 顶向下」处理，
/// 与实测的 NV12 输出一致；仅当出现明显异常时再调整。
fn stride_raw_is_bottom_up(_stride: usize, _w: u32) -> bool {
    false
}

/// RGB32（BGRX）区域平均缩放到 tw×th。
fn downscale_rgb32(data: &[u8], w: u32, h: u32, stride: i32, tw: u32, th: u32) -> Option<Frame> {
    let abs_stride = stride.unsigned_abs() as usize;
    if abs_stride < (w as usize) * 4 {
        return None;
    }
    if data.len() < abs_stride * (h as usize) {
        return None;
    }
    let bottom_up = stride > 0; // RGB32：正 stride 为自下而上
    let mut out = vec![0u8; (tw as usize) * (th as usize) * 4];
    for ty in 0..th as usize {
        let sy0 = ty * h as usize / th as usize;
        let sy1 = ((ty + 1) * h as usize / th as usize)
            .max(sy0 + 1)
            .min(h as usize);
        for tx in 0..tw as usize {
            let sx0 = tx * w as usize / tw as usize;
            let sx1 = ((tx + 1) * w as usize / tw as usize)
                .max(sx0 + 1)
                .min(w as usize);
            let (mut bs, mut gs, mut rs, mut n) = (0u32, 0u32, 0u32, 0u32);
            for sy in sy0..sy1 {
                let row = if bottom_up { h as usize - 1 - sy } else { sy };
                let base = row * abs_stride;
                for sx in sx0..sx1 {
                    let i = base + sx * 4;
                    bs += data[i] as u32;
                    gs += data[i + 1] as u32;
                    rs += data[i + 2] as u32;
                    n += 1;
                }
            }
            let n = n.max(1) as f32;
            let o = (ty * tw as usize + tx) * 4;
            out[o] = (bs as f32 / n).round() as u8;
            out[o + 1] = (gs as f32 / n).round() as u8;
            out[o + 2] = (rs as f32 / n).round() as u8;
            out[o + 3] = 255;
        }
    }
    Some(Frame {
        w: tw,
        h: th,
        bgra: out,
    })
}

/// 亮度方差：衡量画面"有没有内容"，用于挑选非黑场帧。
fn luma_variance(f: &Frame) -> f64 {
    let n = (f.w as usize) * (f.h as usize);
    if n == 0 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut sum2 = 0.0f64;
    for px in f.bgra.chunks_exact(4) {
        let l = 0.299 * px[2] as f64 + 0.587 * px[1] as f64 + 0.114 * px[0] as f64;
        sum += l;
        sum2 += l * l;
    }
    let mean = sum / n as f64;
    (sum2 / n as f64 - mean * mean).max(0.0)
}

/// 顺时针旋转 BGRA 帧（0/90/180/270）。
fn rotate_frame(f: Frame, deg: u32) -> Frame {
    if deg == 0 {
        return f;
    }
    let (w, h) = (f.w as usize, f.h as usize);
    let (nw, nh) = match deg {
        90 | 270 => (h, w),
        _ => (w, h),
    };
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match deg {
                90 => (h - 1 - y, x),
                180 => (w - 1 - x, h - 1 - y),
                270 => (y, w - 1 - x),
                _ => (x, y),
            };
            let si = (y * w + x) * 4;
            let di = (ny * nw + nx) * 4;
            out[di..di + 4].copy_from_slice(&f.bgra[si..si + 4]);
        }
    }
    Frame {
        w: nw as u32,
        h: nh as u32,
        bgra: out,
    }
}
