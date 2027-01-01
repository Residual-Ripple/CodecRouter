//! CodecRouter Light Editorial Theme
//! 暖白底色 + 森林绿强调色 + 克制的技术工具视觉。
#![allow(dead_code)]

/// 所有颜色均为 0xAARRGGBB。
/// ---------- 基础表面 ----------
pub const BG: u32 = 0xFFF6F6F1;
pub const BG_RAIL: u32 = 0xFFEDEFE8;

pub const SURFACE: u32 = 0xFFFFFFFF;
pub const SURFACE2: u32 = 0xFFEAF1E5;
pub const SURFACE3: u32 = 0xFFDDE7D6;
pub const INPUT_BG: u32 = 0xFFF9FAF6;

/// ---------- 描边 ----------
pub const STROKE: u32 = 0xFFE2E4DC;
pub const STROKE2: u32 = 0xFFCBD4C4;
pub const WINDOW_BORDER: u32 = 0xFFD6D9D0;

/// ---------- 文字 ----------
pub const TEXT: u32 = 0xFF252921;
pub const DIM: u32 = 0xFF687064;
pub const FAINT: u32 = 0xFF92998D;

/// ---------- 品牌强调色：森林绿 ----------
pub const INDIGO: u32 = 0xFF527A43;
pub const AQUA: u32 = 0xFF6F965C;
pub const ACCENT: u32 = 0xFF527A43;
pub const ACCENT_HOVER: u32 = 0xFF426936;
pub const ACCENT_PRESS: u32 = 0xFF36582D;

/// ---------- 状态色 ----------
pub const AMBER: u32 = 0xFFB77928;
pub const DANGER: u32 = 0xFFB94A45;
pub const OK: u32 = 0xFF527A43;

/// 主按钮上的文字颜色
pub const ON_ACCENT: u32 = 0xFFFFFFFF;
pub const CLOSE_HOVER: u32 = 0xFFFCE9E7;

/// 合成带透明度的颜色：alpha 0..=255。
pub const fn argb(a: u8, rgb: u32) -> u32 {
    ((a as u32) << 24) | (rgb & 0x00FF_FFFF)
}

// ---------- 尺寸 ----------
pub const TITLEBAR_H: f32 = 44.0;
pub const RADIUS_CARD: f32 = 10.0;
pub const RADIUS_CTRL: f32 = 6.0;
pub const RADIUS_BTN: f32 = 6.0;

pub const FONT_FAMILY: &str = "Microsoft YaHei UI";

/// 字体粗细（DWRITE_FONT_WEIGHT）
pub const W_REGULAR: u16 = 400;
pub const W_SEMIBOLD: u16 = 600;
pub const W_BOLD: u16 = 700;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }

    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(
            self.x + d,
            self.y + d,
            (self.w - 2.0 * d).max(0.0),
            (self.h - 2.0 * d).max(0.0),
        )
    }

    pub fn offset(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }
}

/// 把编码标识转成图标里的短标签（H.265 / H.264 / AV1 …）。
pub fn codec_badge(codec: &str) -> &'static str {
    match codec {
        "HEVC" => "H.265",
        "H264" => "H.264",
        "AV1" => "AV1",
        "VP9" => "VP9",
        "VP8" => "VP8",
        "MPEG4" => "M4",
        "MPEG2" => "M2",
        "MPEG1" => "M1",
        "WMV" => "WMV",
        "H263" => "263",
        "VP6" => "VP6",
        "REAL" => "RV",
        "THEORA" => "TH",
        "SCREEN" => "SCR",
        _ => "?",
    }
}

/// 目标显示名（用于结果徽章 / Toast / 规则摘要）。
pub fn target_display(target: codec_core::settings::PlayerTarget, exe_path: &str) -> String {
    use codec_core::settings::PlayerTarget;

    match target {
        PlayerTarget::MoviesAndTv => "电影和电视".to_string(),
        PlayerTarget::Custom => {
            let stem = std::path::Path::new(exe_path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();

            if stem.is_empty() {
                "自定义（未设置）".to_string()
            } else {
                stem
            }
        }
        PlayerTarget::Unconfigured => "未配置".to_string(),
        PlayerTarget::SystemDefault => "系统默认".to_string(),
    }
}
