//! 应用设置：与原版 `%APPDATA%\CodecRouterPlayer\settings.json`（v2）格式完全兼容。
//!
//! - 枚举 `PlayerTarget` 按 System.Text.Json 默认行为序列化为数字（0..3）；
//! - 字段名、顺序、默认值与 C# 版一致，可与原版互相读写；
//! - 支持 v1 → v2 迁移（电影和电视播不了的编码改为「未配置」）。

use crate::codec::{codec_display_name, movies_tv_supported, KNOWN_CODECS};
use indexmap::IndexMap;
use serde::de::{self, Deserializer, Visitor};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

/// 路由目标：电影和电视 / 自定义播放器 / 系统默认 / 未配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PlayerTarget {
    MoviesAndTv = 0,
    Custom = 1,
    SystemDefault = 2,
    Unconfigured = 3,
}

impl PlayerTarget {
    pub fn from_index(i: usize) -> Option<Self> {
        match i {
            0 => Some(Self::MoviesAndTv),
            1 => Some(Self::Custom),
            2 => Some(Self::SystemDefault),
            3 => Some(Self::Unconfigured),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// 设置页下拉框里的文字。
    pub fn label(self) -> &'static str {
        match self {
            Self::MoviesAndTv => "电影和电视",
            Self::Custom => "自定义播放器",
            Self::SystemDefault => "系统默认",
            Self::Unconfigured => "未配置",
        }
    }

    pub fn from_label(s: &str) -> Option<Self> {
        match s {
            "电影和电视" => Some(Self::MoviesAndTv),
            "自定义播放器" => Some(Self::Custom),
            "系统默认" => Some(Self::SystemDefault),
            "未配置" => Some(Self::Unconfigured),
            _ => None,
        }
    }
}

impl Serialize for PlayerTarget {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(*self as u8)
    }
}

impl<'de> Deserialize<'de> for PlayerTarget {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TargetVisitor;
        impl<'de> Visitor<'de> for TargetVisitor {
            type Value = PlayerTarget;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("player target (0-3)")
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<PlayerTarget, E> {
                match v {
                    0 => Ok(PlayerTarget::MoviesAndTv),
                    1 => Ok(PlayerTarget::Custom),
                    2 => Ok(PlayerTarget::SystemDefault),
                    3 => Ok(PlayerTarget::Unconfigured),
                    _ => Err(E::custom(format!("invalid PlayerTarget: {}", v))),
                }
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<PlayerTarget, E> {
                if v < 0 {
                    return Err(E::custom("invalid PlayerTarget"));
                }
                self.visit_u64(v as u64)
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<PlayerTarget, E> {
                match v {
                    "MoviesAndTv" => Ok(PlayerTarget::MoviesAndTv),
                    "Custom" => Ok(PlayerTarget::Custom),
                    "SystemDefault" => Ok(PlayerTarget::SystemDefault),
                    "Unconfigured" => Ok(PlayerTarget::Unconfigured),
                    _ => Err(E::custom(format!("invalid PlayerTarget: {}", v))),
                }
            }
        }
        deserializer.deserialize_any(TargetVisitor)
    }
}

fn default_target() -> PlayerTarget {
    PlayerTarget::MoviesAndTv
}

pub fn default_arguments() -> String {
    "\"{file}\"".to_string()
}

/// 反序列化 null 为默认空串（C# 里字符串字段可能是 null）。
fn de_string_null<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

/// 单条编码的路由规则。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodecRule {
    #[serde(rename = "Target", default = "default_target")]
    pub target: PlayerTarget,
    #[serde(rename = "ExePath", default, deserialize_with = "de_string_null")]
    pub exe_path: String,
    #[serde(
        rename = "Arguments",
        default = "default_arguments",
        deserialize_with = "de_string_null"
    )]
    pub arguments: String,
}

impl Default for CodecRule {
    fn default() -> Self {
        Self {
            target: PlayerTarget::MoviesAndTv,
            exe_path: String::new(),
            arguments: default_arguments(),
        }
    }
}

impl CodecRule {
    pub fn new(target: PlayerTarget, exe_path: impl Into<String>) -> Self {
        Self {
            target,
            exe_path: exe_path.into(),
            arguments: default_arguments(),
        }
    }
}

/// 用户手动添加的播放器（绿色免安装版）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomPlayer {
    #[serde(rename = "Name", default, deserialize_with = "de_string_null")]
    pub name: String,
    #[serde(rename = "ExePath", default, deserialize_with = "de_string_null")]
    pub exe_path: String,
}

/// 扫描到的已安装播放器。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledPlayer {
    #[serde(rename = "Name", default, deserialize_with = "de_string_null")]
    pub name: String,
    #[serde(rename = "ExePath", default, deserialize_with = "de_string_null")]
    pub exe_path: String,
    #[serde(rename = "IsCustom", default)]
    pub is_custom: bool,
}

impl InstalledPlayer {
    pub fn new(name: impl Into<String>, exe_path: impl Into<String>, is_custom: bool) -> Self {
        Self {
            name: name.into(),
            exe_path: exe_path.into(),
            is_custom,
        }
    }
}

fn default_version() -> i32 {
    2
}

fn default_cache_time() -> String {
    "0001-01-01T00:00:00".to_string()
}

/// 完整设置。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(rename = "Rules", default)]
    pub rules: IndexMap<String, CodecRule>,
    #[serde(rename = "RecentFiles", default)]
    pub recent_files: Vec<String>,
    #[serde(rename = "CustomPlayers", default)]
    pub custom_players: Vec<CustomPlayer>,
    #[serde(rename = "Version", default = "default_version")]
    pub version: i32,
    /// 播放器扫描缓存：避免每次打开设置/选择面板都重扫注册表。
    #[serde(rename = "PlayerCache", default)]
    pub player_cache: Option<Vec<InstalledPlayer>>,
    #[serde(rename = "PlayerCacheTime", default = "default_cache_time")]
    pub player_cache_time: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            rules: IndexMap::new(),
            recent_files: Vec::new(),
            custom_players: Vec::new(),
            version: 2,
            player_cache: None,
            player_cache_time: default_cache_time(),
        }
    }
}

/// 设置文件路径：`%APPDATA%\CodecRouterPlayer\settings.json`。
/// 可用环境变量 `CODECROUTER_SETTINGS_PATH` 覆盖（测试/多配置用）。
pub fn settings_path() -> PathBuf {
    if let Ok(p) = std::env::var("CODECROUTER_SETTINGS_PATH") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    PathBuf::from(appdata)
        .join("CodecRouterPlayer")
        .join("settings.json")
}

impl AppSettings {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load() -> Self {
        let path = settings_path();
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(mut s) = serde_json::from_str::<AppSettings>(&text) {
                s.migrate();
                s.ensure_defaults();
                return s;
            }
        }
        let mut fresh = Self::new();
        fresh.ensure_defaults();
        fresh
    }

    /// v1 → v2：电影和电视播不了的编码从默认 MoviesAndTv 改为未配置。
    fn migrate(&mut self) {
        if self.version >= 2 {
            return;
        }
        for (codec, rule) in self.rules.iter_mut() {
            if !movies_tv_supported(codec) && rule.target == PlayerTarget::MoviesAndTv {
                rule.target = PlayerTarget::Unconfigured;
            }
            if rule.target == PlayerTarget::Custom && rule.exe_path.trim().is_empty() {
                rule.target = PlayerTarget::Unconfigured;
            }
        }
        self.version = 2;
        self.save();
    }

    /// 补齐全部已知编码的默认规则：H.264 / WMV → 电影和电视，其余 → 未配置。
    pub fn ensure_defaults(&mut self) {
        for codec in KNOWN_CODECS {
            if !self.rules.contains_key(codec) {
                let target = if movies_tv_supported(codec) {
                    PlayerTarget::MoviesAndTv
                } else {
                    PlayerTarget::Unconfigured
                };
                self.rules
                    .insert(codec.to_string(), CodecRule::new(target, ""));
            }
        }
    }

    pub fn save(&self) {
        let path = settings_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(&path, json);
        }
    }

    /// 取某编码的规则；找不到则退回 UNKNOWN 的规则。
    pub fn rule_for(&self, codec: &str) -> CodecRule {
        if let Some(r) = self.rules.get(codec) {
            return r.clone();
        }
        if let Some(r) = self.rules.get("UNKNOWN") {
            return r.clone();
        }
        CodecRule::default()
    }

    /// 记录最近打开（去重、置顶、最多 8 条）。
    pub fn add_recent(&mut self, path: &str) {
        self.recent_files.retain(|p| p != path);
        self.recent_files.insert(0, path.to_string());
        self.recent_files.truncate(8);
    }

    /// 播放器缓存是否仍在 7 天有效期内。
    pub fn cache_is_fresh(&self) -> bool {
        match parse_iso_to_unix(&self.player_cache_time) {
            Some(t) => {
                let days = (now_unix() - t) as f64 / 86400.0;
                days < 7.0
            }
            None => false,
        }
    }
}

// ---------- 极简 ISO 8601 时间工具（避免引入 chrono/time 依赖） ----------

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 把 Unix 秒格式化为 `YYYY-MM-DDTHH:MM:SS.0000000Z`（.NET 可直接解析）。
pub fn format_iso_utc(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(86400);
    let secs = unix_secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.0000000Z",
        y,
        m,
        d,
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

/// 解析 ISO 8601 时间串为 Unix 秒（支持 `Z`、`±HH:MM`、`±HHMM`、小数秒；无时区按 UTC）。
pub fn parse_iso_to_unix(s: &str) -> Option<i64> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 19 {
        return None;
    }
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let mo: u32 = s.get(5..7)?.parse().ok()?;
    let d: u32 = s.get(8..10)?.parse().ok()?;
    let h: i64 = s.get(11..13)?.parse().ok()?;
    let mi: i64 = s.get(14..16)?.parse().ok()?;
    let se: i64 = s.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let mut idx = 19usize;
    if b.get(idx) == Some(&b'.') {
        idx += 1;
        while idx < b.len() && b[idx].is_ascii_digit() {
            idx += 1;
        }
    }
    let mut offset_secs: i64 = 0;
    match b.get(idx) {
        None | Some(b'Z') | Some(b'z') => {}
        Some(sign @ (b'+' | b'-')) => {
            let rest = s.get(idx + 1..)?;
            let rb = rest.as_bytes();
            let (oh, om) = if rb.len() >= 5 && rb[2] == b':' {
                (
                    rest[0..2].parse::<i64>().ok()?,
                    rest[3..5].parse::<i64>().ok()?,
                )
            } else if rb.len() >= 4 {
                (
                    rest[0..2].parse::<i64>().ok()?,
                    rest[2..4].parse::<i64>().ok()?,
                )
            } else {
                return None;
            };
            let mag = oh * 3600 + om * 60;
            offset_secs = if *sign == b'+' { mag } else { -mag };
        }
        _ => {}
    }
    let days = days_from_civil(y, mo, d);
    Some(days * 86400 + h * 3600 + mi * 60 + se - offset_secs)
}

/// 编码在规则页的显示名（透传 codec 模块）。
pub fn display_name(codec: &str) -> &'static str {
    codec_display_name(codec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_round_trip() {
        let t = 1_800_000_000i64;
        let s = format_iso_utc(t);
        assert!(s.ends_with('Z'));
        assert_eq!(parse_iso_to_unix(&s), Some(t));
        // .NET 风格带偏移
        assert_eq!(
            parse_iso_to_unix("2027-01-01T02:20:00.1234567+08:00"),
            parse_iso_to_unix("2026-12-31T18:20:00Z")
        );
        assert_eq!(
            parse_iso_to_unix("2027-01-01T02:20:00+08:00"),
            Some(days_from_civil(2027, 1, 1) * 86400 + 2 * 3600 + 20 * 60 - 8 * 3600)
        );
        assert_eq!(
            parse_iso_to_unix("0001-01-01T00:00:00"),
            Some(-62_135_596_800)
        );
        assert_eq!(parse_iso_to_unix("garbage"), None);
    }

    #[test]
    fn defaults_and_rule_lookup() {
        let mut s = AppSettings::new();
        s.ensure_defaults();
        assert_eq!(s.rules.len(), KNOWN_CODECS.len());
        assert_eq!(s.rule_for("H264").target, PlayerTarget::MoviesAndTv);
        assert_eq!(s.rule_for("WMV").target, PlayerTarget::MoviesAndTv);
        assert_eq!(s.rule_for("HEVC").target, PlayerTarget::Unconfigured);
        assert_eq!(s.rule_for("HEVC").arguments, "\"{file}\"");
        // 未知编码回退到 UNKNOWN 规则
        s.rules.get_mut("UNKNOWN").unwrap().target = PlayerTarget::SystemDefault;
        assert_eq!(
            s.rule_for("NOT_A_CODEC").target,
            PlayerTarget::SystemDefault
        );
    }

    #[test]
    fn json_compat_with_original_format() {
        // 原版 System.Text.Json 生成的格式（枚举为数字、PascalCase、时间带偏移）
        let json = r#"{
  "Rules": {
    "HEVC": {
      "Target": 1,
      "ExePath": "C:\\Apps\\PotPlayer\\PotPlayerMini64.exe",
      "Arguments": "\"{file}\""
    },
    "H264": {
      "Target": 0,
      "ExePath": "",
      "Arguments": "\"{file}\""
    },
    "UNKNOWN": {
      "Target": 3,
      "ExePath": null,
      "Arguments": null
    }
  },
  "RecentFiles": [
    "D:\\video\\a.mkv"
  ],
  "CustomPlayers": [
    {
      "Name": "绿色版播放器",
      "ExePath": "E:\\Tools\\player.exe"
    }
  ],
  "Version": 2,
  "PlayerCache": [
    {
      "Name": "VLC media player",
      "ExePath": "C:\\Program Files\\VideoLAN\\VLC\\vlc.exe",
      "IsCustom": false
    }
  ],
  "PlayerCacheTime": "2027-01-01T02:20:00.1234567+08:00"
}"#;
        let s: AppSettings = serde_json::from_str(json).unwrap();
        assert_eq!(s.rules["HEVC"].target, PlayerTarget::Custom);
        assert_eq!(
            s.rules["HEVC"].exe_path,
            r"C:\Apps\PotPlayer\PotPlayerMini64.exe"
        );
        assert_eq!(s.rules["H264"].target, PlayerTarget::MoviesAndTv);
        assert_eq!(s.rules["UNKNOWN"].exe_path, "");
        assert_eq!(s.rules["UNKNOWN"].arguments, "");
        assert_eq!(s.recent_files, vec![r"D:\video\a.mkv"]);
        assert_eq!(s.custom_players[0].name, "绿色版播放器");
        assert!(s.player_cache.as_ref().unwrap()[0]
            .exe_path
            .ends_with("vlc.exe"));
        assert!(s.cache_is_fresh());

        // 重新序列化：枚举必须是数字、字段名保持 PascalCase
        let out = serde_json::to_string(&s).unwrap();
        assert!(out.contains("\"Target\":1"));
        assert!(out.contains("\"PlayerCacheTime\":\"2027-01-01T02:20:00.1234567+08:00\""));
        assert!(out.contains("\"IsCustom\":false"));
        let back: AppSettings = serde_json::from_str(&out).unwrap();
        assert_eq!(back.rules.len(), 3);
    }

    #[test]
    fn migration_v1_to_v2() {
        let json = r#"{
  "Rules": {
    "HEVC": { "Target": 0, "ExePath": "", "Arguments": "\"{file}\"" },
    "H264": { "Target": 0, "ExePath": "", "Arguments": "\"{file}\"" },
    "AV1":  { "Target": 1, "ExePath": "  ", "Arguments": "\"{file}\"" },
    "VP9":  { "Target": 1, "ExePath": "C:\\p.exe", "Arguments": "\"{file}\"" }
  },
  "Version": 1
}"#;
        let mut s: AppSettings = serde_json::from_str(json).unwrap();
        assert_eq!(s.version, 1);
        // 直接调用私有 migrate 会写盘，这里只验证逻辑：临时指定设置路径
        let tmp = std::env::temp_dir().join(format!("cr-migrate-{}.json", std::process::id()));
        std::env::set_var("CODECROUTER_SETTINGS_PATH", &tmp);
        s.migrate();
        std::env::remove_var("CODECROUTER_SETTINGS_PATH");
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(s.version, 2);
        assert_eq!(s.rules["HEVC"].target, PlayerTarget::Unconfigured);
        assert_eq!(s.rules["H264"].target, PlayerTarget::MoviesAndTv);
        assert_eq!(s.rules["AV1"].target, PlayerTarget::Unconfigured);
        assert_eq!(s.rules["VP9"].target, PlayerTarget::Custom);
    }

    #[test]
    fn recent_files_dedup_and_cap() {
        let mut s = AppSettings::new();
        for i in 0..10 {
            s.add_recent(&format!("f{}.mp4", i));
        }
        assert_eq!(s.recent_files.len(), 8);
        assert_eq!(s.recent_files[0], "f9.mp4");
        s.add_recent("f5.mp4");
        assert_eq!(s.recent_files[0], "f5.mp4");
        assert_eq!(s.recent_files.iter().filter(|p| *p == "f5.mp4").count(), 1);
    }
}
