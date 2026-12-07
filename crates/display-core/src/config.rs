//! Конфигурация приложения Egoist Display и безопасная JSON-сериализация.

use crate::schedule::{EyeCareConfig, ScheduleConfig, EYE_CARE_MAX_PCT};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// Режим размещения в системной панели Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DisplayMode {
    /// Встроенный компактный виджет слева от Egoist Battery / системного трея.
    #[default]
    TaskbarWidget,
    /// Только значок в системном трее.
    TrayOnly,
}

/// Сохраняемые настройки пользователя.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub display_mode: DisplayMode,
    pub linked: bool,
    pub wheel_step: u8,
    pub hidden_keys: BTreeSet<String>,
    pub schedule: ScheduleConfig,
    pub eye_care: EyeCareConfig,
    /// Базовая яркость каждого монитора для плавного расписания (ключ -> 0..=100).
    pub base_brightness: BTreeMap<String, u8>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            display_mode: DisplayMode::TaskbarWidget,
            linked: false,
            wheel_step: 5,
            hidden_keys: BTreeSet::new(),
            schedule: ScheduleConfig::default(),
            eye_care: EyeCareConfig::default(),
            base_brightness: BTreeMap::new(),
        }
    }
}

impl AppConfig {
    /// Загружает настройки из JSON; при отсутствии или повреждении возвращает значения по умолчанию.
    pub fn load_or_default(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut cfg = serde_json::from_str::<Self>(&raw).unwrap_or_default();
        cfg.wheel_step = cfg.wheel_step.clamp(1, 25);
        cfg.eye_care.strength_pct = cfg.eye_care.strength_pct.clamp(1, EYE_CARE_MAX_PCT);
        cfg
    }

    /// Атомарно сохраняет настройки в JSON.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Переключает видимость монитора в виджете панели задач.
    pub fn toggle_hidden(&mut self, key: &str) -> bool {
        if self.hidden_keys.contains(key) {
            self.hidden_keys.remove(key);
            false
        } else {
            self.hidden_keys.insert(key.to_string());
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_broken_json_fallback() {
        let dir = std::env::temp_dir().join("egoist_display_cfg_test");
        let _ = fs::remove_dir_all(&dir);
        let cfg_path = dir.join("config.json");

        let mut cfg = AppConfig {
            display_mode: DisplayMode::TrayOnly,
            linked: true,
            wheel_step: 10,
            hidden_keys: BTreeSet::new(),
            schedule: ScheduleConfig {
                enabled: true,
                ..ScheduleConfig::default()
            },
            eye_care: EyeCareConfig {
                enabled: true,
                strength_pct: 10,
                only_at_night: false,
            },
            base_brightness: BTreeMap::from([("XMI27B2:UID4357".to_string(), 12)]),
        };
        assert!(cfg.toggle_hidden("XMI27B1:UID4355"));
        cfg.save(&cfg_path).expect("сохранение должно пройти");

        let loaded = AppConfig::load_or_default(&cfg_path);
        assert_eq!(loaded, cfg);

        fs::write(&cfg_path, "{broken").unwrap();
        assert_eq!(AppConfig::load_or_default(&cfg_path), AppConfig::default());

        let _ = fs::remove_dir_all(&dir);
    }
}
