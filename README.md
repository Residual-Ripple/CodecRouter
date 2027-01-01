# CodecRouter · Rust 重写版

> 识别视频编码，自动分流给不同播放器的 Windows 小工具 —— 用 Rust 完整重写 [Residual-Ripple/CodecRouter](https://github.com/Residual-Ripple/CodecRouter)，
> 功能 1:1 对齐，并加入 **常驻后台 / 托盘 / 右下角 Toast 卡片** 与 **全新的视觉设计**。

- 主程序：`CodecRouterPlayer.exe`（约 1.0 MB，含内嵌多尺寸图标资源；Win32 原生自绘，零运行时依赖）
- 命令行：`codecrouter.exe`（约 530 KB）
- 缩略图扩展：`Thumb\CodecRouterThumb.dll`（约 310 KB，纯 Rust COM DLL）
- 参考项目：C# WPF（.NET 8 自包含发布约 150 MB）+ C++ 缩略图扩展

---

## 一、和原版相比做了什么

### 1. 功能 1:1 对齐

| 模块 | 说明 |
|---|---|
| 编码探测 | 内容嗅探 + 扩展名兜底；MP4/MOV、MKV/WebM、AVI、FLV、MPEG-TS/M2TS、ASF/WMV、MPEG-PS、RealMedia、Ogg 九类容器；HEVC/H.264/AV1/VP9/VP8/VP6/MPEG-4/2/1/WMV/VC-1/H.263/RealVideo/Theora/Screen Video 等编码；**输出与原版逐字节一致**（容器/编码/显示名/识别依据） |
| 路由规则 | 电影和电视 / 自定义播放器 / 系统默认 / 未配置；`{file}` 参数模板；「电影和电视」仅 H.264、WMV 默认可用，其余默认「未配置」；保存时未配置项自动跟随第一个可用自定义播放器；播放器失效时依次回退到设置中选过的其他播放器；系统默认即本程序时防自循环 |
| 播放器扫描 | 注册表 App Paths（64/32 位视图）、卸载列表、常见安装目录，7 天缓存；支持手动添加绿色版 |
| 系统集成 | 一键注册默认打开方式（ProgId `CodecRouterPlayer.Video` + OpenWithProgids + Capabilities，27 种扩展名，全部 HKCU）；缩略图扩展安装/备份/卸载；`SHChangeNotify` 通知 |
| 缩略图扩展 | `IThumbnailProvider` + `IInitializeWithFile` + `IInitializeWithStream`；**四级兜底**：内嵌封面（MP4 `covr` / MKV 附件）→ Media Foundation 首帧抽帧 → 安装时备份的系统原处理器（防递归）→ 带编码标识的品牌占位卡片。任意视频都能给出缩略图 |
| 数据兼容 | 直接读写 `%APPDATA%\CodecRouterPlayer\settings.json`（v2 格式、数字枚举、PascalCase 字段、v1→v2 迁移）；注册表键位、ProgId、CLSID 与原版一致，可与原版无缝互相替换 |

### 2. 新增：常驻后台（解决冷启动慢）

- 首次启动后常驻托盘；之后双击视频（或命令行带文件启动）时，新进程只做一次 `FindWindow + WM_COPYDATA` 转发就退出，**实测 17 ms 内返回**，由常驻进程完成探测 → 路由 → 弹卡片。
- **双击文件不再弹出主窗口**：右下角滑入一张小卡片（Toast）显示「文件名 / 编码 / 容器 → 播放器 / 状态」，3.6 秒自动消失，带倒计时进度条，鼠标悬停暂停。
- 未配置编码时，Toast 变为**紧凑播放器选择卡片**（列表 + 「记住此选择」+「浏览…」+「打开」），同样不弹主窗口。
- 托盘图标右键菜单：打开主界面 / 打开视频… / 设置… / 开机自启动 / 退出；关闭主窗口仅隐藏到托盘。
- 可选开机自启动（HKCU Run，默认关闭，设置页或托盘菜单可切换）。
- 隐藏窗口时释放 Direct2D 渲染目标；纯托盘常驻时不加载任何渲染 DLL（延迟创建工厂）。

### 3. 全新视觉设计（与参考项目区分）

原版是「深蓝 + 薄荷绿」，本版是独立的 **Light Editorial** 设计语言（暖白 + 森林绿）：

- 暖白底 `#F6F6F1` / 侧栏 `#EDEFE8` / 卡片纯白 `#FFFFFF`，森林绿主色 `#527A43 → #6F965C`，文字墨绿黑 `#252921`，描边 `#E2E4DC / #CBD4C4`
- 左侧图标栏 + 大标题 Hero 区 + **「容器 → 编码 → 播放器」管线式结果展示**（原版是三格并排徽章）
- 浅鼠尾草绿卡片与胶囊状态条、渐变描边 Hero 卡片、圆角弹层；Toast 为纯白浮层（选择器列表带暖白底 + 细描边，选中行浅鼠尾草绿 + 森林绿边框）
- **应用图标「Prism Ring」**：森林绿渐变圆角方块 + 白色圆环与圆角播放三角，用 SDF（有符号距离场）逐像素抗锯齿渲染，16–256 px 全尺寸一致；多尺寸 ICO 通过 `windres` 嵌入 exe（资源管理器/任务栏/快捷方式显示），界面内品牌标记、托盘与窗口图标同源
- **边缘质感打磨**：所有填充矩形吸附到设备像素网格、发丝线恒为 1 设备像素（任意 DPI 都不糊）；自绘 1px 窗口轮廓 + Win10 亮色系统框 / Win11 原生圆角（`DWMWA_WINDOW_CORNER_PREFERENCE`）；Toast 与下拉弹层同样走系统圆角（Win10 退回圆角窗口区域）；设置导航图标为更干净的滑杆
- 设置页统一新风格：徽章化编码列表、行内展开/折叠、原生 EDIT 输入框（暖白底 + 深色文字，中文输入法/选区/光标正常）、浅色圆角下拉弹层
- 全部界面 Direct2D + DirectWrite 软件光栅化自绘：不创建 D3D 设备，低配设备/远程桌面也能跑

### 4. 优化对比（本机实测，Release）

| 指标 | 原版（.NET 8 WPF 自包含 + C++ DLL） | Rust 重写版 |
|---|---|---|
| 发布体积 | 目录式发布约 150 MB 量级（压缩包数十 MB） | **1.4 MB**（3 个文件） |
| 运行时依赖 | .NET 8 运行时 + WPF 原生库 | 无（仅系统 DLL：d2d1/dwrite/ole32/shell32…） |
| 常驻托盘空闲内存 | 无此形态 | **Working Set ≈ 10.6 MB / 私有 ≈ 2.6 MB** |
| 双击打开视频的额外等待 | 每次冷启动整个 WPF 应用（约 1 秒级） | 转发实例 **≈ 17 ms**（常驻进程异步处理） |
| 显示 Toast 时内存 | — | Working Set ≈ 22 MB |
| 显示主窗口时内存 | WPF 应用常驻约 100 MB+ | Working Set ≈ 36 MB |
| 探测引擎 | 每包多次 `Read/Seek`，PS 分配 1 MB 缓冲 | `seek_read` 定位读取、零额外分配、无 panic 保证 |
| 缩略图扩展 | C++ + GDI+，需 MinGW/MSVC 单独编译 | 纯 Rust cdylib + WIC，同一工具链产出 |

> 说明：WPF 原版体积/内存为经验量级；Rust 版数据为本机（Win10 22H2 / 16 GB / RX 6650 XT）实测。

---

## 二、目录结构

```
.
├── Cargo.toml                  # workspace
├── rust-toolchain.toml         # 固定 stable-x86_64-pc-windows-gnu
├── build.sh / build.ps1        # 一键构建并组装 release/
├── release/                    # 发布产物
│   ├── CodecRouterPlayer.exe   # GUI 主程序（常驻后台 / 托盘 / Toast）
│   ├── codecrouter.exe         # 命令行工具
│   └── Thumb/CodecRouterThumb.dll
├── samples/                    # 合成测试样本（hvc1/avc1/AV1/改扩展名）
├── crates/
│   ├── codec-core/             # 核心库（无 UI 依赖）
│   │   └── src/
│   │       ├── probe.rs        # 九类容器探测引擎（含 29 项单元测试）
│   │       ├── cover.rs        # MP4 covr / MKV 封面附件提取
│   │       ├── settings.rs     # 兼容原版的 settings.json（含迁移、时间工具）
│   │       ├── scanner.rs      # 播放器扫描（注册表 + 常见目录 + 缓存）
│   │       ├── launcher.rs     # 启动路由（UWP COM 激活 / 自定义 / 系统默认 / 回退链）
│   │       ├── shell.rs        # 默认打开方式、缩略图注册、开机自启动
│   │       ├── ipc.rs          # 常驻进程单实例转发（隐藏窗口 + WM_COPYDATA）
│   │       └── codec.rs        # 编码常量、显示名、扩展名
│   ├── codecrouter/            # CLI（probe / route / rules / scan / register / thumb / ipc …）
│   ├── codecrouter-player/     # GUI（Win32 原生自绘）
│   │   └── src/
│   │       ├── main.rs         # 启动模式分发（转发 / 常驻）
│   │       ├── app.rs          # 共享状态、控制器窗口（托盘 + IPC）、路由调度
│   │       ├── main_window.rs  # 主窗口
│   │       ├── settings_window.rs # 设置窗口（三页 + 原生 EDIT + 下拉弹层）
│   │       ├── toast.rs        # 右下角 Toast / 选择器卡片
│   │       ├── widgets.rs      # 控件绘制、图标生成、文件对话框、输入对话框、PopupList
│   │       ├── gfx.rs          # Direct2D / DirectWrite 封装
│   │       ├── theme.rs        # Light Editorial 设计变量（暖白 + 森林绿）
│   │       └── win.rs          # 无边框窗口、DPI、消息循环基础设施
│   └── codecrouter-thumb/      # 缩略图 COM DLL（含 COM 端到端测试）
└── .tools/                     # 本地工具链（MinGW-w64、.NET SDK 对照用，不入库）
```

---

## 三、构建

### 环境

- Windows 10/11 x64
- Rust 工具链：`rustup` 安装 `stable-x86_64-pc-windows-gnu`（`rust-toolchain.toml` 已固定，`rustup` 会自动拉取）
- 链接器：MinGW-w64（gcc 16.2，MSVCRT 或 UCRT 均可）。本仓库放在 `.tools/mingw64/bin`（MSYS2 包：`gcc / binutils / crt / headers / winpthreads / libwinpthread-git / windows-default-manifest / libiconv / zlib / zstd / gmp / mpfr / mpc / isl`）
- 不需要 .NET SDK、不需要 Visual Studio

> 想改用 MSVC 工具链：把 `rust-toolchain.toml` 改成 `channel = "stable-x86_64-pc-windows-msvc"` 并安装 VS Build Tools（VC.Tools.x86.x64 + Windows SDK）即可，源码无需改动。

### 构建命令

```bash
./build.sh          # 或 PowerShell: .\build.ps1
```

等价于：

```bash
export PATH="$PWD/.tools/mingw64/bin:$PATH"
cargo build --release --workspace
cp target/release/CodecRouterPlayer.exe target/release/codecrouter.exe release/
cp target/release/CodecRouterThumb.dll release/Thumb/
```

图标由代码生成，需要重新生成 exe 图标资源时：

```bash
cargo run -p codecrouter --example gen_icon   # 写出 assets/app.ico（9 个尺寸）
cargo build --release -p codecrouter-player    # build.rs 用 windres 把它嵌入 exe
```

### 测试

```bash
export PATH="$PWD/.tools/mingw64/bin:$PATH"
cargo test --workspace
```

- `codec-core`：36 项（探测九类容器/各编码/边界畸形、封面提取含未知长度 Segment 与 QuickTime meta、品牌图标渲染与 ICO 布局、设置兼容与迁移、扫描过滤、启动校验、GUID 校验等）
- `codecrouter-player`：2 项（运行时图标生成、颜色工具）
- `codecrouter-thumb`：3 项（占位卡片文字渲染；COM 端到端：`DllGetClassObject → IClassFactory → IThumbnailProvider`，内嵌 PNG 封面经 WIC 解码为 HBITMAP、`IInitializeWithStream` 流路径、无封面时退回占位卡片、引用计数与卸载）

### 与原版的行为对照

`codec-core` 的探测引擎与从原仓库直接编译的 C# `CodecProbe.cs`（.NET 8 控制台）逐文件对比：

| 语料 | 结果 |
|---|---|
| 合成语料 124 个（九类容器 × 各编码 × 扩展名标错 / 截断 / 乱序 / 音频轨在前 / 64 位 box 等） | **124 / 124 完全一致** |
| 随机变异 220 个（截断、翻字节、插入、清零） | **220 / 220 完全一致，0 崩溃** |
| 真实视频样本 12 个（mp4/mkv/webm/avi/ts/vob/mpg/rm/flv/ogv/wmv） | **12 / 12 完全一致** |

---

## 四、使用

### 常驻后台

1. 运行 `release\CodecRouterPlayer.exe`：打开主界面并常驻托盘（关闭主窗口 = 隐藏到托盘）。
2. 之后双击视频（或 `CodecRouterPlayer.exe <文件>`）：新进程把路径转发给常驻进程后立即退出，右下角弹出结果卡片；编码未配置时弹出播放器选择卡片。
3. 托盘图标左键：打开主界面；右键：打开主界面 / 打开视频… / 设置… / 开机自启动 / 退出。
4. 开机自启动：设置 → 系统集成 → 「开启开机自启动」，或托盘菜单勾选；等价于 `codecrouter autostart on`。

启动参数：

| 参数 | 行为 |
|---|---|
| （无）/ `--main` | 显示主窗口（已有常驻则转发后退出） |
| `<视频文件>` | 转发给常驻进程处理；无常驻则本进程常驻并处理（不弹主窗口） |
| `--tray` | 静默常驻托盘（自启动使用） |
| `--settings` | 直接打开设置窗口 |
| `--quit` | 让常驻进程退出 |

### 设置窗口

- **格式规则**：15 种编码逐行配置「播放方式 / 已装播放器 / 浏览 / 路径 / 参数」；保存时校验路径存在，并把未配置项自动跟随第一个可用自定义播放器；「全部恢复默认」恢复 H.264/WMV → 电影和电视、其余未配置。
- **已装播放器**：自动扫描 + 「添加播放器」（绿色版）+「移除」+「重新扫描」。
- **系统集成**：注册/取消默认打开方式、安装/卸载封面缩略图扩展、开关开机自启动。

### 命令行 `codecrouter.exe`

```
codecrouter probe <视频> [--json]                    识别容器与编码
codecrouter route <视频> [--dry-run] [--json]        按当前设置路由（--dry-run 只显示目标）
codecrouter rules [--json]                           列出各编码规则
codecrouter rule set <编码> <tv|custom|system|unconfigured> [--exe 路径] [--args 模板]
codecrouter scan [--force] [--json]                  扫描已安装播放器
codecrouter status [--json]                          设置/常驻/系统集成状态
codecrouter register | unregister                    注册 / 取消注册默认打开方式（HKCU）
codecrouter thumb install | uninstall | status | debug [扩展名] [--dump]
codecrouter thumb extract <视频> <输出图片>          提取内嵌封面
codecrouter autostart on | off | status              开机自启动
codecrouter ipc ping | open <视频> | show | settings | quit
codecrouter settings path                            设置文件路径
```

环境变量 `CODECROUTER_SETTINGS_PATH` 可临时指定另一份设置文件（测试 / 多配置用）。

---

## 五、兼容性与已知说明

- **配置**：`%APPDATA%\CodecRouterPlayer\settings.json`（v2）。枚举按原版 System.Text.Json 规则存为数字（0=电影和电视 1=自定义 2=系统默认 3=未配置），字段名/顺序一致；支持原版 v1 文件自动迁移。本机原版配置（含 `\u0022{file}\u0022` 转义）已实测可被 Rust 版正确读取。
- **注册表**（全部 HKCU，免管理员）：`Software\Classes\CodecRouterPlayer.Video`、各扩展名 `OpenWithProgids` / `PerceivedType`、`Software\CodecRouterPlayer\Capabilities`、`Software\RegisteredApplications`、`Software\Classes\CLSID\{D3A5C9E1-4B7F-4E2A-9C6D-1F8B3A5E7C90}`、`Software\CodecRouterPlayer\ThumbBackup`、`Software\Microsoft\Windows\CurrentVersion\Run\CodecRouterPlayer`。
- **默认打开方式**：注册的 ProgId 命令指向同目录的 `CodecRouterPlayer.exe "%1"`（即使通过 `codecrouter.exe register` 调用也会自动选 GUI 程序）。Windows 10/11 的最终默认应用仍由用户在「默认应用」设置页确认，程序不会也无法绕过。
- **缩略图兼容性**：`IThumbnailProvider` 按四级兜底给图，任何视频都不会再"没缩略图"：
  1. **内嵌封面**（画质最好）：MP4 `covr`（兼容 ISO FullBox 与 QuickTime 两种 `meta`、多个 `data` 原子逐个校验图片魔数）；MKV/WebM 附件（兼容 Segment/Attachments 使用"未知长度"的文件——ffmpeg/WebM 常见；按 `cover.*` > `small_cover` > `poster` > `folder` > 图片 mime 择优）。容器按文件头嗅探，改名文件同样能提取；`IInitializeWithFile` 与 `IInitializeWithStream` 两条路径都支持（路径为空时直接读流）。
  2. **Media Foundation 首帧**：没有封面时用系统解码器抽帧，取前 12 帧中亮度方差最大的一帧（避开片头黑场），支持 NV12 / RGB32 输出与 `MF_MT_VIDEO_ROTATION` 旋转（竖拍视频方向正确）。本机实测 H.264 MP4、WMV、XviD AVI 都能抽出真实画面。
  3. **委托系统原处理器**：安装时按原版顺序备份（`.ext\shellex` → `SystemFileAssociations\.ext` → ProgId → `SystemFileAssociations\video`），有备份且不是自身时调用并防递归。
  4. **品牌占位卡片**：以上都不行时（如本机没装 HEVC 扩展的 HEVC 视频、AV1/RM/OGV/FLV 等），生成暖深色圆角卡片，显示森林绿渐变圆环播放标 + 编码短标签（HEVC / H.264 / AV1 …）+ 容器名，风格与主程序一致。
  - `codecrouter thumb debug .mp4 --dump` 可查看当前注册情况。
- **单实例**：常驻进程通过隐藏顶层窗口（类名 `CodecRouterPlayer.IPC.{...}`）接收 `WM_COPYDATA`；与提权进程混用时受 UIPI 限制，属 Windows 机制。

## 六、许可

MIT。功能与行为参考 [Residual-Ripple/CodecRouter](https://github.com/Residual-Ripple/CodecRouter)（MIT）。
