use std::path::Path;

use crate::color::{average_ramps, build_gamma_ramp, ColorParams, GammaRamp};
use crate::edid::{Chromaticity, PanelInfo};

/// Embedded real X-Rite i1Pro 2 spectrophotometer-measured profile (#1 match to AUO76A8).
pub const MEASURED_B156HAN02_1_ICM: &[u8] = include_bytes!("../assets/profiles/e590_b156han02_1.icm");

pub struct BuiltinProfile {
    pub id: &'static str,
    pub label: &'static str,
    pub summary: &'static str,
    pub xyz_dist: f32,
    pub bytes: &'static [u8],
}

/// All 7 real X-Rite i1Pro 2 measured `B156HAN02.1` profiles from Notebookcheck,
/// ordered by Euclidean D50-XYZ primary distance against `AUO76A8` EDID.
pub const BUILTIN_PROFILES: &[BuiltinProfile] = &[
    BuiltinProfile {
        id: "e590",
        label: "ThinkPad E590 — B156HAN02_1.icm (Default, nearest to 7-unit average)",
        summary: "6736K/γ2.41 -> 6433K/γ2.24 · dE 1.0 · 256 nits · XYZ dist 0.0134",
        xyz_dist: 0.0134,
        bytes: include_bytes!("../assets/profiles/e590_b156han02_1.icm"),
    },
    BuiltinProfile {
        id: "e15_gen2",
        label: "ThinkPad E15 Gen 2 — B156HAN02_1_02.icm (dist 0.030)",
        summary: "7277K/γ2.48 -> 6498K/γ2.24 · dE 0.9 · 219 nits · XYZ dist 0.0295",
        xyz_dist: 0.0295,
        bytes: include_bytes!("../assets/profiles/e15_gen2_b156han02_1.icm"),
    },
    BuiltinProfile {
        id: "ideapad5",
        label: "IdeaPad 5 15IIL05 — B156HAN02_1 (dist 0.031)",
        summary: "6262K/γ2.74 -> 6545K/γ2.44 · dE 0.74 · 307 nits · XYZ dist 0.0314",
        xyz_dist: 0.0314,
        bytes: include_bytes!("../assets/profiles/ideapad5_b156han02_1.icm"),
    },
    BuiltinProfile {
        id: "gf63_9sc",
        label: "MSI GF63 Thin 9SC — GF63.icm (AUO21ED, dist 0.034)",
        summary: "6158K/γ2.53 -> 6517K/γ2.39 · dE 0.78 · 252 nits · XYZ dist 0.0336",
        xyz_dist: 0.0336,
        bytes: include_bytes!("../assets/profiles/gf63_9sc_b156han02_1.icm"),
    },
    BuiltinProfile {
        id: "l15",
        label: "ThinkPad L15 — B156HAN02_1_03.icm (dist 0.040)",
        summary: "6838K/γ2.32 -> 6465K/γ2.23 · dE 0.9 · 208 nits · XYZ dist 0.0401",
        xyz_dist: 0.0401,
        bytes: include_bytes!("../assets/profiles/l15_b156han02_1.icm"),
    },
    BuiltinProfile {
        id: "gf63_8rc",
        label: "MSI GF63 8RC — B156HAN02_1 (AUO21ED, dist 0.044)",
        summary: "7192K/γ2.43 -> 6432K/γ2.20 · dE 0.9 · 238 nits · XYZ dist 0.0438",
        xyz_dist: 0.0438,
        bytes: include_bytes!("../assets/profiles/gf63_8rc_b156han02_1.icm"),
    },
    BuiltinProfile {
        id: "t15_gen2",
        label: "ThinkPad T15 Gen 2 — B156HAN02_1_04.icm (dist 0.062)",
        summary: "6732K/γ2.26 -> 6574K/γ2.21 · dE 0.8 · 296 nits · XYZ dist 0.0623",
        xyz_dist: 0.0623,
        bytes: include_bytes!("../assets/profiles/t15_gen2_b156han02_1.icm"),
    },
];

pub const MY_TUNING_PROFILE_ID: &str = "my_tuning";
pub const MY_TUNING_PROFILE_LABEL: &str = "My Tuning (Default)";
pub const MY_TUNING_PROFILE_SUMMARY: &str = "Gamma 1.15, contrast -0.10, no measured profile";

pub const AVG7_PROFILE_ID: &str = "avg7";
pub const AVG7_PROFILE_LABEL: &str = "7-Unit B156HAN02.1 Average (Balanced Ensemble)";
pub const AVG7_PROFILE_SUMMARY: &str =
    "Mean of 7 X-Rite i1Pro 2 units · removes single-panel warm/cool bias";

pub fn load_builtin_vcgt(profile_id: &str) -> Option<(GammaRamp, &'static str, &'static str)> {
    if profile_id == MY_TUNING_PROFILE_ID {
        let params = ColorParams {
            cct_kelvin: 6500.0,
            gamma: 1.15,
            contrast: -0.10,
            brightness: 0.0,
            rgb_gain: [1.0, 1.0, 1.0],
            saturation: 1.0,
            black_anchor: 0.0,
        };
        return Some((
            build_gamma_ramp(&params),
            MY_TUNING_PROFILE_LABEL,
            MY_TUNING_PROFILE_SUMMARY,
        ));
    }
    if profile_id == AVG7_PROFILE_ID {
        let ramps: Vec<GammaRamp> = BUILTIN_PROFILES
            .iter()
            .filter_map(|p| parse_icc_vcgt(p.bytes))
            .collect();
        let avg = average_ramps(&ramps)?;
        return Some((avg, AVG7_PROFILE_LABEL, AVG7_PROFILE_SUMMARY));
    }
    let prof = BUILTIN_PROFILES
        .iter()
        .find(|p| p.id == profile_id)
        .unwrap_or(&BUILTIN_PROFILES[0]);
    let ramp = parse_icc_vcgt(prof.bytes)?;
    Some((ramp, prof.label, prof.summary))
}

/// Parses a `vcgt` (Video Card Gamma Table) tag from an ICC/ICM profile into a 256x3 u16 ramp.
/// Supports table type 0 (1-byte or 2-byte entries, any entry count resampled to 256).
pub fn parse_icc_vcgt(bytes: &[u8]) -> Option<GammaRamp> {
    if bytes.len() < 132 || &bytes[36..40] != b"acsp" {
        return None;
    }
    let tag_count = read_be_u32(bytes, 128)? as usize;
    let mut vcgt_off = None;
    let mut vcgt_len = 0usize;
    for i in 0..tag_count {
        let base = 132 + i * 12;
        if base + 12 > bytes.len() {
            return None;
        }
        if &bytes[base..base + 4] == b"vcgt" {
            vcgt_off = Some(read_be_u32(bytes, base + 4)? as usize);
            vcgt_len = read_be_u32(bytes, base + 8)? as usize;
            break;
        }
    }
    let off = vcgt_off?;
    if off + vcgt_len > bytes.len() || vcgt_len < 18 {
        return None;
    }
    let tag = &bytes[off..off + vcgt_len];
    if &tag[0..4] != b"vcgt" {
        return None;
    }
    let gamma_type = read_be_u32(tag, 8)?;
    if gamma_type == 1 {
        // Formula-type vcgt: rGamma, rMin, rMax, gGamma, gMin, gMax, bGamma, bMin, bMax (Fixed16.16)
        if tag.len() < 12 + 9 * 4 {
            return None;
        }
        let mut ramp = [[0u16; 256]; 3];
        for ch in 0..3 {
            let base = 12 + ch * 12;
            let gamma = (read_be_u32(tag, base)? as f32 / 65536.0).clamp(0.2, 5.0);
            let min_v = (read_be_u32(tag, base + 4)? as f32 / 65536.0).clamp(0.0, 1.0);
            let max_v = (read_be_u32(tag, base + 8)? as f32 / 65536.0).clamp(min_v, 1.0);
            for i in 0..256 {
                let x = i as f32 / 255.0;
                let y = (min_v + (max_v - min_v) * x.powf(gamma)).clamp(0.0, 1.0);
                ramp[ch][i] = (y * 65535.0).round() as u16;
            }
        }
        return Some(ramp);
    }
    if gamma_type != 0 {
        return None;
    }
    let channels = read_be_u16(tag, 12)? as usize;
    let entries = read_be_u16(tag, 14)? as usize;
    let entry_size = read_be_u16(tag, 16)? as usize;
    if channels != 3 || entries < 2 || (entry_size != 1 && entry_size != 2) {
        return None;
    }
    let data = &tag[18..];
    if data.len() < channels * entries * entry_size {
        return None;
    }

    let read_entry = |ch: usize, idx: usize| -> f32 {
        let pos = (ch * entries + idx) * entry_size;
        if entry_size == 2 {
            read_be_u16(data, pos).unwrap_or(0) as f32 / 65535.0
        } else {
            data[pos] as f32 / 255.0
        }
    };

    let mut ramp = [[0u16; 256]; 3];
    for ch in 0..3 {
        for i in 0..256 {
            let f = (i as f32 / 255.0) * (entries - 1) as f32;
            let i0 = f.floor() as usize;
            let i1 = (i0 + 1).min(entries - 1);
            let frac = f - i0 as f32;
            let v0 = read_entry(ch, i0);
            let v1 = read_entry(ch, i1);
            let v = (v0 + (v1 - v0) * frac).clamp(0.0, 1.0);
            ramp[ch][i] = (v * 65535.0).round() as u16;
        }
    }
    Some(ramp)
}

pub fn parse_icc_description(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 132 || &bytes[36..40] != b"acsp" {
        return None;
    }
    let tag_count = read_be_u32(bytes, 128)? as usize;
    for i in 0..tag_count {
        let base = 132 + i * 12;
        if base + 12 > bytes.len() {
            return None;
        }
        if &bytes[base..base + 4] == b"desc" {
            let off = read_be_u32(bytes, base + 4)? as usize;
            let len = read_be_u32(bytes, base + 8)? as usize;
            if off + len > bytes.len() || len < 12 {
                return None;
            }
            let ascii_len = read_be_u32(bytes, off + 8)? as usize;
            if off + 12 + ascii_len > bytes.len() {
                return None;
            }
            let raw = &bytes[off + 12..off + 12 + ascii_len];
            let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
            let s = String::from_utf8_lossy(&raw[..end]).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

fn read_be_u32(buf: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_be_bytes(buf.get(off..off + 4)?.try_into().ok()?))
}

fn read_be_u16(buf: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_be_bytes(buf.get(off..off + 2)?.try_into().ok()?))
}

/// Generates a valid binary ICC v2.4 display color profile tailored to the detected panel's
/// EDID primaries, white point, luminance, and the active Splendid gamma ramp (`vcgt`).
pub fn build_icc_profile(
    panel: &PanelInfo,
    system_model: &str,
    mode_label: &str,
    vcgt_ramp: &GammaRamp,
) -> Vec<u8> {
    let desc_text = format!(
        "ASUS_{}_8086_{}{} ({} - {})",
        sanitize(system_model),
        panel.vendor_hex_le,
        panel.product_hex,
        panel.model_name,
        mode_label
    );

    let (xr, xg, xb) =
        primaries_to_d50_adapted_xyz(&panel.red, &panel.green, &panel.blue, &panel.white);

    let mut tags: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    tags.push((*b"desc", encode_desc(&desc_text)));
    tags.push((*b"cprt", encode_text("Generated by SplendidRS (Open-Source ASUS Splendid Remake)")));
    tags.push((*b"dmnd", encode_desc(&format!("ASUS / {}", panel.manufacturer))));
    tags.push((*b"dmdd", encode_desc(&format!("{} ({}) via EDID", panel.model_name, panel.hardware_id))));
    tags.push((*b"lumi", encode_xyz(0.0, panel.luminance_nits, 0.0)));
    // ICC v2 PCS D50 white point
    tags.push((*b"wtpt", encode_xyz(0.9642, 1.0000, 0.8249)));
    tags.push((*b"bkpt", encode_xyz(0.0012, 0.0012, 0.0018)));
    tags.push((*b"rXYZ", encode_xyz(xr[0], xr[1], xr[2])));
    tags.push((*b"gXYZ", encode_xyz(xg[0], xg[1], xg[2])));
    tags.push((*b"bXYZ", encode_xyz(xb[0], xb[1], xb[2])));

    // Standard panel TRC curves (gamma 2.2)
    let trc = encode_curv_gamma(panel.gamma.clamp(1.8, 2.6));
    tags.push((*b"rTRC", trc.clone()));
    tags.push((*b"gTRC", trc.clone()));
    tags.push((*b"bTRC", trc));

    // Embedded Video Card Gamma Table (vcgt) matching the active Splendid mode
    tags.push((*b"vcgt", encode_vcgt(vcgt_ramp)));

    let tag_count = tags.len() as u32;
    let table_size = 4 + tags.len() * 12;
    let mut offset = 128 + table_size;
    let mut tag_table = Vec::with_capacity(table_size);
    tag_table.extend_from_slice(&tag_count.to_be_bytes());
    let mut body = Vec::new();

    for (sig, data) in &tags {
        tag_table.extend_from_slice(sig);
        tag_table.extend_from_slice(&(offset as u32).to_be_bytes());
        tag_table.extend_from_slice(&(data.len() as u32).to_be_bytes());
        body.extend_from_slice(data);
        let pad = (4 - (data.len() % 4)) % 4;
        body.extend(std::iter::repeat(0u8).take(pad));
        offset += data.len() + pad;
    }

    let total_size = 128 + tag_table.len() + body.len();
    let mut header = [0u8; 128];
    header[0..4].copy_from_slice(&(total_size as u32).to_be_bytes());
    // Preferred CMM type
    header[4..8].copy_from_slice(b"lcms");
    // Profile version 2.4.0.0
    header[8] = 2;
    header[9] = 0x40;
    // Device class: display ('mntr')
    header[12..16].copy_from_slice(b"mntr");
    // Data color space: 'RGB '
    header[16..20].copy_from_slice(b"RGB ");
    // PCS: 'XYZ '
    header[20..24].copy_from_slice(b"XYZ ");
    // Creation timestamp
    header[24..26].copy_from_slice(&2026u16.to_be_bytes());
    header[26..28].copy_from_slice(&12u16.to_be_bytes());
    header[28..30].copy_from_slice(&20u16.to_be_bytes());
    // File signature: 'acsp'
    header[36..40].copy_from_slice(b"acsp");
    // Primary platform: 'MSFT'
    header[40..44].copy_from_slice(b"MSFT");
    // Device manufacturer / model
    header[48..52].copy_from_slice(b"ASUS");
    // PCS illuminant D50
    header[68..72].copy_from_slice(&to_s15_fixed16(0.9642).to_be_bytes());
    header[72..76].copy_from_slice(&to_s15_fixed16(1.0000).to_be_bytes());
    header[76..80].copy_from_slice(&to_s15_fixed16(0.8249).to_be_bytes());
    // Creator signature
    header[80..84].copy_from_slice(b"SPLR");

    let mut out = Vec::with_capacity(total_size);
    out.extend_from_slice(&header);
    out.extend_from_slice(&tag_table);
    out.extend_from_slice(&body);
    out
}

pub fn save_icc_profile(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Create dir failed: {e}"))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("Write failed: {e}"))
}

/// Copies profile into Windows color folder / calls mscms.dll InstallColorProfileW
pub fn install_icc_profile(path: &Path) -> Result<String, String> {
    use std::ptr;
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    let wide_dll: Vec<u16> = "mscms.dll".encode_utf16().chain(std::iter::once(0)).collect();
    let wide_path: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let lib = LoadLibraryW(wide_dll.as_ptr());
        if lib.is_null() {
            return Err("Could not load mscms.dll".to_string());
        }
        let proc = GetProcAddress(lib, b"InstallColorProfileW\0".as_ptr());
        let Some(p) = proc else {
            FreeLibrary(lib);
            return Err("InstallColorProfileW not found".to_string());
        };
        let install_fn: extern "system" fn(*const u16, *const u16) -> i32 = std::mem::transmute(p);
        let ok = install_fn(ptr::null(), wide_path.as_ptr());
        FreeLibrary(lib);
        if ok == 0 {
            return Err(
                "Windows denied installing profile (try running as Administrator or use Color Management / colorcpl.exe)."
                    .to_string(),
            );
        }
    }
    Ok(
        "Profile installed, but not assigned to your display. Open Color Management (colorcpl.exe) to assign it."
            .to_string(),
    )
}

fn sanitize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

fn to_s15_fixed16(v: f64) -> i32 {
    (v * 65536.0).round() as i32
}

fn encode_xyz(x: f64, y: f64, z: f64) -> Vec<u8> {
    let mut v = Vec::with_capacity(20);
    v.extend_from_slice(b"XYZ ");
    v.extend_from_slice(&0u32.to_be_bytes());
    v.extend_from_slice(&to_s15_fixed16(x).to_be_bytes());
    v.extend_from_slice(&to_s15_fixed16(y).to_be_bytes());
    v.extend_from_slice(&to_s15_fixed16(z).to_be_bytes());
    v
}

fn encode_text(s: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(8 + s.len() + 1);
    v.extend_from_slice(b"text");
    v.extend_from_slice(&0u32.to_be_bytes());
    v.extend_from_slice(s.as_bytes());
    v.push(0);
    v
}

fn encode_desc(s: &str) -> Vec<u8> {
    let ascii = s.as_bytes();
    let len = (ascii.len() + 1) as u32;
    let mut v = Vec::with_capacity(12 + ascii.len() + 1 + 80);
    v.extend_from_slice(b"desc");
    v.extend_from_slice(&0u32.to_be_bytes());
    v.extend_from_slice(&len.to_be_bytes());
    v.extend_from_slice(ascii);
    v.push(0);
    // Unicode language code + count=0 + ScriptCode count=0 + 67 padding bytes
    v.extend_from_slice(&0u32.to_be_bytes());
    v.extend_from_slice(&0u32.to_be_bytes());
    v.extend_from_slice(&0u16.to_be_bytes());
    v.push(0);
    v.extend(std::iter::repeat(0u8).take(67));
    v
}

fn encode_curv_gamma(gamma: f64) -> Vec<u8> {
    let count = 256u32;
    let mut v = Vec::with_capacity(12 + 512);
    v.extend_from_slice(b"curv");
    v.extend_from_slice(&0u32.to_be_bytes());
    v.extend_from_slice(&count.to_be_bytes());
    for i in 0..256 {
        let x = i as f64 / 255.0;
        let y = (x.powf(gamma) * 65535.0).round().clamp(0.0, 65535.0) as u16;
        v.extend_from_slice(&y.to_be_bytes());
    }
    v
}

fn encode_vcgt(ramp: &GammaRamp) -> Vec<u8> {
    let mut v = Vec::with_capacity(18 + 3 * 256 * 2);
    v.extend_from_slice(b"vcgt");
    v.extend_from_slice(&0u32.to_be_bytes());
    v.extend_from_slice(&0u32.to_be_bytes()); // table type = 0
    v.extend_from_slice(&3u16.to_be_bytes()); // channels = 3
    v.extend_from_slice(&256u16.to_be_bytes()); // entries = 256
    v.extend_from_slice(&2u16.to_be_bytes()); // entry size = 2 bytes (u16)
    for ch in 0..3 {
        for i in 0..256 {
            v.extend_from_slice(&ramp[ch][i].to_be_bytes());
        }
    }
    v
}

fn primaries_to_d50_adapted_xyz(
    r: &Chromaticity,
    g: &Chromaticity,
    b: &Chromaticity,
    w: &Chromaticity,
) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let rx = r.x / r.y;
    let rz = (1.0 - r.x - r.y) / r.y;
    let gx = g.x / g.y;
    let gz = (1.0 - g.x - g.y) / g.y;
    let bx = b.x / b.y;
    let bz = (1.0 - b.x - b.y) / b.y;

    let mat = [
        [rx, gx, bx],
        [1.0, 1.0, 1.0],
        [rz, gz, bz],
    ];
    let inv = invert_3x3(mat).unwrap_or([
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ]);
    let ws = [w.x / w.y, 1.0, (1.0 - w.x - w.y) / w.y];
    let s = mul_mat_vec(inv, ws);

    let m_rgb = [
        [s[0] * rx, s[1] * gx, s[2] * bx],
        [s[0], s[1], s[2]],
        [s[0] * rz, s[1] * gz, s[2] * bz],
    ];

    // Bradford chromatic adaptation from panel white point -> ICC D50 PCS
    let brad = [
        [0.8951, 0.2664, -0.1614],
        [-0.7502, 1.7135, 0.0367],
        [0.0389, -0.0685, 1.0296],
    ];
    let brad_inv = invert_3x3(brad).unwrap();
    let d50 = [0.9642, 1.0, 0.8249];
    let cone_src = mul_mat_vec(brad, ws);
    let cone_dst = mul_mat_vec(brad, d50);
    let scale = [
        [cone_dst[0] / cone_src[0], 0.0, 0.0],
        [0.0, cone_dst[1] / cone_src[1], 0.0],
        [0.0, 0.0, cone_dst[2] / cone_src[2]],
    ];
    let adapt = mul_mat_mat(brad_inv, mul_mat_mat(scale, brad));
    let m_d50 = mul_mat_mat(adapt, m_rgb);

    (
        [m_d50[0][0], m_d50[1][0], m_d50[2][0]],
        [m_d50[0][1], m_d50[1][1], m_d50[2][1]],
        [m_d50[0][2], m_d50[1][2], m_d50[2][2]],
    )
}

fn mul_mat_vec(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn mul_mat_mat(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut c = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            c[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    c
}

fn invert_3x3(m: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if det.abs() < 1e-12 {
        return None;
    }
    let id = 1.0 / det;
    Some([
        [
            (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * id,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * id,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * id,
        ],
        [
            (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * id,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * id,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * id,
        ],
        [
            (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * id,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * id,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * id,
        ],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn my_tuning_profile_ramp_matches_expected_curve() {
        let (ramp, label, summary) =
            load_builtin_vcgt(MY_TUNING_PROFILE_ID).expect("my_tuning must load");
        assert_eq!(label, "My Tuning (Default)");
        assert_eq!(summary, "Gamma 1.15, contrast -0.10, no measured profile");

        for ch in 0..3 {
            assert_eq!(ramp[ch][0], 0);
            assert_eq!(ramp[ch][255], 65535);
            for i in 1..256 {
                assert!(
                    ramp[ch][i] >= ramp[ch][i - 1],
                    "non-monotonic at ch {ch} idx {i}"
                );
            }
        }
        for i in 0..256 {
            assert_eq!(ramp[0][i], ramp[1][i], "R != G at {i}");
            assert_eq!(ramp[0][i], ramp[2][i], "R != B at {i}");
        }
        let v128 = ramp[0][128] as f32 / 65535.0;
        let v243 = ramp[0][243] as f32 / 65535.0;
        assert!(
            (v128 - 0.457).abs() < 0.003,
            "index 128 was {v128:.4}, expected ~0.457"
        );
        assert!(
            (v243 - 0.941).abs() < 0.003,
            "index 243 was {v243:.4}, expected ~0.941"
        );
    }
}
