//! 端到端测试：加载 CodecRouterThumb.dll，通过 COM 调用 DllGetClassObject → IClassFactory →
//! IThumbnailProvider，验证内嵌封面解码路径与「无封面」失败路径。

use std::ffi::c_void;
use std::path::PathBuf;
use windows::core::{Interface, GUID, PCSTR, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Gdi::{DeleteObject, GetObjectW, BITMAP, HBITMAP, HGDIOBJ};
use windows::Win32::System::Com::{
    CoInitializeEx, IClassFactory, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithFile, IInitializeWithStream};
use windows::Win32::UI::Shell::{
    IThumbnailProvider, SHCreateStreamOnFileEx, WTSAT_ARGB, WTS_ALPHATYPE,
};

const THUMB_CLSID: GUID = GUID::from_u128(0xd3a5c9e1_4b7f_4e2a_9c6d_1f8b3a5e7c90);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn dll_path() -> PathBuf {
    // 测试 exe 位于 target/<profile>/... 下，向上逐级查找 CodecRouterThumb.dll
    let exe = std::env::current_exe().unwrap();
    for anc in exe.ancestors().skip(1).take(8) {
        let cand = anc.join("CodecRouterThumb.dll");
        if cand.is_file() {
            return cand;
        }
    }
    exe.parent().unwrap().join("CodecRouterThumb.dll")
}

type DllGetClassObjectFn =
    unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> windows::core::HRESULT;
type DllCanUnloadNowFn = unsafe extern "system" fn() -> windows::core::HRESULT;

fn load_dll() -> (HMODULE, DllGetClassObjectFn, DllCanUnloadNowFn) {
    let path = dll_path();
    assert!(path.is_file(), "找不到 DLL: {}", path.display());
    unsafe {
        let w = wide(&path.to_string_lossy());
        let h = LoadLibraryW(PCWSTR(w.as_ptr())).expect("LoadLibraryW 失败");
        let gco = GetProcAddress(h, PCSTR(b"DllGetClassObject\0".as_ptr()))
            .expect("缺少 DllGetClassObject 导出");
        let cun = GetProcAddress(h, PCSTR(b"DllCanUnloadNow\0".as_ptr()))
            .expect("缺少 DllCanUnloadNow 导出");
        (
            h,
            std::mem::transmute::<unsafe extern "system" fn() -> isize, DllGetClassObjectFn>(gco),
            std::mem::transmute::<unsafe extern "system" fn() -> isize, DllCanUnloadNowFn>(cun),
        )
    }
}

fn mp4_box(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
    v.extend_from_slice(typ);
    v.extend_from_slice(payload);
    v
}

fn mp4_with_cover(img: &[u8]) -> Vec<u8> {
    let mut data_payload = vec![0u8; 8];
    data_payload.extend_from_slice(img);
    let data = mp4_box(b"data", &data_payload);
    let covr = mp4_box(b"covr", &data);
    let ilst = mp4_box(b"ilst", &covr);
    let mut meta_payload = vec![0u8; 4];
    meta_payload.extend_from_slice(&ilst);
    let meta = mp4_box(b"meta", &meta_payload);
    let udta = mp4_box(b"udta", &meta);
    let moov = mp4_box(b"moov", &udta);
    let ftyp = mp4_box(b"ftyp", b"isom\0\0\0\0isom");
    [ftyp, moov].concat()
}

#[test]
fn com_thumbnail_provider_end_to_end() {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        assert!(
            hr.is_ok() || hr.0 == 0x80010106u32 as i32,
            "CoInitializeEx 失败"
        );

        let (_hmod, get_class_object, can_unload) = load_dll();

        // 错误的 CLSID 应返回 CLASS_E_CLASSNOTAVAILABLE
        let bad = GUID::from_u128(0x11111111_2222_3333_4444_555555555555);
        let mut ppv: *mut c_void = std::ptr::null_mut();
        let hr = get_class_object(&bad, &IClassFactory::IID, &mut ppv);
        assert_eq!(
            hr.0, 0x80040111u32 as i32,
            "错误 CLSID 应返回 CLASS_E_CLASSNOTAVAILABLE"
        );
        assert!(ppv.is_null());

        // 正确 CLSID → IClassFactory
        let mut factory_ptr: *mut c_void = std::ptr::null_mut();
        let hr = get_class_object(&THUMB_CLSID, &IClassFactory::IID, &mut factory_ptr);
        assert!(hr.is_ok(), "DllGetClassObject 失败: 0x{:08X}", hr.0 as u32);
        assert!(!factory_ptr.is_null());
        let factory = IClassFactory::from_raw(factory_ptr);

        // CreateInstance → IThumbnailProvider
        let provider: IThumbnailProvider = match factory.CreateInstance(None) {
            Ok(p) => p,
            Err(e) => panic!("CreateInstance 失败: 0x{:08X}", e.code().0 as u32),
        };

        // 对象存活期间不能卸载
        assert_eq!(
            can_unload().0,
            1,
            "有存活对象时 DllCanUnloadNow 应返回 S_FALSE"
        );

        // 准备带封面的 MP4
        let dir = std::env::temp_dir().join(format!("cr-thumb-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cover_png = include_bytes!("data/cover.png");
        let video = dir.join("with_cover.mp4");
        std::fs::write(&video, mp4_with_cover(cover_png)).unwrap();

        // IInitializeWithFile → Initialize → GetThumbnail
        let init_file: IInitializeWithFile = provider.cast().expect("QI IInitializeWithFile 失败");
        let wpath = wide(&video.to_string_lossy());
        init_file
            .Initialize(PCWSTR(wpath.as_ptr()), 0)
            .expect("Initialize(WithFile) 失败");

        let mut hbmp = HBITMAP::default();
        let mut alpha = WTS_ALPHATYPE(0);
        let r = provider.GetThumbnail(64, &mut hbmp, &mut alpha);
        assert!(r.is_ok(), "GetThumbnail 失败: {:?}", r.err());
        assert!(!hbmp.0.is_null(), "应返回有效 HBITMAP");
        assert_eq!(alpha.0, WTSAT_ARGB.0, "应返回 WTSAT_ARGB");

        // 校验位图尺寸：16x16 封面、cx=64 → 不放大，保持 16x16
        let mut bmp: BITMAP = std::mem::zeroed();
        let got = GetObjectW(
            HGDIOBJ(hbmp.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut _ as *mut c_void),
        );
        assert_eq!(got, std::mem::size_of::<BITMAP>() as i32);
        assert_eq!(bmp.bmWidth, 16, "封面不应被放大");
        assert_eq!(bmp.bmHeight, 16);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));

        // IInitializeWithStream 路径（资源管理器常用）：同样能从流里取出封面
        {
            let provider2: IThumbnailProvider =
                factory.CreateInstance(None).expect("CreateInstance 失败");
            let init_stream: IInitializeWithStream =
                provider2.cast().expect("QI IInitializeWithStream 失败");
            let fs = SHCreateStreamOnFileEx(
                PCWSTR(wpath.as_ptr()),
                windows::Win32::System::Com::STGM_READ.0,
                0,
                false,
                None,
            )
            .expect("SHCreateStreamOnFileEx 失败");
            init_stream
                .Initialize(&fs, windows::Win32::System::Com::STGM_READ.0)
                .expect("Initialize(WithStream) 失败");
            let mut hbmp3 = HBITMAP::default();
            let mut alpha3 = WTS_ALPHATYPE(0);
            let r3 = provider2.GetThumbnail(64, &mut hbmp3, &mut alpha3);
            assert!(r3.is_ok(), "流初始化路径 GetThumbnail 失败: {:?}", r3.err());
            assert!(!hbmp3.0.is_null(), "流初始化路径应返回有效 HBITMAP");
            let mut bmp3: BITMAP = std::mem::zeroed();
            GetObjectW(
                HGDIOBJ(hbmp3.0),
                std::mem::size_of::<BITMAP>() as i32,
                Some(&mut bmp3 as *mut _ as *mut c_void),
            );
            assert_eq!(bmp3.bmWidth, 16, "流初始化路径应解码出 16px 封面");
            let _ = DeleteObject(HGDIOBJ(hbmp3.0));
        }

        // 无封面、无法解码、无备份处理器 → 退回占位卡片（保证任何视频都有缩略图）
        let video2 = dir.join("no_cover.mp4");
        std::fs::write(&video2, mp4_box(b"ftyp", b"isom\0\0\0\0isom")).unwrap();
        let wpath2 = wide(&video2.to_string_lossy());
        init_file
            .Initialize(PCWSTR(wpath2.as_ptr()), 0)
            .expect("Initialize(WithFile) 失败");
        let mut hbmp2 = HBITMAP::default();
        let mut alpha2 = WTS_ALPHATYPE(0);
        let r2 = provider.GetThumbnail(64, &mut hbmp2, &mut alpha2);
        assert!(r2.is_ok(), "无封面时应返回占位缩略图: {:?}", r2.err());
        assert!(!hbmp2.0.is_null(), "占位缩略图应返回有效 HBITMAP");
        let mut bmp2: BITMAP = std::mem::zeroed();
        let got2 = GetObjectW(
            HGDIOBJ(hbmp2.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp2 as *mut _ as *mut c_void),
        );
        assert_eq!(got2, std::mem::size_of::<BITMAP>() as i32);
        assert_eq!(bmp2.bmWidth, 64, "占位缩略图应为 cx×cx");
        assert_eq!(bmp2.bmHeight, 64);
        let _ = DeleteObject(HGDIOBJ(hbmp2.0));

        // 释放对象后允许卸载
        drop(init_file);
        drop(provider);
        drop(factory);
        assert_eq!(
            can_unload().0,
            0,
            "对象全部释放后 DllCanUnloadNow 应返回 S_OK"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
