use eframe::egui::ColorImage;

use crate::color::{inverse_transform, preview_transform, ColorMatrix, GammaRamp};

/// Generates a rich procedural Splendid calibration preview image (landscape sunset +
/// sky gradient + forest/water reflection + color checker & skin tone strip + gray ramp).
///
/// - When `inverse_mode` is `true` (correction is active on the display showing the window):
///   - Left of `split_x` (Before) = inverse-transformed source (cancels active hardware curve/matrix)
///   - Right of `split_x` (After) = raw source (hardware applies the active curve/matrix)
/// - When `inverse_mode` is `false` (bypassed / failed / window on another display):
///   - Left of `split_x` (Before) = raw source
///   - Right of `split_x` (After) = forward-simulated source
pub fn render_preview_image(
    width: usize,
    height: usize,
    ramp: &GammaRamp,
    matrix: &ColorMatrix,
    split_x: f32,
    simulate_after: bool,
    inverse_mode: bool,
) -> ColorImage {
    let mut pixels = vec![0u8; width * height * 4];
    let swatch_h = (height as f32 * 0.17) as usize;
    let scene_h = height - swatch_h;

    let swatches: [[f32; 3]; 10] = [
        [0.86, 0.22, 0.20], // Vivid Red
        [0.95, 0.56, 0.18], // Sunset Orange
        [0.94, 0.82, 0.20], // Warm Yellow
        [0.24, 0.68, 0.34], // Leaf Green
        [0.14, 0.66, 0.82], // Cyan Sky
        [0.20, 0.40, 0.86], // Cobalt Blue
        [0.58, 0.30, 0.78], // Violet
        [0.82, 0.61, 0.49], // Skin Light
        [0.58, 0.37, 0.26], // Skin Medium
        [0.96, 0.96, 0.98], // Pure White (blue-light indicator)
    ];

    for y in 0..height {
        for x in 0..width {
            let u = x as f32 / (width - 1).max(1) as f32;
            let rgb = if y < scene_h {
                let v = y as f32 / (scene_h - 1).max(1) as f32;
                scene_color(u, v)
            } else {
                let sy = (y - scene_h) as f32 / swatch_h.max(1) as f32;
                if sy < 0.68 {
                    let idx = ((u * swatches.len() as f32).floor() as usize)
                        .min(swatches.len() - 1);
                    swatches[idx]
                } else {
                    // Clean grayscale ramp at the bottom to spot banding / gamma tint
                    let g = u;
                    [g, g, g]
                }
            };

            let out = if !simulate_after {
                rgb
            } else if inverse_mode {
                if u < split_x {
                    inverse_transform(rgb, ramp, matrix)
                } else {
                    rgb
                }
            } else if u >= split_x {
                preview_transform(rgb, ramp, matrix)
            } else {
                rgb
            };

            let mut r = (out[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            let mut g = (out[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            let mut b = (out[2].clamp(0.0, 1.0) * 255.0).round() as u8;

            // Subtle crisp split divider line when Before/After simulation is enabled
            if simulate_after && split_x > 0.02 && split_x < 0.98 {
                let px_split = (split_x * width as f32) as i32;
                if (x as i32 - px_split).abs() <= 0 {
                    r = 255;
                    g = 255;
                    b = 255;
                }
            }

            let idx = (y * width + x) * 4;
            pixels[idx] = r;
            pixels[idx + 1] = g;
            pixels[idx + 2] = b;
            pixels[idx + 3] = 255;
        }
    }

    ColorImage::from_rgba_unmultiplied([width, height], &pixels)
}

fn scene_color(u: f32, v: f32) -> [f32; 3] {
    let horizon = 0.62;
    let sun_x = 0.68;
    let sun_y = 0.44;
    let dx = (u - sun_x) * 1.9;
    let dy = v - sun_y;
    let sun_dist = (dx * dx + dy * dy).sqrt();

    if v < horizon {
        // Sky gradient: deep cerulean top -> soft violet -> warm peach horizon
        let t = (v / horizon).clamp(0.0, 1.0);
        let top = [0.09, 0.25, 0.58];
        let mid = [0.30, 0.54, 0.80];
        let hor = [0.95, 0.62, 0.42];
        let mut sky = if t < 0.58 {
            lerp3(top, mid, t / 0.58)
        } else {
            lerp3(mid, hor, (t - 0.58) / 0.42)
        };

        // Soft glowing sun + atmospheric bloom
        let glow = (-sun_dist * 4.2).exp() * 0.65;
        let disc = ((0.095 - sun_dist) * 35.0).clamp(0.0, 1.0);
        sky[0] += glow * 1.0 + disc * 0.9;
        sky[1] += glow * 0.68 + disc * 0.82;
        sky[2] += glow * 0.32 + disc * 0.55;

        // Soft layered clouds
        let cloud_wave = (u * 13.0 + (v * 6.0).sin() * 0.7).sin() * 0.5 + 0.5;
        let cloud_band = (-(v - 0.34).powi(2) * 80.0).exp() * cloud_wave;
        let cloud_col = [0.96, 0.82, 0.76];
        sky = lerp3(sky, cloud_col, cloud_band * 0.28);

        // Far mountain ridge
        let m1 = 0.54
            + (u * 6.2).sin() * 0.055
            + (u * 15.0 + 1.2).cos() * 0.025
            + (u * 29.0).sin() * 0.008;
        if v > m1 {
            let depth = ((v - m1) * 5.0).clamp(0.0, 1.0);
            return lerp3([0.24, 0.27, 0.44], [0.14, 0.16, 0.28], depth);
        }

        // Mid pine ridge
        let m2 = 0.59
            + (u * 4.5 + 2.1).cos() * 0.045
            + (u * 21.0).sin() * 0.015;
        if v > m2 {
            let shade = ((v - m2) * 8.0).clamp(0.0, 1.0);
            return lerp3([0.14, 0.33, 0.27], [0.07, 0.19, 0.16], shade);
        }

        sky
    } else {
        // Lake reflection + foreground lush hills
        let wt = ((v - horizon) / (1.0 - horizon)).clamp(0.0, 1.0);
        let ripple = ((v * 140.0 + (u * 28.0).sin() * 1.5).sin() * 0.5 + 0.5) * 0.05;
        let mut water = lerp3([0.26, 0.46, 0.62], [0.06, 0.15, 0.26], wt);

        // Warm sunset reflection shimmer on water
        let refl_x = (-(u - sun_x).powi(2) * (18.0 + (1.0 - wt) * 35.0)).exp();
        let refl_streak = (v * 180.0).sin().abs().powf(0.4);
        let refl = refl_x * refl_streak * (1.0 - wt * 0.45);
        water[0] += refl * 0.85 + ripple;
        water[1] += refl * 0.52 + ripple * 0.8;
        water[2] += refl * 0.20 + ripple;

        // Foreground green bank on left
        let bank = 0.88 - (1.0 - u).powf(2.1) * 0.22 + (u * 19.0).sin() * 0.01;
        if u < 0.52 && v > bank {
            let g = ((v - bank) * 12.0).clamp(0.0, 1.0);
            return lerp3([0.20, 0.52, 0.24], [0.09, 0.26, 0.14], g);
        }

        water
    }
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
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
