//! 轻量级容器/编码探测引擎：直接解析文件头识别视频编码，不依赖 FFmpeg 等外部组件。
//!
//! 与原版 CodecProbe.cs 的行为逐项对齐：先按文件头嗅探真实容器（扩展名标错也能识别），
//! 再按扩展名兜底；九类容器各自的解析顺序、映射表与 detail 文案均保持一致。

use std::fs::File;
use std::io;
use std::os::windows::fs::FileExt;
use std::path::Path;

/// 探测结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeResult {
    /// 容器显示名：MP4/MOV、MKV/WebM、AVI、FLV、MPEG-TS、M2TS、ASF/WMV、MPEG-PS、RealMedia、Ogg…
    pub container: String,
    /// 编码标识：HEVC、H264、AV1… 或 UNKNOWN
    pub codec: String,
    /// 编码显示名：HEVC / H.265 等
    pub codec_display: String,
    /// 识别依据（stsd sample entry / CodecID / PMT stream_type …）
    pub detail: String,
}

impl ProbeResult {
    pub fn unknown(container: &str, detail: &str) -> Self {
        Self {
            container: container.to_string(),
            codec: "UNKNOWN".to_string(),
            codec_display: "未知编码".to_string(),
            detail: detail.to_string(),
        }
    }

    fn new(container: &str, codec: &str, display: &str, detail: impl Into<String>) -> Self {
        Self {
            container: container.to_string(),
            codec: codec.to_string(),
            codec_display: display.to_string(),
            detail: detail.into(),
        }
    }
}

/// 与 .NET `Encoding.ASCII.GetString` 对齐：非 ASCII 字节一律映射为 '?'。
fn ascii_lossy(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| if b < 0x80 { b as char } else { '?' })
        .collect()
}

/// 只读随机访问的文件源：用 seek_read 做定位读取，避免来回 seek。
struct Src {
    file: File,
    len: u64,
}

impl Src {
    fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self { file, len })
    }

    /// 从 pos 开始尽量读满 buf，返回实际读到的字节数。
    fn read_at(&self, pos: u64, buf: &mut [u8]) -> usize {
        let mut total = 0usize;
        while total < buf.len() {
            match self
                .file
                .seek_read(&mut buf[total..], pos.saturating_add(total as u64))
            {
                Ok(0) => break,
                Ok(n) => total += n,
                Err(_) => break,
            }
        }
        total
    }

    fn read_vec(&self, pos: u64, len: usize) -> Vec<u8> {
        let mut buf = vec![0u8; len];
        let n = self.read_at(pos, &mut buf);
        buf.truncate(n);
        buf
    }

    fn byte_at(&self, pos: u64) -> Option<u8> {
        if pos >= self.len {
            return None;
        }
        let mut b = [0u8; 1];
        if self.read_at(pos, &mut b) == 1 {
            Some(b[0])
        } else {
            None
        }
    }
}

/// 探测入口：永不 panic，失败时返回 `UNKNOWN` 结果。
pub fn probe<P: AsRef<Path>>(path: P) -> ProbeResult {
    match probe_inner(path.as_ref()) {
        Ok(r) => r,
        Err(e) => ProbeResult::unknown("?", &format!("读取失败: {}", e)),
    }
}

fn probe_inner(path: &Path) -> io::Result<ProbeResult> {
    let src = Src::open(path)?;
    if let Some(kind) = sniff(&src) {
        return Ok(probe_by_container(&src, kind));
    }

    // 扩展名兜底（与原版 Path.GetExtension(path).ToLowerInvariant() 对齐）
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let ext = if ext.is_empty() {
        String::new()
    } else {
        format!(".{}", ext)
    };
    let kind = match ext.as_str() {
        ".mp4" | ".m4v" | ".mov" | ".3gp" | ".3g2" | ".f4v" => Some("mp4"),
        ".mkv" | ".webm" | ".mka" => Some("mkv"),
        ".avi" | ".divx" => Some("avi"),
        ".flv" => Some("flv"),
        ".ts" | ".m2ts" | ".mts" | ".m2t" => Some("ts"),
        ".wmv" | ".asf" => Some("asf"),
        ".mpg" | ".mpeg" | ".vob" | ".m1v" | ".m2v" | ".mpv" => Some("ps"),
        ".rm" | ".rmvb" => Some("rm"),
        ".ogv" | ".ogg" => Some("ogg"),
        _ => None,
    };
    if let Some(kind) = kind {
        return Ok(probe_by_container(&src, kind));
    }
    Ok(ProbeResult::unknown(
        &ext.trim_start_matches('.').to_ascii_uppercase(),
        "不支持解析该容器",
    ))
}

/// 按文件头嗅探真实容器。
fn sniff(src: &Src) -> Option<&'static str> {
    let mut b = [0u8; 16];
    let n = src.read_at(0, &mut b);
    if n < 8 {
        return None;
    }
    if &b[4..8] == b"ftyp" {
        return Some("mp4");
    }
    if b[0] == 0x1A && b[1] == 0x45 && b[2] == 0xDF && b[3] == 0xA3 {
        return Some("mkv");
    }
    if &b[0..4] == b"RIFF" && n >= 12 && &b[8..12] == b"AVI " {
        return Some("avi");
    }
    if &b[0..3] == b"FLV" {
        return Some("flv");
    }
    if &b[0..4] == b".RMF" {
        return Some("rm");
    }
    if &b[0..4] == b"OggS" {
        return Some("ogg");
    }
    if b[0] == 0x30 && b[1] == 0x26 && b[2] == 0xB2 && b[3] == 0x75 {
        return Some("asf");
    }
    if b[0] == 0x47 || (n > 4 && b[4] == 0x47) {
        return Some("ts");
    }
    if b[0] == 0 && b[1] == 0 && b[2] == 1 && (b[3] == 0xBA || b[3] == 0xB3) {
        return Some("ps");
    }
    None
}

fn probe_by_container(src: &Src, kind: &str) -> ProbeResult {
    match kind {
        "mp4" => probe_mp4(src).unwrap_or_else(|| ProbeResult::unknown("MP4/MOV", "未能解析 stsd")),
        "mkv" => probe_matroska(src)
            .unwrap_or_else(|| ProbeResult::unknown("MKV/WebM", "未能解析 CodecID")),
        "avi" => probe_avi(src).unwrap_or_else(|| ProbeResult::unknown("AVI", "未能解析 strf")),
        "flv" => probe_flv(src).unwrap_or_else(|| ProbeResult::unknown("FLV", "未能解析视频 Tag")),
        "ts" => {
            probe_ts(src).unwrap_or_else(|| ProbeResult::unknown("MPEG-TS", "未能解析 PAT/PMT"))
        }
        "asf" => {
            probe_asf(src).unwrap_or_else(|| ProbeResult::unknown("ASF/WMV", "未能解析流属性"))
        }
        "ps" => probe_ps(src).unwrap_or_else(|| ProbeResult::unknown("MPEG-PS", "未能找到序列头")),
        "rm" => {
            probe_rm(src).unwrap_or_else(|| ProbeResult::unknown("RealMedia", "未能解析视频流"))
        }
        "ogg" => probe_ogg(src).unwrap_or_else(|| ProbeResult::unknown("Ogg", "未能解析流标识")),
        _ => ProbeResult::unknown("?", "未知容器"),
    }
}

// ---------- MP4 ----------

const MP4_CONTAINERS: [&[u8; 4]; 8] = [
    b"moov", b"trak", b"mdia", b"minf", b"stbl", b"edts", b"udta", b"mvex",
];

fn probe_mp4(src: &Src) -> Option<ProbeResult> {
    let mut found: Option<String> = None;
    let mut pos = 0u64;
    walk_mp4(src, &mut pos, src.len, 0, &mut found);
    let found = found?;
    let (codec, display) = map_mp4_codec(&found);
    Some(ProbeResult::new(
        "MP4/MOV",
        &codec,
        &display,
        format!("stsd sample entry: {}", found),
    ))
}

fn walk_mp4(src: &Src, pos: &mut u64, end: u64, depth: u32, found: &mut Option<String>) {
    if depth > 8 || found.is_some() {
        return;
    }
    let mut hdr = [0u8; 16];
    while *pos + 8 <= end && found.is_none() {
        let box_start = *pos;
        if src.read_at(box_start, &mut hdr[..8]) < 8 {
            return;
        }
        let mut size = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let btype = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let mut hdr_len: u64 = 8;
        if size == 1 {
            if src.read_at(box_start + 8, &mut hdr[8..16]) < 8 {
                return;
            }
            size = u64::from_be_bytes(hdr[8..16].try_into().unwrap());
            hdr_len = 16;
        } else if size == 0 {
            size = end - box_start;
        }
        if size < hdr_len {
            return;
        }
        let payload = box_start + hdr_len;
        let box_end = box_start.saturating_add(size).min(end);

        if &btype == b"stsd" {
            // 跳过 version/flags(4) + entry_count(4)，读取首个 sample entry 的 type
            let p = payload + 8;
            if p + 8 <= box_end && src.read_at(p, &mut hdr[..8]) == 8 {
                let t = ascii_lossy(&hdr[4..8]).trim().to_string();
                *found = Some(t);
            }
            return;
        }
        if MP4_CONTAINERS.iter().any(|c| *c == &btype) {
            let mut child = payload;
            walk_mp4(src, &mut child, box_end, depth + 1, found);
            if found.is_some() {
                return;
            }
        }
        *pos = box_end;
    }
}

fn map_mp4_codec(f: &str) -> (String, String) {
    match f.to_ascii_lowercase().as_str() {
        "hvc1" | "hev1" | "hvt1" => ("HEVC".into(), "HEVC / H.265".into()),
        "avc1" | "avc2" | "avc3" | "dva1" | "dvav" => ("H264".into(), "H.264 / AVC".into()),
        "av01" => ("AV1".into(), "AV1".into()),
        "vp09" => ("VP9".into(), "VP9".into()),
        "vp08" => ("VP8".into(), "VP8".into()),
        "mp4v" | "xvid" | "divx" => ("MPEG4".into(), "MPEG-4 Part 2".into()),
        "dvh1" | "dvhe" => ("HEVC".into(), "HEVC / H.265 (Dolby Vision)".into()),
        "encv" => ("UNKNOWN".into(), "加密视频".into()),
        _ => ("UNKNOWN".into(), format!("其他 ({})", f)),
    }
}

// ---------- Matroska / WebM (EBML) ----------

const EBML_MASTERS: [u64; 6] = [
    0x1A45_DFA3, // EBML
    0x1853_8067, // Segment
    0x1654_AE6B, // Tracks
    0xAE,        // TrackEntry
    0x114D_9B74, // SeekHead
    0x1F43_B675, // Cluster
];

fn probe_matroska(src: &Src) -> Option<ProbeResult> {
    // 在前 8MB 内查找 Tracks 元素（跳过 Cluster 大段数据）
    let limit = src.len.min(8 * 1024 * 1024);
    let mut codec_id: Option<String> = None;
    let mut pos = 0u64;
    walk_ebml(src, &mut pos, limit, 0, &mut codec_id);
    let codec_id = codec_id?;
    let (codec, display) = map_mkv_codec(&codec_id);
    Some(ProbeResult::new(
        "MKV/WebM",
        &codec,
        &display,
        format!("CodecID: {}", codec_id),
    ))
}

/// EBML 变长整数：keep_marker=true 用于元素 ID（保留长度标记位），false 用于长度（去掉标记位，全 1 表示未知长度）。
fn read_vint(src: &Src, pos: &mut u64, keep_marker: bool) -> Option<u64> {
    let first = src.byte_at(*pos)?;
    if first == 0 {
        return None;
    }
    *pos += 1;
    let mut len = 1usize;
    while len <= 8 && (first as u32 & (0x80u32 >> (len - 1))) == 0 {
        len += 1;
    }
    if len > 8 {
        return None;
    }
    let mut val: u64 = if keep_marker {
        first as u64
    } else {
        (first as u32 & (0xFFu32 >> len)) as u64
    };
    for _ in 1..len {
        let b = src.byte_at(*pos)?;
        *pos += 1;
        val = (val << 8) | b as u64;
    }
    if !keep_marker {
        let all_ones: u64 = (1u64 << (7 * len)) - 1;
        if val == all_ones {
            return None;
        }
    }
    Some(val)
}

fn walk_ebml(src: &Src, pos: &mut u64, end: u64, depth: u32, codec_id: &mut Option<String>) {
    if depth > 6 || codec_id.is_some() {
        return;
    }
    while *pos < end && codec_id.is_none() {
        let Some(id) = read_vint(src, pos, true) else {
            return;
        };
        let Some(size) = read_vint(src, pos, false) else {
            return;
        };
        let payload = *pos;
        let Some(box_end) = payload.checked_add(size) else {
            return;
        };
        if box_end > src.len {
            return;
        }
        if id == 0x86 {
            let len = size.min(64) as usize;
            let buf = src.read_vec(payload, len);
            let text = ascii_lossy(&buf).trim_end_matches('\0').to_string();
            *codec_id = Some(text);
            return;
        }
        if EBML_MASTERS.contains(&id) {
            // Cluster 内不含 Tracks，直接跳过以提速
            if id != 0x1F43_B675 {
                let mut child = payload;
                let child_end = box_end.min(end);
                walk_ebml(src, &mut child, child_end, depth + 1, codec_id);
                if codec_id.is_some() {
                    return;
                }
            }
        }
        if box_end <= payload {
            return;
        }
        *pos = box_end;
    }
}

fn map_mkv_codec(id: &str) -> (String, String) {
    match id {
        "V_MPEGH/ISO/HEVC" => ("HEVC".into(), "HEVC / H.265".into()),
        "V_MPEG4/ISO/AVC" => ("H264".into(), "H.264 / AVC".into()),
        "V_AV1" => ("AV1".into(), "AV1".into()),
        "V_VP9" => ("VP9".into(), "VP9".into()),
        "V_VP8" => ("VP8".into(), "VP8".into()),
        "V_MPEG4/MS/V3" | "V_MPEG4/ISO/ASP" | "V_MPEG4/ISO/SP" => {
            ("MPEG4".into(), "MPEG-4 Part 2".into())
        }
        "V_MPEG2" => ("MPEG2".into(), "MPEG-2".into()),
        "V_MPEG1" => ("MPEG1".into(), "MPEG-1".into()),
        _ => ("UNKNOWN".into(), format!("其他 ({})", id)),
    }
}

// ---------- AVI ----------

fn probe_avi(src: &Src) -> Option<ProbeResult> {
    let mut hdr = [0u8; 12];
    if src.read_at(0, &mut hdr) < 12 {
        return None;
    }
    if &hdr[0..4] != b"RIFF" {
        return None;
    }
    let riff_size = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as u64;
    let end = src.len.min(12 + riff_size);
    let mut pos = 12u64;
    let fourcc = find_avi_vids_strf(src, &mut pos, end, 0)?;
    let (codec, display) = map_avi_codec(&fourcc);
    Some(ProbeResult::new(
        "AVI",
        &codec,
        &display,
        format!("biCompression: {}", fourcc),
    ))
}

fn find_avi_vids_strf(src: &Src, pos: &mut u64, end: u64, depth: u32) -> Option<String> {
    if depth > 6 {
        return None;
    }
    let mut hdr = [0u8; 12];
    let mut saw_vids = false;
    while *pos + 8 <= end {
        let start = *pos;
        if src.read_at(start, &mut hdr[..8]) < 8 {
            return None;
        }
        let ctype = [hdr[0], hdr[1], hdr[2], hdr[3]];
        let size = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as u64;
        let payload = start + 8;
        let box_end = payload
            .saturating_add(size)
            .saturating_add(size % 2)
            .min(end);

        if &ctype == b"LIST" {
            if src.read_at(start + 8, &mut hdr[8..12]) < 4 {
                return None;
            }
            // 与原版一致：无论 strl 还是其他 LIST 都递归
            let mut child = start + 12;
            if let Some(r) = find_avi_vids_strf(src, &mut child, box_end, depth + 1) {
                return Some(r);
            }
        } else if &ctype == b"strh" {
            if src.read_at(payload, &mut hdr[..8]) == 8 {
                saw_vids = &hdr[0..4] == b"vids";
            }
        } else if &ctype == b"strf" && saw_vids {
            let mut b = [0u8; 20];
            if src.read_at(payload, &mut b) == 20 {
                let f = ascii_lossy(&b[16..20])
                    .trim_matches(|c| c == '\0' || c == ' ')
                    .to_string();
                return Some(f);
            }
        }
        *pos = box_end;
    }
    None
}

fn map_avi_codec(f: &str) -> (String, String) {
    match f.to_ascii_uppercase().as_str() {
        "HEVC" | "H265" | "HVC1" | "HEV1" => ("HEVC".into(), "HEVC / H.265".into()),
        "H264" | "X264" | "AVC1" | "DAVC" => ("H264".into(), "H.264 / AVC".into()),
        "AV01" => ("AV1".into(), "AV1".into()),
        "VP90" => ("VP9".into(), "VP9".into()),
        "VP80" => ("VP8".into(), "VP8".into()),
        "XVID" | "DIVX" | "DX50" | "FMP4" | "MP4V" | "DIV3" | "MP43" => {
            ("MPEG4".into(), "MPEG-4 Part 2".into())
        }
        "MPG2" | "MPEG" => ("MPEG2".into(), "MPEG-2".into()),
        "WMV3" | "WVC1" => ("WMV".into(), "WMV/VC-1".into()),
        _ => ("UNKNOWN".into(), format!("其他 ({})", f)),
    }
}

// ---------- FLV ----------

fn probe_flv(src: &Src) -> Option<ProbeResult> {
    let mut hdr = [0u8; 13];
    if src.read_at(0, &mut hdr) < 13 {
        return None;
    }
    if &hdr[0..3] != b"FLV" {
        return None;
    }
    let limit = src.len.min(4 * 1024 * 1024);
    let mut pos = 13u64;
    let mut tag = [0u8; 11];
    while pos + 11 <= limit {
        if src.read_at(pos, &mut tag) < 11 {
            return None;
        }
        let ttype = tag[0] & 0x1F;
        let size = ((tag[1] as u32) << 16) | ((tag[2] as u32) << 8) | tag[3] as u32;
        if ttype == 9 && size >= 1 {
            let first = src.byte_at(pos + 11)?;
            if (first & 0x80) != 0 {
                // Enhanced FLV：packetType(1) + FourCC(4)
                let four = src.read_vec(pos + 13, 4);
                if four.len() == 4 {
                    let f = ascii_lossy(&four).to_ascii_lowercase();
                    let (c, d) = match f.as_str() {
                        "hvc1" | "hev1" => ("HEVC", "HEVC / H.265"),
                        "avc1" => ("H264", "H.264 / AVC"),
                        "av01" => ("AV1", "AV1"),
                        "vp09" => ("VP9", "VP9"),
                        _ => ("UNKNOWN", ""),
                    };
                    let display = if d.is_empty() {
                        format!("其他 ({})", f)
                    } else {
                        d.to_string()
                    };
                    return Some(ProbeResult::new(
                        "FLV",
                        c,
                        &display,
                        format!("Enhanced FLV FourCC: {}", f),
                    ));
                }
                return None;
            }
            let codec_id = first & 0x0F;
            let (c, d): (&str, String) = match codec_id {
                2 => ("H263", "Sorenson H.263".into()),
                3 => ("SCREEN", "Screen Video".into()),
                4 | 5 => ("VP6", "VP6".into()),
                6 => ("SCREEN", "Screen Video 2".into()),
                7 => ("H264", "H.264 / AVC".into()),
                _ => ("UNKNOWN", format!("其他 (codecid {})", codec_id)),
            };
            return Some(ProbeResult::new(
                "FLV",
                c,
                &d,
                format!("FLV VideoTag codecID: {}", codec_id),
            ));
        }
        // 跳过 payload + PreviousTagSize
        pos += 11 + size as u64 + 4;
    }
    None
}

// ---------- MPEG-TS（PAT → PMT → stream_type） ----------

fn probe_ts(src: &Src) -> Option<ProbeResult> {
    // 探测包长：188（TS）或 192（M2TS，4 字节时间戳前缀）
    let mut probe = [0u8; 400];
    let got = src.read_at(0, &mut probe);
    let (pkt, offset): (usize, usize) = if got >= 380 && probe[0] == 0x47 && probe[188] == 0x47 {
        (188, 0)
    } else if got >= 388 && probe[4] == 0x47 && probe[196] == 0x47 {
        (192, 4)
    } else {
        return None;
    };

    let limit = src.len.min(4 * 1024 * 1024);
    let mut pmt_pid: i32 = -1;
    let mut pos: u64 = 0;
    let mut buf = vec![0u8; pkt];
    while pos + pkt as u64 <= limit {
        if src.read_at(pos, &mut buf) < pkt {
            break;
        }
        if buf[offset] != 0x47 {
            pos += 1; // 重新对齐
            continue;
        }
        let pid = (((buf[offset + 1] & 0x1F) as i32) << 8) | buf[offset + 2] as i32;
        let pusi = (buf[offset + 1] & 0x40) != 0;
        let afc = (buf[offset + 3] >> 4) & 3;
        let mut p = offset + 4;
        if (afc & 2) != 0 {
            let l = *buf.get(p)? as usize;
            p += 1 + l;
        }
        if (afc & 1) == 0 || p >= offset + pkt {
            pos += pkt as u64;
            continue;
        }
        if pusi {
            let l = *buf.get(p)? as usize;
            p += 1 + l; // pointer_field
        }
        if p + 8 > offset + pkt {
            pos += pkt as u64;
            continue;
        }

        if pid == 0 && pmt_pid < 0 && buf[p] == 0x00 {
            // PAT
            let sec_len = (((buf[p + 1] & 0x0F) as i64) << 8) | buf[p + 2] as i64;
            let end = (p as i64 + 3 + sec_len - 4).min((offset + pkt) as i64);
            let mut q = p + 8;
            while (q as i64) + 4 <= end {
                let prog_num = ((buf[q] as u16) << 8) | buf[q + 1] as u16;
                let pid_val = (((buf[q + 2] & 0x1F) as i32) << 8) | buf[q + 3] as i32;
                if prog_num != 0 {
                    pmt_pid = pid_val;
                    break;
                }
                q += 4;
            }
        } else if pid == pmt_pid && buf[p] == 0x02 {
            // PMT
            let sec_len = (((buf[p + 1] & 0x0F) as i64) << 8) | buf[p + 2] as i64;
            let end = (p as i64 + 3 + sec_len - 4).min((offset + pkt) as i64);
            if (p as i64 + 12) > end {
                pos += pkt as u64;
                continue;
            }
            let info_len = (((buf[p + 10] & 0x0F) as usize) << 8) | buf[p + 11] as usize;
            let mut q = p + 12 + info_len;
            while (q as i64) + 5 <= end {
                let st = buf[q];
                let es_len = (((buf[q + 3] & 0x0F) as usize) << 8) | buf[q + 4] as usize;
                let mapped: Option<(&str, &str)> = match st {
                    0x01 => Some(("MPEG1", "MPEG-1")),
                    0x02 => Some(("MPEG2", "MPEG-2")),
                    0x10 => Some(("MPEG4", "MPEG-4 Part 2")),
                    0x1B => Some(("H264", "H.264 / AVC")),
                    0x24 => Some(("HEVC", "HEVC / H.265")),
                    0x06 => Some(("UNKNOWN", "私有流 (PES 0x06)")),
                    _ => None,
                };
                if let Some((c, d)) = mapped {
                    return Some(ProbeResult::new(
                        if pkt == 192 { "M2TS" } else { "MPEG-TS" },
                        c,
                        d,
                        format!("PMT stream_type: 0x{:02X}", st),
                    ));
                }
                q += 5 + es_len;
            }
        }
        pos += pkt as u64;
    }
    None
}

// ---------- ASF / WMV ----------

const ASF_HEADER_GUID: [u8; 16] = [
    0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
];
const ASF_STREAM_PROPS_GUID: [u8; 16] = [
    0xB7, 0xDC, 0x07, 0x91, 0xA9, 0xB7, 0x11, 0xCF, 0x8E, 0xE6, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65,
];
const ASF_VIDEO_MEDIA_GUID: [u8; 16] = [
    0xC0, 0xEF, 0x19, 0xBC, 0x4D, 0x5B, 0xCF, 0x11, 0x8E, 0xE5, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65,
];

fn probe_asf(src: &Src) -> Option<ProbeResult> {
    let mut hdr = [0u8; 30];
    if src.read_at(0, &mut hdr) < 30 {
        return None;
    }
    if hdr[0..16] != ASF_HEADER_GUID {
        return None;
    }
    let header_size = u64::from_le_bytes(hdr[16..24].try_into().unwrap());
    let end = src.len.min(header_size);
    let mut pos = 30u64;
    let mut obj = [0u8; 24];
    while pos + 24 <= end {
        let start = pos;
        if src.read_at(start, &mut obj) < 24 {
            return None;
        }
        let size = u64::from_le_bytes(obj[16..24].try_into().unwrap());
        if size < 24 {
            return None;
        }
        let payload = start + 24;
        let obj_end = start.saturating_add(size).min(end);
        if obj[0..16] == ASF_STREAM_PROPS_GUID && size >= 24 + 78 {
            let mut body = [0u8; 78];
            if src.read_at(payload, &mut body) < 78 {
                return None;
            }
            if body[0..16] == ASF_VIDEO_MEDIA_GUID {
                // body: streamType(16) + ecType(16) + timeOffset(8) + typeSpecificLen(4)
                //       + ecLen(4) + flags(2) + reserved(4) = 54，随后 BITMAPINFOHEADER
                let fourcc = ascii_lossy(&body[54 + 16..54 + 20])
                    .trim_matches(|c| c == '\0' || c == ' ')
                    .to_string();
                let (c, d): (&str, String) = match fourcc.to_ascii_uppercase().as_str() {
                    "WMV1" => ("WMV", "WMV7".into()),
                    "WMV2" => ("WMV", "WMV8".into()),
                    "WMV3" => ("WMV", "WMV9".into()),
                    "WVC1" => ("WMV", "VC-1".into()),
                    "MP4S" | "MP42" => ("MPEG4", "MPEG-4 Part 2".into()),
                    "H264" | "AVC1" => ("H264", "H.264 / AVC".into()),
                    "HEVC" | "HVC1" => ("HEVC", "HEVC / H.265".into()),
                    _ => ("UNKNOWN", format!("其他 ({})", fourcc)),
                };
                return Some(ProbeResult::new(
                    "ASF/WMV",
                    c,
                    &d,
                    format!("biCompression: {}", fourcc),
                ));
            }
        }
        pos = obj_end;
    }
    None
}

// ---------- MPEG-PS ----------

fn probe_ps(src: &Src) -> Option<ProbeResult> {
    let limit = src.len.min(4 * 1024 * 1024);
    let mut buf = vec![0u8; 1024 * 1024 + 4];
    let mut scanned: u64 = 0;
    let mut saw_pack = false;
    let mut carry: usize = 0;
    while scanned < limit {
        let want = ((buf.len() - carry) as u64).min(limit - scanned) as usize;
        if want == 0 {
            break;
        }
        let n = src.read_at(scanned, &mut buf[carry..carry + want]);
        if n == 0 {
            break;
        }
        let total = carry + n;
        let mut i = 0usize;
        while i + 4 <= total {
            if buf[i] == 0 && buf[i + 1] == 0 && buf[i + 2] == 1 {
                if buf[i + 3] == 0xBA {
                    saw_pack = true;
                }
                if buf[i + 3] == 0xB3 {
                    // 向后找 sequence extension（00 00 01 B5，首字节高 4 位为 1）→ MPEG-2
                    let mut mpeg2 = false;
                    let mut j = i + 4;
                    while j + 5 <= total {
                        if buf[j] == 0
                            && buf[j + 1] == 0
                            && buf[j + 2] == 1
                            && buf[j + 3] == 0xB5
                            && (buf[j + 4] & 0xF0) == 0x10
                        {
                            mpeg2 = true;
                            break;
                        }
                        if buf[j] == 0 && buf[j + 1] == 0 && buf[j + 2] == 1 && buf[j + 3] == 0xB7 {
                            break;
                        }
                        j += 1;
                    }
                    return Some(ProbeResult::new(
                        "MPEG-PS",
                        if mpeg2 { "MPEG2" } else { "MPEG1" },
                        if mpeg2 { "MPEG-2" } else { "MPEG-1" },
                        format!(
                            "sequence header 0x000001B3{}",
                            if mpeg2 { " + extension" } else { "" }
                        ),
                    ));
                }
            }
            i += 1;
        }
        scanned += n as u64;
        carry = total.min(4);
        buf.copy_within(total - carry..total, 0);
    }
    if saw_pack {
        Some(ProbeResult::unknown(
            "MPEG-PS",
            "找到 pack 头但无视频序列头",
        ))
    } else {
        None
    }
}

// ---------- RealMedia ----------

fn probe_rm(src: &Src) -> Option<ProbeResult> {
    let mut hdr = [0u8; 4];
    if src.read_at(0, &mut hdr) < 4 || &hdr != b".RMF" {
        return None;
    }
    // 在前 256KB 内查找 RealVideo FourCC（RV10/RV20/RV30/RV40/RVTR）
    let limit = src.len.min(256 * 1024) as usize;
    let buf = src.read_vec(0, limit);
    let text = ascii_lossy(&buf);
    for (fcc, name) in [
        ("RV40", "RealVideo 9/10"),
        ("RV30", "RealVideo 8"),
        ("RV20", "RealVideo G2"),
        ("RV10", "RealVideo 1"),
        ("RVTR", "RealVideo (transform)"),
    ] {
        if text.contains(fcc) {
            return Some(ProbeResult::new(
                "RealMedia",
                "REAL",
                name,
                format!("FourCC: {}", fcc),
            ));
        }
    }
    None
}

// ---------- Ogg ----------

fn probe_ogg(src: &Src) -> Option<ProbeResult> {
    let mut hdr = [0u8; 4];
    if src.read_at(0, &mut hdr) < 4 || &hdr != b"OggS" {
        return None;
    }
    let limit = src.len.min(256 * 1024) as usize;
    let buf = src.read_vec(0, limit);
    let n = buf.len();
    let mut i = 0usize;
    while i + 7 <= n {
        // Theora 标识包：0x80 + "theora"
        if buf[i] == 0x80 && &buf[i + 1..i + 7] == b"theora" {
            return Some(ProbeResult::new(
                "Ogg",
                "THEORA",
                "Theora",
                "identification header: 0x80 theora",
            ));
        }
        i += 1;
    }
    Some(ProbeResult::unknown(
        "Ogg",
        "未找到 Theora 视频流（可能为纯音频）",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// 写入临时文件并返回路径（Drop 时删除）。
    struct TempFile(std::path::PathBuf);
    impl TempFile {
        fn new(name: &str, data: &[u8]) -> Self {
            let id = COUNTER.fetch_add(1, Ordering::SeqCst);
            let dir =
                std::env::temp_dir().join(format!("codecrouter-probe-test-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(format!("{}-{}", id, name));
            std::fs::write(&path, data).unwrap();
            TempFile(path)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn be32(v: u32) -> [u8; 4] {
        v.to_be_bytes()
    }
    fn le32(v: u32) -> [u8; 4] {
        v.to_le_bytes()
    }

    // ---- MP4 构造 ----
    fn mp4_box(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&be32(8 + payload.len() as u32));
        v.extend_from_slice(typ);
        v.extend_from_slice(payload);
        v
    }
    fn mp4_sample(entry: &[u8; 4]) -> Vec<u8> {
        // stsd: version/flags + entry_count + sample entry(size + type + 8 字节占位)
        let mut stsd_payload = Vec::new();
        stsd_payload.extend_from_slice(&[0, 0, 0, 0]);
        stsd_payload.extend_from_slice(&be32(1));
        let mut entry_bytes = Vec::new();
        entry_bytes.extend_from_slice(&be32(16));
        entry_bytes.extend_from_slice(entry);
        entry_bytes.extend_from_slice(&[0u8; 8]);
        stsd_payload.extend_from_slice(&entry_bytes);
        let stsd = mp4_box(b"stsd", &stsd_payload);
        let stbl = mp4_box(b"stbl", &stsd);
        let minf = mp4_box(b"minf", &stbl);
        let mdia = mp4_box(b"mdia", &minf);
        let trak = mp4_box(b"trak", &mdia);
        let moov = mp4_box(b"moov", &trak);
        let ftyp = mp4_box(b"ftyp", b"isom\0\0\0\0isom");
        let mut v = ftyp;
        v.extend_from_slice(&moov);
        v
    }

    #[test]
    fn mp4_codecs() {
        for (entry, codec, display) in [
            ("hvc1", "HEVC", "HEVC / H.265"),
            ("hev1", "HEVC", "HEVC / H.265"),
            ("avc1", "H264", "H.264 / AVC"),
            ("av01", "AV1", "AV1"),
            ("vp09", "VP9", "VP9"),
            ("vp08", "VP8", "VP8"),
            ("mp4v", "MPEG4", "MPEG-4 Part 2"),
            ("dvh1", "HEVC", "HEVC / H.265 (Dolby Vision)"),
            ("encv", "UNKNOWN", "加密视频"),
        ] {
            let f = TempFile::new("a.mp4", &mp4_sample(entry.as_bytes().try_into().unwrap()));
            let r = probe(f.path());
            assert_eq!(r.container, "MP4/MOV", "entry {}", entry);
            assert_eq!(r.codec, codec, "entry {}", entry);
            assert_eq!(r.codec_display, display, "entry {}", entry);
            assert_eq!(r.detail, format!("stsd sample entry: {}", entry));
        }
        // 未知 entry
        let f = TempFile::new("a.mp4", &mp4_sample(b"mp4a"));
        let r = probe(f.path());
        assert_eq!(r.codec, "UNKNOWN");
        assert_eq!(r.codec_display, "其他 (mp4a)");
    }

    #[test]
    fn mp4_64bit_box_and_truncated() {
        // 64 位 largesize 的 moov
        let mut inner = mp4_sample(b"hvc1");
        // 取出 moov 内容：去掉 ftyp(20 字节) 和 moov 头(8 字节)
        let moov_payload = inner.split_off(20 + 8);
        let mut largesize = Vec::new();
        largesize.extend_from_slice(&be32(1));
        largesize.extend_from_slice(b"moov");
        largesize.extend_from_slice(&((16 + moov_payload.len()) as u64).to_be_bytes());
        largesize.extend_from_slice(&moov_payload);
        let mut data = mp4_box(b"ftyp", b"isom\0\0\0\0isom");
        data.extend_from_slice(&largesize);
        let f = TempFile::new("big.mp4", &data);
        assert_eq!(probe(f.path()).codec, "HEVC");

        // 截断：只有 ftyp
        let f = TempFile::new("t.mp4", &mp4_box(b"ftyp", b"isom\0\0\0\0isom"));
        let r = probe(f.path());
        assert_eq!(r.codec, "UNKNOWN");
        assert_eq!(r.detail, "未能解析 stsd");
        assert_eq!(r.container, "MP4/MOV");
    }

    // ---- MKV 构造 ----
    fn ebml_size(n: usize) -> Vec<u8> {
        if n < 0x7F {
            vec![0x80 | n as u8]
        } else if n < 0x3FFF {
            vec![0x40 | (n >> 8) as u8, (n & 0xFF) as u8]
        } else {
            vec![
                0x20 | (n >> 16) as u8,
                ((n >> 8) & 0xFF) as u8,
                (n & 0xFF) as u8,
            ]
        }
    }
    fn ebml_elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(id);
        v.extend_from_slice(&ebml_size(payload.len()));
        v.extend_from_slice(payload);
        v
    }
    fn mkv_bytes(codec_id: &str) -> Vec<u8> {
        let ebml = ebml_elem(&[0x1A, 0x45, 0xDF, 0xA3], &ebml_elem(&[0x42, 0x86], &[1]));
        let codec = ebml_elem(&[0x86], codec_id.as_bytes());
        let track = ebml_elem(&[0xAE], &codec);
        let tracks = ebml_elem(&[0x16, 0x54, 0xAE, 0x6B], &track);
        let info = ebml_elem(
            &[0x15, 0x49, 0xA9, 0x66],
            &ebml_elem(&[0x44, 0x89], &[0x40]),
        );
        let segment = ebml_elem(&[0x18, 0x53, 0x80, 0x67], &[info, tracks].concat());
        [ebml, segment].concat()
    }

    #[test]
    fn mkv_codecs() {
        for (id, codec, display) in [
            ("V_MPEGH/ISO/HEVC", "HEVC", "HEVC / H.265"),
            ("V_MPEG4/ISO/AVC", "H264", "H.264 / AVC"),
            ("V_AV1", "AV1", "AV1"),
            ("V_VP9", "VP9", "VP9"),
            ("V_VP8", "VP8", "VP8"),
            ("V_MPEG4/ISO/ASP", "MPEG4", "MPEG-4 Part 2"),
            ("V_MPEG2", "MPEG2", "MPEG-2"),
            ("V_MPEG1", "MPEG1", "MPEG-1"),
        ] {
            let f = TempFile::new("a.mkv", &mkv_bytes(id));
            let r = probe(f.path());
            assert_eq!(r.container, "MKV/WebM");
            assert_eq!(r.codec, codec, "id {}", id);
            assert_eq!(r.codec_display, display, "id {}", id);
            assert_eq!(r.detail, format!("CodecID: {}", id));
        }
        let f = TempFile::new("a.webm", &mkv_bytes("V_FOO"));
        let r = probe(f.path());
        assert_eq!(r.codec, "UNKNOWN");
        assert_eq!(r.codec_display, "其他 (V_FOO)");
    }

    // ---- AVI 构造 ----
    fn riff_chunk(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(typ);
        v.extend_from_slice(&le32(payload.len() as u32));
        v.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            v.push(0);
        }
        v
    }
    fn avi_bytes(fourcc: &[u8; 4]) -> Vec<u8> {
        let mut strh = vec![0u8; 56];
        strh[0..4].copy_from_slice(b"vids");
        strh[4..8].copy_from_slice(fourcc);
        let mut strf = vec![0u8; 40];
        strf[16..20].copy_from_slice(fourcc);
        let mut strl_payload = Vec::new();
        strl_payload.extend_from_slice(b"strl");
        strl_payload.extend_from_slice(&riff_chunk(b"strh", &strh));
        strl_payload.extend_from_slice(&riff_chunk(b"strf", &strf));
        let strl = riff_chunk(b"LIST", &strl_payload);
        let mut hdrl_payload = Vec::new();
        hdrl_payload.extend_from_slice(b"hdrl");
        hdrl_payload.extend_from_slice(&strl);
        let hdrl = riff_chunk(b"LIST", &hdrl_payload);
        let mut body = Vec::new();
        body.extend_from_slice(b"AVI ");
        body.extend_from_slice(&hdrl);
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&le32(body.len() as u32));
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn avi_codecs() {
        for (fcc, codec, display) in [
            (b"HEVC", "HEVC", "HEVC / H.265"),
            (b"H264", "H264", "H.264 / AVC"),
            (b"XVID", "MPEG4", "MPEG-4 Part 2"),
            (b"MPG2", "MPEG2", "MPEG-2"),
            (b"WMV3", "WMV", "WMV/VC-1"),
            (b"WVC1", "WMV", "WMV/VC-1"),
            (b"AV01", "AV1", "AV1"),
        ] {
            let f = TempFile::new("a.avi", &avi_bytes(fcc));
            let r = probe(f.path());
            assert_eq!(r.container, "AVI");
            assert_eq!(r.codec, codec);
            assert_eq!(r.codec_display, display);
            assert_eq!(
                r.detail,
                format!("biCompression: {}", std::str::from_utf8(fcc).unwrap())
            );
        }
        let f = TempFile::new("a.avi", &avi_bytes(b"ABCD"));
        let r = probe(f.path());
        assert_eq!(r.codec, "UNKNOWN");
        assert_eq!(r.codec_display, "其他 (ABCD)");
    }

    // ---- FLV 构造 ----
    fn flv_bytes(payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"FLV\x01\x01");
        v.extend_from_slice(&be32(9));
        v.extend_from_slice(&be32(0));
        // 视频 tag
        v.push(9);
        let size = payload.len() as u32;
        v.push((size >> 16) as u8);
        v.push((size >> 8) as u8);
        v.push(size as u8);
        v.extend_from_slice(&[0, 0, 0, 0]); // timestamp(3) + timestamp_extended(1)
        v.extend_from_slice(&[0, 0, 0]); // stream id
        v.extend_from_slice(payload);
        v.extend_from_slice(&be32(11 + size));
        v
    }

    #[test]
    fn flv_codecs() {
        for (id, codec, display) in [
            (2u8, "H263", "Sorenson H.263"),
            (3, "SCREEN", "Screen Video"),
            (4, "VP6", "VP6"),
            (5, "VP6", "VP6"),
            (6, "SCREEN", "Screen Video 2"),
            (7, "H264", "H.264 / AVC"),
        ] {
            let f = TempFile::new("a.flv", &flv_bytes(&[0x10 | id, 0, 0, 0, 0]));
            let r = probe(f.path());
            assert_eq!(r.container, "FLV");
            assert_eq!(r.codec, codec, "id {}", id);
            assert_eq!(r.codec_display, display, "id {}", id);
            assert_eq!(r.detail, format!("FLV VideoTag codecID: {}", id));
        }
        // Enhanced FLV
        let f = TempFile::new(
            "e.flv",
            &flv_bytes(&[0x80 | 0x17, 0x00, b'h', b'v', b'c', b'1']),
        );
        let r = probe(f.path());
        assert_eq!(r.codec, "HEVC");
        assert_eq!(r.detail, "Enhanced FLV FourCC: hvc1");
        // 未知 codecid
        let f = TempFile::new("u.flv", &flv_bytes(&[0x19, 0, 0, 0, 0]));
        let r = probe(f.path());
        assert_eq!(r.codec, "UNKNOWN");
        assert_eq!(r.codec_display, "其他 (codecid 9)");
    }

    // ---- TS 构造 ----
    fn ts_packet(pid: u16, pusi: bool, payload: &[u8]) -> Vec<u8> {
        let mut p = vec![0xFFu8; 188];
        p[0] = 0x47;
        p[1] = (if pusi { 0x40 } else { 0 }) | ((pid >> 8) as u8 & 0x1F);
        p[2] = (pid & 0xFF) as u8;
        p[3] = 0x10; // payload only
        let mut q = 4usize;
        if pusi {
            p[q] = 0; // pointer_field
            q += 1;
        }
        p[q..q + payload.len()].copy_from_slice(payload);
        p
    }
    fn ts_bytes(stream_type: u8, m2ts: bool) -> Vec<u8> {
        let pmt_pid: u16 = 0x100;
        // PAT
        let mut pat = Vec::new();
        pat.push(0x00); // table_id
        let sec_len: u16 = 13;
        pat.push(0xB0 | ((sec_len >> 8) as u8 & 0x0F));
        pat.push((sec_len & 0xFF) as u8);
        pat.extend_from_slice(&[0x00, 0x01]); // tsid
        pat.push(0xC1); // version
        pat.push(0x00);
        pat.push(0x00);
        pat.extend_from_slice(&[0x00, 0x01]); // program_number 1
        pat.push(0xE0 | ((pmt_pid >> 8) as u8 & 0x1F));
        pat.push((pmt_pid & 0xFF) as u8);
        pat.extend_from_slice(&[0, 0, 0, 0]); // CRC

        // PMT
        let mut pmt = Vec::new();
        pmt.push(0x02);
        let sec_len: u16 = 9 + 5 + 4;
        pmt.push(0xB0 | ((sec_len >> 8) as u8 & 0x0F));
        pmt.push((sec_len & 0xFF) as u8);
        pmt.extend_from_slice(&[0x00, 0x01]); // program_number
        pmt.push(0xC1);
        pmt.push(0x00);
        pmt.push(0x00);
        pmt.extend_from_slice(&[0xE0 | ((0x101 >> 8) as u8 & 0x1F), 0x01]); // PCR PID
        pmt.extend_from_slice(&[0xF0, 0x00]); // program_info_length = 0
        pmt.push(stream_type);
        pmt.extend_from_slice(&[0xE1, 0x00]); // elementary PID
        pmt.extend_from_slice(&[0xF0, 0x00]); // es_info_length = 0
        pmt.extend_from_slice(&[0, 0, 0, 0]); // CRC

        let mut out = Vec::new();
        for (pid, pusi, payload) in [(0u16, true, &pat), (pmt_pid, true, &pmt)] {
            let pkt = ts_packet(pid, pusi, payload);
            if m2ts {
                out.extend_from_slice(&[0, 0, 0, 0]);
            }
            out.extend_from_slice(&pkt);
        }
        // 追加一个空包（0x1FFF），保证探测头 400 字节足够
        let mut null_pkt = vec![0xFFu8; 188];
        null_pkt[0] = 0x47;
        null_pkt[1] = 0x1F;
        null_pkt[2] = 0xFF;
        null_pkt[3] = 0x10;
        if m2ts {
            out.extend_from_slice(&[0, 0, 0, 0]);
        }
        out.extend_from_slice(&null_pkt);
        out
    }

    #[test]
    fn ts_codecs() {
        for (st, codec, display) in [
            (0x01u8, "MPEG1", "MPEG-1"),
            (0x02, "MPEG2", "MPEG-2"),
            (0x10, "MPEG4", "MPEG-4 Part 2"),
            (0x1B, "H264", "H.264 / AVC"),
            (0x24, "HEVC", "HEVC / H.265"),
            (0x06, "UNKNOWN", "私有流 (PES 0x06)"),
        ] {
            let f = TempFile::new("a.ts", &ts_bytes(st, false));
            let r = probe(f.path());
            assert_eq!(r.container, "MPEG-TS");
            assert_eq!(r.codec, codec, "st 0x{:02X}", st);
            assert_eq!(r.codec_display, display);
            assert_eq!(r.detail, format!("PMT stream_type: 0x{:02X}", st));
        }
        // M2TS（192 字节包）
        let f = TempFile::new("a.m2ts", &ts_bytes(0x24, true));
        let r = probe(f.path());
        assert_eq!(r.container, "M2TS");
        assert_eq!(r.codec, "HEVC");
    }

    // ---- ASF 构造 ----
    fn asf_bytes(fourcc: &[u8; 4]) -> Vec<u8> {
        let mut body = vec![0u8; 78];
        body[0..16].copy_from_slice(&ASF_VIDEO_MEDIA_GUID);
        body[54 + 16..54 + 20].copy_from_slice(fourcc);
        let mut obj = Vec::new();
        obj.extend_from_slice(&ASF_STREAM_PROPS_GUID);
        obj.extend_from_slice(&((24 + 78) as u64).to_le_bytes());
        obj.extend_from_slice(&body);
        let mut out = Vec::new();
        out.extend_from_slice(&ASF_HEADER_GUID);
        out.extend_from_slice(&((30 + obj.len()) as u64).to_le_bytes());
        out.extend_from_slice(&[1, 0, 0, 0, 1, 2]);
        out.extend_from_slice(&obj);
        out
    }

    #[test]
    fn asf_codecs() {
        for (fcc, codec, display) in [
            (b"WMV1", "WMV", "WMV7"),
            (b"WMV2", "WMV", "WMV8"),
            (b"WMV3", "WMV", "WMV9"),
            (b"WVC1", "WMV", "VC-1"),
            (b"MP42", "MPEG4", "MPEG-4 Part 2"),
            (b"H264", "H264", "H.264 / AVC"),
            (b"HEVC", "HEVC", "HEVC / H.265"),
        ] {
            let f = TempFile::new("a.wmv", &asf_bytes(fcc));
            let r = probe(f.path());
            assert_eq!(r.container, "ASF/WMV");
            assert_eq!(r.codec, codec);
            assert_eq!(r.codec_display, display);
            assert_eq!(
                r.detail,
                format!("biCompression: {}", std::str::from_utf8(fcc).unwrap())
            );
        }
    }

    // ---- PS 构造 ----
    #[test]
    fn ps_mpeg1_and_mpeg2() {
        // MPEG-1：只有 pack 头 + sequence header
        let mut data = Vec::new();
        data.extend_from_slice(&[0, 0, 1, 0xBA, 0x44, 0, 4, 0, 4, 1, 0, 0, 3]);
        data.extend_from_slice(&[0, 0, 1, 0xB3, 0x2D, 0x01, 0xE0, 0x24]);
        data.extend_from_slice(&[0, 0, 1, 0xB7]);
        let f = TempFile::new("a.mpg", &data);
        let r = probe(f.path());
        assert_eq!(r.container, "MPEG-PS");
        assert_eq!(r.codec, "MPEG1");
        assert_eq!(r.codec_display, "MPEG-1");
        assert_eq!(r.detail, "sequence header 0x000001B3");

        // MPEG-2：带 sequence extension
        let mut data = Vec::new();
        data.extend_from_slice(&[0, 0, 1, 0xBA, 0x44, 0, 4, 0, 4, 1, 0, 0, 3]);
        data.extend_from_slice(&[0, 0, 1, 0xB3, 0x2D, 0x01, 0xE0, 0x24]);
        data.extend_from_slice(&[0, 0, 1, 0xB5, 0x14, 0x8A, 0x00, 0x01]);
        let f = TempFile::new("b.mpg", &data);
        let r = probe(f.path());
        assert_eq!(r.codec, "MPEG2");
        assert_eq!(r.codec_display, "MPEG-2");
        assert_eq!(r.detail, "sequence header 0x000001B3 + extension");

        // 只有 pack 头
        let data = [0u8, 0, 1, 0xBA, 0, 0, 0, 0].to_vec();
        let f = TempFile::new("c.mpg", &data);
        let r = probe(f.path());
        assert_eq!(r.codec, "UNKNOWN");
        assert_eq!(r.detail, "找到 pack 头但无视频序列头");
    }

    // ---- RM / Ogg ----
    #[test]
    fn rm_and_ogg() {
        let mut rm = b".RMF\0\0\0\x12".to_vec();
        rm.extend_from_slice(&[0u8; 64]);
        rm.extend_from_slice(b"VIDO\x00\x00\x00\x00RV40");
        let f = TempFile::new("a.rmvb", &rm);
        let r = probe(f.path());
        assert_eq!(r.container, "RealMedia");
        assert_eq!(r.codec, "REAL");
        assert_eq!(r.codec_display, "RealVideo 9/10");
        assert_eq!(r.detail, "FourCC: RV40");

        let mut ogg = b"OggS\x00\x02".to_vec();
        ogg.extend_from_slice(&[0u8; 20]);
        ogg.push(0x80);
        ogg.extend_from_slice(b"theora");
        let f = TempFile::new("a.ogv", &ogg);
        let r = probe(f.path());
        assert_eq!(r.container, "Ogg");
        assert_eq!(r.codec, "THEORA");
        assert_eq!(r.codec_display, "Theora");
        assert_eq!(r.detail, "identification header: 0x80 theora");

        // 纯音频 Ogg
        let mut ogg = b"OggS\x00\x02".to_vec();
        ogg.extend_from_slice(b"\x01vorbis");
        let f = TempFile::new("b.ogg", &ogg);
        let r = probe(f.path());
        assert_eq!(r.codec, "UNKNOWN");
        assert_eq!(r.detail, "未找到 Theora 视频流（可能为纯音频）");
    }

    // ---- 嗅探优先 / 扩展名兜底 / 错误处理 ----
    #[test]
    fn sniff_overrides_extension() {
        // MP4 内容但扩展名是 .avi
        let f = TempFile::new("wrong.avi", &mp4_sample(b"hvc1"));
        let r = probe(f.path());
        assert_eq!(r.container, "MP4/MOV");
        assert_eq!(r.codec, "HEVC");
    }

    #[test]
    fn unknown_extension_and_missing_file() {
        let f = TempFile::new("a.xyz", b"hello world, not a video");
        let r = probe(f.path());
        assert_eq!(r.container, "XYZ");
        assert_eq!(r.codec, "UNKNOWN");
        assert_eq!(r.detail, "不支持解析该容器");

        let r = probe("Z:\\definitely\\not\\exists\\video.mp4");
        assert_eq!(r.container, "?");
        assert_eq!(r.codec, "UNKNOWN");
        assert!(r.detail.starts_with("读取失败: "));
    }

    #[test]
    fn malformed_inputs_never_panic() {
        // 各种截断/乱码输入
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("empty.mp4", vec![]),
            ("tiny.mkv", vec![0x1A, 0x45, 0xDF]),
            (
                "bad.mkv",
                vec![0x1A, 0x45, 0xDF, 0xA3, 0xFF, 0xFF, 0xFF, 0xFF, 0x01, 0x02],
            ),
            ("bad.ts", {
                let mut v = vec![0x47u8; 400];
                for i in (0..400).step_by(7) {
                    v[i] = 0x12;
                }
                v
            }),
            ("bad.mpg", {
                let mut v = vec![0u8; 5000];
                v[0] = 0;
                v[1] = 0;
                v[2] = 1;
                v[3] = 0xBA;
                v[100] = 0xFF;
                v
            }),
            ("bad.asf", {
                let mut v = Vec::new();
                v.extend_from_slice(&ASF_HEADER_GUID);
                v.extend_from_slice(&u64::MAX.to_le_bytes());
                v.extend_from_slice(&[0u8; 16]);
                v
            }),
            ("bad.avi", {
                let mut v = b"RIFF".to_vec();
                v.extend_from_slice(&u32::MAX.to_le_bytes());
                v.extend_from_slice(b"AVI ");
                v.extend_from_slice(&[0xFF; 64]);
                v
            }),
            ("bad.flv", {
                let mut v = b"FLV\x01\x01\x00\x00\x00\x09\x00\x00\x00\x00".to_vec();
                v.extend_from_slice(&[0x09, 0xFF, 0xFF, 0xFF]);
                v
            }),
        ];
        for (name, data) in cases {
            let f = TempFile::new(name, &data);
            let r = probe(f.path());
            // 只要不 panic 即可
            assert!(!r.container.is_empty());
        }
    }
}
