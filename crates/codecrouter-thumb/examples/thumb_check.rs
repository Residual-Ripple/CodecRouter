//! 手动验证工具：加载指定 CodecRouterThumb.dll，对视频文件调用 IThumbnailProvider::GetThumbnail。
//! 用法: thumb_check <dll 路径> <视频文件> [cx] [输出.bmp]
use std::ffi::c_void;
use windows::core::{Interface, GUID, PCSTR, PCWSTR};
use windows::Win32::Graphics::Gdi::{DeleteObject, GetObjectW, BITMAP, HBITMAP, HGDIOBJ};
use windows::Win32::System::Com::{CoInitializeEx, IClassFactory, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::PropertiesSystem::IInitializeWithFile;
use windows::Win32::UI::Shell::{IThumbnailProvider, WTSAT_ARGB, WTS_ALPHATYPE};

const THUMB_CLSID: GUID = GUID::from_u128(0xd3a5c9e1_4b7f_4e2a_9c6d_1f8b3a5e7c90);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("用法: thumb_check <dll> <video> [cx]");
        std::process::exit(2);
    }
    let cx: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(96);
    let out_bmp = args.get(3).cloned();
    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        assert!(hr.is_ok() || hr.0 == 0x80010106u32 as i32);
        let w = wide(&args[0]);
        let hmod = LoadLibraryW(PCWSTR(w.as_ptr())).expect("LoadLibraryW 失败");
        let gco = GetProcAddress(hmod, PCSTR(b"DllGetClassObject\0".as_ptr()))
            .expect("缺少 DllGetClassObject");
        let gco: unsafe extern "system" fn(
            *const GUID,
            *const GUID,
            *mut *mut c_void,
        ) -> windows::core::HRESULT =
            std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(gco);
        let mut factory_ptr: *mut c_void = std::ptr::null_mut();
        let hr = gco(&THUMB_CLSID, &IClassFactory::IID, &mut factory_ptr);
        assert!(hr.is_ok(), "DllGetClassObject 失败: 0x{:08X}", hr.0 as u32);
        let factory = IClassFactory::from_raw(factory_ptr);
        let provider: IThumbnailProvider =
            factory.CreateInstance(None).expect("CreateInstance 失败");
        let init: IInitializeWithFile = provider.cast().expect("QI IInitializeWithFile 失败");
        let vp = wide(&args[1]);
        init.Initialize(PCWSTR(vp.as_ptr()), 0)
            .expect("Initialize 失败");
        let mut hbmp = HBITMAP::default();
        let mut alpha = WTS_ALPHATYPE(0);
        match provider.GetThumbnail(cx, &mut hbmp, &mut alpha) {
            Ok(()) if !hbmp.0.is_null() => {
                let mut bmp: BITMAP = std::mem::zeroed();
                GetObjectW(
                    HGDIOBJ(hbmp.0),
                    std::mem::size_of::<BITMAP>() as i32,
                    Some(&mut bmp as *mut _ as *mut c_void),
                );
                println!(
                    "OK: {}x{} alpha={} (argb={})",
                    bmp.bmWidth,
                    bmp.bmHeight,
                    alpha.0,
                    alpha.0 == WTSAT_ARGB.0
                );
                if let Some(out) = &out_bmp {
                    save_bmp(out, hbmp, bmp.bmWidth, bmp.bmHeight);
                }
                let _ = DeleteObject(HGDIOBJ(hbmp.0));
            }
            Ok(()) => {
                println!("FAIL: 空位图");
                std::process::exit(1);
            }
            Err(e) => {
                println!("FAIL: 0x{:08X}", e.code().0 as u32);
                std::process::exit(1);
            }
        }
    }
}

fn save_bmp(path: &str, hbmp: HBITMAP, w: i32, h: i32) {
    use windows::Win32::Graphics::Gdi::{
        GetDC, GetDIBits, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, RGBQUAD,
    };
    unsafe {
        let hdc = GetDC(None);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            bmiColors: [RGBQUAD::default(); 1],
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(
            hdc,
            hbmp,
            0,
            h as u32,
            Some(pixels.as_mut_ptr() as *mut _),
            &mut bmi.clone(),
            DIB_RGB_COLORS,
        );
        let _ = ReleaseDC(None, hdc);
        if lines == 0 {
            eprintln!("GetDIBits 失败");
            return;
        }
        // 写 32bpp BMP（top-down）
        let mut out = Vec::with_capacity(54 + pixels.len());
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&((54 + pixels.len()) as u32).to_le_bytes());
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&(-h).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
        out.extend_from_slice(&[0u8; 16]);
        out.extend_from_slice(&pixels);
        let _ = std::fs::write(path, out);
    }
}
