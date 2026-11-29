# 码上播 · CodecRouter

> 识别编码，马上分流播放 —— Windows 视频编码路由播放器

[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-blue)](#)
[![.NET](https://img.shields.io/badge/.NET-8.0%20WPF-512BD4)](#)
[![License](https://img.shields.io/badge/license-MIT-green)](#)

**码上播**是一款播放器形态的 Windows 工具：打开视频文件时自动识别视频编码，按编码把文件分流给不同的播放器——常规格式交给 Win10 自带的「电影和电视」，HEVC 等格式交给你指定的播放器（PotPlayer / VLC / mpv…）。每种编码走哪个播放器，完全由你定义。

## 为什么需要它

Win10 自带播放器对 HEVC 等编码支持不佳（需要付费扩展），而第三方播放器虽全能却未必是你日常首选。码上播让你**两全其美**：

- 双击视频 → 自动识别编码 → 常规格式用系统「电影和电视」，HEVC 用 PotPlayer
- 无需手动选择播放器，无需转换格式
- 识别完成后自动退出，不留后台进程

## 功能特性

### 编码识别（无需 FFmpeg）
直接解析容器文件头：

| 容器 | 识别方式 | 可识别编码 |
|------|---------|-----------|
| MP4 / MOV / M4V | `stsd` sample entry | HEVC (hvc1/hev1)、H.264、AV1、VP9/VP8、MPEG-4 |
| MKV / WebM | EBML `CodecID` | HEVC、H.264、AV1、VP9/VP8、MPEG-2/1 |
| AVI | `strf` FourCC | HEVC、H.264、Xvid/DivX、WMV 等 |
| TS / WMV / FLV / MPG | 容器推断 | 走「未知/其他」规则 |

### 路由规则
- 每种编码独立配置：**电影和电视 / 自定义播放器 / 系统默认**
- 默认规则：HEVC → 自定义播放器，其余 → 电影和电视
- 自定义播放器支持启动参数模板（`{file}` 替换为视频完整路径）
- 「电影和电视」通过 COM `ActivateForFile` 携带文件激活，失败自动降级系统默认

### 播放器管理
- 自动扫描注册表（App Paths / 卸载列表）与常见安装目录，识别 VLC、PotPlayer、MPC-HC/BE、mpv等播放器
- **手动添加**绿色免安装播放器（命名 + 徽章 + 可移除，持久保存）
- 规则行下拉直选已装播放器，路径完整回显

### 系统集成（免管理员，全部写 HKCU）
- **默认打开方式**：一键注册 ProgId + 17 种视频扩展名关联，引导系统「默认应用」页确认（遵循 Win10 UserChoice 安全机制）
- **资源管理器视频封面**：原生 C++ 缩略图扩展（IThumbnailProvider）
  - 优先提取内嵌封面：MP4 `covr` atom、MKV cover/poster 附件
  - 无封面时委托系统原缩略图处理器抽帧，效果与正常播放器一致
  - 安装前备份原处理器，卸载即恢复系统原状

## 快速开始

### 直接使用
1. 下载 [Releases](../../releases) 中的压缩包并解压（保持 `CodecRouterPlayer.exe` 与 `Thumb/` 同级）
2. 双击运行，无需安装 .NET（已内置运行时）
3. 设置 → 已装播放器：确认扫描结果，绿色播放器点「添加播放器」
4. 设置 → 格式规则：为 HEVC 选择播放器
5. 拖入视频或点「打开视频」

### 接管双击播放
设置 → 系统集成 → 「注册并设为默认…」，在弹出的系统设置页将视频格式默认应用选为「编码路由播放器」。

### 显示视频封面
设置 → 系统集成 → 「安装封面扩展」。若图标未刷新，重启资源管理器。

## 从源码构建

环境要求：
- [.NET 8 SDK](https://dotnet.microsoft.com/download/dotnet/8.0)（主程序）
- MinGW-w64 g++（缩略图扩展，Linux 交叉编译或 Windows 原生均可）

```bash
# 主程序（单文件自包含）
dotnet publish source/CodecRouter/CodecRouter.csproj -c Release -r win-x64 \
  --self-contained true -p:PublishSingleFile=true \
  -p:IncludeNativeLibrariesForSelfExtract=true -p:EnableCompressionInSingleFile=true

# 缩略图扩展（放到主程序目录的 Thumb/ 下）
x86_64-w64-mingw32-g++ -shared -O2 -std=c++17 -o CodecRouterThumb.dll \
  source/ThumbNative/thumb.cpp -lgdiplus -lshlwapi -lole32 -luuid -static

# 软件图标（可选，需 Python + Pillow）
python3 source/ThumbNative/make_icon.py
```

Windows 下用 MSVC 编译缩略图扩展亦可，链接 `gdiplus.lib shlwapi.lib ole32.lib`。

## 项目结构

```
├── CodecRouterPlayer.exe      # 主程序（发布产物）
├── Thumb/
│   └── CodecRouterThumb.dll   # 缩略图扩展（发布产物）
└── source/
    ├── CodecRouter/           # 主程序 C# .NET 8 WPF
    │   ├── CodecProbe.cs      # 容器解析 / 编码识别
    │   ├── PlayerLauncher.cs  # 播放器启动（COM 激活 / 进程 / shell）
    │   ├── PlayerScanner.cs   # 已装播放器扫描
    │   ├── ShellIntegration.cs# 默认关联注册 / 缩略图安装卸载
    │   ├── AppSettings.cs     # 规则与配置持久化
    │   ├── MainWindow.xaml    # 主界面
    │   ├── SettingsWindow.xaml# 设置界面
    │   └── app.ico            # 软件图标
    └── ThumbNative/           # 缩略图扩展 C++
        ├── thumb.cpp          # COM IThumbnailProvider 实现
        ├── cover.h            # 内嵌封面提取（MP4/MKV）
        └── make_icon.py       # 图标生成脚本
```

## 配置与数据

| 位置 | 内容 |
|------|------|
| `%APPDATA%\CodecRouterPlayer\settings.json` | 路由规则、最近列表、手动添加的播放器 |
| `HKCU\Software\CodecRouterPlayer` | 系统集成注册、缩略图原处理器备份 |
| `HKCU\Software\Classes\CodecRouterPlayer.Video` | 文件关联 ProgId |

删除以上内容即可完全恢复出厂状态（或在设置页逐项卸载/取消注册）。

## 已知边界

- 加密视频（`encv`）与 TS 流无法从容器头判定编码，走 UNKNOWN 规则，建议将其设为兼容性好的播放器
- 移动程序目录后需重新执行「注册默认打开方式」与「安装缩略图扩展」（注册表记录绝对路径）
- Win10 默认应用的最终确认必须在系统设置页完成，这是系统安全机制，任何第三方程序都不能绕过

## 路线图

- [ ] 批量扫描目录 / 按分辨率、HDR 路由
- [ ] 记住每个文件的播放器选择
- [ ] 更多容器支持（FLV 头解析、TS PMT 解析）
- [ ] 浅色主题

## 许可

[MIT](LICENSE)