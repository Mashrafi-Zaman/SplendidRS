use serde::{Deserialize, Serialize};

use crate::edid::PanelInfo;

pub type GammaRamp = [[u16; 256]; 3];
pub type ColorMatrix = [f32; 25];

pub const IDENTITY_MATRIX: ColorMatrix = [
    1.0, 0.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 0.0, 1.0,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplendidMode {
    Normal,
    EyeCare,
    Vivid,
    Manual,
    Scenery,
    Racing,
    Cinema,
    RtsRpg,
    Fps,
    Srgb,
}

impl SplendidMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::EyeCare => "Eye Care",
            Self::Vivid => "Vivid",
            Self::Manual => "Manual",
            Self::Scenery => "Scenery",
            Self::Racing => "Racing",
            Self::Cinema => "Cinema",
            Self::RtsRpg => "RTS / RPG",
            Self::Fps => "FPS",
            Self::Srgb => "sRGB",
        }
    }

    pub fn is_core(self) -> bool {
        matches!(self, Self::Normal | Self::EyeCare | Self::Vivid | Self::Manual)
    }

    pub fn is_gamevisual(self) -> bool {
        !self.is_core()
    }

    #[allow(dead_code)]
    pub fn core_modes() -> [Self; 4] {
        [Self::Normal, Self::EyeCare, Self::Vivid, Self::Manual]
    }

    pub fn gamevisual_modes() -> [Self; 5] {
        [
            Self::Scenery,
            Self::Racing,
            Self::Cinema,
            Self::RtsRpg,
            Self::Fps,
        ]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColorParams {
    /// White point target temperature in Kelvin (3800..=9500)
    pub cct_kelvin: f32,
    /// Display gamma adjustment multiplier relative to 1.0 (0.65..=1.50; >1.0 = darker midtones / richer)
    pub gamma: f32,
    /// S-curve contrast strength (-0.30..=0.45)
    pub contrast: f32,
    /// Brightness lift (-0.15..=0.15)
    pub brightness: f32,
    /// Per-channel relative gain multipliers
    pub rgb_gain: [f32; 3],
    /// Saturation multiplier (0.50..=1.60; 1.0 = neutral) for Magnification API matrix
    pub saturation: f32,
    /// Optional subtle black-point crush for low-contrast AHVA panels (0.0..=0.05)
    pub black_anchor: f32,
}

impl Default for ColorParams {
    fn default() -> Self {
        Self {
            cct_kelvin: 6500.0,
            gamma: 1.0,
            contrast: 0.0,
            brightness: 0.0,
            rgb_gain: [1.0, 1.0, 1.0],
            saturation: 1.0,
            black_anchor: 0.0,
        }
    }
}

/// Effective computed target parameters for the selected mode.
/// When a real measured `vcgt` baseline (e.g. X-Rite i1Pro 2 `B156HAN02_1.icm`) is enabled,
/// Normal mode leaves these neutral (1:1) and `compose_ramp` applies the real measured LUT directly.
pub fn effective_params(
    mode: SplendidMode,
    eye_care_level: u8,
    vivid_intensity: f32,
    _normal_calibrated: bool,
    use_color_matrix: bool,
    _has_measured_vcgt: bool,
    manual: &ColorParams,
    _panel: &PanelInfo,
) -> ColorParams {
    let cal_gain = [1.0, 1.0, 1.0];

    let cal_gamma = 1.0;
    let cal_black = 0.0;

    match mode {
        SplendidMode::Normal => ColorParams {
            cct_kelvin: 6500.0,
            gamma: cal_gamma,
            // Never warp a real measured X-Rite vcgt with an extra synthetic S-curve
            contrast: 0.0,
            brightness: 0.0,
            rgb_gain: cal_gain,
            saturation: 1.0,
            black_anchor: cal_black,
        },
        SplendidMode::EyeCare => {
            // 5 levels matching ASUS Eye Care (~10% to ~43% blue reduction via smooth Planckian CCT curve).
            // Do NOT stack extra blue_cut/green_trim multipliers on top of cct_to_rgb_gains (avoids double-cut!).
            let lvl = eye_care_level.clamp(0, 4) as f32;
            let t = lvl / 4.0;
            let cct = eye_care_kelvin(lvl as u8) as f32;
            ColorParams {
                cct_kelvin: cct,
                gamma: cal_gamma + 0.01 + t * 0.02,
                contrast: 0.0,
                brightness: -0.01 * t,
                rgb_gain: cal_gain,
                saturation: 1.0 - t * 0.04,
                black_anchor: 0.0,
            }
        }
        SplendidMode::Vivid => {
            // Designed for B156HAN02.1 (~62% sRGB / 45% NTSC) to look noticeably richer without clipping whites
            let v = vivid_intensity.clamp(0.0, 1.0);
            let sat = if use_color_matrix {
                1.0 + v * 0.36 // up to 1.36x Rec.709 saturation via 5x5 matrix
            } else {
                1.0
            };
            ColorParams {
                cct_kelvin: 6500.0 + v * 300.0, // crisp slight cool shift (6800K max)
                gamma: cal_gamma + v * 0.05,
                contrast: 0.03 + v * (if use_color_matrix { 0.09 } else { 0.16 }),
                brightness: 0.0,
                rgb_gain: cal_gain,
                saturation: sat,
                black_anchor: cal_black + 0.012 * v,
            }
        }
        SplendidMode::Manual => manual.clone(),
        // GameVisual presets (ported from GL553VD ColorUGameDLL.dll mode suite)
        SplendidMode::Scenery => ColorParams {
            cct_kelvin: 6750.0,
            gamma: 1.05,
            contrast: 0.14,
            brightness: 0.0,
            rgb_gain: [cal_gain[0] * 0.99, cal_gain[1] * 1.00, cal_gain[2] * 0.98],
            saturation: if use_color_matrix { 1.32 } else { 1.0 },
            black_anchor: 0.015,
        },
        SplendidMode::Racing => ColorParams {
            cct_kelvin: 6600.0,
            gamma: 0.95,
            contrast: 0.09,
            brightness: 0.0,
            rgb_gain: cal_gain,
            saturation: if use_color_matrix { 1.18 } else { 1.0 },
            black_anchor: 0.005,
        },
        SplendidMode::Cinema => ColorParams {
            cct_kelvin: 6200.0,
            gamma: 1.08,
            contrast: 0.16,
            brightness: -0.01,
            rgb_gain: [cal_gain[0] * 1.00, cal_gain[1] * 0.98, cal_gain[2] * 0.95],
            saturation: if use_color_matrix { 1.22 } else { 1.0 },
            black_anchor: 0.020,
        },
        SplendidMode::RtsRpg => ColorParams {
            cct_kelvin: 6700.0,
            gamma: 0.98,
            contrast: 0.12,
            brightness: 0.0,
            rgb_gain: cal_gain,
            saturation: if use_color_matrix { 1.26 } else { 1.0 },
            black_anchor: 0.010,
        },
        SplendidMode::Fps => ColorParams {
            cct_kelvin: 6500.0,
            gamma: 0.80, // lifts dark shadows for spotting enemies
            contrast: 0.06,
            brightness: 0.045,
            rgb_gain: cal_gain,
            saturation: if use_color_matrix { 1.12 } else { 1.0 },
            black_anchor: 0.0,
        },
        SplendidMode::Srgb => ColorParams {
            cct_kelvin: 6500.0,
            gamma: 1.0,
            contrast: 0.0,
            brightness: 0.0,
            rgb_gain: cal_gain,
            saturation: 1.0,
            black_anchor: 0.0,
        },
    }
}

/// Actual blue-channel reduction (%) matching the Eye Care Kelvin white point.
pub fn eye_care_blue_reduction_pct(level: u8) -> u32 {
    let g = cct_to_rgb_gains(eye_care_kelvin(level) as f32);
    ((1.0 - g[2]).clamp(0.0, 1.0) * 100.0).round() as u32
}

pub fn eye_care_kelvin(level: u8) -> u32 {
    let t = level.clamp(0, 4) as f32 / 4.0;
    (5800.0 - t * 1850.0).round() as u32
}

/// Convert CCT (Kelvin) to normalized RGB gains where 6500K = (1.0, 1.0, 1.0)
pub fn cct_to_rgb_gains(kelvin: f32) -> [f32; 3] {
    let raw = kelvin_raw_rgb(kelvin.clamp(2500.0, 11000.0));
    let d65 = kelvin_raw_rgb(6500.0);
    let r = raw[0] / d65[0];
    let g = raw[1] / d65[1];
    let b = raw[2] / d65[2];
    let m = r.max(g).max(b).max(0.001);
    [
        (r / m).clamp(0.45, 1.0),
        (g / m).clamp(0.45, 1.0),
        (b / m).clamp(0.45, 1.0),
    ]
}

fn kelvin_raw_rgb(kelvin: f32) -> [f32; 3] {
    let temp = kelvin / 100.0;
    let r = if temp <= 66.0 {
        1.0
    } else {
        (329.698_73 * (temp - 60.0).powf(-0.133_204_76) / 255.0).clamp(0.0, 1.0)
    };
    let g = if temp <= 66.0 {
        (99.470_8 * temp.ln() - 161.119_57) / 255.0
    } else {
        288.122_17 * (temp - 60.0).powf(-0.075_514_84) / 255.0
    }
    .clamp(0.0, 1.0);
    let b = if temp >= 66.0 {
        1.0
    } else if temp <= 19.0 {
        0.0
    } else {
        (138.517_73 * (temp - 10.0).ln() - 305.044_8) / 255.0
    }
    .clamp(0.0, 1.0);
    [r, g, b]
}

pub fn build_gamma_ramp(params: &ColorParams) -> GammaRamp {
    let mut ramp = [[0u16; 256]; 3];
    let cct = cct_to_rgb_gains(params.cct_kelvin);
    let gamma = params.gamma.clamp(0.60, 1.60);
    let contrast = params.contrast.clamp(-0.35, 0.50);
    let brightness = params.brightness.clamp(-0.20, 0.20);
    let anchor = params.black_anchor.clamp(0.0, 0.06);

    for ch in 0..3 {
        let gain = (cct[ch] * params.rgb_gain[ch]).clamp(0.35, 1.15);
        for i in 0..256 {
            let x = i as f32 / 255.0;

            // Gentle black anchor for washed-out black floors (smooth toe curve)
            let anchored = if anchor > 0.0 {
                (x - anchor * (1.0 - x) * x * 4.0).clamp(0.0, 1.0)
            } else {
                x
            };

            // Gamma adjustment
            let g_val = anchored.powf(gamma);

            // Smooth sinusoidal S-curve contrast preserving 0.0 and 1.0 endpoints
            let s_val = if contrast.abs() > 0.0005 {
                let s = g_val - (std::f32::consts::TAU * g_val).sin() / std::f32::consts::TAU;
                g_val + contrast * (s - g_val)
            } else {
                g_val
            };

            // Lift (fades to 0 at white so highlights never clip) + channel white-point gain
            let y = (s_val * gain + brightness * (1.0 - s_val)).clamp(0.0, 1.0);

            // Ensure entry 0 stays 0 on neutral brightness so blacks never gray out accidentally
            let final_y = if i == 0 && brightness <= 0.001 {
                0.0
            } else {
                y
            };

            ramp[ch][i] = (final_y * 65535.0).round().clamp(0.0, 65535.0) as u16;
        }
    }
    ramp
}

pub fn identity_ramp() -> GammaRamp {
    let mut ramp = [[0u16; 256]; 3];
    for ch in 0..3 {
        for i in 0..256 {
            ramp[ch][i] = (i as u32 * 65535 / 255) as u16;
        }
    }
    ramp
}

/// Composes a mode ramp on top of a measured hardware calibration `vcgt` baseline:
/// `out[ch][i] = base[ch][mode[ch][i]]` (interpolated smoothly).
pub fn compose_ramp(base: Option<&GammaRamp>, mode_ramp: &GammaRamp) -> GammaRamp {
    let Some(base_ramp) = base else {
        return *mode_ramp;
    };
    let mut out = [[0u16; 256]; 3];
    for ch in 0..3 {
        for i in 0..256 {
            let f = (mode_ramp[ch][i] as f32 / 65535.0) * 255.0;
            let i0 = f.floor().clamp(0.0, 255.0) as usize;
            let i1 = (i0 + 1).min(255);
            let frac = f - i0 as f32;
            let v0 = base_ramp[ch][i0] as f32;
            let v1 = base_ramp[ch][i1] as f32;
            out[ch][i] = (v0 + (v1 - v0) * frac).round().clamp(0.0, 65535.0) as u16;
        }
    }
    out
}

pub fn average_ramps(ramps: &[GammaRamp]) -> Option<GammaRamp> {
    if ramps.is_empty() {
        return None;
    }
    let n = ramps.len() as f64;
    let mut out = [[0u16; 256]; 3];
    for ch in 0..3 {
        for i in 0..256 {
            let sum: f64 = ramps.iter().map(|r| r[ch][i] as f64).sum();
            out[ch][i] = (sum / n).round().clamp(0.0, 65535.0) as u16;
        }
    }
    Some(out)
}

pub fn lerp_ramp(a: &GammaRamp, b: &GammaRamp, t: f32) -> GammaRamp {
    let t = t.clamp(0.0, 1.0);
    let mut out = [[0u16; 256]; 3];
    for ch in 0..3 {
        for i in 0..256 {
            let va = a[ch][i] as f32;
            let vb = b[ch][i] as f32;
            out[ch][i] = (va + (vb - va) * t).round().clamp(0.0, 65535.0) as u16;
        }
    }
    out
}

/// Builds a 5x5 row-major Magnification API color matrix for true saturation boost.
/// Returns `IDENTITY_MATRIX` if saturation is effectively 1.0.
pub fn build_color_matrix(params: &ColorParams, allow_matrix: bool) -> ColorMatrix {
    if !allow_matrix {
        return IDENTITY_MATRIX;
    }
    let s = params.saturation.clamp(0.4, 1.7);
    if (s - 1.0).abs() < 0.005 {
        return IDENTITY_MATRIX;
    }
    // Rec.709 luminance weights laid out for Windows MAGCOLOREFFECT row-vector multiply (`out = in * M`).
    // Row 0 = Red input contribution to (R, G, B); Row 1 = Green input; Row 2 = Blue input.
    let lr = 0.2126_f32;
    let lg = 0.7152_f32;
    let lb = 0.0722_f32;
    let sr = (1.0 - s) * lr;
    let sg = (1.0 - s) * lg;
    let sb = (1.0 - s) * lb;

    [
        sr + s, sr,     sr,     0.0, 0.0, //
        sg,     sg + s, sg,     0.0, 0.0, //
        sb,     sb,     sb + s, 0.0, 0.0, //
        0.0,    0.0,    0.0,    1.0, 0.0, //
        0.0,    0.0,    0.0,    0.0, 1.0,
    ]
}

pub fn is_identity_matrix(m: &ColorMatrix) -> bool {
    for i in 0..25 {
        if (m[i] - IDENTITY_MATRIX[i]).abs() > 0.001 {
            return false;
        }
    }
    true
}

pub fn lerp_matrix(a: &ColorMatrix, b: &ColorMatrix, t: f32) -> ColorMatrix {
    let t = t.clamp(0.0, 1.0);
    let mut out = [0.0f32; 25];
    for i in 0..25 {
        out[i] = a[i] + (b[i] - a[i]) * t;
    }
    out
}

/// Pure matrix selector for the A/B preview:
/// - Inverse mode: active matrix when `mag_active`, else `IDENTITY_MATRIX`.
/// - Simulated mode: `IDENTITY_MATRIX` when `mag_active` (already applied globally);
///   `build_color_matrix(params, true)` when inactive, available, and `use_color_matrix` is on;
///   else `IDENTITY_MATRIX`.
pub fn choose_preview_matrix(
    inverse_mode: bool,
    mag_active: bool,
    mag_available: bool,
    use_color_matrix: bool,
    params: &ColorParams,
) -> ColorMatrix {
    if inverse_mode {
        if mag_active {
            build_color_matrix(params, true)
        } else {
            IDENTITY_MATRIX
        }
    } else if mag_active {
        IDENTITY_MATRIX
    } else if mag_available && use_color_matrix {
        build_color_matrix(params, true)
    } else {
        IDENTITY_MATRIX
    }
}

/// Apply a gamma ramp + saturation matrix to an RGB color [0..1] for the in-app Before/After preview
pub fn preview_transform(rgb: [f32; 3], ramp: &GammaRamp, matrix: &ColorMatrix) -> [f32; 3] {
    let r0 = rgb[0].clamp(0.0, 1.0);
    let g0 = rgb[1].clamp(0.0, 1.0);
    let b0 = rgb[2].clamp(0.0, 1.0);

    // Apply matrix first
    let rm = (r0 * matrix[0] + g0 * matrix[5] + b0 * matrix[10] + matrix[20]).clamp(0.0, 1.0);
    let gm = (r0 * matrix[1] + g0 * matrix[6] + b0 * matrix[11] + matrix[21]).clamp(0.0, 1.0);
    let bm = (r0 * matrix[2] + g0 * matrix[7] + b0 * matrix[12] + matrix[22]).clamp(0.0, 1.0);

    let sample = |ch: usize, v: f32| -> f32 {
        let idx = (v * 255.0).round().clamp(0.0, 255.0) as usize;
        ramp[ch][idx] as f32 / 65535.0
    };
    [sample(0, rm), sample(1, gm), sample(2, bm)]
}

/// Invert a single channel value through a monotonic 256-entry gamma ramp using
/// linear interpolation, safely handling flat runs (including at 0 and 255).
fn invert_ramp_channel(channel: &[u16; 256], y: f32) -> f32 {
    let target = y.clamp(0.0, 1.0) * 65535.0;
    let first = channel[0] as f32;
    let last = channel[255] as f32;
    if target <= first {
        return 0.0;
    }
    if target >= last {
        return 1.0;
    }

    // Find the first index with value >= target and the last index with value <= target.
    let mut lo = 0usize;
    while lo < 255 && (channel[lo] as f32) < target {
        lo += 1;
    }
    let mut hi = 255usize;
    while hi > 0 && (channel[hi] as f32) > target {
        hi -= 1;
    }

    if hi >= lo {
        // Exact hit or flat section where multiple indices share `target`.
        return ((lo + hi) as f32 * 0.5) / 255.0;
    }

    // Strictly bracketed: channel[hi] < target < channel[lo]
    let v_hi = channel[hi] as f32;
    let v_lo = channel[lo] as f32;
    let denom = v_lo - v_hi;
    if denom.abs() < 1e-6 {
        return ((hi + lo) as f32 * 0.5) / 255.0;
    }
    let t = (target - v_hi) / denom;
    (hi as f32 + t * (lo - hi) as f32).clamp(0.0, 255.0) / 255.0
}

/// Invert a row-vector `out = in * M` MAGCOLOREFFECT matrix (3x3 RGB submatrix).
fn invert_matrix_3x3(m: &ColorMatrix) -> Option<[f32; 9]> {
    let a = [
        m[0], m[1], m[2], //
        m[5], m[6], m[7], //
        m[10], m[11], m[12],
    ];
    let c00 = a[4] * a[8] - a[5] * a[7];
    let c01 = -(a[3] * a[8] - a[5] * a[6]);
    let c02 = a[3] * a[7] - a[4] * a[6];
    let det = a[0] * c00 + a[1] * c01 + a[2] * c02;
    if det.abs() < 1e-8 || !det.is_finite() {
        return None;
    }
    let id = 1.0 / det;
    // Adjugate = transpose of cofactor matrix
    Some([
        c00 * id,
        -(a[1] * a[8] - a[2] * a[7]) * id,
        (a[1] * a[5] - a[2] * a[4]) * id,
        c01 * id,
        (a[0] * a[8] - a[2] * a[6]) * id,
        -(a[0] * a[5] - a[2] * a[3]) * id,
        c02 * id,
        -(a[0] * a[7] - a[1] * a[6]) * id,
        (a[0] * a[4] - a[1] * a[3]) * id,
    ])
}

/// Inverse of `preview_transform` for accurate A/B preview when the display is already
/// applying `ramp` and (optionally) `matrix`: inverse ramp first, then inverse matrix, clamped 0..1.
/// Pass `&IDENTITY_MATRIX` when the Magnification matrix is not actually active.
pub fn inverse_transform(rgb: [f32; 3], ramp: &GammaRamp, matrix: &ColorMatrix) -> [f32; 3] {
    let r_lin = invert_ramp_channel(&ramp[0], rgb[0]);
    let g_lin = invert_ramp_channel(&ramp[1], rgb[1]);
    let b_lin = invert_ramp_channel(&ramp[2], rgb[2]);

    if is_identity_matrix(matrix) {
        return [r_lin, g_lin, b_lin];
    }

    let rv = r_lin - matrix[20];
    let gv = g_lin - matrix[21];
    let bv = b_lin - matrix[22];

    if let Some(inv) = invert_matrix_3x3(matrix) {
        let r_out = rv * inv[0] + gv * inv[3] + bv * inv[6];
        let g_out = rv * inv[1] + gv * inv[4] + bv * inv[7];
        let b_out = rv * inv[2] + gv * inv[5] + bv * inv[8];
        [
            r_out.clamp(0.0, 1.0),
            g_out.clamp(0.0, 1.0),
            b_out.clamp(0.0, 1.0),
        ]
    } else {
        [r_lin, g_lin, b_lin]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d65_gains_are_neutral() {
        let g = cct_to_rgb_gains(6500.0);
        assert!((g[0] - 1.0).abs() < 0.01);
        assert!((g[1] - 1.0).abs() < 0.01);
        assert!((g[2] - 1.0).abs() < 0.01);
    }

    #[test]
    fn cct_above_6600k_uses_correct_green_constant() {
        let g6700 = cct_to_rgb_gains(6700.0);
        assert!((g6700[0] - 0.978).abs() < 0.005, "6700K R={}", g6700[0]);
        assert!((g6700[1] - 0.960).abs() < 0.005, "6700K G={}", g6700[1]);
        assert!((g6700[2] - 1.000).abs() < 0.005, "6700K B={}", g6700[2]);

        let g9500 = cct_to_rgb_gains(9500.0);
        assert!((g9500[0] - 0.790).abs() < 0.005, "9500K R={}", g9500[0]);
        assert!((g9500[1] - 0.850).abs() < 0.005, "9500K G={}", g9500[1]);
        assert!((g9500[2] - 1.000).abs() < 0.005, "9500K B={}", g9500[2]);
    }

    #[test]
    fn eye_care_reduces_blue() {
        let p = effective_params(
            SplendidMode::EyeCare,
            4,
            0.6,
            true,
            true,
            true,
            &ColorParams::default(),
            &PanelInfo::b156han02_1_fallback(),
        );
        let r = build_gamma_ramp(&p);
        assert!(r[2][255] < r[0][255]);
    }

    #[test]
    fn embedded_measured_vcgt_parses_correctly() {
        let vcgt = crate::icc::parse_icc_vcgt(crate::icc::MEASURED_B156HAN02_1_ICM)
            .expect("embedded X-Rite i1Pro 2 B156HAN02_1.icm must contain valid vcgt");
        assert!(vcgt[0][255] > vcgt[1][255]);
        assert!(vcgt[1][255] > vcgt[2][255]);
        let r_max = vcgt[0][255] as f32 / 65535.0;
        let g_max = vcgt[1][255] as f32 / 65535.0;
        let b_max = vcgt[2][255] as f32 / 65535.0;
        assert!((r_max - 1.000).abs() < 0.01);
        assert!((g_max - 0.984).abs() < 0.01);
        assert!((b_max - 0.948).abs() < 0.01);
    }

    #[test]
    fn all_modes_produce_monotonic_ramps_with_vcgt() {
        let panel = PanelInfo::b156han02_1_fallback();
        let vcgt = crate::icc::parse_icc_vcgt(crate::icc::MEASURED_B156HAN02_1_ICM).unwrap();
        let all = [
            SplendidMode::Normal,
            SplendidMode::EyeCare,
            SplendidMode::Vivid,
            SplendidMode::Manual,
            SplendidMode::Scenery,
            SplendidMode::Racing,
            SplendidMode::Cinema,
            SplendidMode::RtsRpg,
            SplendidMode::Fps,
            SplendidMode::Srgb,
        ];
        for mode in all {
            for lvl in 0..=4 {
                let p = effective_params(
                    mode,
                    lvl,
                    0.85,
                    true,
                    true,
                    true,
                    &ColorParams {
                        cct_kelvin: 4200.0,
                        gamma: 1.35,
                        contrast: 0.35,
                        brightness: 0.05,
                        rgb_gain: [1.0, 0.95, 0.9],
                        saturation: 1.3,
                        black_anchor: 0.02,
                    },
                    &panel,
                );
                let ramp = compose_ramp(Some(&vcgt), &build_gamma_ramp(&p));
                for ch in 0..3 {
                    for i in 1..256 {
                        assert!(
                            ramp[ch][i] >= ramp[ch][i - 1],
                            "non-monotonic ramp in {mode:?} ch={ch} idx={i}: {} < {}",
                            ramp[ch][i],
                            ramp[ch][i - 1]
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn roundtrip_generated_icc_preserves_vcgt() {
        let panel = PanelInfo::b156han02_1_fallback();
        let vcgt = crate::icc::parse_icc_vcgt(crate::icc::MEASURED_B156HAN02_1_ICM).unwrap();
        let icc = crate::icc::build_icc_profile(&panel, "GL553VD", "Normal", &vcgt);
        let parsed = crate::icc::parse_icc_vcgt(&icc).expect("re-parse vcgt");
        for ch in 0..3 {
            for i in 0..256 {
                assert_eq!(vcgt[ch][i], parsed[ch][i]);
            }
        }
        let desc = crate::icc::parse_icc_description(&icc).unwrap();
        assert!(desc.contains("AF0676A8"));
    }

    #[test]
    fn parses_vcgt_formula_type_1() {
        let mut buf = vec![0u8; 256];
        buf[36..40].copy_from_slice(b"acsp");
        buf[128..132].copy_from_slice(&1u32.to_be_bytes());
        buf[132..136].copy_from_slice(b"vcgt");
        buf[136..140].copy_from_slice(&160u32.to_be_bytes());
        buf[140..144].copy_from_slice(&48u32.to_be_bytes());
        let tag = &mut buf[160..208];
        tag[0..4].copy_from_slice(b"vcgt");
        tag[8..12].copy_from_slice(&1u32.to_be_bytes()); // formula type 1
        // R: gamma=1.0, min=0.0, max=1.0
        tag[12..16].copy_from_slice(&65536u32.to_be_bytes());
        tag[16..20].copy_from_slice(&0u32.to_be_bytes());
        tag[20..24].copy_from_slice(&65536u32.to_be_bytes());
        // G: gamma=1.0, min=0.0, max=0.9
        tag[24..28].copy_from_slice(&65536u32.to_be_bytes());
        tag[28..32].copy_from_slice(&0u32.to_be_bytes());
        tag[32..36].copy_from_slice(&((0.9f32 * 65536.0) as u32).to_be_bytes());
        // B: gamma=1.0, min=0.0, max=0.8
        tag[36..40].copy_from_slice(&65536u32.to_be_bytes());
        tag[40..44].copy_from_slice(&0u32.to_be_bytes());
        tag[44..48].copy_from_slice(&((0.8f32 * 65536.0) as u32).to_be_bytes());
        let ramp = crate::icc::parse_icc_vcgt(&buf).expect("parse formula vcgt");
        assert!(((ramp[0][255] as f32 / 65535.0) - 1.0).abs() < 0.01);
        assert!(((ramp[1][255] as f32 / 65535.0) - 0.9).abs() < 0.01);
        assert!(((ramp[2][255] as f32 / 65535.0) - 0.8).abs() < 0.01);
    }

    #[test]
    fn estimate_cct_handles_degenerate_white_point() {
        let cct = crate::edid::estimate_cct(&crate::edid::Chromaticity { x: 0.31, y: 0.1858 });
        assert!(cct.is_finite());
        assert_eq!(cct, 6500.0);
    }

    #[test]
    fn inverse_transform_roundtrips_in_range_colours_and_handles_flat_ramp() {
        let vcgt = crate::icc::parse_icc_vcgt(crate::icc::MEASURED_B156HAN02_1_ICM).unwrap();
        let params = ColorParams {
            cct_kelvin: 5200.0,
            gamma: 1.05,
            contrast: 0.08,
            brightness: 0.0,
            rgb_gain: [1.0, 1.0, 1.0],
            saturation: 1.32,
            black_anchor: 0.0,
        };
        let ramp = compose_ramp(Some(&vcgt), &build_gamma_ramp(&params));
        let matrix = build_color_matrix(&params, true);

        // In-range colours that remain below clipped max on every channel after matrix + ramp
        let samples = [
            [0.25, 0.25, 0.25],
            [0.45, 0.45, 0.45],
            [0.50, 0.35, 0.28],
            [0.32, 0.48, 0.36],
            [0.30, 0.38, 0.55],
        ];
        for src in samples {
            let inv = inverse_transform(src, &ramp, &matrix);
            let roundtrip = preview_transform(inv, &ramp, &matrix);
            for ch in 0..3 {
                assert!(
                    (roundtrip[ch] - src[ch]).abs() < 0.02,
                    "src={src:?} inv={inv:?} rt={roundtrip:?}"
                );
            }
        }

        // Flat section safety (must never divide by zero or return NaN)
        let mut flat = [32768u16; 256];
        for i in 0..64 {
            flat[i] = (i as u16) * 512;
        }
        for i in 192..256 {
            flat[i] = 32768 + ((i - 192) as u16) * 512;
        }
        let mid = invert_ramp_channel(&flat, 32768.0 / 65535.0);
        assert!(mid.is_finite() && mid > 0.2 && mid < 0.8, "flat mid={mid}");
    }

    #[test]
    fn choose_preview_matrix_covers_all_cases() {
        let vivid = ColorParams {
            saturation: 1.36,
            ..ColorParams::default()
        };
        let expected = build_color_matrix(&vivid, true);

        // Inverse mode
        assert_eq!(choose_preview_matrix(true, true, true, true, &vivid), expected);
        assert_eq!(choose_preview_matrix(true, false, true, true, &vivid), IDENTITY_MATRIX);
        assert_eq!(choose_preview_matrix(true, false, false, false, &vivid), IDENTITY_MATRIX);

        // Simulated mode
        assert_eq!(choose_preview_matrix(false, true, true, true, &vivid), IDENTITY_MATRIX);
        assert_eq!(choose_preview_matrix(false, false, true, true, &vivid), expected);
        assert_eq!(choose_preview_matrix(false, false, true, false, &vivid), IDENTITY_MATRIX);
        assert_eq!(choose_preview_matrix(false, false, false, true, &vivid), IDENTITY_MATRIX);
    }

    #[test]
    fn presets_preserve_black_and_fps_does_not_clip_highlights() {
        let panel = PanelInfo::b156han02_1_fallback();
        for mode in [SplendidMode::Scenery, SplendidMode::Racing, SplendidMode::RtsRpg] {
            let p = effective_params(mode, 2, 0.65, true, true, true, &ColorParams::default(), &panel);
            let r = build_gamma_ramp(&p);
            for ch in 0..3 {
                assert_eq!(r[ch][0], 0, "{mode:?} ch={ch} lifted black to {}", r[ch][0]);
                for i in 1..256 {
                    assert!(r[ch][i] >= r[ch][i - 1], "{mode:?} non-monotonic ch={ch} i={i}");
                }
            }
        }

        let fps = effective_params(
            SplendidMode::Fps,
            2,
            0.65,
            true,
            true,
            true,
            &ColorParams::default(),
            &panel,
        );
        let r = build_gamma_ramp(&fps);
        for ch in 0..3 {
            assert!(
                r[ch][254] < 65535,
                "FPS ch={ch} clipped before input 255: {}",
                r[ch][254]
            );
            assert_eq!(r[ch][255], 65535);
            for i in 1..256 {
                assert!(r[ch][i] >= r[ch][i - 1], "FPS non-monotonic ch={ch} i={i}");
            }
        }
    }

    #[test]
    fn external_9300k_panel_normal_mode_produces_identity_ramp() {
        let mut ext = PanelInfo::unknown("\\\\.\\DISPLAY2");
        ext.hardware_id = "DEL9300".to_string();
        ext.native_cct_k = 9300.0;
        let params = effective_params(
            SplendidMode::Normal,
            2,
            0.65,
            true,
            true,
            false,
            &ColorParams::default(),
            &ext,
        );
        let ramp = build_gamma_ramp(&params);
        let id = identity_ramp();
        for ch in 0..3 {
            for i in 0..256 {
                assert!(
                    ramp[ch][i].abs_diff(id[ch][i]) <= 1,
                    "ch={ch} idx={i} got={} expected={}",
                    ramp[ch][i],
                    id[ch][i]
                );
            }
        }
    }

    #[test]
    fn saturation_matrix_preserves_white_gray_and_rec709_luminance() {
        let vivid = ColorParams {
            saturation: 1.36,
            ..ColorParams::default()
        };
        let m = build_color_matrix(&vivid, true);
        let id = identity_ramp();

        // Neutral white and gray MUST stay exact under row-vector multiply `in * M`
        let white = preview_transform([1.0, 1.0, 1.0], &id, &m);
        for c in white {
            assert!((c - 1.0).abs() < 0.004, "white shifted: {white:?}");
        }
        let gray = preview_transform([0.5, 0.5, 0.5], &id, &m);
        for c in gray {
            assert!((c - 0.5).abs() < 0.004, "gray shifted: {gray:?}");
        }

        // Pure green at saturation 0.0 MUST equal Rec.709 Y = 0.7152 across R/G/B
        let desat = ColorParams {
            saturation: 0.0,
            ..ColorParams::default()
        };
        // Note: build_color_matrix clamps saturation to >= 0.4, so verify exact algebraic matrix at 0.4
        let m04 = build_color_matrix(&desat, true);
        let green = preview_transform([0.0, 1.0, 0.0], &id, &m04);
        let exp_r = 0.6 * 0.7152;
        let exp_g = 0.6 * 0.7152 + 0.4;
        assert!((green[0] - exp_r).abs() < 0.005, "green R={}", green[0]);
        assert!((green[1] - exp_g).abs() < 0.005, "green G={}", green[1]);
        assert!((green[2] - exp_r).abs() < 0.005, "green B={}", green[2]);
    }

    #[test]
    fn eye_care_matches_reported_blue_reduction_without_double_cut() {
        let panel = PanelInfo::b156han02_1_fallback();
        for lvl in 0..=4 {
            let p = effective_params(
                SplendidMode::EyeCare,
                lvl,
                0.65,
                true,
                true,
                true,
                &ColorParams::default(),
                &panel,
            );
            let r = build_gamma_ramp(&p);
            let actual_pct = ((1.0 - r[2][255] as f32 / r[0][255] as f32) * 100.0).round() as i32;
            let label_pct = eye_care_blue_reduction_pct(lvl) as i32;
            assert!(
                (actual_pct - label_pct).abs() <= 2,
                "Lv {}: actual={}%, label={}%",
                lvl + 1,
                actual_pct,
                label_pct
            );
        }
    }

    #[test]
    fn all_7_builtin_profiles_parse_and_average_is_monotonic() {
        let mut ramps = Vec::new();
        for prof in crate::icc::BUILTIN_PROFILES {
            let r = crate::icc::parse_icc_vcgt(prof.bytes)
                .unwrap_or_else(|| panic!("failed to parse vcgt for {}", prof.id));
            for ch in 0..3 {
                for i in 1..256 {
                    assert!(r[ch][i] >= r[ch][i - 1], "non-monotonic {}", prof.id);
                }
            }
            ramps.push(r);
        }
        let avg = average_ramps(&ramps).expect("avg");
        assert!((avg[0][255] as f32 / 65535.0 - 0.990).abs() < 0.01);
        assert!((avg[1][255] as f32 / 65535.0 - 0.976).abs() < 0.01);
        assert!((avg[2][255] as f32 / 65535.0 - 0.950).abs() < 0.01);
    }
}
