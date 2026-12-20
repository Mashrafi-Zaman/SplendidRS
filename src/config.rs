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

pub fn parse_config(text: &str) -> AppConfig {
    let mut cfg: AppConfig = serde_json::from_str(text).unwrap_or_default();
    if cfg.mode == SplendidMode::Srgb {
        cfg.mode = SplendidMode::Normal;
    }
    cfg
}

pub fn load_config() -> AppConfig {
    let Some(path) = config_path() else {
        return AppConfig::default();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return AppConfig::default();
    };
    parse_config(&text)
}

pub fn save_config(cfg: &AppConfig) {
    let Some(path) = config_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(path, json);
    }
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
}
