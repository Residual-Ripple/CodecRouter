//! CodecRouterThumb.dll —— 资源管理器视频封面缩略图 Shell 扩展（纯 Rust，无运行时依赖）。
//!
//! 实现 `IThumbnailProvider`，按以下顺序尽力给出缩略图：
//! 1. 内嵌封面：MP4 `covr` / MKV 附件（cover.*、poster.*、folder.*），WIC 解码；
//! 2. Media Foundation 抽帧：无封面时用系统解码器解出首帧（H.264/VP9/WMV/MPEG-4…）；
//! 3. 委托系统原处理器：安装时备份过 CLSID 时调用（防递归）；
//! 4. 占位卡片：以上都不可用时生成带编码标识的品牌卡片，保证任何视频都有缩略图。

#![allow(non_snake_case)]

mod bitmap;
mod frame;
mod render;

use bitmap::hbitmap_from_bgra;
use codec_core::codec::THUMB_CLSID;
use codec_core::cover;
use std::ffi::c_void;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use windows::core::{implement, IUnknown, Interface, Result as WinResult, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, E_POINTER,
    HMODULE, S_FALSE, S_OK,
};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, IWICPalette,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapInterpolationModeHighQualityCubic, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IClassFactory, IClassFactory_Impl, IStream,
    CLSCTX_INPROC_SERVER, STATFLAG_DEFAULT, STATSTG, STGM_READ, STGM_SHARE_DENY_WRITE,
    STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IInitializeWithFile, IInitializeWithFile_Impl, IInitializeWithStream,
    IInitializeWithStream_Impl,
};
use windows::Win32::UI::Shell::{
    IThumbnailProvider, IThumbnailProvider_Impl, SHCreateMemStream, SHCreateStreamOnFileEx,
    WTSAT_ARGB, WTSAT_UNKNOWN, WTS_ALPHATYPE,
};
use winreg::enums::*;
use winreg::RegKey;

/// 存活对象计数（对象 + 类厂 + LockServer），用于 DllCanUnloadNow。
static LIVE_OBJECTS: AtomicIsize = AtomicIsize::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn our_clsid() -> GUID {
    guid_from_str(THUMB_CLSID).expect("THUMB_CLSID 必须是合法 GUID")
}

fn guid_from_str(s: &str) -> Option<GUID> {
    let t = s.trim();
    let inner = t
        .strip_prefix('{')
        .and_then(|x| x.strip_suffix('}'))
        .unwrap_or(t);
    let parts: Vec<&str> = inner.split('-').collect();
    if parts.len() != 5 {
        return None;
    }
    let d1 = u32::from_str_radix(parts[0], 16).ok()?;
    let d2 = u16::from_str_radix(parts[1], 16).ok()?;
    let d3 = u16::from_str_radix(parts[2], 16).ok()?;
    if parts[3].len() != 4 || parts[4].len() != 12 {
        return None;
    }
    let mut d4 = [0u8; 8];
    let a = u16::from_str_radix(parts[3], 16).ok()?;
    d4[0] = (a >> 8) as u8;
    d4[1] = (a & 0xFF) as u8;
    for i in 0..6 {
        d4[2 + i] = u8::from_str_radix(&parts[4][i * 2..i * 2 + 2], 16).ok()?;
    }
    let v: u128 = ((d1 as u128) << 96)
        | ((d2 as u128) << 80)
        | ((d3 as u128) << 64)
        | u64::from_be_bytes(d4) as u128;
    Some(GUID::from_u128(v))
}

fn ext_lower(path: &str) -> String {
    Path::new(path)
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_ascii_lowercase()))
        .unwrap_or_default()
}

/// 读取安装时备份的原缩略图处理器 CLSID。
fn read_backup_clsid(ext: &str) -> Option<GUID> {
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\CodecRouterPlayer\ThumbBackup")
        .ok()?;
    let s: String = key.get_value(ext).ok()?;
    guid_from_str(&s)
}

// ---------- 以 IStream 为数据源的 Read+Seek 适配 ----------

struct StreamIo {
    stream: IStream,
}

impl Read for StreamIo {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut got = 0u32;
        let hr = unsafe {
            self.stream.Read(
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                Some(&mut got),
            )
        };
        if hr.is_err() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "IStream::Read 失败",
            ));
        }
        Ok(got as usize)
    }
}

impl Seek for StreamIo {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        let (origin, offset) = match pos {
            SeekFrom::Start(n) => (STREAM_SEEK_SET, n as i64),
            SeekFrom::Current(n) => (STREAM_SEEK_CUR, n),
            SeekFrom::End(n) => (STREAM_SEEK_END, n),
        };
        let mut newpos = 0u64;
        unsafe {
            self.stream
                .Seek(offset, origin, Some(&mut newpos))
                .map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::Other, "IStream::Seek 失败")
                })?;
        }
        Ok(newpos)
    }
}

// ---------- 缩略图提供程序 ----------

struct State {
    path: String,
    stream: Option<IStream>,
    stream_len: u64,
}

#[implement(IThumbnailProvider, IInitializeWithFile, IInitializeWithStream)]
struct ThumbProvider {
    state: Mutex<State>,
}

impl ThumbProvider {
    fn new() -> Self {
        LIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
        Self {
            state: Mutex::new(State {
                path: String::new(),
                stream: None,
                stream_len: 0,
            }),
        }
    }

    fn path(&self) -> String {
        self.state
            .lock()
            .map(|s| s.path.clone())
            .unwrap_or_default()
    }

    /// 提取内嵌封面字节：优先按文件路径，其次用宿主给的 IStream（路径为空或文件不可读时）。
    fn cover_bytes(&self) -> Option<Vec<u8>> {
        let (path, stream, stream_len) = {
            let st = self.state.lock().ok()?;
            (st.path.clone(), st.stream.clone(), st.stream_len)
        };
        if !path.is_empty() {
            if let Some(data) = cover::extract_cover(Path::new(&path)) {
                return Some(data);
            }
        }
        let stream = stream?;
        if stream_len < 16 {
            return None;
        }
        let io = StreamIo { stream };
        cover::extract_cover_from(io, stream_len, &ext_lower(&path))
    }
}

impl Drop for ThumbProvider {
    fn drop(&mut self) {
        LIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IInitializeWithFile_Impl for ThumbProvider_Impl {
    fn Initialize(&self, pszfilepath: &PCWSTR, _grfmode: u32) -> WinResult<()> {
        let path = if pszfilepath.is_null() {
            String::new()
        } else {
            unsafe { pszfilepath.to_string().unwrap_or_default() }
        };
        if let Ok(mut st) = self.this.state.lock() {
            st.path = path;
        }
        Ok(())
    }
}

impl IInitializeWithStream_Impl for ThumbProvider_Impl {
    fn Initialize(&self, pstream: Option<&IStream>, _grfmode: u32) -> WinResult<()> {
        let Some(stream) = pstream else {
            return Err(E_INVALIDARG.into());
        };
        let mut name = String::new();
        let mut len = 0u64;
        unsafe {
            let mut st: STATSTG = std::mem::zeroed();
            if stream.Stat(&mut st, STATFLAG_DEFAULT).is_ok() {
                len = st.cbSize;
                if !st.pwcsName.is_null() {
                    name = st.pwcsName.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(st.pwcsName.0 as *const c_void));
                }
            }
        }
        if let Ok(mut s) = self.this.state.lock() {
            s.path = name;
            s.stream = Some(stream.clone());
            s.stream_len = len;
        }
        Ok(())
    }
}

impl IThumbnailProvider_Impl for ThumbProvider_Impl {
    fn GetThumbnail(
        &self,
        cx: u32,
        phbmp: *mut HBITMAP,
        pdwalpha: *mut WTS_ALPHATYPE,
    ) -> WinResult<()> {
        if phbmp.is_null() || pdwalpha.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            *phbmp = HBITMAP(std::ptr::null_mut());
            *pdwalpha = WTSAT_UNKNOWN;
        }
        let cx = if cx == 0 {
            256
        } else if cx > 1024 {
            1024
        } else {
            cx
        };

        // 1) 内嵌封面（海报，画质最好）
        if let Some(data) = self.this.cover_bytes() {
            if let Some(bmp) = unsafe { decode_to_hbitmap(&data, cx) } {
                unsafe {
                    *phbmp = bmp;
                    *pdwalpha = WTSAT_ARGB;
                }
                return Ok(());
            }
        }

        // 2) Media Foundation 首帧
        let path = self.this.path();
        if !path.is_empty() {
            if let Some(f) = frame::extract_frame(&path, cx) {
                if let Some(bmp) = hbitmap_from_bgra(f.w, f.h, &f.bgra) {
                    unsafe {
                        *phbmp = bmp;
                        *pdwalpha = WTSAT_ARGB;
                    }
                    return Ok(());
                }
            }
        }

        // 3) 委托系统原处理器（安装时备份过 CLSID 才有）
        if self.delegate(cx, phbmp, pdwalpha).is_ok() {
            return Ok(());
        }

        // 4) 占位卡片：带编码标识，保证任何视频都有缩略图
        if !path.is_empty() {
            let codec = codec_core::probe::probe(Path::new(&path)).codec;
            let container = Path::new(&path)
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_uppercase())
                .unwrap_or_default();
            if let Some(bmp) =
                render::placeholder_bitmap(render::codec_short(&codec), &container, cx)
            {
                unsafe {
                    *phbmp = bmp;
                    *pdwalpha = WTSAT_ARGB;
                }
                return Ok(());
            }
        }
        Err(E_FAIL.into())
    }
}

impl ThumbProvider_Impl {
    fn delegate(
        &self,
        cx: u32,
        phbmp: *mut HBITMAP,
        pdwalpha: *mut WTS_ALPHATYPE,
    ) -> WinResult<()> {
        let path = self.this.path();
        if path.is_empty() {
            return Err(E_FAIL.into());
        }
        let Some(clsid) = read_backup_clsid(&ext_lower(&path)) else {
            return Err(E_FAIL.into());
        };
        if clsid == our_clsid() {
            return Err(E_FAIL.into()); // 防递归
        }
        unsafe {
            let unk: IUnknown = CoCreateInstance(&clsid, None, CLSCTX_INPROC_SERVER)?;
            let wpath = wide(&path);
            if let Ok(init_file) = unk.cast::<IInitializeWithFile>() {
                if init_file
                    .Initialize(PCWSTR(wpath.as_ptr()), STGM_READ.0)
                    .is_ok()
                {
                    if let Ok(prov) = unk.cast::<IThumbnailProvider>() {
                        return prov.GetThumbnail(cx, phbmp, pdwalpha);
                    }
                }
                return Err(E_FAIL.into());
            }
            if let Ok(init_stream) = unk.cast::<IInitializeWithStream>() {
                let fs = SHCreateStreamOnFileEx(
                    PCWSTR(wpath.as_ptr()),
                    STGM_READ.0 | STGM_SHARE_DENY_WRITE.0,
                    0,
                    false,
                    None,
                )?;
                if init_stream.Initialize(&fs, STGM_READ.0).is_ok() {
                    if let Ok(prov) = unk.cast::<IThumbnailProvider>() {
                        return prov.GetThumbnail(cx, phbmp, pdwalpha);
                    }
                }
                return Err(E_FAIL.into());
            }
            Err(E_FAIL.into())
        }
    }
}

/// 用 WIC 把封面图片解码并等比缩放到 cx 以内，输出 32bpp 预乘 ARGB 的 HBITMAP。
unsafe fn decode_to_hbitmap(data: &[u8], cx: u32) -> Option<HBITMAP> {
    let factory: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
    let stream = SHCreateMemStream(Some(data))?;
    let decoder = factory
        .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
        .ok()?;
    let frame = decoder.GetFrame(0).ok()?;
    let (mut w, mut h) = (0u32, 0u32);
    frame.GetSize(&mut w, &mut h).ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let (tw, th) = bitmap::fit_size(w, h, cx);

    let scaler = factory.CreateBitmapScaler().ok()?;
    if scaler
        .Initialize(&frame, tw, th, WICBitmapInterpolationModeHighQualityCubic)
        .is_err()
        && scaler
            .Initialize(&frame, tw, th, WICBitmapInterpolationModeFant)
            .is_err()
    {
        return None;
    }
    let converter = factory.CreateFormatConverter().ok()?;
    converter
        .Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None::<&IWICPalette>,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;

    let mut pixels = vec![0u8; (tw as usize) * (th as usize) * 4];
    if converter
        .CopyPixels(std::ptr::null(), tw * 4, &mut pixels)
        .is_err()
    {
        return None;
    }
    hbitmap_from_bgra(tw, th, &pixels)
}

// ---------- 类厂 ----------

#[implement(IClassFactory)]
struct ClassFactory;

impl ClassFactory {
    fn new() -> Self {
        LIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
        ClassFactory
    }
}

impl Drop for ClassFactory {
    fn drop(&mut self) {
        LIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IClassFactory_Impl for ClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> WinResult<()> {
        if ppvobject.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            *ppvobject = std::ptr::null_mut();
        }
        if punkouter.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        if riid.is_null() {
            return Err(E_POINTER.into());
        }
        let unknown: IUnknown = ThumbProvider::new().into();
        let hr = unsafe { query_interface(&unknown, riid, ppvobject) };
        if hr.is_ok() {
            Ok(())
        } else {
            Err(hr.into())
        }
    }

    fn LockServer(&self, flock: BOOL) -> WinResult<()> {
        if flock.as_bool() {
            LIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
        } else {
            LIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(())
    }
}

unsafe fn query_interface(unknown: &IUnknown, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    (Interface::vtable(unknown).QueryInterface)(unknown.as_raw(), riid, ppv)
}

// ---------- 导出 ----------

#[no_mangle]
pub extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    unsafe {
        *ppv = std::ptr::null_mut();
    }
    if rclsid.is_null() || riid.is_null() {
        return E_POINTER;
    }
    unsafe {
        if *rclsid != our_clsid() {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
    }
    let factory: IClassFactory = ClassFactory::new().into();
    let unknown: IUnknown = match factory.cast() {
        Ok(u) => u,
        Err(e) => return e.code(),
    };
    unsafe { query_interface(&unknown, riid, ppv) }
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if LIVE_OBJECTS.load(Ordering::SeqCst) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

unsafe fn module_path() -> Option<String> {
    let mut hmod = HMODULE::default();
    let addr = DllRegisterServer as *const () as *const u16;
    GetModuleHandleExW(
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        PCWSTR(addr),
        &mut hmod,
    )
    .ok()?;
    let mut buf = vec![0u16; 1024];
    let n = GetModuleFileNameW(hmod, &mut buf) as usize;
    if n == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..n]))
}

/// regsvr32 兼容：写 HKCU（免管理员）。
#[no_mangle]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    let Some(path) = (unsafe { module_path() }) else {
        return E_FAIL;
    };
    let res: std::result::Result<(), Box<dyn std::error::Error>> = (|| {
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(format!(
            r"Software\Classes\CLSID\{}\InprocServer32",
            THUMB_CLSID
        ))?;
        k.set_value("", &path)?;
        k.set_value("ThreadingModel", &"Both")?;
        Ok(())
    })();
    match res {
        Ok(()) => S_OK,
        Err(_) => E_FAIL,
    }
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    let res = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Software\\Classes\\CLSID", KEY_READ | KEY_WRITE)
        .and_then(|k| k.delete_subkey_all(THUMB_CLSID));
    match res {
        Ok(()) => S_OK,
        Err(_) => S_OK, // 不存在也视为成功
    }
}
