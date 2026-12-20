use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::ptr;

use windows_sys::Win32::Graphics::Gdi::{
    CreateDCW, DeleteDC, EnumDisplayDevicesW, DISPLAY_DEVICEW,
    DISPLAY_DEVICE_ATTACHED_TO_DESKTOP, DISPLAY_DEVICE_PRIMARY_DEVICE, HDC,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_SZ,
};

use crate::color::{identity_ramp, is_identity_matrix, ColorMatrix, GammaRamp, IDENTITY_MATRIX};

#[link(name = "gdi32")]
extern "system" {
    fn GetDeviceGammaRamp(hdc: HDC, lp_ramp: *mut u16) -> i32;
    fn SetDeviceGammaRamp(hdc: HDC, lp_ramp: *const u16) -> i32;
}

#[derive(Debug, Clone)]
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
    mag_api: Option<MagApi>,
    mag_initialized: bool,
    current_ramp: GammaRamp,
    current_matrix: ColorMatrix,
}

impl DisplayBackend {
    pub fn new() -> Self {
        let mut original_ramps = Vec::new();
        for target in enumerate_displays() {
            if let Some(ramp) = get_gamma_ramp(&target.device_name) {
                original_ramps.push((target.device_name, ramp));
            }
        }
        let mag_api = load_mag_api();
        Self {
            original_ramps,
            mag_api,
            mag_initialized: false,
            current_ramp: identity_ramp(),
            current_matrix: IDENTITY_MATRIX,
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

    pub fn restore_all(&mut self) {
        let saved = self.original_ramps.clone();
        for (name, ramp) in saved {
            let _ = set_gamma_ramp(&name, &ramp);
        }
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
        self.apply(device_name, &linear, &IDENTITY_MATRIX)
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

// ---------- Windows Startup (HKCU\Software\Microsoft\Windows\CurrentVersion\Run) ----------

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APP_VALUE: &str = "SplendidRS";

pub fn is_autostart_enabled() -> bool {
    unsafe {
        let mut hkey: HKEY = ptr::null_mut();
        let key_w: Vec<u16> = RUN_KEY.encode_utf16().chain(std::iter::once(0)).collect();
        if RegOpenKeyExW(HKEY_CURRENT_USER, key_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let val_w: Vec<u16> = APP_VALUE.encode_utf16().chain(std::iter::once(0)).collect();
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
        RegCloseKey(hkey);
        status == 0 && size > 0
    }
}

pub fn set_autostart(enable: bool) -> Result<(), String> {
    unsafe {
        let mut hkey: HKEY = ptr::null_mut();
        let key_w: Vec<u16> = RUN_KEY.encode_utf16().chain(std::iter::once(0)).collect();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            key_w.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        ) != 0
        {
            return Err("Could not open HKCU Run registry key".to_string());
        }
        let val_w: Vec<u16> = APP_VALUE.encode_utf16().chain(std::iter::once(0)).collect();
        let status = if enable {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Failed to locate exe: {e}"))?;
            let cmd = format!("\"{}\" --apply", exe.display());
            let data_w: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
            RegSetValueExW(
                hkey,
                val_w.as_ptr(),
                0,
                REG_SZ,
                data_w.as_ptr() as *const u8,
                (data_w.len() * 2) as u32,
            )
        } else {
            RegDeleteValueW(hkey, val_w.as_ptr())
        };
        RegCloseKey(hkey);
        if status == 0 || (!enable && status == 2) {
            Ok(())
        } else {
            Err(format!("Registry update failed (code {status})"))
        }
    }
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
