use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::color::{ColorParams, SplendidMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    Light,
    Dark,
    System,
}

impl Default for ThemeMode {
    fn default() -> Self {
        ThemeMode::System
    }
}

fn default_builtin_profile() -> String {
    "e590".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub theme_mode: ThemeMode,
    pub mode: SplendidMode,
    /// 0..=4 (displayed as Level 1..=5)
    pub eye_care_level: u8,
    /// 0.0..=1.0
    pub vivid_intensity: f32,
    pub normal_calibrated: bool,
    pub use_color_matrix: bool,
    pub smooth_transitions: bool,
    pub apply_on_startup: bool,
    /// Whether colour correction is currently enabled (persisted across launches).
    #[serde(default = "default_true")]
    pub correction_enabled: bool,
    /// Whether the scheduled task (`--restore`) should reapply colours after sign-in/wake/unlock.
    #[serde(default = "default_true")]
    pub auto_restore: bool,
    /// Keep gamma LUT active after closing the app (default: false -> stays active!)
    pub restore_on_exit: bool,
    pub selected_display: Option<String>,
    #[serde(default = "default_builtin_profile")]
    pub builtin_profile_id: String,
    pub custom_icm_path: Option<String>,
    pub custom_icm_hwid: Option<String>,
    pub manual: ColorParams,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::System,
            mode: SplendidMode::Normal,
            eye_care_level: 2,
            vivid_intensity: 0.65,
            normal_calibrated: true,
            use_color_matrix: true,
            smooth_transitions: true,
            apply_on_startup: true,
            correction_enabled: true,
            auto_restore: true,
            restore_on_exit: false,
            selected_display: None,
            builtin_profile_id: default_builtin_profile(),
            custom_icm_path: None,
            custom_icm_hwid: None,
            manual: ColorParams {
                cct_kelvin: 6500.0,
                gamma: 1.0,
                contrast: 0.0,
                brightness: 0.0,
                rgb_gain: [1.0, 1.0, 1.0],
                saturation: 1.0,
                black_anchor: 0.0,
            },
        }
    }
}

pub fn config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("SplendidRS").join("config.json"))
}

fn config_backup_path(path: &std::path::Path) -> PathBuf {
    path.with_file_name("config.backup.json")
}

fn config_bad_path(path: &std::path::Path) -> PathBuf {
    path.with_file_name("config.bad.json")
}

/// Strictly parses a config JSON string, migrating legacy `Srgb` mode to `Normal`.
pub fn parse_config_strict(text: &str) -> Result<AppConfig, serde_json::Error> {
    let mut cfg: AppConfig = serde_json::from_str(text)?;
    if cfg.mode == SplendidMode::Srgb {
        cfg.mode = SplendidMode::Normal;
    }
    Ok(cfg)
}

#[cfg(test)]
pub fn parse_config(text: &str) -> AppConfig {
    parse_config_strict(text).unwrap_or_default()
}

pub fn load_config_from(path: &std::path::Path) -> AppConfig {
    let backup = config_backup_path(path);
    match std::fs::read_to_string(path) {
        Ok(text) => match parse_config_strict(&text) {
            Ok(cfg) => return cfg,
            Err(_) => {
                // Preserve damaged file for inspection before falling back to backup.
                let bad = config_bad_path(path);
                let _ = std::fs::remove_file(&bad);
                let _ = std::fs::rename(path, &bad);
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Ok(btext) = std::fs::read_to_string(&backup) {
                if let Ok(cfg) = parse_config_strict(&btext) {
                    return cfg;
                }
            }
            return AppConfig::default();
        }
        Err(_) => {
            let bad = config_bad_path(path);
            let _ = std::fs::remove_file(&bad);
            let _ = std::fs::rename(path, &bad);
        }
    }

    if let Ok(btext) = std::fs::read_to_string(&backup) {
        if let Ok(cfg) = parse_config_strict(&btext) {
            return cfg;
        }
    }
    AppConfig::default()
}

pub fn load_config() -> AppConfig {
    let Some(path) = config_path() else {
        return AppConfig::default();
    };
    load_config_from(&path)
}

/// Atomically writes `data` to `path` via a sibling temp file and replace.
pub fn atomic_write_bytes(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        "{}.tmp.{}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    {
        let mut f = std::fs::File::create(&tmp_path)?;
        f.write_all(data)?;
        let _ = f.sync_all();
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn MoveFileExW(
                lp_existing_file_name: *const u16,
                lp_new_file_name: *const u16,
                dw_flags: u32,
            ) -> i32;
        }
        const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
        const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
        let from_w: Vec<u16> = tmp_path
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let to_w: Vec<u16> = path
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let ok = unsafe {
            MoveFileExW(
                from_w.as_ptr(),
                to_w.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    #[cfg(not(windows))]
    {
        if let Err(e) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(e);
        }
        Ok(())
    }
}

pub fn save_config_to(path: &std::path::Path, cfg: &AppConfig) {
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let bytes = json.as_bytes();
        // Keep config.backup.json as a copy of the last valid saved config.
        let _ = atomic_write_bytes(path, bytes);
        let backup = config_backup_path(path);
        let _ = atomic_write_bytes(&backup, bytes);
    }
}

pub fn save_config(cfg: &AppConfig) {
    let Some(path) = config_path() else {
        return;
    };
    save_config_to(&path, cfg);
}

/// Pure decision function for `--restore` (scheduled task).
/// Returns `true` only when correction is enabled, auto-restore is enabled,
/// and the user has not enabled `restore_on_exit`.
pub fn should_auto_restore(cfg: &AppConfig) -> bool {
    cfg.correction_enabled && cfg.auto_restore && !cfg.restore_on_exit
}

/// Returns whether a configured custom ICM belongs to `panel`.
/// Old configs without `custom_icm_hwid` only apply the custom ICM to B156HAN02.1.
pub fn custom_icm_applies_to(custom_hwid: Option<&str>, panel: &crate::edid::PanelInfo) -> bool {
    match custom_hwid {
        Some(hwid) if !hwid.is_empty() => panel.hardware_id.eq_ignore_ascii_case(hwid),
        _ => panel.is_b156han02_1(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edid::PanelInfo;

    #[test]
    fn old_config_without_custom_icm_hwid_loads_and_scopes_to_b156() {
        let old_json = r#"{
            "theme_mode": "Dark",
            "mode": "Normal",
            "custom_icm_path": "C:\\profiles\\mine.icm"
        }"#;
        let cfg: AppConfig = serde_json::from_str(old_json).expect("old config must load");
        assert_eq!(cfg.custom_icm_path.as_deref(), Some("C:\\profiles\\mine.icm"));
        assert!(cfg.custom_icm_hwid.is_none());

        let b156 = PanelInfo::b156han02_1_fallback();
        let mut ext = PanelInfo::unknown("\\\\.\\DISPLAY2");
        ext.hardware_id = "DEL40A1".to_string();

        assert!(custom_icm_applies_to(cfg.custom_icm_hwid.as_deref(), &b156));
        assert!(!custom_icm_applies_to(cfg.custom_icm_hwid.as_deref(), &ext));
        assert!(custom_icm_applies_to(Some("del40a1"), &ext));
        assert!(!custom_icm_applies_to(Some("DEL40A1"), &b156));
    }

    #[test]
    fn saved_srgb_mode_migrates_to_normal_and_preserves_other_settings() {
        let old_json = r#"{
            "theme_mode": "Light",
            "mode": "Srgb",
            "eye_care_level": 4,
            "vivid_intensity": 0.42,
            "builtin_profile_id": "gf63_9sc",
            "smooth_transitions": false
        }"#;
        let cfg = parse_config(old_json);
        assert_eq!(cfg.mode, SplendidMode::Normal);
        assert_eq!(cfg.theme_mode, ThemeMode::Light);
        assert_eq!(cfg.eye_care_level, 4);
        assert!((cfg.vivid_intensity - 0.42).abs() < 1e-5);
        assert_eq!(cfg.builtin_profile_id, "gf63_9sc");
        assert!(!cfg.smooth_transitions);
        assert!(cfg.correction_enabled);
        assert!(cfg.auto_restore);
    }

    #[test]
    fn should_auto_restore_checks_all_three_flags() {
        let mut cfg = AppConfig::default();
        assert!(should_auto_restore(&cfg));

        cfg.correction_enabled = false;
        assert!(!should_auto_restore(&cfg));

        cfg.correction_enabled = true;
        cfg.auto_restore = false;
        assert!(!should_auto_restore(&cfg));

        cfg.auto_restore = true;
        cfg.restore_on_exit = true;
        assert!(!should_auto_restore(&cfg));
    }

    #[test]
    fn atomic_write_bytes_creates_and_replaces_without_temp_leftover() {
        let dir = std::env::temp_dir().join(format!("splendidrs_atomic_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let target = dir.join("config.json");
        atomic_write_bytes(&target, b"{\"v\":1}").expect("first write");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "{\"v\":1}");
        atomic_write_bytes(&target, b"{\"v\":2}").expect("replace write");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "{\"v\":2}");
        let entries: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(entries.len(), 1, "expected no leftover temp files");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_config_valid_damaged_with_backup_and_both_damaged() {
        let dir = std::env::temp_dir().join(format!("splendidrs_backup_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg_path = dir.join("config.json");
        let backup_path = dir.join("config.backup.json");
        let bad_path = dir.join("config.bad.json");

        // 1. Valid config loads and save updates backup
        let mut orig = AppConfig::default();
        orig.eye_care_level = 4;
        orig.builtin_profile_id = "gf63_9sc".to_string();
        save_config_to(&cfg_path, &orig);
        assert!(backup_path.exists());
        let loaded = load_config_from(&cfg_path);
        assert_eq!(loaded.eye_care_level, 4);
        assert_eq!(loaded.builtin_profile_id, "gf63_9sc");

        // 2. Damaged config.json with good backup -> renames to config.bad.json & loads backup
        std::fs::write(&cfg_path, "{ not valid json !!!").unwrap();
        let recovered = load_config_from(&cfg_path);
        assert!(bad_path.exists(), "damaged config should be renamed to config.bad.json");
        assert!(!cfg_path.exists());
        assert_eq!(recovered.eye_care_level, 4);
        assert_eq!(recovered.builtin_profile_id, "gf63_9sc");

        // 3. Both damaged -> returns defaults and renames damaged config.json
        std::fs::write(&cfg_path, "{{{broken").unwrap();
        std::fs::write(&backup_path, "}}}also broken").unwrap();
        let def = load_config_from(&cfg_path);
        assert!(bad_path.exists());
        assert_eq!(def.eye_care_level, AppConfig::default().eye_care_level);
        assert_eq!(def.builtin_profile_id, "e590");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
