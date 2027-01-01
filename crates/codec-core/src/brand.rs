//! 品牌图标「Prism Ring」：森林绿渐变圆角方块 + 白色圆环与播放三角。
//! 用有符号距离场（SDF）逐像素解析抗锯齿，任意尺寸都平滑清晰；同时输出 ICO / RT_ICON 数据。

/// 图标主色（与亮色主题一致）：森林绿 → 鼠尾草绿。
const INDIGO: (f32, f32, f32) = (0x52 as f32, 0x7A as f32, 0x43 as f32);
const AQUA: (f32, f32, f32) = (0x6F as f32, 0x96 as f32, 0x5C as f32);
const WHITE: (f32, f32, f32) = (255.0, 255.0, 255.0);
const GLYPH_TINT: (f32, f32, f32) = (226.0, 250.0, 250.0);
const SHADOW: (f32, f32, f32) = (16.0, 20.0, 14.0);

fn clamp01(v: f32) -> f32 {
    if v < 0.0 {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}

fn mix(a: (f32, f32, f32), b: (f32, f32, f32), t: f32) -> (f32, f32, f32) {
    (
        a.0 + (b.0 - a.0) * t,
        a.1 + (b.1 - a.1) * t,
        a.2 + (b.2 - a.2) * t,
    )
}

fn sd_round_rect(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let dx = (px - cx).abs() - (hx - r);
    let dy = (py - cy).abs() - (hy - r);
    let ax = dx.max(0.0);
    let ay = dy.max(0.0);
    (ax * ax + ay * ay).sqrt() + dx.max(dy).min(0.0) - r
}

fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (pax, pay) = (px - ax, py - ay);
    let (bax, bay) = (bx - ax, by - ay);
    let denom = bax * bax + bay * bay;
    let h = if denom > 0.0 {
        clamp01((pax * bax + pay * bay) / denom)
    } else {
        0.0
    };
    let (dx, dy) = (pax - bax * h, pay - bay * h);
    (dx * dx + dy * dy).sqrt()
}

fn inside_triangle(px: f32, py: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let sign = |p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)| {
        (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1)
    };
    let d1 = sign((px, py), a, b);
    let d2 = sign((px, py), b, c);
    let d3 = sign((px, py), c, a);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

fn sd_triangle(px: f32, py: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    let d = sd_segment(px, py, a.0, a.1, b.0, b.1)
        .min(sd_segment(px, py, b.0, b.1, c.0, c.1))
        .min(sd_segment(px, py, c.0, c.1, a.0, a.1));
    if inside_triangle(px, py, a, b, c) {
        -d
    } else {
        d
    }
}

/// 渲染图标像素：BGRA（直通 alpha，未预乘），行主序自顶向下，长度 size*size*4。
pub fn render_icon(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut out = vec![0u8; (size as usize) * (size as usize) * 4];
    if size == 0 {
        return out;
    }
    // 图形几何（单位坐标，0..1）
    let tri = ((0.428, 0.368), (0.428, 0.632), (0.645, 0.50));
    for y in 0..size {
        for x in 0..size {
            let ux = (x as f32 + 0.5) / s;
            let uy = (y as f32 + 0.5) / s;
            // 圆角方块（外轮廓）
            let d_tile = sd_round_rect(ux, uy, 0.5, 0.5, 0.5 - 0.03, 0.5 - 0.03, 0.235) * s;
            let a_tile = clamp01(0.5 - d_tile);
            if a_tile <= 0.0 {
                continue;
            }
            // 对角渐变 + 顶部柔光 + 底部压暗
            let t = clamp01((ux * 0.62 + uy * 0.72 - 0.10) / 0.90);
            let mut col = mix(INDIGO, AQUA, t);
            col = mix(col, WHITE, clamp01(1.0 - uy * 2.6) * 0.15);
            col = mix(col, SHADOW, clamp01((uy - 0.58) / 0.42) * 0.10);

            // 圆环（略粗，小尺寸仍清晰）+ 圆角播放三角
            let len = ((ux - 0.5).powi(2) + (uy - 0.5).powi(2)).sqrt();
            let d_ring = ((len - 0.305).abs() - 0.047) * s;
            let d_tri = (sd_triangle(ux, uy, tri.0, tri.1, tri.2) - 0.016) * s;
            let a_glyph = clamp01(0.5 - d_ring.min(d_tri));
            if a_glyph > 0.0 {
                let gcol = mix(WHITE, GLYPH_TINT, clamp01((ux - 0.35) / 0.4));
                col = mix(col, gcol, a_glyph);
            }
            let idx = ((y * size + x) * 4) as usize;
            out[idx] = col.2.round().clamp(0.0, 255.0) as u8;
            out[idx + 1] = col.1.round().clamp(0.0, 255.0) as u8;
            out[idx + 2] = col.0.round().clamp(0.0, 255.0) as u8;
            out[idx + 3] = (a_tile * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// 生成单个尺寸的 RT_ICON 资源体（BITMAPINFOHEADER + 自下而上像素 + AND 掩码）。
pub fn icon_dib(size: u32) -> Vec<u8> {
    let pixels = render_icon(size);
    let mask_row = ((size + 31) / 32) * 4;
    let mask_size = mask_row * size;
    let dib_size = 40 + size * size * 4 + mask_size;
    let mut out = Vec::with_capacity(dib_size as usize);
    out.extend_from_slice(&40u32.to_le_bytes()); // biSize
    out.extend_from_slice(&(size as i32).to_le_bytes()); // biWidth
    out.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // biHeight（图标为 XOR+AND 双高度）
    out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    out.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(size * size * 4 + mask_size).to_le_bytes()); // biSizeImage
    out.extend_from_slice(&[0u8; 16]);
    // 像素自下而上
    for y in (0..size).rev() {
        let start = (y * size * 4) as usize;
        out.extend_from_slice(&pixels[start..start + (size * 4) as usize]);
    }
    // AND 掩码（alpha == 0 置 1）
    let mut mask = vec![0u8; mask_size as usize];
    for y in 0..size {
        for x in 0..size {
            let idx = ((y * size + x) * 4 + 3) as usize;
            if pixels[idx] == 0 {
                let row = (size - 1 - y) as usize;
                let byte = row * mask_row as usize + (x / 8) as usize;
                mask[byte] |= 0x80 >> (x % 8);
            }
        }
    }
    out.extend_from_slice(&mask);
    out
}

/// 生成多尺寸 ICO 文件字节（供 exe 资源嵌入使用）。
pub fn ico_file(sizes: &[u32]) -> Vec<u8> {
    let mut images: Vec<(u32, Vec<u8>)> = sizes.iter().map(|&s| (s, icon_dib(s))).collect();
    images.sort_by_key(|(s, _)| *s);
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, dib) in &images {
        out.push(if *size >= 256 { 0 } else { *size as u8 });
        out.push(if *size >= 256 { 0 } else { *size as u8 });
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += dib.len() as u32;
    }
    for (_, dib) in &images {
        out.extend_from_slice(dib);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_has_content_and_transparent_corners() {
        let px = render_icon(32);
        assert_eq!(px.len(), 32 * 32 * 4);
        // 四角透明（圆角外）
        for (x, y) in [(0usize, 0usize), (31, 0), (0, 31), (31, 31)] {
            assert_eq!(px[(y * 32 + x) * 4 + 3], 0, "角落应透明");
        }
        // 中心与环上有像素（不透明或半透明）
        let opaque = px.chunks_exact(4).filter(|p| p[3] > 200).count();
        assert!(opaque > 32 * 32 / 3, "图标主体应不透明，实际 {}", opaque);
        // 中心（播放三角内）应为接近白色
        let c = px[(16 * 32 + 16) * 4..][..3].to_vec();
        assert!(
            c[0] > 200 && c[1] > 200 && c[2] > 200,
            "中心应为白色三角: {:?}",
            c
        );
    }

    #[test]
    fn ico_layout_is_consistent() {
        let ico = ico_file(&[16, 32, 48]);
        assert_eq!(&ico[..4], &[0, 0, 1, 0]);
        assert_eq!(u16::from_le_bytes([ico[4], 0]), 3);
        let first_off =
            u32::from_le_bytes([ico[6 + 12], ico[6 + 13], ico[6 + 14], ico[6 + 15]]) as usize;
        // 第一张图从偏移处开始，且是 40 字节的 BITMAPINFOHEADER
        assert_eq!(
            u32::from_le_bytes([
                ico[first_off],
                ico[first_off + 1],
                ico[first_off + 2],
                ico[first_off + 3]
            ]),
            40
        );
        // 每张图偏移递增、长度合法
        let mut total = 0u32;
        for i in 0..3 {
            let e = 6 + i * 16;
            let len = u32::from_le_bytes([ico[e + 8], ico[e + 9], ico[e + 10], ico[e + 11]]);
            let off = u32::from_le_bytes([ico[e + 12], ico[e + 13], ico[e + 14], ico[e + 15]]);
            assert!(off >= 6 + 16 * 3);
            assert!(off + len <= ico.len() as u32);
            total += len;
        }
        assert_eq!(6 + 16 * 3 + total as usize, ico.len());
    }
}
