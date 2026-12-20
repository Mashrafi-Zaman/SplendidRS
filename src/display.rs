use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Graphics::Gdi::{
    CreateDCW, DeleteDC, EnumDisplayDevicesW, DISPLAY_DEVICEW,
    DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICE_PRIMARY_DEVICE, HDC,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_READ, KEY_SET_VALUE, REG_DWORD,
};

use crate::color::{identity_ramp, is_identity_matrix, ColorMatrix, GammaRamp, IDENTITY_MATRIX};
use crate::config::{atomic_write_bytes, config_path};

/// Max per-entry difference tolerated when matching a driver-read ramp against a saved ramp.
/// Covers 8-bit GPU LUT quantization rounding (65535 / 255 = 257).
pub const RAMP_MATCH_TOLERANCE: u16 = 257;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct StoredRamp {
    r: Vec<u16>,
    g: Vec<u16>,
    b: Vec<u16>,
}

impl StoredRamp {
    fn from_ramp(ramp: &GammaRamp) -> Self {
        Self {
            r: ramp[0].to_vec(),
            g: ramp[1].to_vec(),
            b: ramp[2].to_vec(),
        }
    }

    fn to_ramp(&self) -> Option<GammaRamp> {
        if self.r.len() != 256 || self.g.len() != 256 || self.b.len() != 256 {
            return None;
        }
        let mut out = [[0u16; 256]; 3];
        out[0].copy_from_slice(&self.r);
        out[1].copy_from_slice(&self.g);
        out[2].copy_from_slice(&self.b);
        Some(out)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct DisplayRampEntry {
    original: Option<StoredRamp>,
    last_applied: Option<StoredRamp>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct RampStateFile {
    #[serde(default)]
    displays: BTreeMap<String, DisplayRampEntry>,
}

fn ramp_state_path() -> Option<PathBuf> {
    config_path().map(|p| p.with_file_name("ramp_state.json"))
}

fn load_ramp_state() -> RampStateFile {
    let Some(path) = ramp_state_path() else {
        return RampStateFile::default();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return RampStateFile::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn save_ramp_state(state: &RampStateFile) {
    let Some(path) = ramp_state_path() else {
        return;
    };
    if let Ok(json) = serde_json::to_string_pretty(state) {
        let _ = atomic_write_bytes(&path, json.as_bytes());
    }
}

/// Returns true when every entry across R/G/B matches within `tolerance`.
pub fn ramps_match(a: &GammaRamp, b: &GammaRamp, tolerance: u16) -> bool {
    for ch in 0..3 {
        for i in 0..256 {
            if a[ch][i].abs_diff(b[ch][i]) > tolerance {
                return false;
            }
        }
    }
    true
}

/// Pure decision function for choosing the true original ramp for a display at launch.
///
/// - If `stored_last_applied` exists and matches `active`, keep `stored_original` (or linear if missing).
/// - If no history exists (`stored_last_applied` is `None`), compare `active` with `expected_current`;
///   if they match (first run after upgrading while SplendidRS's curve was already active), use linear.
/// - Otherwise, treat `active` as the new true original ramp.
pub fn decide_original_ramp(
    active: &GammaRamp,
    stored_original: Option<&GammaRamp>,
    stored_last_applied: Option<&GammaRamp>,
    expected_current: Option<&GammaRamp>,
    tolerance: u16,
) -> GammaRamp {
    if let Some(last) = stored_last_applied {
        if ramps_match(active, last, tolerance) {
            return stored_original.copied().unwrap_or_else(identity_ramp);
        }
        return *active;
    }

    // First run with no persisted history for this display
    if let Some(expected) = expected_current {
        if ramps_match(active, expected, tolerance) {
            return identity_ramp();
        }
    }
    *active
}

#[link(name = "gdi32")]
extern "system" {
    fn GetDeviceGammaRamp(hdc: HDC, lp_ramp: *mut u16) -> i32;
    fn SetDeviceGammaRamp(hdc: HDC, lp_ramp: *const u16) -> i32;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayTarget {
    pub device_name: String, // e.g. "\\\\.\\DISPLAY1"
    pub gpu_name: String,
    pub is_primary: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct ApplyStatus {
    pub gamma_ok: bool,
    pub gamma_msg: String,
    pub matrix_active: bool,
    pub matrix_msg: String,
}

type MagInitFn = extern "system" fn() -> i32;
type MagUninitFn = extern "system" fn() -> i32;
type MagSetColorFn = extern "system" fn(*const f32) -> i32;

struct MagApi {
    init: MagInitFn,
    uninit: MagUninitFn,
    set_color: MagSetColorFn,
}

pub struct DisplayBackend {
    original_ramps: Vec<(String, GammaRamp)>,
    state: RampStateFile,
    state_dirty: bool,
    mag_api: Option<MagApi>,
    mag_initialized: bool,
    current_ramp: GammaRamp,
    current_matrix: ColorMatrix,
}

impl DisplayBackend {
    pub fn new(expected_device: Option<&str>, expected_ramp: Option<&GammaRamp>) -> Self {
        let mut state = load_ramp_state();
        let mut original_ramps = Vec::new();
        let mut state_dirty = false;

        for target in enumerate_displays() {
            if let Some(active) = get_gamma_ramp(&target.device_name) {
                let entry = state.displays.get(&target.device_name);
                let stored_orig = entry.and_then(|e| e.original.as_ref()).and_then(StoredRamp::to_ramp);
                let stored_last = entry.and_then(|e| e.last_applied.as_ref()).and_then(StoredRamp::to_ramp);
                let exp = if expected_device.is_none() || expected_device == Some(target.device_name.as_str()) {
                    expected_ramp
                } else {
                    None
                };
                let chosen = decide_original_ramp(
                    &active,
                    stored_orig.as_ref(),
                    stored_last.as_ref(),
                    exp,
                    RAMP_MATCH_TOLERANCE,
                );
                if stored_orig.as_ref() != Some(&chosen) {
                    let e = state.displays.entry(target.device_name.clone()).or_default();
                    e.original = Some(StoredRamp::from_ramp(&chosen));
                    state_dirty = true;
                }
                original_ramps.push((target.device_name, chosen));
            } else if let Some(stored_orig) = state
                .displays
                .get(&target.device_name)
                .and_then(|e| e.original.as_ref())
                .and_then(StoredRamp::to_ramp)
            {
                original_ramps.push((target.device_name, stored_orig));
            }
        }
        if state_dirty {
            save_ramp_state(&state);
        }

        let mag_api = load_mag_api();
        Self {
            original_ramps,
            state,
            state_dirty: false,
            mag_api,
            mag_initialized: false,
            current_ramp: identity_ramp(),
            current_matrix: IDENTITY_MATRIX,
        }
    }

    /// Captures and stores the original ramp of any newly connected display without
    /// re-evaluating originals of displays that were already tracked.
    pub fn capture_new_displays(&mut self, displays: &[DisplayTarget]) {
        let mut dirty = false;
        for target in displays {
            if self
                .original_ramps
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(&target.device_name))
            {
                continue;
            }
            if let Some(active) = get_gamma_ramp(&target.device_name) {
                let entry = self.state.displays.get(&target.device_name);
                let stored_orig = entry
                    .and_then(|e| e.original.as_ref())
                    .and_then(StoredRamp::to_ramp);
                let stored_last = entry
                    .and_then(|e| e.last_applied.as_ref())
                    .and_then(StoredRamp::to_ramp);
                let chosen = decide_original_ramp(
                    &active,
                    stored_orig.as_ref(),
                    stored_last.as_ref(),
                    None,
                    RAMP_MATCH_TOLERANCE,
                );
                if stored_orig.as_ref() != Some(&chosen) {
                    let e = self
                        .state
                        .displays
                        .entry(target.device_name.clone())
                        .or_default();
                    e.original = Some(StoredRamp::from_ramp(&chosen));
                    dirty = true;
                }
                self.original_ramps.push((target.device_name.clone(), chosen));
            }
        }
        if dirty {
            save_ramp_state(&self.state);
        }
    }

    /// Persist the last ramp SplendidRS settled on for a display immediately.
    pub fn record_last_applied(&mut self, device_name: &str, ramp: &GammaRamp) {
        let entry = self.state.displays.entry(device_name.to_string()).or_default();
        entry.last_applied = Some(StoredRamp::from_ramp(ramp));
        self.state_dirty = false;
        save_ramp_state(&self.state);
    }

    /// Stage a ramp update in memory without hitting disk yet (flushed by `flush_ramp_state`).
    pub fn stage_last_applied(&mut self, device_name: &str, ramp: &GammaRamp) {
        let entry = self.state.displays.entry(device_name.to_string()).or_default();
        entry.last_applied = Some(StoredRamp::from_ramp(ramp));
        self.state_dirty = true;
    }

    /// Atomically flush any pending `ramp_state.json` update to disk.
    pub fn flush_ramp_state(&mut self) {
        if self.state_dirty {
            self.state_dirty = false;
            save_ramp_state(&self.state);
        }
    }

    pub fn clear_last_applied(&mut self, device_name: &str) {
        if let Some(entry) = self.state.displays.get_mut(device_name) {
            if entry.last_applied.take().is_some() {
                save_ramp_state(&self.state);
            }
        }
    }

    pub fn mag_available(&self) -> bool {
        self.mag_api.is_some()
    }

    pub fn mag_active(&self) -> bool {
        self.mag_initialized
    }

    pub fn current_ramp(&self) -> &GammaRamp {
        &self.current_ramp
    }

    pub fn current_matrix(&self) -> &ColorMatrix {
        &self.current_matrix
    }

    pub fn apply(
        &mut self,
        device_name: &str,
        ramp: &GammaRamp,
        matrix: &ColorMatrix,
    ) -> ApplyStatus {
        let gamma_ok = set_gamma_ramp(device_name, ramp);
        let gamma_msg = if gamma_ok {
            format!("LUT active on {device_name}")
        } else {
            format!(
                "Driver rejected LUT on {device_name} (check Windows Night Light / HDR / driver)"
            )
        };
        self.current_ramp = *ramp;

        let (matrix_active, matrix_msg) = self.apply_matrix(matrix);
        self.current_matrix = *matrix;

        ApplyStatus {
            gamma_ok,
            gamma_msg,
            matrix_active,
            matrix_msg,
        }
    }

    fn apply_matrix(&mut self, matrix: &ColorMatrix) -> (bool, String) {
        let is_id = is_identity_matrix(matrix);
        if is_id {
            if self.mag_initialized {
                if let Some(api) = &self.mag_api {
                    let _ = (api.set_color)(IDENTITY_MATRIX.as_ptr());
                    let _ = (api.uninit)();
                }
                self.mag_initialized = false;
            }
            return (false, "Color Matrix idle (zero overhead)".to_string());
        }

        let Some(api) = &self.mag_api else {
            return (
                false,
                "Magnification.dll unavailable (using gamma-only)".to_string(),
            );
        };

        if !self.mag_initialized {
            if (api.init)() == 0 {
                return (
                    false,
                    "MagInitialize failed (using gamma-only)".to_string(),
                );
            }
            self.mag_initialized = true;
        }

        if (api.set_color)(matrix.as_ptr()) != 0 {
            (true, "True Saturation Matrix active".to_string())
        } else {
            (false, "MagSetFullscreenColorEffect rejected".to_string())
        }
    }

    /// Restores the stored true original ramp for a single display and clears its `last_applied`.
    pub fn restore_display(&mut self, device_name: &str) {
        if let Some((_, ramp)) = self
            .original_ramps
            .iter()
            .find(|(name, _)| name == device_name)
            .cloned()
        {
            let _ = set_gamma_ramp(device_name, &ramp);
        }
        if let Some(entry) = self.state.displays.get_mut(device_name) {
            if entry.last_applied.take().is_some() {
                save_ramp_state(&self.state);
            }
        }
    }

    pub fn restore_all(&mut self) {
        let saved = self.original_ramps.clone();
        for (name, ramp) in saved {
            let _ = set_gamma_ramp(&name, &ramp);
            if let Some(entry) = self.state.displays.get_mut(&name) {
                entry.last_applied = None;
            }
        }
        save_ramp_state(&self.state);
        self.state_dirty = false;
        if self.mag_initialized {
            if let Some(api) = &self.mag_api {
                let _ = (api.set_color)(IDENTITY_MATRIX.as_ptr());
                let _ = (api.uninit)();
            }
            self.mag_initialized = false;
        }
        self.current_ramp = identity_ramp();
        self.current_matrix = IDENTITY_MATRIX;
    }

    pub fn reset_to_linear(&mut self, device_name: &str) -> ApplyStatus {
        let linear = identity_ramp();
        let st = self.apply(device_name, &linear, &IDENTITY_MATRIX);
        if st.gamma_ok {
            self.clear_last_applied(device_name);
        }
        st
    }
}

impl Drop for DisplayBackend {
    fn drop(&mut self) {
        // Ensure Magnification overlay is always cleaned up if still active on drop
        if self.mag_initialized {
            if let Some(api) = &self.mag_api {
                let _ = (api.set_color)(IDENTITY_MATRIX.as_ptr());
                let _ = (api.uninit)();
            }
            self.mag_initialized = false;
        }
    }
}

pub fn enumerate_displays() -> Vec<DisplayTarget> {
    let mut list = Vec::new();
    unsafe {
        let mut idx = 0u32;
        loop {
            let mut dd: DISPLAY_DEVICEW = std::mem::zeroed();
            dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(ptr::null(), idx, &mut dd, 0) == 0 {
                break;
            }
            idx += 1;
            if (dd.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) == 0 {
                continue;
            }
            let dev_name = utf16_array_to_string(&dd.DeviceName);
            let gpu_name = utf16_array_to_string(&dd.DeviceString);
            let is_primary = (dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE) != 0;
            list.push(DisplayTarget {
                device_name: dev_name,
                gpu_name,
                is_primary,
            });
        }
    }
    list.sort_by_key(|d| (!d.is_primary, d.device_name.clone()));
    list
}

/// Shared selected-display resolver used by both the GUI and CLI (`--apply`, `--reset`, `--dump-icm`).
pub fn select_display_name(selected: Option<&str>, displays: &[DisplayTarget]) -> String {
    if let Some(sel) = selected {
        if displays.iter().any(|d| d.device_name == sel) {
            return sel.to_string();
        }
    }
    displays
        .first()
        .map(|d| d.device_name.clone())
        .unwrap_or_else(|| "\\\\.\\DISPLAY1".to_string())
}

fn create_display_dc(device_name: &str) -> HDC {
    let driver: Vec<u16> = "DISPLAY".encode_utf16().chain(std::iter::once(0)).collect();
    let dev: Vec<u16> = device_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe { CreateDCW(driver.as_ptr(), dev.as_ptr(), ptr::null(), ptr::null()) }
}

pub fn get_gamma_ramp(device_name: &str) -> Option<GammaRamp> {
    let hdc = create_display_dc(device_name);
    if hdc.is_null() {
        return None;
    }
    let mut ramp = [[0u16; 256]; 3];
    let ok = unsafe { GetDeviceGammaRamp(hdc, ramp.as_mut_ptr() as *mut u16) };
    unsafe { DeleteDC(hdc) };
    if ok != 0 {
        Some(ramp)
    } else {
        None
    }
}

pub fn set_gamma_ramp(device_name: &str, ramp: &GammaRamp) -> bool {
    let hdc = create_display_dc(device_name);
    if hdc.is_null() {
        return false;
    }
    let ok = unsafe { SetDeviceGammaRamp(hdc, ramp.as_ptr() as *const u16) };
    unsafe { DeleteDC(hdc) };
    ok != 0
}

fn load_mag_api() -> Option<MagApi> {
    unsafe {
        let name: Vec<u16> = "Magnification.dll"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let lib = LoadLibraryW(name.as_ptr());
        if lib.is_null() {
            return None;
        }
        let p_init = GetProcAddress(lib, b"MagInitialize\0".as_ptr())?;
        let p_uninit = GetProcAddress(lib, b"MagUninitialize\0".as_ptr())?;
        let p_set = GetProcAddress(lib, b"MagSetFullscreenColorEffect\0".as_ptr())?;
        Some(MagApi {
            init: std::mem::transmute(p_init),
            uninit: std::mem::transmute(p_uninit),
            set_color: std::mem::transmute(p_set),
        })
    }
}

fn utf16_array_to_string(arr: &[u16]) -> String {
    let end = arr.iter().position(|&c| c == 0).unwrap_or(arr.len());
    OsString::from_wide(&arr[..end])
        .to_string_lossy()
        .into_owned()
}

// ---------- Legacy HKCU Run cleanup & Scheduled Task verification ----------

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APP_VALUE: &str = "SplendidRS";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduledTaskStatus {
    Ok,
    Missing,
    WrongPath,
}

/// Removes any leftover `SplendidRS` value from `HKCU\...\Run` (no admin required).
pub fn cleanup_legacy_run_entry() {
    unsafe {
        let mut hkey: HKEY = ptr::null_mut();
        let key_w: Vec<u16> = RUN_KEY.encode_utf16().chain(std::iter::once(0)).collect();
        if RegOpenKeyExW(HKEY_CURRENT_USER, key_w.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) != 0 {
            return;
        }
        let val_w: Vec<u16> = APP_VALUE.encode_utf16().chain(std::iter::once(0)).collect();
        let _ = RegDeleteValueW(hkey, val_w.as_ptr());
        RegCloseKey(hkey);
    }
}

fn xml_unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Pure parser comparing the `<Command>` element in `schtasks /Query /XML` output
/// against the currently running executable path.
pub fn parse_task_status_from_xml(xml: &str, current_exe: &str) -> ScheduledTaskStatus {
    let Some(start_tag) = xml.find("<Command>") else {
        return ScheduledTaskStatus::Missing;
    };
    let rest = &xml[start_tag + "<Command>".len()..];
    let Some(end_tag) = rest.find("</Command>") else {
        return ScheduledTaskStatus::Missing;
    };
    let raw_cmd = xml_unescape(rest[..end_tag].trim());
    let cmd = raw_cmd.trim_matches('"').trim();
    let cur = current_exe.trim_matches('"').trim();
    if cmd.is_empty() {
        ScheduledTaskStatus::Missing
    } else if cmd.eq_ignore_ascii_case(cur) {
        ScheduledTaskStatus::Ok
    } else {
        ScheduledTaskStatus::WrongPath
    }
}

fn decode_schtasks_output(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

/// Checks once whether the `SplendidRS` scheduled task exists and points to this exe.
/// Runs with `CREATE_NO_WINDOW` so no console flashes.
pub fn query_scheduled_task_status() -> ScheduledTaskStatus {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let Ok(current_exe) = std::env::current_exe() else {
        return ScheduledTaskStatus::Missing;
    };
    let cur_str = current_exe.to_string_lossy();
    let Ok(output) = std::process::Command::new("schtasks")
        .args(["/Query", "/TN", "SplendidRS", "/XML"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return ScheduledTaskStatus::Missing;
    };
    if !output.status.success() {
        return ScheduledTaskStatus::Missing;
    }
    let xml = decode_schtasks_output(&output.stdout);
    parse_task_status_from_xml(&xml, &cur_str)
}

/// Reads Windows theme preference matching LiteCleaner's `system_prefers_dark_mode()`.
pub fn system_prefers_dark_mode() -> bool {
    unsafe {
        let mut hkey: HKEY = ptr::null_mut();
        let key_w: Vec<u16> =
            "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
        if RegOpenKeyExW(HKEY_CURRENT_USER, key_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return true;
        }
        let val_w: Vec<u16> = "AppsUseLightTheme"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut dtype: u32 = 0;
        let mut val: u32 = 1;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let status = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            ptr::null_mut(),
            &mut dtype,
            &mut val as *mut u32 as *mut u8,
            &mut size,
        );
        RegCloseKey(hkey);
        if status == 0 && dtype == REG_DWORD {
            val == 0
        } else {
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scaled_ramp(b_scale: f32) -> GammaRamp {
        let mut r = identity_ramp();
        for i in 0..256 {
            r[2][i] = (r[2][i] as f32 * b_scale).round() as u16;
        }
        r
    }

    #[test]
    fn ramps_match_respects_tolerance() {
        let a = identity_ramp();
        let mut b = a;
        b[1][128] = b[1][128].saturating_add(200);
        assert!(ramps_match(&a, &b, RAMP_MATCH_TOLERANCE));
        b[1][128] = b[1][128].saturating_add(400);
        assert!(!ramps_match(&a, &b, RAMP_MATCH_TOLERANCE));
    }

    #[test]
    fn decide_original_keeps_stored_when_active_matches_last_applied() {
        let orig = scaled_ramp(0.98);
        let applied = scaled_ramp(0.85);
        let mut rounded = applied;
        rounded[2][255] = rounded[2][255].saturating_add(128);
        let chosen = decide_original_ramp(
            &rounded,
            Some(&orig),
            Some(&applied),
            None,
            RAMP_MATCH_TOLERANCE,
        );
        assert_eq!(chosen, orig);
    }

    #[test]
    fn decide_original_uses_linear_if_active_is_ours_but_no_original_stored() {
        let applied = scaled_ramp(0.82);
        let chosen = decide_original_ramp(
            &applied,
            None,
            Some(&applied),
            None,
            RAMP_MATCH_TOLERANCE,
        );
        assert_eq!(chosen, identity_ramp());
    }

    #[test]
    fn decide_original_captures_new_external_ramp() {
        let old_orig = identity_ramp();
        let last_applied = scaled_ramp(0.85);
        let external = scaled_ramp(0.70);
        let chosen = decide_original_ramp(
            &external,
            Some(&old_orig),
            Some(&last_applied),
            None,
            RAMP_MATCH_TOLERANCE,
        );
        assert_eq!(chosen, external);
    }

    #[test]
    fn decide_original_first_run_detects_matching_config_ramp_and_uses_linear() {
        let expected = scaled_ramp(0.948);
        let chosen = decide_original_ramp(
            &expected,
            None,
            None,
            Some(&expected),
            RAMP_MATCH_TOLERANCE,
        );
        assert_eq!(chosen, identity_ramp());
    }

    #[test]
    fn decide_original_first_run_preserves_unmatched_active_ramp() {
        let expected = scaled_ramp(0.948);
        let other = scaled_ramp(0.75);
        let chosen = decide_original_ramp(
            &other,
            None,
            None,
            Some(&expected),
            RAMP_MATCH_TOLERANCE,
        );
        assert_eq!(chosen, other);
    }

    #[test]
    fn stored_ramp_json_roundtrips() {
        let orig = scaled_ramp(0.948);
        let mut file = RampStateFile::default();
        file.displays.insert(
            "\\\\.\\DISPLAY1".to_string(),
            DisplayRampEntry {
                original: Some(StoredRamp::from_ramp(&identity_ramp())),
                last_applied: Some(StoredRamp::from_ramp(&orig)),
            },
        );
        let json = serde_json::to_string(&file).unwrap();
        let parsed: RampStateFile = serde_json::from_str(&json).unwrap();
        let entry = parsed.displays.get("\\\\.\\DISPLAY1").unwrap();
        assert_eq!(entry.original.as_ref().unwrap().to_ramp().unwrap(), identity_ramp());
        assert_eq!(entry.last_applied.as_ref().unwrap().to_ramp().unwrap(), orig);
    }

    #[test]
    fn parse_task_status_matches_missing_ok_and_wrong_path() {
        assert_eq!(
            parse_task_status_from_xml("", "C:\\App\\SplendidRS.exe"),
            ScheduledTaskStatus::Missing
        );
        let xml = r#"<Task><Actions><Exec><Command>C:\Apps &amp; Tools\SplendidRS.exe</Command><Arguments>--restore</Arguments></Exec></Actions></Task>"#;
        assert_eq!(
            parse_task_status_from_xml(xml, "c:\\apps & tools\\splendidrs.exe"),
            ScheduledTaskStatus::Ok
        );
        assert_eq!(
            parse_task_status_from_xml(xml, "C:\\Other\\SplendidRS.exe"),
            ScheduledTaskStatus::WrongPath
        );
        let quoted = r#"<Task><Actions><Exec><Command>"C:\Apps\SplendidRS.exe"</Command></Exec></Actions></Task>"#;
        assert_eq!(
            parse_task_status_from_xml(quoted, "C:\\Apps\\SplendidRS.exe"),
            ScheduledTaskStatus::Ok
        );
    }
}

/// Applies Windows 10/11 immersive dark/light mode to the native window titlebar via dwmapi.dll.
pub fn apply_dwm_titlebar_theme(is_dark: bool) {
    use windows_sys::Win32::Foundation::{FreeLibrary, HWND};

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> HWND;
    }

    let title_w: Vec<u16> = "SplendidRS"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let dll_w: Vec<u16> = "dwmapi.dll"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let hwnd = FindWindowW(ptr::null(), title_w.as_ptr());
        if hwnd.is_null() {
            return;
        }
        let lib = LoadLibraryW(dll_w.as_ptr());
        if lib.is_null() {
            return;
        }
        if let Some(proc) = GetProcAddress(lib, b"DwmSetWindowAttribute\0".as_ptr()) {
            let set_attr: extern "system" fn(HWND, u32, *const i32, u32) -> i32 =
                std::mem::transmute(proc);
            let val: i32 = if is_dark { 1 } else { 0 };
            // 20 = DWMWA_USE_IMMERSIVE_DARK_MODE (Win11 / Win10 20H1+), fallback 19 for older Win10
            let hr = set_attr(hwnd, 20, &val, 4);
            if hr != 0 {
                let _ = set_attr(hwnd, 19, &val, 4);
            }
        }
        FreeLibrary(lib);
    }
}

/// Returns the Windows display device name (e.g. `\\.\DISPLAY1`) currently hosting the
/// SplendidRS window, so A/B preview knows whether hardware correction is active on it.
pub fn window_display_name() -> Option<String> {
    use windows_sys::Win32::Foundation::HWND;

    #[repr(C)]
    struct MonitorInfoExW {
        cb_size: u32,
        rc_monitor: [i32; 4],
        rc_work: [i32; 4],
        dw_flags: u32,
        sz_device: [u16; 32],
    }

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> HWND;
        fn MonitorFromWindow(hwnd: HWND, dw_flags: u32) -> isize;
        fn GetMonitorInfoW(hmonitor: isize, lpmi: *mut MonitorInfoExW) -> i32;
    }

    const MONITOR_DEFAULTTONEAREST: u32 = 2;
    let title_w: Vec<u16> = "SplendidRS"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let hwnd = FindWindowW(ptr::null(), title_w.as_ptr());
        if hwnd.is_null() {
            return None;
        }
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if hmon == 0 {
            return None;
        }
        let mut info: MonitorInfoExW = std::mem::zeroed();
        info.cb_size = std::mem::size_of::<MonitorInfoExW>() as u32;
        if GetMonitorInfoW(hmon, &mut info) == 0 {
            return None;
        }
        Some(utf16_array_to_string(&info.sz_device))
    }
}
