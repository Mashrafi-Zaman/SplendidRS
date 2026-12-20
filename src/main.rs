#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod color;
mod config;
mod display;
mod edid;
mod icc;
mod preview;
mod ui;

use std::path::PathBuf;

use eframe::egui;

use crate::app::SplendidApp;
use crate::color::{build_color_matrix, build_gamma_ramp, compose_ramp, effective_params, SplendidMode};
use crate::config::{
    custom_icm_applies_to, load_config, load_config_with_status, save_config, should_auto_restore,
    AppConfig,
};
use crate::display::{enumerate_displays, select_display_name, DisplayBackend};
use crate::edid::{detect_system, PanelInfo, SystemInfo};
use crate::icc::{build_icc_profile, load_builtin_vcgt, parse_icc_vcgt, save_icc_profile};
use crate::preview::build_app_icon_rgba;

fn compute_ramp_for_display(
    cfg: &AppConfig,
    system: &SystemInfo,
    dev: &str,
    mode: SplendidMode,
) -> (PanelInfo, [[u16; 256]; 3], [f32; 25]) {
    let p = system
        .panel_for_display(dev)
        .cloned()
        .unwrap_or_else(|| PanelInfo::unknown(dev));
    let base_vcgt = if cfg.normal_calibrated {
        let custom = if custom_icm_applies_to(cfg.custom_icm_hwid.as_deref(), &p) {
            cfg.custom_icm_path
                .as_ref()
                .and_then(|path| std::fs::read(path).ok())
                .and_then(|b| parse_icc_vcgt(&b))
        } else {
            None
        };
        custom.or_else(|| {
            if p.is_b156han02_1() {
                load_builtin_vcgt(&cfg.builtin_profile_id).map(|(r, _, _)| r)
            } else {
                None
            }
        })
    } else {
        None
    };
    let params = effective_params(
        mode,
        cfg.eye_care_level,
        cfg.vivid_intensity,
        cfg.normal_calibrated,
        false,
        base_vcgt.is_some(),
        &cfg.manual,
        &p,
    );
    let ramp = compose_ramp(base_vcgt.as_ref(), &build_gamma_ramp(&params));
    // Skip Magnification API matrix in one-shot commands since Windows clears it on process exit.
    let mat = build_color_matrix(&params, false);
    (p, ramp, mat)
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let system = detect_system();
    let (cfg, cfg_migrated) = load_config_with_status();

    if args.iter().any(|a| a == "--version") {
        println!("SplendidRS {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    if args.iter().any(|a| a == "--info") {
        let displays = enumerate_displays();
        let dev = select_display_name(cfg.selected_display.as_deref(), &displays);
        let p = system
            .panel_for_display(&dev)
            .cloned()
            .unwrap_or_else(|| PanelInfo::unknown(&dev));
        println!("Display: {dev}");
        println!("Laptop: {} {}", system.manufacturer, system.model);
        println!("GPUs: {}", system.gpus.join(", "));
        println!("Panel: {} ({})", p.model_name, p.hardware_id);
        println!(
            "Resolution: {}x{} @ {:.2} Hz ({}-bit)",
            p.width_px, p.height_px, p.refresh_hz, p.bit_depth
        );
        println!(
            "Primaries: R({:.4},{:.4}) G({:.4},{:.4}) B({:.4},{:.4}) W({:.4},{:.4})",
            p.red.x, p.red.y, p.green.x, p.green.y, p.blue.x, p.blue.y, p.white.x, p.white.y
        );
        println!(
            "sRGB: {:.1}% coverage ({:.1}% area), CCT {:.0}K",
            p.srgb_coverage_pct, p.srgb_area_pct, p.native_cct_k
        );
        println!(
            "ASUS Splendid ICM key: {}",
            p.splendid_icm_filename(&system.model, "8086")
        );
        return Ok(());
    }

    if let Some(pos) = args.iter().position(|a| a == "--dump-icm") {
        let displays = enumerate_displays();
        let dev = select_display_name(cfg.selected_display.as_deref(), &displays);
        let p = system
            .panel_for_display(&dev)
            .cloned()
            .unwrap_or_else(|| PanelInfo::unknown(&dev));
        let base_vcgt = if cfg.normal_calibrated {
            let custom = if custom_icm_applies_to(cfg.custom_icm_hwid.as_deref(), &p) {
                cfg.custom_icm_path
                    .as_ref()
                    .and_then(|path| std::fs::read(path).ok())
                    .and_then(|b| parse_icc_vcgt(&b))
            } else {
                None
            };
            custom.or_else(|| {
                if p.is_b156han02_1() {
                    load_builtin_vcgt(&cfg.builtin_profile_id).map(|(r, _, _)| r)
                } else {
                    None
                }
            })
        } else {
            None
        };
        let params = effective_params(
            SplendidMode::Normal,
            cfg.eye_care_level,
            cfg.vivid_intensity,
            cfg.normal_calibrated,
            false,
            base_vcgt.is_some(),
            &cfg.manual,
            &p,
        );
        let ramp = compose_ramp(base_vcgt.as_ref(), &build_gamma_ramp(&params));
        let bytes = build_icc_profile(&p, &system.model, "Normal", &ramp);
        let out_path = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(p.splendid_icm_filename(&system.model, "8086")));
        match save_icc_profile(&out_path, &bytes) {
            Ok(()) => println!("Wrote {} ({} bytes)", out_path.display(), bytes.len()),
            Err(e) => eprintln!("Failed to write ICM: {e}"),
        }
        return Ok(());
    }

    if args.iter().any(|a| a == "--reset") {
        let displays = enumerate_displays();
        let dev = select_display_name(cfg.selected_display.as_deref(), &displays);
        let mut backend = DisplayBackend::new(Some(&dev), None);
        let st = backend.reset_to_linear(&dev);
        println!("{}", st.gamma_msg);
        return Ok(());
    }

    if args.iter().any(|a| a == "--apply") {
        let displays = enumerate_displays();
        let dev = select_display_name(cfg.selected_display.as_deref(), &displays);
        let (_, ramp, mat) = compute_ramp_for_display(&cfg, &system, &dev, cfg.mode);
        let mut backend = DisplayBackend::new(Some(&dev), Some(&ramp));
        let st = backend.apply(&dev, &ramp, &mat);
        if st.gamma_ok {
            backend.record_last_applied(&dev, &ramp);
        }
        println!("{}", st.gamma_msg);
        return Ok(());
    }

    if args.iter().any(|a| a == "--restore") {
        if !should_auto_restore(&cfg) || is_gui_instance_running() {
            return Ok(());
        }
        let displays = enumerate_displays();
        let dev = select_display_name(cfg.selected_display.as_deref(), &displays);
        let (_, ramp, mat) = compute_ramp_for_display(&cfg, &system, &dev, cfg.mode);
        let mut backend = DisplayBackend::new(Some(&dev), Some(&ramp));
        let st = backend.apply(&dev, &ramp, &mat);
        if st.gamma_ok {
            backend.record_last_applied(&dev, &ramp);
        }

        // Wait 15 seconds (drivers may reset LUT right after logon/wake/unlock), then reapply.
        std::thread::sleep(std::time::Duration::from_secs(15));
        let cfg2 = load_config();
        if !should_auto_restore(&cfg2) || is_gui_instance_running() {
            return Ok(());
        }
        let displays2 = enumerate_displays();
        let dev2 = select_display_name(cfg2.selected_display.as_deref(), &displays2);
        if !dev2.eq_ignore_ascii_case(&dev) {
            return Ok(());
        }
        let (_, ramp2, mat2) = compute_ramp_for_display(&cfg2, &system, &dev2, cfg2.mode);
        let st2 = backend.apply(&dev2, &ramp2, &mat2);
        if st2.gamma_ok {
            backend.record_last_applied(&dev2, &ramp2);
        }
        return Ok(());
    }

    // Allow only one GUI instance (CLI commands above still run while GUI is open).
    let _instance_guard = match acquire_single_gui_instance() {
        Some(guard) => guard,
        None => {
            focus_existing_window();
            return Ok(());
        }
    };

    if cfg_migrated {
        save_config(&cfg);
    }

    let icon_rgba = build_app_icon_rgba(32);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SplendidRS")
            .with_inner_size([840.0, 640.0])
            .with_min_inner_size([720.0, 560.0])
            .with_icon(egui::IconData {
                rgba: icon_rgba,
                width: 32,
                height: 32,
            }),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "SplendidRS",
        options,
        Box::new(move |cc| Ok(Box::new(SplendidApp::new(cc, cfg, system)))),
    )
}

struct InstanceGuard(Option<windows_sys::Win32::Foundation::HANDLE>);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if let Some(h) = self.0 {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
    }
}

const GUI_INSTANCE_MUTEX_NAME: &str = "Local\\SplendidRS_GUI_SingleInstance_Mutex";

fn is_gui_instance_running() -> bool {
    use windows_sys::Win32::Foundation::HANDLE;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenMutexW(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            lp_name: *const u16,
        ) -> HANDLE;
    }

    const SYNCHRONIZE: u32 = 0x0010_0000;
    let name: Vec<u16> = GUI_INSTANCE_MUTEX_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZE, 0, name.as_ptr());
        if !handle.is_null() {
            windows_sys::Win32::Foundation::CloseHandle(handle);
            true
        } else {
            false
        }
    }
}

fn acquire_single_gui_instance() -> Option<InstanceGuard> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE};

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(
            lp_mutex_attributes: *const std::ffi::c_void,
            b_initial_owner: i32,
            lp_name: *const u16,
        ) -> HANDLE;
    }

    let name: Vec<u16> = GUI_INSTANCE_MUTEX_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if handle.is_null() {
            return Some(InstanceGuard(None));
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            windows_sys::Win32::Foundation::CloseHandle(handle);
            return None;
        }
        Some(InstanceGuard(Some(handle)))
    }
}

fn focus_existing_window() {
    use windows_sys::Win32::Foundation::HWND;

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> HWND;
        fn ShowWindow(hwnd: HWND, n_cmd_show: i32) -> i32;
        fn SetForegroundWindow(hwnd: HWND) -> i32;
    }

    const SW_RESTORE: i32 = 9;
    let title_w: Vec<u16> = "SplendidRS"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title_w.as_ptr());
        if !hwnd.is_null() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}
