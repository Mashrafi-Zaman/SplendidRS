use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::ptr;

use windows_sys::Win32::Graphics::Gdi::{EnumDisplayDevicesW, DISPLAY_DEVICEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE,
    KEY_READ, REG_BINARY, REG_SZ,
};

#[derive(Debug, Clone)]
pub struct Chromaticity {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone)]
pub struct PanelInfo {
    pub hardware_id: String,
    pub manufacturer: String,
    pub vendor_hex_be: String,
    pub vendor_hex_le: String,
    pub product_hex: String,
    pub model_name: String,
    pub edid_version: String,
    pub year: u16,
    pub week: u8,
    pub width_cm: u8,
    pub height_cm: u8,
    pub diagonal_in: f64,
    pub width_px: u32,
    pub height_px: u32,
    pub refresh_hz: f64,
    pub bit_depth: u8,
    pub gamma: f64,
    pub red: Chromaticity,
    pub green: Chromaticity,
    pub blue: Chromaticity,
    pub white: Chromaticity,
    pub native_cct_k: f64,
    pub srgb_area_pct: f64,
    pub srgb_coverage_pct: f64,
    pub luminance_nits: f64,
    pub is_fallback: bool,
}

impl PanelInfo {
    /// ASUS Splendid naming convention: `{MODEL}_8086_{VENDOR_LE}{PRODUCT}.icm`
    /// e.g. original panel `LGD046F` -> `GL553VD_8086_E430046F.icm`
    ///      current  panel `AUO76A8` -> `GL553VD_8086_AF0676A8.icm`
    pub fn splendid_icm_filename(&self, system_model: &str, gpu_vendor_hex: &str) -> String {
        let model = sanitize_name(system_model);
        let model = if model.is_empty() {
            "GL553VD".to_string()
        } else {
            model
        };
        format!(
            "{}_{}_{}{}.icm",
            model, gpu_vendor_hex, self.vendor_hex_le, self.product_hex
        )
    }

    /// Fallback / known baseline for this laptop's AUO B156HAN02.1 (AUO76A8) panel
    pub fn b156han02_1_fallback() -> Self {
        let red = Chromaticity {
            x: 0.5752,
            y: 0.3457,
        };
        let green = Chromaticity {
            x: 0.3467,
            y: 0.5723,
        };
        let blue = Chromaticity {
            x: 0.1582,
            y: 0.1172,
        };
        let white = Chromaticity {
            x: 0.3135,
            y: 0.3291,
        };
        let (srgb_area_pct, srgb_coverage_pct) = compute_srgb_metrics(&red, &green, &blue);
        Self {
            hardware_id: "AUO76A8".to_string(),
            manufacturer: "AUO".to_string(),
            vendor_hex_be: "06AF".to_string(),
            vendor_hex_le: "AF06".to_string(),
            product_hex: "76A8".to_string(),
            model_name: "B156HAN02.1".to_string(),
            edid_version: "1.4".to_string(),
            year: 2022,
            week: 0,
            width_cm: 34,
            height_cm: 19,
            diagonal_in: 15.3,
            width_px: 1920,
            height_px: 1080,
            refresh_hz: 60.05,
            bit_depth: 8,
            gamma: 2.2,
            native_cct_k: estimate_cct(&white),
            srgb_area_pct,
            srgb_coverage_pct,
            luminance_nits: 250.0,
            red,
            green,
            blue,
            white,
            is_fallback: true,
        }
    }

    pub fn is_b156han02_1(&self) -> bool {
        self.hardware_id.eq_ignore_ascii_case("AUO76A8")
            || self.model_name.to_ascii_uppercase().contains("B156HAN02")
    }

    /// Neutral fallback when a selected display's EDID cannot be identified.
    /// Does NOT assume B156HAN02.1 so built-in profiles are never misapplied.
    pub fn unknown(device_name: &str) -> Self {
        let (red, green, blue, white) = srgb_primaries();
        let (srgb_area_pct, srgb_coverage_pct) = compute_srgb_metrics(&red, &green, &blue);
        Self {
            hardware_id: "UNKNOWN".to_string(),
            manufacturer: "UNK".to_string(),
            vendor_hex_be: "0000".to_string(),
            vendor_hex_le: "0000".to_string(),
            product_hex: "0000".to_string(),
            model_name: format!("Unidentified ({device_name})"),
            edid_version: "?".to_string(),
            year: 0,
            week: 0,
            width_cm: 0,
            height_cm: 0,
            diagonal_in: 0.0,
            width_px: 0,
            height_px: 0,
            refresh_hz: 0.0,
            bit_depth: 8,
            gamma: 2.2,
            native_cct_k: 6500.0,
            srgb_area_pct,
            srgb_coverage_pct,
            luminance_nits: 250.0,
            red,
            green,
            blue,
            white,
            is_fallback: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SystemInfo {
    pub manufacturer: String,
    pub model: String,
    pub gpus: Vec<String>,
    pub panels: Vec<PanelInfo>,
}

impl SystemInfo {
    /// Resolves the `PanelInfo` belonging to a specific Windows display device (e.g. `\\.\DISPLAY1`).
    /// Returns `None` if the display has no matching EDID (never assumes B156HAN02.1).
    pub fn panel_for_display(&self, device_name: &str) -> Option<&PanelInfo> {
        let hwid = monitor_hwid_for_device(device_name);
        find_panel_by_hwid(&self.panels, hwid.as_deref())
    }
}

/// Pure lookup matching a monitor hardware ID against detected EDID panels.
pub fn find_panel_by_hwid<'a>(panels: &'a [PanelInfo], hwid: Option<&str>) -> Option<&'a PanelInfo> {
    let target = hwid?;
    if target.is_empty() {
        return None;
    }
    panels
        .iter()
        .find(|p| p.hardware_id.eq_ignore_ascii_case(target))
}

pub fn detect_system() -> SystemInfo {
    let manufacturer = read_reg_string(
        HKEY_LOCAL_MACHINE,
        "HARDWARE\\DESCRIPTION\\System\\BIOS",
        "SystemManufacturer",
    )
    .unwrap_or_else(|| "ASUSTeK COMPUTER INC.".to_string());

    let model = read_reg_string(
        HKEY_LOCAL_MACHINE,
        "HARDWARE\\DESCRIPTION\\System\\BIOS",
        "SystemProductName",
    )
    .unwrap_or_else(|| "GL553VD".to_string());

    let gpus = detect_gpus();
    let panels = detect_panels_from_registry();

    SystemInfo {
        manufacturer,
        model,
        gpus,
        panels,
    }
}

fn detect_gpus() -> Vec<String> {
    let mut result = Vec::new();
    let base = "SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}";
    for sub in enum_subkeys(HKEY_LOCAL_MACHINE, base) {
        let path = format!("{base}\\{sub}");
        if let Some(desc) = read_reg_string(HKEY_LOCAL_MACHINE, &path, "DriverDesc") {
            let trimmed = desc.trim().to_string();
            if !trimmed.is_empty() && !result.contains(&trimmed) {
                result.push(trimmed);
            }
        }
    }
    result
}

fn detect_panels_from_registry() -> Vec<PanelInfo> {
    let active_hwids = detect_active_monitor_hwids();
    let mut panels = Vec::new();
    let base = "SYSTEM\\CurrentControlSet\\Enum\\DISPLAY";
    for hw_dir in enum_subkeys(HKEY_LOCAL_MACHINE, base) {
        let hw_path = format!("{base}\\{hw_dir}");
        for inst in enum_subkeys(HKEY_LOCAL_MACHINE, &hw_path) {
            let dev_params = format!("{hw_path}\\{inst}\\Device Parameters");
            if let Some(bytes) = read_reg_binary(HKEY_LOCAL_MACHINE, &dev_params, "EDID") {
                if let Some(info) = parse_edid(&bytes) {
                    if !panels
                        .iter()
                        .any(|p: &PanelInfo| p.hardware_id == info.hardware_id)
                    {
                        panels.push(info);
                    }
                }
            }
        }
    }
    // Sort currently connected active monitors first, then internal AUO panel, then alphabetical
    panels.sort_by_key(|p| {
        let is_active = active_hwids
            .iter()
            .any(|id| id.eq_ignore_ascii_case(&p.hardware_id));
        let is_b156 = p.is_b156han02_1();
        (!is_active, !is_b156, p.hardware_id.clone())
    });
    panels
}

/// Queries `EnumDisplayDevicesW` for the monitor hardware ID attached to `device_name`.
/// Parses `"MONITOR\\<HWID>\\..."` and returns `<HWID>`.
pub fn monitor_hwid_for_device(device_name: &str) -> Option<String> {
    let dev_w = to_wide_null(device_name);
    unsafe {
        let mut mon: DISPLAY_DEVICEW = std::mem::zeroed();
        mon.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        if EnumDisplayDevicesW(dev_w.as_ptr(), 0, &mut mon, 0) == 0 {
            return None;
        }
        let end = mon
            .DeviceID
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(mon.DeviceID.len());
        let dev_id = OsString::from_wide(&mon.DeviceID[..end])
            .to_string_lossy()
            .into_owned();
        let mut parts = dev_id.split('\\');
        let _ = parts.next();
        let hwid = parts.next()?;
        if hwid.is_empty() {
            None
        } else {
            Some(hwid.to_string())
        }
    }
}

fn detect_active_monitor_hwids() -> Vec<String> {
    let mut hwids = Vec::new();
    unsafe {
        let mut idx = 0u32;
        loop {
            let mut adapter: DISPLAY_DEVICEW = std::mem::zeroed();
            adapter.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(ptr::null(), idx, &mut adapter, 0) == 0 {
                break;
            }
            idx += 1;
            if (adapter.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) == 0 {
                continue;
            }
            let end = adapter
                .DeviceName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(adapter.DeviceName.len());
            let dev_name = OsString::from_wide(&adapter.DeviceName[..end])
                .to_string_lossy()
                .into_owned();
            if let Some(hwid) = monitor_hwid_for_device(&dev_name) {
                hwids.push(hwid);
            }
        }
    }
    hwids
}

pub fn parse_edid(data: &[u8]) -> Option<PanelInfo> {
    if data.len() < 128 {
        return None;
    }
    // Check standard EDID header
    let header = [0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];
    if data[0..8] != header {
        return None;
    }

    let mfg_be = ((data[8] as u16) << 8) | (data[9] as u16);
    let c1 = (((mfg_be >> 10) & 0x1F) as u8 + b'@') as char;
    let c2 = (((mfg_be >> 5) & 0x1F) as u8 + b'@') as char;
    let c3 = ((mfg_be & 0x1F) as u8 + b'@') as char;
    let manufacturer = format!("{c1}{c2}{c3}");
    let vendor_hex_be = format!("{:02X}{:02X}", data[8], data[9]);
    let vendor_hex_le = format!("{:02X}{:02X}", data[9], data[8]);
    let product_hex = format!("{:02X}{:02X}", data[11], data[10]);
    let hardware_id = format!("{manufacturer}{product_hex}");

    let week = data[16];
    let year = 1990u16 + data[17] as u16;
    let edid_version = format!("{}.{}", data[18], data[19]);

    let bit_depth = if (data[20] & 0x80) != 0 {
        match (data[20] >> 4) & 0x07 {
            1 => 6,
            2 => 8,
            3 => 10,
            4 => 12,
            5 => 14,
            6 => 16,
            _ => 8,
        }
    } else {
        8
    };

    let width_cm = data[21];
    let height_cm = data[22];
    let diagonal_in =
        ((width_cm as f64).powi(2) + (height_cm as f64).powi(2)).sqrt() / 2.54;

    let gamma = if data[23] == 0xFF {
        2.2
    } else {
        (data[23] as f64 + 100.0) / 100.0
    };

    let red = Chromaticity {
        x: (((data[27] as u16) << 2) | ((data[25] as u16 >> 6) & 0x03)) as f64 / 1024.0,
        y: (((data[28] as u16) << 2) | ((data[25] as u16 >> 4) & 0x03)) as f64 / 1024.0,
    };
    let green = Chromaticity {
        x: (((data[29] as u16) << 2) | ((data[25] as u16 >> 2) & 0x03)) as f64 / 1024.0,
        y: (((data[30] as u16) << 2) | ((data[25] as u16) & 0x03)) as f64 / 1024.0,
    };
    let blue = Chromaticity {
        x: (((data[31] as u16) << 2) | ((data[26] as u16 >> 6) & 0x03)) as f64 / 1024.0,
        y: (((data[32] as u16) << 2) | ((data[26] as u16 >> 4) & 0x03)) as f64 / 1024.0,
    };
    let white = Chromaticity {
        x: (((data[33] as u16) << 2) | ((data[26] as u16 >> 2) & 0x03)) as f64 / 1024.0,
        y: (((data[34] as u16) << 2) | ((data[26] as u16) & 0x03)) as f64 / 1024.0,
    };

    // Detailed timing block 1 (bytes 54..71)
    let pclk_khz = (((data[55] as u32) << 8) | data[54] as u32) * 10;
    let h_active = (((data[58] as u32 >> 4) & 0x0F) << 8) | data[56] as u32;
    let h_blank = ((data[58] as u32 & 0x0F) << 8) | data[57] as u32;
    let v_active = (((data[61] as u32 >> 4) & 0x0F) << 8) | data[59] as u32;
    let v_blank = ((data[61] as u32 & 0x0F) << 8) | data[60] as u32;
    let total_px = (h_active + h_blank) * (v_active + v_blank);
    let refresh_hz = if total_px > 0 && pclk_khz > 0 {
        (pclk_khz as f64 * 1000.0) / total_px as f64
    } else {
        60.0
    };

    // Parse 4 descriptor blocks (54, 72, 90, 108) for ASCII model name (tag 0xFC or 0xFE)
    let mut model_name = String::new();
    for base in [54usize, 72, 90, 108] {
        if data[base] == 0 && data[base + 1] == 0 && data[base + 2] == 0 {
            let tag = data[base + 3];
            if tag == 0xFC || tag == 0xFE {
                let raw = &data[base + 5..base + 18];
                let s: String = raw
                    .iter()
                    .take_while(|&&b| b != 0x0A && b != 0x00)
                    .filter(|&&b| (0x20..=0x7E).contains(&b))
                    .map(|&b| b as char)
                    .collect();
                let trimmed = s.trim().to_string();
                if !trimmed.is_empty() && (tag == 0xFC || model_name.is_empty()) {
                    model_name = trimmed;
                }
            }
        }
    }
    if model_name.is_empty() {
        model_name = hardware_id.clone();
    }

    let (srgb_area_pct, srgb_coverage_pct) = compute_srgb_metrics(&red, &green, &blue);
    let luminance_nits = 250.0;

    Some(PanelInfo {
        hardware_id,
        manufacturer,
        vendor_hex_be,
        vendor_hex_le,
        product_hex,
        model_name,
        edid_version,
        year,
        week,
        width_cm,
        height_cm,
        diagonal_in,
        width_px: h_active,
        height_px: v_active,
        refresh_hz,
        bit_depth,
        gamma,
        native_cct_k: estimate_cct(&white),
        srgb_area_pct,
        srgb_coverage_pct,
        luminance_nits,
        red,
        green,
        blue,
        white,
        is_fallback: false,
    })
}

/// McCamy's formula for Correlated Color Temperature (CCT) from CIE 1931 (x, y)
pub fn estimate_cct(w: &Chromaticity) -> f64 {
    let denom = 0.1858 - w.y;
    if denom.abs() < 1e-6 {
        return 6500.0;
    }
    let n = (w.x - 0.3320) / denom;
    let cct = 449.0 * n.powi(3) + 3525.0 * n.powi(2) + 6823.3 * n + 5520.33;
    if cct.is_finite() {
        cct.clamp(1500.0, 25000.0)
    } else {
        6500.0
    }
}

pub fn srgb_primaries() -> (Chromaticity, Chromaticity, Chromaticity, Chromaticity) {
    (
        Chromaticity { x: 0.6400, y: 0.3300 },
        Chromaticity { x: 0.3000, y: 0.6000 },
        Chromaticity { x: 0.1500, y: 0.0600 },
        Chromaticity { x: 0.3127, y: 0.3290 },
    )
}

fn tri_area(a: &Chromaticity, b: &Chromaticity, c: &Chromaticity) -> f64 {
    0.5 * ((a.x * (b.y - c.y) + b.x * (c.y - a.y) + c.x * (a.y - b.y)).abs())
}

fn point_in_tri(p: (f64, f64), a: &Chromaticity, b: &Chromaticity, c: &Chromaticity) -> bool {
    let sign = |p1: (f64, f64), p2: (f64, f64), p3: (f64, f64)| {
        (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1)
    };
    let d1 = sign(p, (a.x, a.y), (b.x, b.y));
    let d2 = sign(p, (b.x, b.y), (c.x, c.y));
    let d3 = sign(p, (c.x, c.y), (a.x, a.y));
    let has_neg = (d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0);
    let has_pos = (d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0);
    !(has_neg && has_pos)
}

/// Returns (gamut_volume_area_ratio_pct, true_intersection_coverage_pct) relative to sRGB in CIE 1931 xy
pub fn compute_srgb_metrics(
    r: &Chromaticity,
    g: &Chromaticity,
    b: &Chromaticity,
) -> (f64, f64) {
    let (sr, sg, sb, _) = srgb_primaries();
    let srgb_area = tri_area(&sr, &sg, &sb);
    let panel_area = tri_area(r, g, b);
    let area_pct = (panel_area / srgb_area) * 100.0;

    // Sample grid over sRGB triangle for accurate intersection coverage
    let steps = 80;
    let mut inside_srgb = 0u32;
    let mut inside_both = 0u32;
    for i in 0..=steps {
        for j in 0..=(steps - i) {
            let u = i as f64 / steps as f64;
            let v = j as f64 / steps as f64;
            let w = 1.0 - u - v;
            let px = u * sr.x + v * sg.x + w * sb.x;
            let py = u * sr.y + v * sg.y + w * sb.y;
            inside_srgb += 1;
            if point_in_tri((px, py), r, g, b) {
                inside_both += 1;
            }
        }
    }
    let coverage_pct = (inside_both as f64 / inside_srgb.max(1) as f64) * 100.0;
    (area_pct, coverage_pct)
}

fn sanitize_name(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect()
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_reg_string(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    unsafe {
        let mut hkey: HKEY = ptr::null_mut();
        let sub_w = to_wide_null(subkey);
        if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let val_w = to_wide_null(value_name);
        let mut dtype: u32 = 0;
        let mut size: u32 = 0;
        let status = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            ptr::null_mut(),
            &mut dtype,
            ptr::null_mut(),
            &mut size,
        );
        if status != 0 || dtype != REG_SZ || size == 0 {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (size as usize + 1) / 2];
        let status = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            ptr::null_mut(),
            &mut dtype,
            buf.as_mut_ptr() as *mut u8,
            &mut size,
        );
        RegCloseKey(hkey);
        if status != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(OsString::from_wide(&buf[..end]).to_string_lossy().into_owned())
    }
}

fn read_reg_binary(root: HKEY, subkey: &str, value_name: &str) -> Option<Vec<u8>> {
    unsafe {
        let mut hkey: HKEY = ptr::null_mut();
        let sub_w = to_wide_null(subkey);
        if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let val_w = to_wide_null(value_name);
        let mut dtype: u32 = 0;
        let mut size: u32 = 0;
        let status = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            ptr::null_mut(),
            &mut dtype,
            ptr::null_mut(),
            &mut size,
        );
        if status != 0 || dtype != REG_BINARY || size == 0 {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let status = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            ptr::null_mut(),
            &mut dtype,
            buf.as_mut_ptr(),
            &mut size,
        );
        RegCloseKey(hkey);
        if status != 0 {
            return None;
        }
        buf.truncate(size as usize);
        Some(buf)
    }
}

fn enum_subkeys(root: HKEY, subkey: &str) -> Vec<String> {
    let mut names = Vec::new();
    unsafe {
        let mut hkey: HKEY = ptr::null_mut();
        let sub_w = to_wide_null(subkey);
        if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return names;
        }
        let mut idx = 0u32;
        loop {
            let mut buf = [0u16; 256];
            let mut len = buf.len() as u32;
            let status = RegEnumKeyExW(
                hkey,
                idx,
                buf.as_mut_ptr(),
                &mut len,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            );
            if status != 0 {
                break;
            }
            names.push(
                OsString::from_wide(&buf[..len as usize])
                    .to_string_lossy()
                    .into_owned(),
            );
            idx += 1;
        }
        RegCloseKey(hkey);
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_panel_by_hwid_matches_exact_and_never_assumes_b156() {
        let mut ext = PanelInfo::unknown("\\\\.\\DISPLAY2");
        ext.hardware_id = "DEL40A1".to_string();
        ext.model_name = "DELL U2415".to_string();
        ext.is_fallback = false;
        let panels = vec![PanelInfo::b156han02_1_fallback(), ext];

        let m1 = find_panel_by_hwid(&panels, Some("auo76a8")).unwrap();
        assert!(m1.is_b156han02_1());

        let m2 = find_panel_by_hwid(&panels, Some("DEL40A1")).unwrap();
        assert!(!m2.is_b156han02_1());
        assert_eq!(m2.hardware_id, "DEL40A1");

        // Unknown / missing monitor ID must return None (never B156HAN02.1)
        assert!(find_panel_by_hwid(&panels, Some("ACR9999")).is_none());
        assert!(find_panel_by_hwid(&panels, None).is_none());
        assert!(find_panel_by_hwid(&panels, Some("")).is_none());
    }

    #[test]
    fn unknown_panel_is_not_b156han02_1_and_is_neutral() {
        let u = PanelInfo::unknown("\\\\.\\DISPLAY2");
        assert!(!u.is_b156han02_1());
        assert!(u.is_fallback);
        assert_eq!(u.native_cct_k, 6500.0);
    }
}
