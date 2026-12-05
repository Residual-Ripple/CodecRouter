// CodecRouterThumb.dll — 视频封面缩略图 Shell 扩展（原生 C++，无运行时依赖）
// IThumbnailProvider：优先内嵌封面（GDI+ 解码），否则委托系统原处理器。
#define WIN32_LEAN_AND_MEAN
#define UNICODE
#define _UNICODE
#include <windows.h>
#include <objbase.h>
#include <shlwapi.h>
#include <thumbcache.h>
#include <gdiplus.h>
#include <string>
#include <vector>
#include "cover.h"

#pragma comment(lib, "gdiplus")

static const CLSID CLSID_CodecRouterThumb =
    {0xd3a5c9e1, 0x4b7f, 0x4e2a, {0x9c, 0x6d, 0x1f, 0x8b, 0x3a, 0x5e, 0x7c, 0x90}};

// MinGW 库中缺少此 GUID，手动定义
static const IID IID_IThumbnailProvider_Local =
    {0xe357fccd, 0xa995, 0x4576, {0xb0, 0x1f, 0x23, 0x46, 0x30, 0x15, 0x4e, 0x96}};
#define IID_IThumbnailProvider IID_IThumbnailProvider_Local

static HMODULE g_hModule = nullptr;
static long g_refCount = 0;
static ULONG_PTR g_gdipToken = 0;

// ---------- 工具 ----------
static std::wstring GetExt(const std::wstring& path) {
    size_t dot = path.rfind(L'.');
    std::wstring ext = dot == std::wstring::npos ? L"" : path.substr(dot);
    for (auto& c : ext) c = (wchar_t)towlower(c);
    return ext;
}

static bool ReadBackupClsid(const std::wstring& ext, CLSID& clsid) {
    HKEY hKey;
    if (RegOpenKeyExW(HKEY_CURRENT_USER, L"Software\\CodecRouterPlayer\\ThumbBackup",
                      0, KEY_READ, &hKey) != ERROR_SUCCESS) return false;
    wchar_t buf[64]; DWORD cb = sizeof(buf), type = 0;
    LONG rc = RegQueryValueExW(hKey, ext.c_str(), nullptr, &type, (BYTE*)buf, &cb);
    RegCloseKey(hKey);
    if (rc != ERROR_SUCCESS || type != REG_SZ) return false;
    return SUCCEEDED(CLSIDFromString(buf, &clsid));
}

// ---------- 缩略图提供程序 ----------
class ThumbProvider : public IThumbnailProvider, public IInitializeWithFile, public IInitializeWithStream {
    long m_ref = 1;
    std::wstring m_path;
    IStream* m_stream = nullptr;
public:
    ThumbProvider() { InterlockedIncrement(&g_refCount); }
    ~ThumbProvider() {
        if (m_stream) m_stream->Release();
        InterlockedDecrement(&g_refCount);
    }

    // IUnknown
    STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        if (riid == IID_IUnknown) *ppv = static_cast<IThumbnailProvider*>(this);
        else if (riid == IID_IThumbnailProvider) *ppv = static_cast<IThumbnailProvider*>(this);
        else if (riid == IID_IInitializeWithFile) *ppv = static_cast<IInitializeWithFile*>(this);
        else if (riid == IID_IInitializeWithStream) *ppv = static_cast<IInitializeWithStream*>(this);
        else { *ppv = nullptr; return E_NOINTERFACE; }
        AddRef();
        return S_OK;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&m_ref); }
    STDMETHODIMP_(ULONG) Release() override {
        long r = InterlockedDecrement(&m_ref);
        if (r == 0) delete this;
        return r;
    }

    // IInitializeWithFile
    STDMETHODIMP Initialize(LPCWSTR pszFilePath, DWORD) override {
        m_path = pszFilePath ? pszFilePath : L"";
        return S_OK;
    }
    // IInitializeWithStream：尽量从流属性拿到文件路径
    STDMETHODIMP Initialize(IStream* pstream, DWORD) override {
        if (!pstream) return E_INVALIDARG;
        m_stream = pstream;
        m_stream->AddRef();
        STATSTG st;
        if (SUCCEEDED(pstream->Stat(&st, STATFLAG_DEFAULT)) && st.pwcsName) {
            m_path = st.pwcsName;
            CoTaskMemFree(st.pwcsName);
        }
        return S_OK;
    }

    // IThumbnailProvider
    STDMETHODIMP GetThumbnail(UINT cx, HBITMAP* phbmp, WTS_ALPHATYPE* pdwAlpha) override {
        if (!phbmp || !pdwAlpha) return E_POINTER;
        *phbmp = nullptr; *pdwAlpha = WTSAT_UNKNOWN;
        if (cx == 0) cx = 256;
        if (cx > 1024) cx = 1024;

        // 1) 内嵌封面
        if (!m_path.empty()) {
            std::vector<uint8_t> data;
            if (cover::Extract(m_path.c_str(), data) && !data.empty()) {
                HBITMAP bmp = DecodeToHbitmap(data, cx);
                if (bmp) {
                    *phbmp = bmp;
                    *pdwAlpha = WTSAT_ARGB;
                    return S_OK;
                }
            }
        }
        // 2) 委托系统原处理器
        return Delegate(cx, phbmp, pdwAlpha);
    }

private:
    static HBITMAP DecodeToHbitmap(const std::vector<uint8_t>& data, UINT cx) {
        IStream* stream = SHCreateMemStream(data.data(), (UINT)data.size());
        if (!stream) return nullptr;
        Gdiplus::Bitmap src(stream);
        HBITMAP result = nullptr;
        if (src.GetLastStatus() == Gdiplus::Ok && src.GetWidth() > 0) {
            UINT w = src.GetWidth(), h = src.GetHeight();
            double scale = std::min((double)cx / w, (double)cx / h);
            if (scale > 1.0) scale = 1.0;
            UINT tw = (UINT)std::max(1.0, w * scale), th = (UINT)std::max(1.0, h * scale);
            Gdiplus::Bitmap dst(tw, th, PixelFormat32bppARGB);
            Gdiplus::Graphics g(&dst);
            g.SetInterpolationMode(Gdiplus::InterpolationModeHighQualityBicubic);
            g.DrawImage(&src, 0, 0, tw, th);
            dst.GetHBITMAP(Gdiplus::Color(0, 0, 0, 0), &result);
        }
        stream->Release();
        return result;
    }

    HRESULT Delegate(UINT cx, HBITMAP* phbmp, WTS_ALPHATYPE* pdwAlpha) {
        if (m_path.empty()) return E_FAIL;
        CLSID clsid;
        if (!ReadBackupClsid(GetExt(m_path), clsid)) return E_FAIL;
        if (clsid == CLSID_CodecRouterThumb) return E_FAIL; // 防递归

        IUnknown* unk = nullptr;
        HRESULT hr = CoCreateInstance(clsid, nullptr, CLSCTX_INPROC_SERVER, IID_IUnknown, (void**)&unk);
        if (FAILED(hr)) return hr;

        hr = E_FAIL;
        IInitializeWithFile* initFile = nullptr;
        IInitializeWithStream* initStream = nullptr;
        IThumbnailProvider* prov = nullptr;
        if (SUCCEEDED(unk->QueryInterface(IID_IInitializeWithFile, (void**)&initFile))) {
            if (SUCCEEDED(initFile->Initialize(m_path.c_str(), STGM_READ))) {
                if (SUCCEEDED(unk->QueryInterface(IID_IThumbnailProvider, (void**)&prov)))
                    hr = prov->GetThumbnail(cx, phbmp, pdwAlpha);
            }
        } else if (SUCCEEDED(unk->QueryInterface(IID_IInitializeWithStream, (void**)&initStream))) {
            IStream* fs = nullptr;
            if (SUCCEEDED(SHCreateStreamOnFileEx(m_path.c_str(), STGM_READ | STGM_SHARE_DENY_WRITE,
                                                 0, FALSE, nullptr, &fs))) {
                if (SUCCEEDED(initStream->Initialize(fs, STGM_READ))) {
                    if (SUCCEEDED(unk->QueryInterface(IID_IThumbnailProvider, (void**)&prov)))
                        hr = prov->GetThumbnail(cx, phbmp, pdwAlpha);
                }
                fs->Release();
            }
        }
        if (prov) prov->Release();
        if (initFile) initFile->Release();
        if (initStream) initStream->Release();
        unk->Release();
        return hr;
    }
};

// ---------- 类厂 ----------
class ClassFactory : public IClassFactory {
    long m_ref = 1;
public:
    ClassFactory() { InterlockedIncrement(&g_refCount); }
    ~ClassFactory() { InterlockedDecrement(&g_refCount); }
    STDMETHODIMP QueryInterface(REFIID riid, void** ppv) override {
        if (!ppv) return E_POINTER;
        if (riid == IID_IUnknown || riid == IID_IClassFactory) {
            *ppv = static_cast<IClassFactory*>(this);
            AddRef();
            return S_OK;
        }
        *ppv = nullptr;
        return E_NOINTERFACE;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&m_ref); }
    STDMETHODIMP_(ULONG) Release() override {
        long r = InterlockedDecrement(&m_ref);
        if (r == 0) delete this;
        return r;
    }
    STDMETHODIMP CreateInstance(IUnknown* outer, REFIID riid, void** ppv) override {
        if (outer) return CLASS_E_NOAGGREGATION;
        auto* p = new (std::nothrow) ThumbProvider();
        if (!p) return E_OUTOFMEMORY;
        HRESULT hr = p->QueryInterface(riid, ppv);
        p->Release();
        return hr;
    }
    STDMETHODIMP LockServer(BOOL lock) override {
        if (lock) InterlockedIncrement(&g_refCount);
        else InterlockedDecrement(&g_refCount);
        return S_OK;
    }
};

// ---------- 导出 ----------
extern "C" {

BOOL WINAPI DllMain(HINSTANCE hinst, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) {
        g_hModule = (HMODULE)hinst;
        DisableThreadLibraryCalls(hinst);
        Gdiplus::GdiplusStartupInput input;
        Gdiplus::GdiplusStartup(&g_gdipToken, &input, nullptr);
    } else if (reason == DLL_PROCESS_DETACH) {
        if (g_gdipToken) Gdiplus::GdiplusShutdown(g_gdipToken);
    }
    return TRUE;
}

__declspec(dllexport) HRESULT WINAPI DllGetClassObject(REFCLSID rclsid, REFIID riid, void** ppv) {
    if (!ppv) return E_POINTER;
    *ppv = nullptr;
    if (rclsid != CLSID_CodecRouterThumb) return CLASS_E_CLASSNOTAVAILABLE;
    auto* cf = new (std::nothrow) ClassFactory();
    if (!cf) return E_OUTOFMEMORY;
    HRESULT hr = cf->QueryInterface(riid, ppv);
    cf->Release();
    return hr;
}

__declspec(dllexport) HRESULT WINAPI DllCanUnloadNow() {
    return g_refCount == 0 ? S_OK : S_FALSE;
}

// 注册/卸载由主程序写 HKCU 完成；此处提供 regsvr32 兼容（写 HKCU 免管理员）
__declspec(dllexport) HRESULT WINAPI DllRegisterServer() {
    wchar_t path[MAX_PATH];
    GetModuleFileNameW(g_hModule, path, MAX_PATH);
    std::wstring base = L"Software\\Classes\\CLSID\\{D3A5C9E1-4B7F-4E2A-9C6D-1F8B3A5E7C90}";
    HKEY k;
    if (RegCreateKeyExW(HKEY_CURRENT_USER, (base + L"\\InprocServer32").c_str(), 0, nullptr,
                        0, KEY_WRITE, nullptr, &k, nullptr) != ERROR_SUCCESS) return E_FAIL;
    RegSetValueExW(k, nullptr, 0, REG_SZ, (const BYTE*)path, (DWORD)((wcslen(path) + 1) * 2));
    const wchar_t* tm = L"Both";
    RegSetValueExW(k, L"ThreadingModel", 0, REG_SZ, (const BYTE*)tm, (DWORD)((wcslen(tm) + 1) * 2));
    RegCloseKey(k);
    return S_OK;
}

__declspec(dllexport) HRESULT WINAPI DllUnregisterServer() {
    RegDeleteTreeW(HKEY_CURRENT_USER,
        L"Software\\Classes\\CLSID\\{D3A5C9E1-4B7F-4E2A-9C6D-1F8B3A5E7C90}");
    return S_OK;
}

} // extern "C"