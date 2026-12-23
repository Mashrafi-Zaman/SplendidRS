use std::sync::OnceLock;

use eframe::egui::ColorImage;

use crate::color::{
    invert_matrix_3x3, invert_ramp_channel, is_identity_matrix, preview_transform, ColorMatrix,
    GammaRamp,
};

/// The reference test image, rendered once per size and transformed per mode.
pub struct PreviewSource {
    pub width: usize,
    pub height: usize,
    pixels: Vec<[u8; 3]>,
}

impl PreviewSource {
    pub fn size(&self) -> [usize; 2] {
        [self.width, self.height]
    }
}

/// 24-patch ColorChecker in sRGB (X-Rite, post-2009 formulation).
const COLOR_CHECKER: [[u8; 3]; 24] = [
    [115, 82, 68], [194, 150, 130], [98, 122, 157], [87, 108, 67], [133, 128, 177], [103, 189, 170],
    [214, 126, 44], [80, 91, 166], [193, 90, 99], [94, 60, 108], [157, 188, 64], [224, 163, 46],
    [56, 61, 150], [70, 148, 73], [175, 54, 60], [231, 199, 31], [187, 86, 149], [8, 133, 161],
    [243, 243, 242], [200, 200, 200], [160, 160, 160], [122, 122, 121], [85, 85, 85], [52, 52, 52],
];
/// Shadow and highlight steps: tell crushed blacks and washed-out whites apart.
const NEAR_BLACK: [u8; 6] = [0, 4, 8, 12, 16, 20];
const NEAR_WHITE: [u8; 6] = [235, 239, 243, 247, 251, 255];
const PANEL_BG: [f32; 3] = [0.105, 0.11, 0.125];

/// Renders the test image at `width` x `height` device pixels: a landscape photo,
/// a ColorChecker with shadow/highlight steps, and grey ramps along the bottom.
pub fn render_preview_source(width: usize, height: usize) -> PreviewSource {
    let width = width.max(64);
    let height = height.max(32);
    let mut pixels = vec![[0u8; 3]; width * height];

    let ramp_h = ((height as f32) * 0.16).round().max(14.0) as usize;
    let top_h = height - ramp_h;
    let scene_w = ((width as f32) * 0.64).round() as usize;
    let scene = scaled_photo(scene_w, top_h);
    let chart_x0 = scene_w;
    let chart_w = width - scene_w;

    // Chart grid: 6 columns x 6 rows (4 ColorChecker rows + shadow row + highlight row).
    let pad = (top_h as f32 * 0.06).max(4.0);
    let cols = 6.0;
    let rows = 6.0;
    let gap = (top_h as f32 * 0.018).max(2.0);
    let cell_w = ((chart_w as f32 - pad * 2.0 - gap * (cols - 1.0)) / cols).max(1.0);
    let cell_h = ((top_h as f32 - pad * 2.0 - gap * (rows - 1.0) - gap * 1.5) / rows).max(1.0);

    for y in 0..height {
        for x in 0..width {
            let rgb: [f32; 3] = if y >= top_h {
                ramp_color(x, y - top_h, width, ramp_h)
            } else if x < scene_w {
                scene[y * scene_w + x]
            } else {
                // ColorChecker panel
                let lx = x as f32 + 0.5 - chart_x0 as f32 - pad;
                let mut ly = y as f32 + 0.5 - pad;
                let mut color = PANEL_BG;
                if lx >= 0.0 && ly >= 0.0 {
                    let c = (lx / (cell_w + gap)).floor();
                    // extra gap between the ColorChecker and the step rows
                    let split = 4.0 * (cell_h + gap);
                    if ly >= split && ly < split + gap * 1.5 {
                        ly = -1.0;
                    } else if ly >= split {
                        ly -= gap * 1.5;
                    }
                    let r = (ly / (cell_h + gap)).floor();
                    let in_x = lx - c * (cell_w + gap);
                    let in_y = ly - r * (cell_h + gap);
                    if c < cols && r < rows && r >= 0.0 && in_x < cell_w && in_y < cell_h && in_y >= 0.0 {
                        let (ci, ri) = (c as usize, r as usize);
                        let v = match ri {
                            0..=3 => COLOR_CHECKER[ri * 6 + ci],
                            4 => [NEAR_BLACK[ci]; 3],
                            _ => [NEAR_WHITE[ci]; 3],
                        };
                        color = [v[0] as f32 / 255.0, v[1] as f32 / 255.0, v[2] as f32 / 255.0];
                    }
                }
                color
            };
            pixels[y * width + x] = [to_u8(rgb[0], x, y), to_u8(rgb[1], x, y), to_u8(rgb[2], x, y)];
        }
    }
    PreviewSource { width, height, pixels }
}

/// The source image unchanged.
pub fn source_image(src: &PreviewSource) -> ColorImage {
    let mut rgba = Vec::with_capacity(src.pixels.len() * 4);
    for p in &src.pixels {
        rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
    }
    ColorImage::from_rgba_unmultiplied(src.size(), &rgba)
}

/// The source as it looks through `ramp`/`matrix` (forward), or with them undone (inverse).
pub fn transformed_image(
    src: &PreviewSource,
    ramp: &GammaRamp,
    matrix: &ColorMatrix,
    inverse: bool,
) -> ColorImage {
    let identity = is_identity_matrix(matrix);
    let mut rgba = Vec::with_capacity(src.pixels.len() * 4);
    if inverse {
        // Per-channel inverse curve for every 8-bit input level.
        let mut inv = [[0f32; 256]; 3];
        for (ch, table) in inv.iter_mut().enumerate() {
            for (v, out) in table.iter_mut().enumerate() {
                *out = invert_ramp_channel(&ramp[ch], v as f32 / 255.0);
            }
        }
        let inv_m = if identity { None } else { invert_matrix_3x3(matrix) };
        for p in &src.pixels {
            let l = [inv[0][p[0] as usize], inv[1][p[1] as usize], inv[2][p[2] as usize]];
            let out = match inv_m {
                Some(m) => {
                    let (r, g, b) = (l[0] - matrix[20], l[1] - matrix[21], l[2] - matrix[22]);
                    [
                        r * m[0] + g * m[3] + b * m[6],
                        r * m[1] + g * m[4] + b * m[7],
                        r * m[2] + g * m[5] + b * m[8],
                    ]
                }
                None => l,
            };
            rgba.extend_from_slice(&[unit(out[0]), unit(out[1]), unit(out[2]), 255]);
        }
    } else if identity {
        for p in &src.pixels {
            rgba.extend_from_slice(&[
                (ramp[0][p[0] as usize] >> 8) as u8,
                (ramp[1][p[1] as usize] >> 8) as u8,
                (ramp[2][p[2] as usize] >> 8) as u8,
                255,
            ]);
        }
    } else {
        for p in &src.pixels {
            let rgb = [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0];
            let o = preview_transform(rgb, ramp, matrix);
            rgba.extend_from_slice(&[unit(o[0]), unit(o[1]), unit(o[2]), 255]);
        }
    }
    ColorImage::from_rgba_unmultiplied(src.size(), &rgba)
}

fn unit(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Quantise with a tiny ordered dither so smooth gradients don't band.
fn to_u8(v: f32, x: usize, y: usize) -> u8 {
    const BAYER: [[f32; 4]; 4] = [
        [0.0, 8.0, 2.0, 10.0],
        [12.0, 4.0, 14.0, 6.0],
        [3.0, 11.0, 1.0, 9.0],
        [15.0, 7.0, 13.0, 5.0],
    ];
    let d = (BAYER[y % 4][x % 4] + 0.5) / 16.0 - 0.5;
    (v.clamp(0.0, 1.0) * 255.0 + d).round().clamp(0.0, 255.0) as u8
}

/// Bottom strip: smooth grey ramp above a 17-step grey wedge.
fn ramp_color(x: usize, y: usize, width: usize, h: usize) -> [f32; 3] {
    let t = x as f32 / (width - 1).max(1) as f32;
    let g = if y < h / 2 {
        t
    } else {
        let steps = 17.0;
        (t * steps).floor().min(steps - 1.0) / (steps - 1.0)
    };
    [g, g, g]
}

/// Landscape photo by Peter Thomas (Unsplash licence): sky, snow, water and grass are
/// colours everyone knows, so a wrong tint or contrast is easy to see.
const PHOTO: &[u8] = include_bytes!("../assets/preview.jpg");
/// Where a wide crop sits vertically, 0 = top. Keeps the mountains and the lake.
const PHOTO_FOCUS: f32 = 0.38;

fn photo() -> &'static image::RgbImage {
    static CELL: OnceLock<image::RgbImage> = OnceLock::new();
    CELL.get_or_init(|| {
        image::load_from_memory_with_format(PHOTO, image::ImageFormat::Jpeg)
            .map(|i| i.into_rgb8())
            .unwrap_or_else(|_| image::RgbImage::from_pixel(1, 1, image::Rgb([128; 3])))
    })
}

/// For each of `out` pixels: the first source pixel and the weights of it and the next ones.
/// Covers `len` source pixels from `from`; averages when shrinking, blends when enlarging.
fn weights(out: usize, from: f32, len: f32, src: usize) -> Vec<(usize, Vec<f32>)> {
    let scale = len / out as f32;
    let reach = scale.max(1.0);
    (0..out)
        .map(|i| {
            let c = from + (i as f32 + 0.5) * scale;
            let first = ((c - reach).floor().max(0.0) as usize).min(src - 1);
            let last = ((c + reach).ceil() as usize).clamp(first + 1, src);
            let mut w: Vec<f32> =
                (first..last).map(|x| (1.0 - (x as f32 + 0.5 - c).abs() / reach).max(0.0)).collect();
            let sum: f32 = w.iter().sum();
            if sum > 0.0 {
                w.iter_mut().for_each(|v| *v /= sum);
            } else {
                w[0] = 1.0;
            }
            (first, w)
        })
        .collect()
}

/// The photo cropped to fill `w` x `h`, values 0 to 1.
fn scaled_photo(w: usize, h: usize) -> Vec<[f32; 3]> {
    let img = photo();
    let (iw, ih) = (img.width() as usize, img.height() as usize);
    let scale = (iw as f32 / w as f32).min(ih as f32 / h as f32);
    let (cw, ch) = (w as f32 * scale, h as f32 * scale);
    let cols = weights(w, (iw as f32 - cw) * 0.5, cw, iw);
    let rows = weights(h, (ih as f32 - ch) * PHOTO_FOCUS, ch, ih);
    let data = img.as_raw();

    // Across first, then down.
    let mut wide = vec![[0f32; 3]; w * ih];
    for y in 0..ih {
        for (x, (first, ws)) in cols.iter().enumerate() {
            let out = &mut wide[y * w + x];
            for (k, wt) in ws.iter().enumerate() {
                let i = (y * iw + first + k) * 3;
                for ch in 0..3 {
                    out[ch] += data[i + ch] as f32 * wt / 255.0;
                }
            }
        }
    }
    let mut res = vec![[0f32; 3]; w * h];
    for (y, (first, ws)) in rows.iter().enumerate() {
        for (k, wt) in ws.iter().enumerate() {
            let line = &wide[(first + k) * w..(first + k + 1) * w];
            for (out, v) in res[y * w..(y + 1) * w].iter_mut().zip(line) {
                for ch in 0..3 {
                    out[ch] += v[ch] * wt;
                }
            }
        }
    }
    res
}

/// Generates a crisp 32x32 RGBA Splendid color-wheel icon for the window & system tray
pub fn build_app_icon_rgba(size: u32) -> Vec<u8> {
    let mut data = vec![0u8; (size * size * 4) as usize];
    let half = (size as f32 - 1.0) * 0.5;
    let outer = half * 0.94;
    let inner = half * 0.34;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - half;
            let dy = y as f32 - half;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = ((y * size + x) * 4) as usize;

            if dist <= outer {
                let edge_aa = ((outer - dist) * 1.4).clamp(0.0, 1.0);
                if dist < inner {
                    // Clean white/cyan core eye
                    let core_aa = ((inner - dist) * 1.5).clamp(0.0, 1.0);
                    let r = lerp(22.0, 238.0, core_aa);
                    let g = lerp(28.0, 244.0, core_aa);
                    let b = lerp(42.0, 255.0, core_aa);
                    data[idx] = r as u8;
                    data[idx + 1] = g as u8;
                    data[idx + 2] = b as u8;
                    data[idx + 3] = 255;
                } else {
                    let angle = dy.atan2(dx); // -pi..pi
                    let hue = (angle + std::f32::consts::PI) / std::f32::consts::TAU;
                    let (r, g, b) = hsv_to_rgb(hue, 0.88, 0.98);
                    data[idx] = (r * 255.0) as u8;
                    data[idx + 1] = (g * 255.0) as u8;
                    data[idx + 2] = (b * 255.0) as u8;
                    data[idx + 3] = (edge_aa * 255.0) as u8;
                }
            }
        }
    }
    data
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let h6 = h * 6.0;
    let i = h6.floor() as i32;
    let f = h6 - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match i.rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_fills_every_size() {
        assert!(photo().width() > 1000, "the embedded photo must decode");
        for (w, h) in [(64, 32), (530, 232), (1400, 300), (300, 900), (2200, 1000)] {
            let p = scaled_photo(w, h);
            assert_eq!(p.len(), w * h);
            assert!(p.iter().flatten().all(|v| (-0.001..=1.001).contains(v)));
            // Blue sky on top, green grass at the bottom.
            let mean = |r: &[[f32; 3]]| {
                let n = r.len() as f32;
                [0, 1, 2].map(|c| r.iter().map(|p| p[c]).sum::<f32>() / n)
            };
            let (top, low) = (mean(&p[..w * h / 8]), mean(&p[w * h * 7 / 8..]));
            assert!(top[2] > top[0] && low[1] > low[2], "{w}x{h}");
        }
    }
}
