# CodecRouter

识别视频编码，自动分流给不同播放器的 Windows 小工具。

打开视频时自动识别编码：常规格式（H.264 等）交给 Win10 自带的「电影和电视」，HEVC 等格式交给你指定的播放器（PotPlayer / VLC / mpv…）。每种编码走哪个播放器，在设置里自由定义。

## 功能

- **编码识别**：直接解析文件头，无需 FFmpeg。支持 MP4/MOV、MKV/WebM、AVI、FLV、MPEG-TS/M2TS、ASF/WMV、MPEG-PS/VOB、RealMedia、Ogg 九类容器，识别 HEVC、H.264、AV1、VP9/VP8/VP6、MPEG-4/2/1、WMV/VC-1、H.263、RealVideo、Theora 等编码；按内容嗅探真实容器，扩展名标错也能识别
- **路由规则**：每种编码可选「电影和电视 / 自定义播放器 / 系统默认 / 未配置」，支持启动参数模板 `{file}`。「电影和电视」仅能可靠播放 H.264 与 WMV，其余编码默认「未配置」；为任一编码选定播放器后，未配置项自动跟随；打开未配置编码时在主页面列出播放器供选择。播放器失效时自动回退到你在设置中选过的其他播放器
- **播放器扫描**：自动发现已安装的播放器，也支持手动添加绿色免安装版
- **默认打开方式**：一键注册文件关联（27 种扩展名），接管视频双击打开
- **视频封面**：可选缩略图扩展，资源管理器优先显示内嵌封面，无封面时由系统抽帧
- 识别完成自动唤起播放器并退出，不留后台

## 使用

1. 下载 [Releases](../../releases) 压缩包，解压后双击 `CodecRouterPlayer.exe`（免安装，无需 .NET）
2. 设置 → 格式规则：为 HEVC 选择你的播放器
3. 拖入视频或点「打开视频」即可

可选：设置 → 系统集成，注册默认打开方式 / 安装封面缩略图扩展。

> 注意：保持 exe 与 `Thumb/` 文件夹同级；设为默认播放器后，建议把「未知编码」规则设为具体播放器。

## 构建

需要 .NET 8 SDK；缩略图扩展需要 MinGW-w64（或 MSVC）。

```bash
# 主程序（目录式发布，ReadyToRun 预编译优化冷启动）
dotnet publish source/CodecRouter -c Release -r win-x64 --self-contained true

# 缩略图扩展（产物放到主程序目录 Thumb/ 下）
x86_64-w64-mingw32-g++ -shared -O2 -std=c++17 -o CodecRouterThumb.dll \
  source/ThumbNative/thumb.cpp -lgdiplus -lshlwapi -lole32 -luuid -static
```

## 结构

```
source/
├── CodecRouter/    # 主程序（C# WPF）：识别、路由、扫描、设置界面
└── ThumbNative/    # 缩略图扩展（C++）：封面提取 + 系统委托
```

配置保存在 `%APPDATA%\CodecRouterPlayer\settings.json`，系统集成只写当前用户注册表（免管理员），卸载即恢复。

## 许可

MIT