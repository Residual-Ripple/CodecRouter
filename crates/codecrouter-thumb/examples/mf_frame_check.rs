//! 验证工具：用 Media Foundation 抽取视频首帧并写出 PPM，检查各容器/编码的可解码性。
//! 用法: mf_frame_check <video> [输出.ppm]

use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSourceReader, MFStartup,
    MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video,
    MFVideoFormat_NV12, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION, MF_SOURCE_READER_FLAG,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("用法: mf_frame_check <video> [out.ppm]");
        std::process::exit(2);
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Err(e) = MFStartup(MF_VERSION, 0) {
            eprintln!("MFStartup 失败: {:?}", e);
            std::process::exit(1);
        }
        let w = wide(&args[0]);
        let t0 = std::time::Instant::now();
        let mut attrs: Option<IMFAttributes> = None;
        if let Err(e) = MFCreateAttributes(&mut attrs, 4) {
            eprintln!("MFCreateAttributes 失败: {:?}", e);
            std::process::exit(1);
        }
        let attrs = attrs.unwrap();
        let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
        let reader: IMFSourceReader =
            match MFCreateSourceReaderFromURL(PCWSTR(w.as_ptr()), &attrs) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("打开失败: {:?}", e);
                    std::process::exit(1);
                }
            };
        // 先看原生类型
        if let Ok(native) = reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0) {
            let sub = native.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default();
            let fs0 = native.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
            println!("原生类型: {:?} {}x{}", sub, fs0 >> 32, fs0 & 0xFFFF_FFFF);
        }
        // 请求 NV12 输出（大多数解码器直接输出 NV12，无需颜色转换器）
        let mt: IMFMediaType = MFCreateMediaType().unwrap();
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).unwrap();
        mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).unwrap();
        if let Err(e) = reader.SetCurrentMediaType(
            MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
            None,
            &mt,
        ) {
            eprintln!("SetCurrentMediaType(NV12) 失败: {:?}", e);
            std::process::exit(1);
        }
        let cur = reader
            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
            .unwrap();
        let fs = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
        let width = (fs >> 32) as u32;
        let height = (fs & 0xFFFF_FFFF) as u32;
        let stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(0) as i32;
        println!("媒体类型: {}x{} stride={}", width, height, stride);

        // 读若干帧，挑方差最大的一帧
        let mut best: Option<(f64, Vec<u8>)> = None;
        for i in 0..8 {
            let mut flags = 0u32;
            let mut sample: Option<IMFSample> = None;
            if let Err(e) = reader.ReadSample(
                MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            ) {
                eprintln!("ReadSample[{}] 失败: {:?}", i, e);
                break;
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let buf: IMFMediaBuffer = match sample.ConvertToContiguousBuffer() {
                Ok(b) => b,
                Err(_) => continue,
            };
            let mut ptr: *mut u8 = std::ptr::null_mut();
            let mut len: u32 = 0;
            if buf.Lock(&mut ptr, None, Some(&mut len)).is_err() || ptr.is_null() {
                continue;
            }
            let data = std::slice::from_raw_parts(ptr, len as usize).to_vec();
            let _ = buf.Unlock();
            let score = variance(&data, width, height, stride);
            if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                best = Some((score, data));
            }
        }
        let Some((score, data)) = best else {
            eprintln!("未取到任何帧");
            std::process::exit(1);
        };
        println!(
            "解码成功: {} 字节, 方差 {:.1}, 用时 {:.0}ms",
            data.len(),
            score,
            t0.elapsed().as_secs_f64() * 1000.0
        );
        if let Some(out) = args.get(1) {
            if stride as u32 == width * 4 {
                write_ppm(out, &data, width, height, stride);
            } else {
                write_ppm_nv12(out, &data, width, height);
            }
            println!("已写出 {}", out);
        }
        let _ = (MF_SOURCE_READER_FLAG::default(), std::ptr::null::<c_void>());
    }
}

fn variance(data: &[u8], w: u32, h: u32, stride: i32) -> f64 {
    if w == 0 || h == 0 {
        return 0.0;
    }
    let step_x = (w / 64).max(1) as usize;
    let step_y = (h / 64).max(1) as usize;
    let mut sum = 0.0f64;
    let mut sum2 = 0.0f64;
    let mut n = 0.0f64;
    for y in (0..h as usize).step_by(step_y) {
        let row = if stride < 0 {
            y * (-stride) as usize
        } else {
            (h as usize - 1 - y) * stride as usize
        };
        for x in (0..w as usize).step_by(step_x) {
            let i = row + x * 4;
            if i + 2 >= data.len() {
                continue;
            }
            let l = 0.299 * data[i + 2] as f64 + 0.587 * data[i + 1] as f64 + 0.114 * data[i] as f64;
            sum += l;
            sum2 += l * l;
            n += 1.0;
        }
    }
    if n == 0.0 {
        return 0.0;
    }
    let mean = sum / n;
    (sum2 / n - mean * mean).max(0.0)
}

fn write_ppm(path: &str, data: &[u8], w: u32, h: u32, stride: i32) {
    let mut out = Vec::with_capacity(32 + (w * h * 3) as usize);
    out.extend_from_slice(format!("P6\n{} {}\n255\n", w, h).as_bytes());
    for y in 0..h as usize {
        let row = if stride < 0 {
            y * (-stride) as usize
        } else {
            (h as usize - 1 - y) * stride as usize
        };
        for x in 0..w as usize {
            let i = row + x * 4;
            if i + 2 >= data.len() {
                out.extend_from_slice(&[0, 0, 0]);
            } else {
                out.push(data[i + 2]);
                out.push(data[i + 1]);
                out.push(data[i]);
            }
        }
    }
    let _ = std::fs::write(path, out);
}

fn write_ppm_nv12(path: &str, data: &[u8], w: u32, h: u32) {
    let (w, h) = (w as usize, h as usize);
    let ysize = w * h;
    let mut out = Vec::with_capacity(32 + w * h * 3);
    out.extend_from_slice(format!("P6\n{} {}\n255\n", w, h).as_bytes());
    for y in 0..h {
        for x in 0..w {
            let yv = data.get(y * w + x).copied().unwrap_or(0) as f32;
            let uv_off = ysize + (y / 2) * w + (x / 2) * 2;
            let u = data.get(uv_off).copied().unwrap_or(128) as f32 - 128.0;
            let v = data.get(uv_off + 1).copied().unwrap_or(128) as f32 - 128.0;
            let r = (yv + 1.402 * v).clamp(0.0, 255.0) as u8;
            let g = (yv - 0.344136 * u - 0.714136 * v).clamp(0.0, 255.0) as u8;
            let b = (yv + 1.772 * u).clamp(0.0, 255.0) as u8;
            out.extend_from_slice(&[r, g, b]);
        }
    }
    let _ = std::fs::write(path, out);
}
