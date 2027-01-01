//! CodecRouter 核心库。
//!
//! 模块划分：
//! - [`codec`]：编码常量、显示名、视频扩展名；
//! - [`probe`]：容器/编码探测引擎（九类容器，不依赖 FFmpeg）；
//! - [`settings`]：与原版 `settings.json` 兼容的设置读写与迁移；
//! - [`scanner`]：已安装播放器扫描（注册表 + 常见目录 + 7 天缓存）；
//! - [`launcher`]：按规则启动播放器（电影和电视 / 自定义 / 系统默认 / 回退链）；
//! - [`shell`]：系统集成（默认打开方式、缩略图扩展注册、开机自启动）；
//! - [`ipc`]：常驻进程单实例转发（隐藏窗口 + WM_COPYDATA）。

pub mod brand;
pub mod codec;
pub mod cover;
pub mod ipc;
pub mod launcher;
pub mod probe;
pub mod scanner;
pub mod settings;
pub mod shell;
