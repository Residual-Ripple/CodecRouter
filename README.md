<div align="center">

<img src="docs/screenshots/icon.png" width="108" alt="CodecRouter" />

# CodecRouter

**把视频交给对的播放器。**

识别视频的**真实编码**，自动分流给最合适的播放器。<br/>
常驻后台、双击即播、不弹主窗口；小到 1 MB，没有任何运行时依赖。

<sub>Windows 10 / 11 · Rust · Win32 原生自绘 · 零 .NET / 零 WebView2</sub>

</div>

![主界面 · 路由结果](docs/screenshots/main_result.png)

CodecRouter 是一个 Windows 小工具：你机器上的 `HEVC` 需要交给 PotPlayer，`H.264` 可以直接用「电影和电视」，`AV1` 留给另一个带解码器的播放器——但文件扩展名经常不可信（`.mp4` 里可能是 HEVC，`.avi` 里可能只是改了名）。CodecRouter 直接解析文件头得到真实容器与编码，再按你为每种编码配置的规则把文件交给对应播放器。

本仓库是 **Rust 重写版**：由原作者基于自己早先的 C# / WPF 版本（[Residual-Ripple/CodecRouter](https://github.com/Residual-Ripple/CodecRouter)）重写而来。识别与路由行为与原版 1:1 对齐（可用原版配置文件和注册表键位无缝互换），同时加入了常驻后台 / 托盘 / 右下角 Toast 卡片，以及一套全新的亮色界面。

---

## 目录

- [为什么是重写](#为什么是重写)
- [截图](#截图)
- [快速开始](#快速开始)
- [使用](#使用)
- [识别与路由规则](#识别与路由规则)
- [资源管理器缩略图扩展](#资源管理器缩略图扩展)
- [命令行](#命令行)
- [配置与注册表](#配置与注册表)
- [架构与目录](#架构与目录)
- [构建与测试](#构建与测试)
- [性能实测](#性能实测)
- [兼容性与已知限制](#兼容性与已知限制)
- [常见问题](#常见问题)
- [从 C# / WPF 版迁移](#从-c--wpf-版迁移)
- [卸载](#卸载)
- [许可](#许可)

---

## 为什么是重写

| | C# / WPF 版（原版） | Rust 版（本仓库） |
|---|---|---|
| 发布形态 | .NET 8 自包含发布，约 150 MB 量级 | **3 个文件，约 1.9 MB** |
| 运行时依赖 | .NET 8 + WPF 原生库 | 无（仅系统 DLL：`d2d1` / `dwrite` / `ole32` / `shell32` …） |
| 双击视频的等待 | 每次冷启动整个 WPF 应用（约 1 秒级） | 转发进程 **≈ 19 ms** 返回，常驻进程异步处理（实测） |
| 常驻托盘空闲占用 | 无此形态 | **Working Set ≈ 10 MB / 私有 ≈ 2 MB** |
| 缩略图扩展 | C++ + GDI+，需单独编译 | 纯 Rust cdylib，同一工具链产出 |
| 界面 | WPF XAML | Win32 无边框窗口 + Direct2D / DirectWrite 软件光栅化自绘 |

重写目标有三条，全部落地：

1. **行为不变**：探测输出与原版逐字节一致；`settings.json`、ProgId、CLSID、注册表键位与原版相同，可随时切回。
2. **启动不卡**：常驻后台 + 轻量转发，双击视频不再等界面启动。
3. **更小更安静**：不用时不占资源，不装运行库，不创建 D3D 设备。

---

## 截图

| 主界面 · 空态 | 主界面 · 路由结果 |
|---|---|
| ![空态](docs/screenshots/main_empty.png) | ![结果](docs/screenshots/main_result.png) |

| 设置 · 格式规则 | 设置 · 系统集成 |
|---|---|
| ![格式规则](docs/screenshots/settings_rules.png) | ![系统集成](docs/screenshots/settings_integration.png) |

| 路由结果卡片（不弹主窗口） | 未配置编码 · 播放器选择卡片 |
|---|---|
| ![结果卡片](docs/screenshots/toast_routed.png) | ![选择器](docs/screenshots/toast_picker.png) |

---

## 快速开始

发布目录（`release/`）只有三个文件：

```
release/
├── CodecRouterPlayer.exe       # 主程序：常驻后台 / 托盘 / 主界面 / 设置 / Toast
├── codecrouter.exe             # 命令行工具（可选，脚本与排查用）
└── Thumb/
    └── CodecRouterThumb.dll    # 资源管理器缩略图扩展（可选）
```

1. **第一次运行** `CodecRouterPlayer.exe`：打开主界面并常驻托盘。以后关闭主窗口只是隐藏，不会退出（托盘右键 → 退出）。
2. **设为默认打开方式**（推荐）：设置 → 系统集成 → 「注册并设为默认…」，然后在 Windows 弹出的「默认应用」页里确认。之后双击视频由 CodecRouter 接管。
3. **按编码配置播放器**：设置 → 格式规则。默认 `H.264 / WMV → 电影和电视`，其余编码「未配置」——第一次遇到未配置的编码时，右下角会弹出选择卡片让你现场选播放器，勾选「记住此选择」即可保存为该编码的规则。
4. （可选）**安装缩略图扩展**：设置 → 系统集成 → 「安装封面扩展」，让资源管理器为没有系统解码器的视频也显示封面 / 帧 / 编码卡片。
5. （可选）**开机自启动**：设置 → 系统集成 → 「开启开机自启动」，或托盘菜单勾选。

> 需要管理员权限吗？**不需要**。所有集成（文件关联、缩略图扩展、开机自启动）都只写当前用户（HKCU）。

---

## 使用

### 双击视频时发生了什么

```
双击视频
  └─ 轻量转发进程：FindWindow + WM_COPYDATA 把路径交给常驻进程，约 19 ms 后退出
        └─ 常驻进程：解析文件头 → 识别容器 / 编码 → 查规则 → 启动播放器
              ├─ 已配置 → 右下角结果卡片（3.6 s 自动消失，悬停暂停倒计时）
              └─ 未配置 → 右下角播放器选择卡片（列表 + 记住此选择 + 浏览… + 打开）
```

- **不弹主窗口**：无论成功、失败还是需要选择，都在右下角的小卡片里完成（错误卡片停留更久，5.2 s）。
- **播放器失效自动回退**：规则里指定的 exe 不存在时，会依次尝试设置里选过的其他播放器，最后回退系统默认。
- **防自循环**：如果系统默认打开方式指向本程序，会自动绕过，不会出现「自己调用自己」的死循环。

### 主界面

- 拖入视频文件或点「打开视频」：立即识别并路由，同时在 Hero 区展示 **容器格式 → 视频编码 → 路由到** 三段管线与识别依据（如 `stsd sample entry: hvc1`）。
- 「再次播放」「识别详情」：重复打开、展开完整识别信息。
- 「最近打开」：最近 8 条记录，单击即可再次打开。

### 设置窗口

| 页面 | 能做什么 |
|---|---|
| **格式规则** | 15 种编码逐行配置「播放方式 / 已装播放器 / 路径 / 参数」。播放方式支持：电影和电视、自定义播放器、系统默认、未配置。保存时校验路径存在；「全部恢复默认」还原为 H.264 / WMV → 电影和电视、其余未配置。**未配置的编码在保存时会自动跟随你配置的自定义播放器**（与原版一致）。 |
| **已装播放器** | 自动扫描注册表 App Paths（64/32 位视图）、卸载列表与常见安装目录（缓存 7 天）；支持「重新扫描」与「添加播放器」手动指定绿色版 exe。 |
| **系统集成** | 注册 / 取消默认打开方式；安装 / 卸载缩略图扩展；开关开机自启动。 |

规则参数支持 `{file}` 占位符，会被替换为视频的完整路径（带引号包裹，例如 `"{file}"`）。

### 托盘

- **左键**：打开主界面。
- **右键**：打开主界面 / 打开视频… / 设置… / 开机自启动 / 退出。

### 启动参数

| 参数 | 行为 |
|---|---|
| （无） / `--main` | 显示主窗口；已有常驻进程时转发后立即退出 |
| `<视频文件>` | 转发给常驻进程处理；若无常驻进程，则本进程常驻并处理（不弹主窗口） |
| `--tray` | 静默常驻托盘（开机自启动使用） |
| `--settings` | 直接打开设置窗口 |
| `--quit` | 让常驻进程退出 |

---

## 识别与路由规则

### 识别引擎

**先按文件内容嗅探容器，再按扩展名兜底**——扩展名标错、重命名的文件也能正确识别。

| 容器 | 说明 |
|---|---|
| MP4 / MOV（含 3GP、M4V） | 解析 `ftyp` / `moov` 盒树，读取 `stsd` sample entry |
| MKV / WebM | EBML 解析，读取 `TrackEntry` 的 `CodecID` |
| AVI | RIFF 块解析，读取 `strh` / `strf` fourcc |
| FLV | 含 Enhanced FLV（`hvc1` / `avc1` / `av01` / `vp09`） |
| MPEG-TS / M2TS | PAT → PMT → stream_type（含 192 字节封装的 M2TS） |
| ASF / WMV | ASF 对象解析，读取流属性中的压缩类型 |
| MPEG-PS（MPG / VOB） | 起始码扫描，区分 MPEG-1 / MPEG-2 |
| RealMedia（RM / RMVB） | `.RMF` 头 + `VIDO` 块 fourcc |
| Ogg（OGV） | 解析 Ogg 页与映射头，识别 Theora 标识包（`0x80 theora`） |

识别的编码：**HEVC / H.265、H.264 / AVC、AV1、VP9、VP8、VP6、MPEG-4 Part 2（Xvid/DivX）、MPEG-2、MPEG-1、WMV / VC-1、H.263（Sorenson）、RealVideo、Theora、Screen Video** 等 15 种。

- 只读取必要字节（`seek_read` 定位读），4 GB 以上的大文件也秒出结果。
- 所有越界、截断、异常长度都做了防护：随机变异 220 个样本 0 崩溃。
- 输出四项：`container`、`codec`、`codecDisplay`、`detail`（识别依据），与原版逐字节一致。

### 路由规则

每种编码一条规则，`Target` 四种取值：

| Target | 含义 | 启动方式 |
|---|---|---|
| `MoviesAndTv` | 电影和电视 | COM `IApplicationActivationManager.ActivateForFile` |
| `Custom` | 自定义播放器 | `ExePath` + `Arguments` 模板（`{file}` 占位） |
| `SystemDefault` | 系统默认 | Shell 关联（带自循环防护） |
| `Unconfigured` | 未配置 | 弹出播放器选择卡片，由你现场选择 |

- 「电影和电视」仅对 `H.264`、`WMV` 默认可用（其他编码依赖商店扩展或完全不支持），所以默认只有这两种走它，其余一律「未配置」。
- 选择卡片里「记住此选择」会把该编码写成「自定义播放器」规则并保存。
- 自定义播放器失效时按「设置里出现过的其他播放器」依次回退，全部失败则弹错误卡片。

---

## 资源管理器缩略图扩展

原版只对**内嵌封面**（MP4 `covr` / MKV 附件）有效，没有封面时依赖系统原处理器。但 Windows 10 默认并没有为 `.mp4` 等扩展名注册 `IThumbnailProvider`——结果就是「有些视频永远没有缩略图」。

Rust 版把它重写为**四级兜底**，任意视频都能给出缩略图：

| 顺序 | 来源 | 说明 |
|---|---|---|
| 1 | **内嵌封面** | 画质最好。MP4 `covr`（兼容 ISO FullBox 与 QuickTime 两种 `meta`、多个 `data` 原子逐个校验图片魔数）；MKV / WebM 附件（兼容未知长度 `Segment` / `Attachments`——ffmpeg、WebM 常见；按 `cover.*` > `small_cover` > `poster` > `folder` > 图片 mime 择优）。容器按文件头嗅探，改名文件同样可提取；同时支持 `IInitializeWithFile` 与 `IInitializeWithStream`（路径为空时直接读流）。 |
| 2 | **Media Foundation 首帧** | 没有封面时用系统解码器抽帧：取前 12 帧中亮度方差最大的一帧（避开片头黑场），支持 NV12 / RGB32 输出，并按 `MF_MT_VIDEO_ROTATION` 旋转（竖拍视频方向正确）。H.264 / WMV / MPEG-4 Part 2 等系统自带解码器的格式都会得到真实画面。 |
| 3 | **委托系统原处理器** | 安装时按 `.ext\shellex` → `SystemFileAssociations\.ext` → ProgId → `SystemFileAssociations\video` 的顺序备份原有处理器；有备份且不是自身时调用（带防递归）。 |
| 4 | **编码占位卡片** | 以上都不可用时（如没装 HEVC 扩展的 HEVC 视频、AV1 / RM / OGV / FLV 等），生成一张暖深色圆角卡片：森林绿渐变圆环播放标 + 编码短标签（`HEVC` / `H.264` / `AV1` …）+ 容器名。风格与主程序一致，在浅色资源管理器里一样醒目。 |

安装 / 卸载（只写 HKCU）：

```powershell
codecrouter thumb install      # 安装（也可在 设置 → 系统集成 里点按钮）
codecrouter thumb uninstall    # 卸载并还原
codecrouter thumb status       # 查看状态
codecrouter thumb debug .mp4 --dump   # 排查：当前生效的处理器、备份、注册表细节
codecrouter thumb extract <视频> <输出图片>  # 只提取内嵌封面（不做扩展安装）
```

> 安装 / 卸载后若缩略图没有立即刷新，重启资源管理器或注销重登即可。

---

## 命令行

`codecrouter.exe` 把界面里的能力全部暴露出来，适合脚本调用与排查问题：

```
codecrouter probe <视频> [--json]                    识别容器与编码
codecrouter route <视频> [--dry-run] [--json]        按当前设置路由（--dry-run 只显示目标，不启动）
codecrouter rules [--json]                           列出各编码规则
codecrouter rule set <编码> <tv|custom|system|unconfigured> [--exe 路径] [--args 模板]
codecrouter scan [--force] [--json]                  扫描已安装播放器
codecrouter status [--json]                          设置 / 常驻进程 / 系统集成状态
codecrouter register | unregister                    注册 / 取消注册默认打开方式
codecrouter thumb install | uninstall | status | debug [扩展名] [--dump]
codecrouter thumb extract <视频> <输出图片>          提取内嵌封面
codecrouter autostart on | off | status              开机自启动
codecrouter ipc ping | open <视频> | show | settings | quit   与常驻进程通信
codecrouter settings path                            打印设置文件路径
```

示例：

```powershell
# 看看这个文件到底是什么编码（按内容而不是扩展名）
codecrouter probe "D:\Videos\demo.mp4" --json
# {"container":"MP4/MOV","codec":"HEVC","codecDisplay":"HEVC / H.265","detail":"stsd sample entry: hvc1"}

# 只预演路由，不真的启动播放器
codecrouter route "D:\Videos\demo.mp4" --dry-run

# 脚本改规则：把 AV1 交给 PotPlayer
codecrouter rule set AV1 custom --exe "C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe" --args '"{file}"'

# 通过常驻进程打开（等同双击）
codecrouter ipc open "D:\Videos\demo.mp4"
```

---

## 配置与注册表

### 设置文件

`%APPDATA%\CodecRouterPlayer\settings.json`（v2），字段名、枚举数值、字段顺序与原版一致；能直接读取原版配置，并自动迁移 v1 文件。

| 字段 | 说明 |
|---|---|
| `Rules` | `{ "<编码>": { "Target": 0..3, "ExePath": "...", "Arguments": "\"{file}\"" } }`；`0=电影和电视 1=自定义 2=系统默认 3=未配置` |
| `RecentFiles` | 最近打开，最多 8 条 |
| `CustomPlayers` | 手动添加的播放器 `{ "Name", "ExePath" }` |
| `Version` | 固定 `2` |
| `PlayerCache` / `PlayerCacheTime` | 播放器扫描缓存（7 天） |

环境变量 `CODECROUTER_SETTINGS_PATH` 可临时指定另一份设置文件（测试 / 多套配置）。

### 注册表（全部 HKCU，免管理员）

| 键 | 用途 |
|---|---|
| `Software\Classes\CodecRouterPlayer.Video` | ProgId（`shell\open\command` 指向 `CodecRouterPlayer.exe "%1"`） |
| `Software\Classes\.<ext>\OpenWithProgids` · `PerceivedType` | 27 种视频扩展名注册 |
| `Software\CodecRouterPlayer\Capabilities` · `Software\RegisteredApplications` | 「默认应用」列表展示 |
| `Software\Classes\CLSID\{D3A5C9E1-4B7F-4E2A-9C6D-1F8B3A5E7C90}` | 缩略图扩展 COM 类 |
| `Software\Classes\.<ext>\ShellEx\{e357fccd-…}` | 缩略图处理器绑定（安装时写入） |
| `Software\CodecRouterPlayer\ThumbBackup` | 安装缩略图扩展时备份的原处理器 CLSID |
| `Software\Microsoft\Windows\CurrentVersion\Run\CodecRouterPlayer` | 开机自启动 |

> Windows 10 / 11 的「最终默认应用」仍由用户在系统设置里确认，程序会打开「默认应用」页并引导确认，但不会也无法绕过系统限制。

---

## 架构与目录

四个 crate，`codec-core` 不依赖任何 UI：

| crate | 产物 | 职责 |
|---|---|---|
| `codec-core` | 库 | 探测引擎、封面提取、品牌图标渲染、设置兼容与迁移、播放器扫描、启动路由、系统集成、单实例 IPC |
| `codecrouter` | `codecrouter.exe` | 命令行工具（也是所有能力的集成测试入口） |
| `codecrouter-player` | `CodecRouterPlayer.exe` | Win32 原生 GUI：常驻托盘、转发、Toast、主窗口、设置窗口 |
| `codecrouter-thumb` | `CodecRouterThumb.dll` | 缩略图 COM 扩展（`IThumbnailProvider` + MF 抽帧 + 占位卡片） |

```
.
├── Cargo.toml                    # workspace
├── rust-toolchain.toml           # 固定 stable-x86_64-pc-windows-gnu
├── build.sh / build.ps1          # 一键构建并组装 release/
├── assets/app.ico                # 代码生成的 9 尺寸图标（构建时嵌入 exe）
├── docs/screenshots/             # README 截图
├── release/                      # 发布产物（三件套）
├── crates/
│   ├── codec-core/src/
│   │   ├── probe.rs              # 九类容器探测引擎
│   │   ├── cover.rs              # MP4 covr / MKV 封面附件提取
│   │   ├── brand.rs              # SDF 图标渲染 + ICO / RT_ICON 输出
│   │   ├── settings.rs           # settings.json v1/v2 兼容
│   │   ├── scanner.rs            # 播放器扫描（注册表 + 常见目录 + 缓存）
│   │   ├── launcher.rs           # 启动路由（UWP COM / 自定义 / 系统默认 / 回退）
│   │   ├── shell.rs              # 默认打开方式、缩略图注册、自启动
│   │   ├── ipc.rs                # 隐藏窗口 + WM_COPYDATA 转发
│   │   └── codec.rs              # 编码常量、显示名、扩展名
│   ├── codecrouter/src/main.rs   # CLI
│   ├── codecrouter-player/src/
│   │   ├── main.rs               # 启动模式分发（转发 / 常驻）
│   │   ├── app.rs                # 共享状态、托盘 + IPC 控制器、路由调度
│   │   ├── main_window.rs        # 主窗口（Hero 管线 / 最近打开）
│   │   ├── settings_window.rs    # 设置窗口（三页 + 原生 EDIT + 下拉弹层）
│   │   ├── toast.rs              # 右下角 Toast / 选择器卡片
│   │   ├── widgets.rs            # 控件绘制、图标、文件对话框、输入对话框
│   │   ├── gfx.rs                # Direct2D / DirectWrite 封装（像素吸附）
│   │   ├── theme.rs              # Light Editorial 设计变量（暖白 + 森林绿）
│   │   └── win.rs                # 无边框窗口、DPI、窗口外观、消息基础设施
│   ├── codecrouter/examples/     # gen_icon（生成 ICO）、fakeplayer（假播放器）
│   └── codecrouter-thumb/
│       ├── src/
│       │   ├── lib.rs            # COM 接口、四级兜底编排
│       │   ├── frame.rs          # Media Foundation 抽帧
│       │   ├── render.rs         # D2D + DWrite 占位卡片
│       │   └── bitmap.rs         # HBITMAP / 缩放工具
│       └── examples/             # thumb_check（DLL 缩略图验证）、mf_frame_check
└── samples/                      # 合成测试样本
```

**界面实现要点**

- **Light Editorial 设计语言**：暖白底 `#F6F6F1`、纯白卡片、森林绿主色 `#527A43 → #6F965C`、墨绿黑文字 `#252921`。
- **图标「Prism Ring」**：渐变圆角方块 + 白色圆环与圆角播放三角，用有符号距离场（SDF）逐像素抗锯齿渲染，16–256 px 一眼干净；生成的多尺寸 ICO 通过 `windres` / `rc.exe` 嵌入 exe，界面内品牌标记、托盘、窗口图标同源。
- **边缘质感**：所有填充矩形吸附到设备像素网格、发丝线恒为 1 设备像素；自绘 1 px 窗口轮廓；Win11 使用系统原生圆角（`DWMWA_WINDOW_CORNER_PREFERENCE`），Win10 退回干净直角 + 圆角窗口区域（Toast）。
- 全部界面用 Direct2D + DirectWrite **软件光栅化**自绘：不创建 D3D 设备，低配 / 远程桌面 / 多显示器混合 DPI 都能跑。

---

## 构建与测试

### 环境

- Windows 10 / 11 x64
- Rust：`rustup` 安装 `stable-x86_64-pc-windows-gnu`（`rust-toolchain.toml` 已固定，rustup 会自动拉取）
- 链接器：MinGW-w64（gcc 16.x，MSVCRT / UCRT 均可）。本仓库使用时放在 `.tools/mingw64/bin`
- 不需要 .NET SDK，不需要装 Visual Studio

> 想改用 MSVC：把 `rust-toolchain.toml` 的 channel 改为 `stable-x86_64-pc-windows-msvc`，安装 VS Build Tools（`VC.Tools.x86.x64` + Windows SDK）即可，源码无需改动；`build.rs` 会自动改用 `rc.exe` 嵌入图标。

### 构建

```bash
./build.sh          # 或 PowerShell：.\build.ps1
```

等价于：

```bash
export PATH="$PWD/.tools/mingw64/bin:$PATH"
cargo build --release --workspace
cp target/release/CodecRouterPlayer.exe target/release/codecrouter.exe release/
cp target/release/CodecRouterThumb.dll release/Thumb/
```

图标由代码生成。改了 `brand.rs` 的几何或配色后重新生成：

```bash
cargo run -p codecrouter --example gen_icon   # 写出 assets/app.ico（9 个尺寸）
cargo build --release -p codecrouter-player    # build.rs 用 windres 嵌入 exe
```

### 测试

```bash
export PATH="$PWD/.tools/mingw64/bin:$PATH"
cargo test --workspace
```

**40 项测试全部通过**：

| 范围 | 数量 | 覆盖 |
|---|---|---|
| `codec-core` | 36 | 探测九类容器 / 各编码 / 边界畸形；封面提取（未知长度 Segment、QuickTime `meta`、多 `data` 原子）；品牌图标渲染与 ICO 布局；设置兼容与迁移；扫描过滤；启动校验；GUID 校验 |
| `codecrouter-player` | 2 | 运行时图标生成、颜色工具 |
| `codecrouter-thumb` | 2 | 占位卡片文字渲染（像素级断言）；COM 端到端（`DllGetClassObject → IClassFactory → IThumbnailProvider`、内嵌 PNG 封面解码为 HBITMAP、`IInitializeWithStream` 流路径、无封面退回占位卡片、引用计数与卸载） |

**与原版的行为对照**（`codec-core` 探测引擎 vs 从原仓库编译的 C# `CodecProbe.cs`，逐文件比对）：

| 语料 | 结果 |
|---|---|
| 合成语料 124 个（九类容器 × 各编码 × 扩展名标错 / 截断 / 乱序 / 音频轨在前 / 64 位 box 等） | **124 / 124 完全一致** |
| 随机变异 220 个（截断、翻字节、插入、清零） | **220 / 220 完全一致，0 崩溃** |
| 真实视频 12 个（mp4 / mkv / webm / avi / ts / vob / mpg / rm / flv / ogv / wmv） | **12 / 12 完全一致** |

开发用的小工具：`thumb_check` 与 `mf_frame_check` 在 `codecrouter-thumb/examples/`（分别验证 DLL 的 `GetThumbnail` 输出与 Media Foundation 抽帧），`gen_icon` 与 `fakeplayer` 在 `codecrouter/examples/`（生成 ICO、记录参数的路由测试假播放器）。

---

## 性能实测

本机：Windows 10 22H2 / 16 GB / AMD RX 6650 XT，Release 构建：

| 指标 | 数值 |
|---|---|
| 发布体积 | 主程序 1.03 MB + CLI 0.54 MB + 缩略图 DLL 0.31 MB ≈ **1.9 MB** |
| 常驻托盘空闲 | Working Set **≈ 10.3 MB** / 私有 **≈ 2.3 MB**（此时不加载任何渲染 DLL） |
| 双击视频的转发进程 | **≈ 19 ms**（转发完成即退出，后续在常驻进程异步完成） |
| 弹出一张 Toast | Working Set ≈ 20 MB |
| 打开主界面 | Working Set ≈ 34 MB |
| 冷启动到主界面可见 | **≈ 30 ms**（热缓存实测，3 次取样） |

---

## 兼容性与已知限制

- **只在 Windows 上**：使用 Win32 / Direct2D / DirectWrite / Media Foundation / COM，无跨平台计划。
- **Win11 特性分支**：系统原生圆角、缩略图处理器备份与委托等 Win11 行为已实现并带实测回退，但本机为 Win10 22H2，未在 Win11 实机逐项验证；无论哪个系统，缩略图都有四级兜底保证出图。
- **HEVC / AV1 抽帧**取决于系统是否安装对应解码器（HEVC 视频扩展 / AV1 视频扩展）；没装时缩略图会退到占位卡片（有内嵌封面时仍显示封面）。
- **默认应用确认**：Windows 不允许程序静默修改默认应用，`注册` 后需要在系统弹出的「默认应用」页确认一次。
- **UIPI**：常驻进程通过 `WM_COPYDATA` 接收转发；若常驻进程以管理员身份运行而转发进程不是（或反之），跨权限消息会被系统拦截——请保持两者权限一致。
- **多显示器混合 DPI**：按 `WM_DPICHANGED` 实时重建布局与渲染目标，已实现；极端缩放（如 175%）下的微调以实际观感为准。
- **探测范围**：识别 9 类容器与 15 种编码，不做完整解码；奇异的封装（如私有容器、DRM 加密流）可能落到「未知」。

---

## 常见问题

**双击视频没反应？**
先看托盘图标是否在（常驻进程是否活着）。也可以在命令行跑 `codecrouter status` 查看常驻状态，或直接双击 `CodecRouterPlayer.exe` 让它常驻。

**装了缩略图扩展但缩略图没变？**
重启资源管理器即可：`Ctrl+Shift+Esc` 打开任务管理器 → 找到「Windows 资源管理器」→ 右键「重新启动」。仍不对时用 `codecrouter thumb debug .mp4 --dump` 看看当前生效的处理器与备份。

**某个编码一直提示「未配置」？**
这是设计如此：「电影和电视」对 HEVC / AV1 / MPEG-2 等并不可靠，所以默认只把 H.264 / WMV 交给它。第一次遇到未配置编码时在卡片里选一个播放器并勾「记住此选择」，或在设置里配置即可（保存后其余未配置项会自动跟随）。

**播放器路径改了 / 卸载了？**
路由时会检测 exe 是否存在，失效则按其他播放器依次回退；改路径请到设置 → 格式规则里更新，或 `codecrouter rule set` 一条命令搞定。

**能不能同时装 C# / WPF 原版？**
两者共用同一份 `settings.json`、同一个 ProgId 与 CLSID，建议只保留一个，避免互相覆盖「默认打开方式」。切换方法见下节。

**它会上传数据吗？**
不会。程序不联网，所有识别、配置、缩略图都在本地完成。

---

## 从 C# / WPF 版迁移

Rust 版与 C# 版**共用同一套数据**，切换零成本：

- 配置：`%APPDATA%\CodecRouterPlayer\settings.json`（v1 自动迁移到 v2）
- 注册表：ProgId `CodecRouterPlayer.Video`、缩略图 CLSID、开机自启动键位完全相同

**从原版切到 Rust 版**：退出原版（包括托盘）→ 用 `release\` 覆盖原程序目录（或直接运行本仓库 `release\` 里的 exe）→ 设置 → 系统集成 → 「注册并设为默认…」（把 ProgId 命令指向新 exe）→ 缩略图扩展如已装，先 `codecrouter thumb uninstall` 再 `codecrouter thumb install`（让它指向新 DLL）。

**切回原版**：退出 Rust 版 → 运行原版 exe → 在原版设置里重新注册默认打开方式 / 缩略图扩展即可。配置文件双方都能直接读，不必删除。

---

## 卸载

按下面几步可以清得干干净净（都不需要管理员）：

```powershell
cd release
.\codecrouter.exe unregister          # 取消默认打开方式
.\codecrouter.exe thumb uninstall     # 卸载缩略图扩展（还原原处理器）
.\codecrouter.exe autostart off       # 关闭开机自启动
.\codecrouter.exe ipc quit            # 退出常驻进程
```

然后删除程序目录，并视需要删除配置目录 `%APPDATA%\CodecRouterPlayer\`。

---

## 许可

MIT。功能与行为源自同一作者的 C# / WPF 版 [Residual-Ripple/CodecRouter](https://github.com/Residual-Ripple/CodecRouter)（MIT）。

界面字体使用系统自带的 Microsoft YaHei UI；图标与占位卡片均由代码绘制——`.ico` 由同一套 SDF 渲染器生成并嵌入 exe，界面元素实时绘制，不依赖外部图片资源。
