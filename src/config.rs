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
    /// Keep gamma LUT active after closing the app (default: false -> stays active!)
    pub restore_on_exit: bool,
    pub selected_display: Option<String>,
    #[serde(default = "default_builtin_profile")]
    pub builtin_profile_id: String,
    pub custom_icm_path: Option<String>,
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
            restore_on_exit: false,
            selected_display: None,
            builtin_profile_id: default_builtin_profile(),
            custom_icm_path: None,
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

pub fn load_config() -> AppConfig {
    let Some(path) = config_path() else {
        return AppConfig::default();
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return AppConfig::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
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
