//! Чистые модели мониторов, нормализация яркости и парсинг идентификаторов без зависимостей от ОС.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Физический интерфейс подключения монитора.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectionKind {
    DisplayPort,
    Hdmi,
    Internal,
    Other,
}

impl ConnectionKind {
    /// Короткое русскоязычное обозначение интерфейса.
    pub fn label_ru(self) -> &'static str {
        match self {
            Self::DisplayPort => "DP",
            Self::Hdmi => "HDMI",
            Self::Internal => "Встроенный",
            Self::Other => "Экран",
        }
    }
}

/// Снимок состояния одного активного монитора.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorSnapshot {
    pub key: String,
    pub device_name: String,
    pub hardware_id: String,
    pub name: String,
    pub is_primary: bool,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub connection: ConnectionKind,
    pub brightness: Option<u8>,
    pub contrast: Option<u8>,
    pub hdr_supported: bool,
    pub hdr_enabled: bool,
    pub ddc_ok: bool,
    pub hidden: bool,
}

impl MonitorSnapshot {
    /// Портретная ли ориентация экрана.
    pub fn is_portrait(&self) -> bool {
        self.height > self.width
    }

    /// Краткая строка яркости для панели задач и ползунка.
    pub fn short_percent_text(&self) -> String {
        self.brightness
            .map_or_else(|| "—".to_string(), |v| format!("{v}%"))
    }

    /// Компактная строка разрешения и герцовки.
    pub fn resolution_text(&self) -> String {
        if self.refresh_hz > 0 {
            format!("{}×{} · {} Гц", self.width, self.height, self.refresh_hz)
        } else {
            format!("{}×{}", self.width, self.height)
        }
    }
}

/// Подставляет понятное имя модели по PnP Hardware ID (если EDID отдаёт общее имя).
pub fn map_known_model_name(hardware_id: &str, edid_name: &str) -> String {
    let hw = hardware_id.trim();
    match hw.to_ascii_uppercase().as_str() {
        "XMI27B1" => return "Xiaomi G Pro 27i".to_string(),
        "XMI27B2" => return "Xiaomi G27Qi".to_string(),
        _ => {}
    }
    let edid = edid_name.trim();
    if !edid.is_empty() {
        edid.to_string()
    } else if !hw.is_empty() {
        hw.to_string()
    } else {
        "Монитор".to_string()
    }
}

/// Делает имена уникальными, если к ПК подключено два одинаковых монитора (`#1`, `#2`).
pub fn disambiguate_names(monitors: &mut [MonitorSnapshot]) {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for m in monitors.iter() {
        *counts.entry(m.name.clone()).or_insert(0) += 1;
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    for m in monitors.iter_mut() {
        if counts.get(&m.name).copied().unwrap_or(0) > 1 {
            let idx = seen.entry(m.name.clone()).or_insert(0);
            *idx += 1;
            m.name = format!("{} #{}", m.name, *idx);
        }
    }
}

/// Извлекает `(hardware_id, stable_key)` из Win32 пути `\\?\DISPLAY#XMI27B2#5&3b837018&0&UID4357#{...}`.
pub fn parse_hardware_key_from_device_path(path: &str) -> (String, String) {
    let clean = path.trim();
    let parts: Vec<&str> = clean.split('#').collect();
    if parts.len() >= 3 {
        let hw = parts[1].trim().to_string();
        let instance = parts[2].trim();
        let uid_part = instance
            .rsplit('&')
            .next()
            .filter(|s| s.starts_with("UID"))
            .unwrap_or(instance);
        let key = if hw.is_empty() {
            uid_part.to_string()
        } else if uid_part.is_empty() {
            hw.clone()
        } else {
            format!("{hw}:{uid_part}")
        };
        return (hw, key);
    }
    (String::new(), clean.to_string())
}

/// Переводит сырое значение DDC/CI `[min..=max]` в проценты `0..=100`.
pub fn normalize_level(cur: u32, min: u32, max: u32) -> u8 {
    if max <= min {
        return cur.min(100) as u8;
    }
    let clamped = cur.clamp(min, max);
    let span = (max - min) as f64;
    let pct = (((clamped - min) as f64) * 100.0 / span).round();
    pct.clamp(0.0, 100.0) as u8
}

/// Переводит проценты `0..=100` в сырое значение DDC/CI `[min..=max]`.
pub fn denormalize_level(percent: u8, min: u32, max: u32) -> u32 {
    let p = percent.min(100) as f64;
    if max <= min {
        return min.saturating_add(p as u32);
    }
    let span = (max - min) as f64;
    let raw = min as f64 + (p * span / 100.0).round();
    (raw as u32).clamp(min, max)
}

/// Применяет знаковый шаг `delta` к текущей яркости с зажимом `0..=100`.
pub fn apply_delta(current: u8, delta: i16) -> u8 {
    (current as i16 + delta).clamp(0, 100) as u8
}

/// Переводит координату `x` на треке ползунка `[left..=right]` в проценты `0..=100`.
pub fn slider_x_to_percent(x: f32, left: f32, right: f32) -> u8 {
    let width = right - left;
    if width <= 1.0 {
        return 0;
    }
    let t = ((x - left) / width).clamp(0.0, 1.0);
    (t * 100.0).round().clamp(0.0, 100.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_monitor(key: &str, name: &str) -> MonitorSnapshot {
        MonitorSnapshot {
            key: key.to_string(),
            device_name: r"\\.\DISPLAY1".to_string(),
            hardware_id: key.to_string(),
            name: name.to_string(),
            is_primary: false,
            width: 2560,
            height: 1440,
            refresh_hz: 120,
            connection: ConnectionKind::DisplayPort,
            brightness: Some(50),
            contrast: Some(75),
            hdr_supported: true,
            hdr_enabled: false,
            ddc_ok: true,
            hidden: false,
        }
    }

    #[test]
    fn maps_known_xiaomi_models_and_fallbacks() {
        assert_eq!(map_known_model_name("XMI27B1", "Mi Monitor"), "Xiaomi G Pro 27i");
        assert_eq!(map_known_model_name("xmi27b2", "Mi Monitor"), "Xiaomi G27Qi");
        assert_eq!(map_known_model_name("DEL4123", "Dell U2723QE"), "Dell U2723QE");
        assert_eq!(map_known_model_name("DEL4123", ""), "DEL4123");
        assert_eq!(map_known_model_name("", ""), "Монитор");
    }

    #[test]
    fn parses_device_path_to_stable_key() {
        let (hw, key) = parse_hardware_key_from_device_path(
            r"\\?\DISPLAY#XMI27B2#5&3b837018&0&UID4357#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}",
        );
        assert_eq!(hw, "XMI27B2");
        assert_eq!(key, "XMI27B2:UID4357");
    }

    #[test]
    fn normalizes_and_denormalizes_ranges() {
        assert_eq!(normalize_level(50, 0, 100), 50);
        assert_eq!(normalize_level(25, 0, 50), 50);
        assert_eq!(normalize_level(150, 100, 200), 50);
        assert_eq!(denormalize_level(50, 100, 200), 150);
        assert_eq!(denormalize_level(150, 0, 100), 100);
    }

    #[test]
    fn clamps_delta_and_slider_positions() {
        assert_eq!(apply_delta(3, -5), 0);
        assert_eq!(apply_delta(97, 5), 100);
        assert_eq!(apply_delta(8, 5), 13);
        assert_eq!(slider_x_to_percent(10.0, 20.0, 120.0), 0);
        assert_eq!(slider_x_to_percent(70.0, 20.0, 120.0), 50);
        assert_eq!(slider_x_to_percent(150.0, 20.0, 120.0), 100);
    }

    #[test]
    fn disambiguates_duplicate_monitor_names() {
        let mut list = vec![
            sample_monitor("A:UID1", "Mi Monitor"),
            sample_monitor("B:UID2", "Mi Monitor"),
            sample_monitor("C:UID3", "LG OLED"),
        ];
        disambiguate_names(&mut list);
        assert_eq!(list[0].name, "Mi Monitor #1");
        assert_eq!(list[1].name, "Mi Monitor #2");
        assert_eq!(list[2].name, "LG OLED");
    }
}
