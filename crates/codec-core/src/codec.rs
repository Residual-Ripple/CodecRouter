//! 编码/容器相关的常量与显示名映射。

/// 规则页列出的全部编码（顺序与原版一致）。
pub const KNOWN_CODECS: [&str; 15] = [
    "HEVC", "H264", "AV1", "VP9", "VP8", "MPEG4", "MPEG2", "MPEG1", "WMV", "H263", "VP6", "REAL",
    "THEORA", "SCREEN", "UNKNOWN",
];

/// 编码在设置界面的显示名。
pub fn codec_display_name(codec: &str) -> &'static str {
    match codec {
        "HEVC" => "HEVC / H.265",
        "H264" => "H.264 / AVC",
        "AV1" => "AV1",
        "VP9" => "VP9",
        "VP8" => "VP8",
        "MPEG4" => "MPEG-4 Part 2 (Xvid/DivX)",
        "MPEG2" => "MPEG-2",
        "MPEG1" => "MPEG-1",
        "WMV" => "WMV / VC-1",
        "H263" => "H.263 (Sorenson)",
        "VP6" => "VP6 (Flash)",
        "REAL" => "RealVideo",
        "THEORA" => "Theora",
        "SCREEN" => "Screen Video",
        _ => "未知 / 其他编码",
    }
}

/// 「电影和电视」无需额外扩展即可可靠播放的编码；其余编码默认「未配置」。
pub fn movies_tv_supported(codec: &str) -> bool {
    matches!(codec, "H264" | "WMV")
}

/// 「电影和电视」UWP 应用 AUMID。
pub const MOVIES_TV_AUMID: &str = "Microsoft.ZuneVideo_8wekyb3d8bbwe!Microsoft.ZuneVideo";

/// 注册表 ProgId。
pub const PROG_ID: &str = "CodecRouterPlayer.Video";

/// 缩略图扩展 CLSID（与原版保持一致）。
pub const THUMB_CLSID: &str = "{D3A5C9E1-4B7F-4E2A-9C6D-1F8B3A5E7C90}";

/// IThumbnailProvider 的 shellex 键名。
pub const THUMB_HANDLER_KEY: &str = r"shellex\{e357fccd-a995-4576-b01f-234630154e96}";

/// 视频扩展名（27 种）。
pub const VIDEO_EXTS: [&str; 27] = [
    ".mp4", ".m4v", ".mov", ".mkv", ".webm", ".avi", ".divx", ".3gp", ".3g2", ".f4v", ".ts",
    ".m2ts", ".mts", ".m2t", ".wmv", ".asf", ".flv", ".mpg", ".mpeg", ".vob", ".m1v", ".m2v",
    ".mpv", ".rm", ".rmvb", ".ogv", ".ogg",
];

/// 判断扩展名是否属于视频扩展名集合（忽略大小写）。
pub fn is_video_ext(ext: &str) -> bool {
    let lower = ext.to_ascii_lowercase();
    VIDEO_EXTS.iter().any(|e| *e == lower)
}
