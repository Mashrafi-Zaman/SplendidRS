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

/// Renders the test image at `width` x `height` device pixels: a landscape photo-style
/// scene, a ColorChecker with shadow/highlight steps, and grey ramps along the bottom.
pub fn render_preview_source(width: usize, height: usize) -> PreviewSource {
    let width = width.max(64);
    let height = height.max(32);
    let mut pixels = vec![[0u8; 3]; width * height];

    let ramp_h = ((height as f32) * 0.16).round().max(14.0) as usize;
    let top_h = height - ramp_h;
    let scene_w = ((width as f32) * 0.64).round() as usize;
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
                scene_color(x as f32 + 0.5, y as f32 + 0.5, scene_w as f32, top_h as f32)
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

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn hash(x: f32, y: f32) -> f32 {
    let mut n = (x as i32).wrapping_mul(374_761_393) ^ (y as i32).wrapping_mul(668_265_263);
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    ((n ^ (n >> 16)) & 0xffff) as f32 / 65_535.0
}

fn value_noise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = hash(ix, iy);
    let b = hash(ix + 1.0, iy);
    let c = hash(ix, iy + 1.0);
    let d = hash(ix + 1.0, iy + 1.0);
    a + (b - a) * ux + (c - a) * uy + (a - b - c + d) * ux * uy
}

fn fbm(x: f32, y: f32) -> f32 {
    let mut v = 0.0;
    let mut amp = 0.5;
    let (mut px, mut py) = (x, y);
    for _ in 0..4 {
        v += amp * value_noise(px, py);
        px *= 2.03;
        py *= 2.03;
        amp *= 0.5;
    }
    v
}

const HORIZON: f32 = 0.64;

fn sky(u: f32, v: f32, w: f32, h: f32) -> [f32; 3] {
    let t = (v / HORIZON).clamp(0.0, 1.0);
    let top = [0.08, 0.18, 0.42];
    let mid = [0.36, 0.56, 0.82];
    let low = [0.98, 0.76, 0.52];
    let mut c = if t < 0.45 { mix(top, mid, t / 0.45) } else { mix(mid, low, (t - 0.45) / 0.55) };

    // Sun: round in pixel space, soft glow plus anti-aliased disc.
    let (sx, sy) = (0.68 * w, 0.30 * h);
    let d = ((u * w - sx).powi(2) + (v * h - sy).powi(2)).sqrt() / h;
    let glow = (-d * 6.0).exp() * 0.55 + (-d * 22.0).exp() * 0.35;
    c = [c[0] + glow, c[1] + glow * 0.72, c[2] + glow * 0.40];
    let r = 0.045;
    let disc = 1.0 - smooth(r - 0.6 / h, r + 0.6 / h, d);
    c = mix(c, [1.0, 0.96, 0.86], disc);

    // Soft clouds, thinning toward the horizon.
    let n = fbm(u * 6.0 * (w / h) * 0.35, v * 9.0);
    let band = smooth(0.48, 0.70, n) * (1.0 - smooth(0.30, 0.55, t)) * 0.55;
    let lit = mix([0.95, 0.88, 0.86], [1.0, 0.86, 0.72], t);
    mix(c, lit, band)
}

/// Landscape scene, anti-aliased by giving every edge a one-pixel soft transition.
fn scene_color(px: f32, py: f32, w: f32, h: f32) -> [f32; 3] {
    let u = px / w;
    let v = py / h;
    let aa = 1.0 / h;

    if v >= HORIZON {
        // Water reflects the sky and hills, darker and rippled.
        let depth = (v - HORIZON) / (1.0 - HORIZON);
        let ripple = ((v * h * 0.9 + (u * 40.0).sin() * 2.0).sin()) * 0.004 * (1.0 + depth * 4.0);
        let mv = (2.0 * HORIZON - v + ripple).max(0.0);
        let mut c = land_or_sky(u, mv, w, h, aa);
        c = mix(c, [0.03, 0.10, 0.16], 0.35 + depth * 0.45);
        // Sun glitter on the water.
        let sx = 0.68;
        let streak = (-(u - sx).powi(2) * (900.0 / (0.3 + depth * 6.0))).exp();
        let sparkle = smooth(0.55, 0.9, value_noise(u * w * 0.12, v * h * 0.6));
        let glint = streak * sparkle * (1.0 - depth * 0.6) * 0.9;
        c = [c[0] + glint, c[1] + glint * 0.8, c[2] + glint * 0.5];

        // Grassy near bank with conifers, bottom left.
        let bank = HORIZON + 0.03 + (u / 0.5).powf(2.2) * 0.42 + (u * 23.0).sin() * 0.004;
        let on_bank = smooth(bank - aa, bank + aa, v);
        if on_bank > 0.0 {
            let g = ((v - bank) * 6.0).clamp(0.0, 1.0);
            let tex = fbm(u * 60.0, v * 90.0) * 0.12;
            let grass = mix([0.30, 0.56, 0.22], [0.10, 0.28, 0.12], g);
            let grass = [grass[0] - tex * 0.5, grass[1] - tex, grass[2] - tex * 0.4];
            c = mix(c, grass, on_bank);
        }
        return c;
    }
    land_or_sky(u, v, w, h, aa)
}

fn land_or_sky(u: f32, v: f32, w: f32, h: f32, aa: f32) -> [f32; 3] {
    let mut c = sky(u, v, w, h);

    // Far range: hazy, close to the sky colour.
    let far = 0.47 + (u * 5.1 + 0.3).sin() * 0.05 + (u * 13.7 + 1.1).sin() * 0.022
        + (u * 31.0).sin() * 0.008 + (fbm(u * 18.0, 0.5) - 0.5) * 0.02;
    let a1 = smooth(far - aa, far + aa, v);
    if a1 > 0.0 {
        let haze = ((v - far) / (HORIZON - far)).clamp(0.0, 1.0);
        let rock = mix([0.42, 0.44, 0.62], [0.58, 0.55, 0.68], haze);
        c = mix(c, rock, a1);
    }

    // Snow caps on the highest peaks.
    let snow = smooth(0.455, 0.44, far) * a1 * (1.0 - smooth(far, far + 0.03, v));
    c = mix(c, [0.92, 0.93, 0.98], snow * 0.8);

    // Near range: forested, darker.
    let near = 0.545 + (u * 3.7 + 2.0).sin() * 0.04 + (u * 11.3).sin() * 0.018
        + (u * 41.0).sin() * 0.006 + (fbm(u * 40.0, 2.0) - 0.5) * 0.03;
    let a2 = smooth(near - aa, near + aa, v);
    if a2 > 0.0 {
        let shade = ((v - near) * 9.0).clamp(0.0, 1.0);
        let tex = fbm(u * 70.0, v * 40.0) * 0.08;
        let forest = mix([0.16, 0.36, 0.28], [0.06, 0.19, 0.15], shade);
        c = mix(c, [forest[0] - tex, forest[1] - tex, forest[2] - tex * 0.6], a2);
    }

    // Shoreline strip just above the water.
    let shore = HORIZON - 0.012;
    let a3 = smooth(shore - aa, shore + aa, v);
    c = mix(c, [0.20, 0.26, 0.18], a3);

    // Conifers on the left shore.
    let aspect = w / h;
    for (i, cx) in [0.05f32, 0.09, 0.14, 0.20, 0.27].iter().enumerate() {
        let tree_h = 0.10 + (i as f32 * 1.7).sin().abs() * 0.05;
        let top = HORIZON - tree_h;
        if v > top - aa && v < HORIZON {
            let half = ((v - top) / tree_h).max(0.0) * 0.032;
            let dx = (u - cx).abs() * aspect;
            let a = (1.0 - smooth(half - aa, half + aa, dx)) * smooth(top - aa, top + aa, v);
            c = mix(c, [0.05, 0.16, 0.10], a);
        }
    }
    c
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
