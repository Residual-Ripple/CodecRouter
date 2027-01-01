//! 视频内嵌封面提取：MP4 `covr` / MKV 附件（cover.* / poster.* / folder.*），纯 Rust 无外部依赖。
//!
//! 兼容性要点：
//! - 容器按文件头嗅探（`ftyp` / EBML 魔数），扩展名只作兜底，改名文件同样能提取；
//! - MP4：`meta` 同时兼容 ISO（FullBox，带 4 字节 version/flags）与 QuickTime（无这 4 字节）；
//!   `covr` 下可能有多个 `data` 原子，逐个校验图片魔数，跳过非图片数据；
//! - MKV：兼容 Segment / Attachments 使用「未知长度」（全 1 vint）的文件（ffmpeg/WebM 常见），
//!   附件按 cover.* > poster.* > folder.* > 图片 mime 的优先级挑选。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MAX_COVER: u64 = 32 * 1024 * 1024;

struct Reader<R: Read + Seek> {
    inner: R,
    pos: u64,
    len: u64,
}

impl<R: Read + Seek> Reader<R> {
    fn new(inner: R, len: u64) -> Self {
        Self { inner, pos: 0, len }
    }

    fn seek(&mut self, p: u64) -> bool {
        if p > self.len {
            return false;
        }
        if self.inner.seek(SeekFrom::Start(p)).is_ok() {
            self.pos = p;
            true
        } else {
            false
        }
    }

    fn read(&mut self, buf: &mut [u8]) -> bool {
        match self.inner.read_exact(buf) {
            Ok(()) => {
                self.pos += buf.len() as u64;
                true
            }
            Err(_) => false,
        }
    }

    fn read_byte(&mut self) -> Option<u8> {
        let mut b = [0u8; 1];
        if self.read(&mut b) {
            Some(b[0])
        } else {
            None
        }
    }
}

fn u32_be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn u64_be(b: &[u8]) -> u64 {
    ((u32_be(b) as u64) << 32) | u32_be(&b[4..]) as u64
}

/// 常见图片格式魔数（用于确认 data 原子 / 附件确实是图片）。
fn looks_like_image(b: &[u8]) -> bool {
    if b.len() < 12 {
        return false;
    }
    let jpeg = b[0] == 0xFF && b[1] == 0xD8;
    let png = &b[..8] == b"\x89PNG\r\n\x1a\n";
    let bmp = &b[..2] == b"BM";
    let gif = &b[..6] == b"GIF87a" || &b[..6] == b"GIF89a";
    let webp = &b[..4] == b"RIFF" && &b[8..12] == b"WEBP";
    let avif = &b[4..8] == b"ftyp"
        && (&b[8..12] == b"avif" || &b[8..12] == b"avis" || &b[8..12] == b"heic");
    let tiff = &b[..4] == b"II*\0" || &b[..4] == b"MM\0*";
    jpeg || png || bmp || gif || webp || avif || tiff
}

// ---------- MP4 ----------

fn is_mp4_container(t: &[u8]) -> bool {
    matches!(
        t,
        b"moov" | b"udta" | b"ilst" | b"trak" | b"mdia" | b"minf" | b"stbl"
    )
}

/// 在 `covr` 容器里寻找第一个可用的图片 `data` 原子。
fn read_data_atom(r: &mut Reader<impl Read + Seek>, end: u64, out: &mut Vec<u8>) -> bool {
    let mut hdr = [0u8; 16];
    while r.pos + 8 <= end {
        let start = r.pos;
        if !r.read(&mut hdr[..8]) {
            return false;
        }
        let size = u32_be(&hdr[..4]) as u64;
        if size < 8 {
            return false;
        }
        let box_end = (start + size).min(end);
        if &hdr[4..8] == b"data" && size > 16 {
            let len = box_end.saturating_sub(start + 16);
            if len == 0 || len > MAX_COVER {
                return false;
            }
            if !r.seek(start + 16) {
                return false;
            }
            let mut buf = vec![0u8; len as usize];
            if !r.read(&mut buf) {
                return false;
            }
            // 有些文件第一个 data 是 0 字节或非图片（如 XML/文本），跳过继续找
            if looks_like_image(&buf) {
                *out = buf;
                return true;
            }
        }
        if !r.seek(box_end) {
            return false;
        }
    }
    false
}

fn walk_mp4(r: &mut Reader<impl Read + Seek>, end: u64, depth: u32, out: &mut Vec<u8>) -> bool {
    if depth > 12 {
        return false;
    }
    let mut hdr = [0u8; 16];
    while r.pos + 8 <= end {
        let start = r.pos;
        if !r.read(&mut hdr[..8]) {
            return false;
        }
        let mut size = u32_be(&hdr[..4]) as u64;
        let mut hdr_len: u64 = 8;
        if size == 1 {
            if !r.read(&mut hdr[8..16]) {
                return false;
            }
            size = u64_be(&hdr[8..16]);
            hdr_len = 16;
        } else if size == 0 {
            size = end.saturating_sub(start);
        }
        if size < hdr_len {
            return false;
        }
        let payload = start + hdr_len;
        let box_end = (start.saturating_add(size)).min(end);
        let t = [hdr[4], hdr[5], hdr[6], hdr[7]];

        if &t == b"covr" {
            if r.seek(payload) && read_data_atom(r, box_end, out) {
                return true;
            }
        } else if &t == b"meta" {
            // ISO：FullBox（4 字节 version/flags）+ 子 box；QuickTime：直接是子 box
            let mut probe = [0u8; 8];
            let mut child = payload + 4;
            if r.seek(payload) && r.read(&mut probe) {
                let looks_like_box = probe[4..8]
                    .iter()
                    .all(|c| c.is_ascii_graphic() || *c == 0xA9);
                if looks_like_box {
                    child = payload;
                }
            }
            if r.seek(child) && walk_mp4(r, box_end, depth + 1, out) {
                return true;
            }
        } else if is_mp4_container(&t) {
            if r.seek(payload) && walk_mp4(r, box_end, depth + 1, out) {
                return true;
            }
        }
        if !r.seek(box_end) {
            return false;
        }
    }
    false
}

// ---------- EBML (MKV / WebM) ----------

/// 读取 EBML 变长整数；返回 (值, 是否「未知长度」)。
fn vint(r: &mut Reader<impl Read + Seek>, keep_marker: bool) -> Option<(u64, bool)> {
    let first = r.read_byte()?;
    if first == 0 {
        return None;
    }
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
        let b = r.read_byte()?;
        val = (val << 8) | b as u64;
    }
    if !keep_marker && val == (1u64 << (7 * len)) - 1 {
        return Some((val, true));
    }
    Some((val, false))
}

/// 解析单个 AttachedFile：返回 (图片字节, 优先级分)。分数越小越优先。
fn parse_attached_file(buf: &[u8], out: &mut Vec<u8>) -> Option<u32> {
    let mut p = 0usize;
    let vint = |p: &mut usize, keep: bool| -> Option<(u64, bool)> {
        if *p >= buf.len() {
            return None;
        }
        let first = buf[*p];
        *p += 1;
        if first == 0 {
            return None;
        }
        let mut len = 1usize;
        while len <= 8 && (first as u32 & (0x80u32 >> (len - 1))) == 0 {
            len += 1;
        }
        if len > 8 || *p + len - 1 > buf.len() {
            return None;
        }
        let mut v: u64 = if keep {
            first as u64
        } else {
            (first as u32 & (0xFFu32 >> len)) as u64
        };
        for _ in 1..len {
            v = (v << 8) | buf[*p] as u64;
            *p += 1;
        }
        if !keep && v == (1u64 << (7 * len)) - 1 {
            return Some((v, true));
        }
        Some((v, false))
    };
    let mut name = String::new();
    let mut mime = String::new();
    let mut data: Vec<u8> = Vec::new();
    while p < buf.len() {
        let Some((id, _)) = vint(&mut p, true) else {
            return None;
        };
        let Some((size, unknown)) = vint(&mut p, false) else {
            return None;
        };
        if unknown {
            return None;
        }
        if p + size as usize > buf.len() {
            return None;
        }
        let payload = &buf[p..p + size as usize];
        match id {
            0x466E => name = String::from_utf8_lossy(payload).into_owned(),
            0x4660 => mime = String::from_utf8_lossy(payload).into_owned(),
            0x465C => data = payload.to_vec(),
            _ => {}
        }
        p += size as usize;
    }
    if data.is_empty() || !looks_like_image(&data) {
        return None;
    }
    let name_l = name.to_lowercase();
    let mime_l = mime.to_lowercase();
    let score = if name_l.starts_with("cover") {
        0
    } else if name_l.starts_with("small_cover") {
        1
    } else if name_l.contains("poster") {
        2
    } else if name_l.contains("folder") || name_l.contains("thumb") {
        3
    } else if mime_l.starts_with("image/") {
        4
    } else if name_l.ends_with(".jpg")
        || name_l.ends_with(".jpeg")
        || name_l.ends_with(".png")
        || name_l.ends_with(".webp")
    {
        5
    } else {
        return None;
    };
    *out = data;
    Some(score)
}

fn is_ebml_master(id: u64) -> bool {
    matches!(
        id,
        0x1A45_DFA3
            | 0x1853_8067
            | 0x1941_A469
            | 0x61A7
            | 0x114D_9B74
            | 0x1654_AE6B
            | 0xAE
            | 0x1F43_B675
            | 0x1254_C367
            | 0x7373
            | 0x1043_A770
            | 0x6924
    )
}

fn walk_ebml(
    r: &mut Reader<impl Read + Seek>,
    end: u64,
    depth: u32,
    best: &mut Option<(u32, Vec<u8>)>,
) -> bool {
    if depth > 10 {
        return false;
    }
    while r.pos < end {
        let Some((id, _)) = vint(r, true) else {
            return false;
        };
        let Some((size, unknown)) = vint(r, false) else {
            return false;
        };
        let payload = r.pos;
        // 未知长度（全 1）：视为延伸到父容器末尾（Segment/Attachments 常见）
        let box_end = if unknown {
            end
        } else {
            match payload.checked_add(size) {
                Some(e) if e <= end && e > payload => e,
                _ => return false,
            }
        };
        if id == 0x61A7 {
            // AttachedFile：读取并评估，多个附件里取分数最低的
            if !unknown && size <= MAX_COVER {
                let mut buf = vec![0u8; size as usize];
                if r.read(&mut buf) {
                    let mut img = Vec::new();
                    if let Some(score) = parse_attached_file(&buf, &mut img) {
                        let better = match best {
                            Some((s, _)) => score < *s,
                            None => true,
                        };
                        if better {
                            *best = Some((score, img));
                            if score == 0 {
                                return true; // cover.* 已是最高优先级
                            }
                        }
                    }
                }
            }
        } else if is_ebml_master(id) && walk_ebml(r, box_end, depth + 1, best) {
            return true;
        }
        if !r.seek(box_end) {
            return false;
        }
    }
    false
}

// ---------- 对外接口 ----------

/// 从任意可定位数据源提取内嵌封面（自动嗅探容器，`ext` 仅作兜底）。
pub fn extract_cover_from<R: Read + Seek>(mut src: R, len: u64, ext_hint: &str) -> Option<Vec<u8>> {
    if len < 16 {
        return None;
    }
    let mut r = Reader::new(&mut src, len);
    let mut head = [0u8; 16];
    if !r.seek(0) || !r.read(&mut head) {
        return None;
    }
    let ext = ext_hint.to_ascii_lowercase();
    let is_mp4 = &head[4..8] == b"ftyp"
        || &head[4..8] == b"moov"
        || matches!(ext.as_str(), ".mp4" | ".m4v" | ".mov" | ".3gp");
    let is_ebml = &head[..4] == b"\x1A\x45\xDF\xA3" || matches!(ext.as_str(), ".mkv" | ".webm");
    if is_mp4 {
        let mut out = Vec::new();
        if r.seek(0) && walk_mp4(&mut r, len, 0, &mut out) && !out.is_empty() {
            return Some(out);
        }
        if &head[..4] == b"\x1A\x45\xDF\xA3" {
            // 极少见：ftyp 与 EBML 同时命中时再试 EBML
            let mut best = None;
            if r.seek(0) && walk_ebml(&mut r, len, 0, &mut best) {
                return best.map(|(_, v)| v);
            }
        }
        None
    } else if is_ebml {
        let mut best = None;
        if r.seek(0) && walk_ebml(&mut r, len, 0, &mut best) {
            return best.map(|(_, v)| v);
        }
        None
    } else {
        None
    }
}

/// 从视频文件提取内嵌封面图片字节（JPEG/PNG/WebP 等）。
pub fn extract_cover(path: &Path) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_ascii_lowercase()))
        .unwrap_or_default();
    extract_cover_from(file, len, &ext)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    struct TempFile(std::path::PathBuf);
    impl TempFile {
        fn new(name: &str, data: &[u8]) -> Self {
            let id = COUNTER.fetch_add(1, Ordering::SeqCst);
            let dir = std::env::temp_dir().join(format!("cr-cover-test-{}", std::process::id()));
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

    fn mp4_box(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
        v.extend_from_slice(typ);
        v.extend_from_slice(payload);
        v
    }

    fn mp4_with_cover(img: &[u8]) -> Vec<u8> {
        let mut data_payload = vec![0u8; 8];
        data_payload.extend_from_slice(img);
        let data = mp4_box(b"data", &data_payload);
        let covr = mp4_box(b"covr", &data);
        let ilst = mp4_box(b"ilst", &covr);
        let mut meta_payload = vec![0u8; 4];
        meta_payload.extend_from_slice(&ilst);
        let meta = mp4_box(b"meta", &meta_payload);
        let udta = mp4_box(b"udta", &meta);
        let moov = mp4_box(b"moov", &udta);
        let ftyp = mp4_box(b"ftyp", b"isom\0\0\0\0isom");
        [ftyp, moov].concat()
    }

    const JPEG: &[u8] = b"\xFF\xD8\xFF\xE0FAKEJPEGDATA\xFF\xD9";

    #[test]
    fn mp4_covr() {
        let f = TempFile::new("a.mp4", &mp4_with_cover(JPEG));
        assert_eq!(extract_cover(f.path()).as_deref(), Some(&JPEG[..]));
        // 无封面
        let f = TempFile::new("b.mp4", &mp4_box(b"ftyp", b"isom\0\0\0\0isom"));
        assert!(extract_cover(f.path()).is_none());
        // 不支持的扩展名，但内容是 MP4（改名文件）→ 按内容嗅探仍可提取
        let f = TempFile::new("c.avi", &mp4_with_cover(JPEG));
        assert_eq!(extract_cover(f.path()).as_deref(), Some(&JPEG[..]));
    }

    #[test]
    fn mp4_quicktime_meta_without_fullbox() {
        // QuickTime 风格：meta 下直接是子 box，没有 4 字节 version/flags
        let mut data_payload = vec![0u8; 8];
        data_payload.extend_from_slice(JPEG);
        let covr = mp4_box(b"covr", &mp4_box(b"data", &data_payload));
        let ilst = mp4_box(b"ilst", &covr);
        let meta = mp4_box(b"meta", &ilst);
        let udta = mp4_box(b"udta", &meta);
        let moov = mp4_box(b"moov", &udta);
        let ftyp = mp4_box(b"ftyp", b"qt  \0\0\0\0qt  ");
        let f = TempFile::new("qt.mov", &[ftyp, moov].concat());
        assert_eq!(extract_cover(f.path()).as_deref(), Some(&JPEG[..]));
    }

    #[test]
    fn mp4_multiple_data_atoms_skip_non_image() {
        // covr 下第一个 data 是空/非图片，第二个才是 JPEG
        let mut empty = vec![0u8; 8];
        empty.extend_from_slice(b"not an image");
        let mut real = vec![0u8; 8];
        real.extend_from_slice(JPEG);
        let mut covr_payload = mp4_box(b"data", &empty);
        covr_payload.extend_from_slice(&mp4_box(b"data", &real));
        let covr = mp4_box(b"covr", &covr_payload);
        let ilst = mp4_box(b"ilst", &covr);
        let mut meta_payload = vec![0u8; 4];
        meta_payload.extend_from_slice(&ilst);
        let meta = mp4_box(b"meta", &meta_payload);
        let moov = mp4_box(b"moov", &mp4_box(b"udta", &meta));
        let ftyp = mp4_box(b"ftyp", b"isom\0\0\0\0isom");
        let f = TempFile::new("multi.mp4", &[ftyp, moov].concat());
        assert_eq!(extract_cover(f.path()).as_deref(), Some(&JPEG[..]));
    }

    fn ebml_size(n: usize) -> Vec<u8> {
        if n < 0x7F {
            vec![0x80 | n as u8]
        } else {
            vec![0x40 | (n >> 8) as u8, (n & 0xFF) as u8]
        }
    }
    fn ebml_elem(id: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(id);
        v.extend_from_slice(&ebml_size(payload.len()));
        v.extend_from_slice(payload);
        v
    }
    /// 未知长度（8 字节全 1 的 vint：01 FF FF FF FF FF FF FF）
    fn ebml_elem_unknown(id: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(id);
        v.extend_from_slice(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        v.extend_from_slice(payload);
        v
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nFAKEPNGDATA";

    fn mkv_bytes(attachments_payload: &[u8], unknown_segment: bool) -> Vec<u8> {
        let attachments = ebml_elem(&[0x19, 0x41, 0xA4, 0x69], attachments_payload);
        let ebml = ebml_elem(&[0x1A, 0x45, 0xDF, 0xA3], &ebml_elem(&[0x42, 0x86], &[1]));
        let segment = if unknown_segment {
            ebml_elem_unknown(&[0x18, 0x53, 0x80, 0x67], &attachments)
        } else {
            ebml_elem(&[0x18, 0x53, 0x80, 0x67], &attachments)
        };
        [ebml, segment].concat()
    }

    #[test]
    fn mkv_attachment() {
        let attached = [
            ebml_elem(&[0x46, 0x6E], b"cover.png"),
            ebml_elem(&[0x46, 0x60], b"image/png"),
            ebml_elem(&[0x46, 0x5C], PNG),
        ]
        .concat();
        let f = TempFile::new(
            "a.mkv",
            &mkv_bytes(&ebml_elem(&[0x61, 0xA7], &attached), false),
        );
        assert_eq!(extract_cover(f.path()).as_deref(), Some(&PNG[..]));

        // 非封面附件（字体等）应被忽略
        let other = [
            ebml_elem(&[0x46, 0x6E], b"font.ttf"),
            ebml_elem(&[0x46, 0x60], b"application/x-truetype-font"),
            ebml_elem(&[0x46, 0x5C], b"FONTDATA"),
        ]
        .concat();
        let f = TempFile::new(
            "b.mkv",
            &mkv_bytes(&ebml_elem(&[0x61, 0xA7], &other), false),
        );
        assert!(extract_cover(f.path()).is_none());
    }

    #[test]
    fn mkv_unknown_size_segment() {
        // ffmpeg / WebM 常见：Segment 与 Attachments 用未知长度
        let attached = [
            ebml_elem(&[0x46, 0x6E], b"cover.jpg"),
            ebml_elem(&[0x46, 0x60], b"image/jpeg"),
            ebml_elem(&[0x46, 0x5C], JPEG),
        ]
        .concat();
        let att_file = ebml_elem(&[0x61, 0xA7], &attached);
        let attachments = ebml_elem_unknown(&[0x19, 0x41, 0xA4, 0x69], &att_file);
        let ebml = ebml_elem(&[0x1A, 0x45, 0xDF, 0xA3], &ebml_elem(&[0x42, 0x86], &[1]));
        let segment = ebml_elem_unknown(&[0x18, 0x53, 0x80, 0x67], &attachments);
        let f = TempFile::new("u.mkv", &[ebml, segment].concat());
        assert_eq!(extract_cover(f.path()).as_deref(), Some(&JPEG[..]));
    }

    #[test]
    fn mkv_prefers_cover_over_other_image() {
        let poster = [
            ebml_elem(&[0x46, 0x6E], b"poster.jpg"),
            ebml_elem(&[0x46, 0x60], b"image/jpeg"),
            ebml_elem(&[0x46, 0x5C], b"\xFF\xD8\xFFPOSTER\xFF\xD9"),
        ]
        .concat();
        let cover = [
            ebml_elem(&[0x46, 0x6E], b"cover.jpg"),
            ebml_elem(&[0x46, 0x60], b"image/jpeg"),
            ebml_elem(&[0x46, 0x5C], JPEG),
        ]
        .concat();
        let mut payload = ebml_elem(&[0x61, 0xA7], &poster);
        payload.extend_from_slice(&ebml_elem(&[0x61, 0xA7], &cover));
        let f = TempFile::new("c.mkv", &mkv_bytes(&payload, true));
        assert_eq!(extract_cover(f.path()).as_deref(), Some(&JPEG[..]));
    }
}
