//! Плавное расписание яркости и расчёт 16-битной гамма-таблицы защиты глаз (снижение синего).

use serde::{Deserialize, Serialize};
use std::f32::consts::PI;

/// Настройки плавного дневного/вечернего расписания яркости.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduleConfig {
    pub enabled: bool,
    /// Начало дневной фазы в минутах от полуночи (по умолчанию 07:00 = 420).
    pub day_start_min: u16,
    /// Начало вечерней/ночной фазы в минутах от полуночи (по умолчанию 17:00 = 1020).
    pub night_start_min: u16,
    /// Длительность плавного перехода в минутах (по умолчанию 30).
    pub transition_mins: u16,
    /// Смещение яркости днём в процентах (по умолчанию +5%).
    pub day_offset: i8,
    /// Смещение яркости вечером/ночью в процентах (по умолчанию -5%).
    pub night_offset: i8,
}

impl Default for ScheduleConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            day_start_min: 7 * 60,
            night_start_min: 17 * 60,
            transition_mins: 30,
            day_offset: 5,
            night_offset: -5,
        }
    }
}

/// Настройки программной защиты глаз (снижение синей составляющей через LUT).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EyeCareConfig {
    pub enabled: bool,
    /// Сила снижения синего канала в процентах (по умолчанию 10%, диапазон 5..=40).
    pub strength_pct: u8,
    /// Включать защиту глаз только в ночной фазе расписания.
    pub only_at_night: bool,
}

impl Default for EyeCareConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            strength_pct: 10,
            only_at_night: false,
        }
    }
}

fn smoothstep_cos(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    0.5 - 0.5 * (PI * clamped).cos()
}

fn minutes_since(start: u16, now: u16) -> u16 {
    (now + 1440 - (start % 1440)) % 1440
}

/// Возвращает долю ночной фазы в диапазоне `0.0` (день) ..= `1.0` (ночь) с плавным переходом.
pub fn compute_night_factor(cfg: &ScheduleConfig, minute_of_day: u16) -> f32 {
    let day = cfg.day_start_min % 1440;
    let night = cfg.night_start_min % 1440;
    let now = minute_of_day % 1440;
    if day == night {
        return 0.0;
    }

    let day_len = minutes_since(day, night);
    let night_len = 1440 - day_len;
    let trans = cfg.transition_mins.min(day_len).min(night_len);

    let since_day = minutes_since(day, now);
    if since_day < day_len {
        // Дневной интервал [day .. night): в начале идёт плавный выход из ночи к дню
        if trans > 0 && since_day < trans {
            1.0 - smoothstep_cos(since_day as f32 / trans as f32)
        } else {
            0.0
        }
    } else {
        // Ночной интервал [night .. day): в начале идёт плавный переход к ночи
        let since_night = since_day - day_len;
        if trans > 0 && since_night < trans {
            smoothstep_cos(since_night as f32 / trans as f32)
        } else {
            1.0
        }
    }
}

/// Вычисляет текущее смещение яркости (в процентах) по расписанию.
pub fn compute_schedule_offset(cfg: &ScheduleConfig, minute_of_day: u16) -> i8 {
    if !cfg.enabled {
        return 0;
    }
    let nf = compute_night_factor(cfg, minute_of_day);
    let d = f32::from(cfg.day_offset);
    let n = f32::from(cfg.night_offset);
    (d + (n - d) * nf).round().clamp(-50.0, 50.0) as i8
}

/// Краткая подпись текущей фазы расписания для интерфейса.
pub fn schedule_phase_label_ru(cfg: &ScheduleConfig, minute_of_day: u16) -> String {
    if !cfg.enabled {
        return "Выкл".to_string();
    }
    let nf = compute_night_factor(cfg, minute_of_day);
    let off = compute_schedule_offset(cfg, minute_of_day);
    let sign = if off > 0 { "+" } else { "" };
    if nf <= 0.01 {
        format!("День {sign}{off}%")
    } else if nf >= 0.99 {
        format!("Вечер {sign}{off}%")
    } else {
        format!("Переход {sign}{off}%")
    }
}

/// Эффективный коэффициент применения защиты глаз `0.0..=1.0`.
pub fn effective_eye_care_factor(
    eye: &EyeCareConfig,
    sched: &ScheduleConfig,
    minute_of_day: u16,
) -> f32 {
    if !eye.enabled || eye.strength_pct == 0 {
        return 0.0;
    }
    if eye.only_at_night {
        compute_night_factor(sched, minute_of_day)
    } else {
        1.0
    }
}

/// Строит 16-битную RGB-таблицу LUT для `SetDeviceGammaRamp`.
/// При `strength_pct == 10` и `factor == 1.0`: `R = 1.00`, `G = 0.97`, `B = 0.90`.
pub fn build_eye_care_ramp(strength_pct: u8, factor: f32) -> ([u16; 256], [u16; 256], [u16; 256]) {
    let eff = (f32::from(strength_pct.min(40)) / 100.0) * factor.clamp(0.0, 1.0);
    let r_scale = 1.0_f32;
    let g_scale = (1.0 - eff * 0.30).clamp(0.5, 1.0);
    let b_scale = (1.0 - eff).clamp(0.5, 1.0);

    let mut r = [0u16; 256];
    let mut g = [0u16; 256];
    let mut b = [0u16; 256];

    for i in 0..256usize {
        let base = (i * 257) as f32;
        if eff <= 0.0001 {
            let v = i as u16 * 257;
            r[i] = v;
            g[i] = v;
            b[i] = v;
        } else {
            r[i] = (base * r_scale).round().clamp(0.0, 65535.0) as u16;
            g[i] = (base * g_scale).round().clamp(0.0, 65535.0) as u16;
            b[i] = (base * b_scale).round().clamp(0.0, 65535.0) as u16;
        }
    }
    (r, g, b)
}

/// Применяет смещение расписания к базовой яркости с зажимом `0..=100`.
pub fn apply_schedule_offset(base: u8, offset: i8) -> u8 {
    (i16::from(base.min(100)) + i16::from(offset)).clamp(0, 100) as u8
}

/// Пересчитывает базовую яркость при ручном изменении пользователем.
pub fn derive_base_brightness(manual_pct: u8, offset: i8) -> u8 {
    (i16::from(manual_pct.min(100)) - i16::from(offset)).clamp(0, 100) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_phases_and_smooth_transitions() {
        let cfg = ScheduleConfig {
            enabled: true,
            ..Default::default()
        };

        // День: 07:30 .. 17:00
        assert_eq!(compute_schedule_offset(&cfg, 7 * 60 + 30), 5);
        assert_eq!(compute_schedule_offset(&cfg, 12 * 60), 5);
        // Ровно в 17:00 ещё на старте перехода (+5%), в 17:15 середина (0%), в 17:30 уже ночь (-5%)
        assert_eq!(compute_schedule_offset(&cfg, 17 * 60), 5);
        assert_eq!(compute_schedule_offset(&cfg, 17 * 60 + 15), 0);
        assert_eq!(compute_schedule_offset(&cfg, 17 * 60 + 30), -5);
        // Полночь и раннее утро до 07:00
        assert_eq!(compute_schedule_offset(&cfg, 23 * 60 + 59), -5);
        assert_eq!(compute_schedule_offset(&cfg, 3 * 60), -5);
        // Утренний переход 07:00 -> 07:15 -> 07:30
        assert_eq!(compute_schedule_offset(&cfg, 7 * 60), -5);
        assert_eq!(compute_schedule_offset(&cfg, 7 * 60 + 15), 0);
        assert_eq!(compute_schedule_offset(&cfg, 7 * 60 + 30), 5);
    }

    #[test]
    fn eye_care_ramp_scales_blue_and_keeps_identity_at_zero() {
        let (r0, g0, b0) = build_eye_care_ramp(10, 0.0);
        assert_eq!(r0[255], 65535);
        assert_eq!(g0[255], 65535);
        assert_eq!(b0[255], 65535);

        let (r10, g10, b10) = build_eye_care_ramp(10, 1.0);
        assert_eq!(r10[255], 65535);
        assert!((f32::from(g10[255]) / 65535.0 - 0.97).abs() < 0.001);
        assert!((f32::from(b10[255]) / 65535.0 - 0.90).abs() < 0.001);
    }

    #[test]
    fn manual_adjustment_updates_base_without_fighting() {
        assert_eq!(derive_base_brightness(10, -5), 15);
        assert_eq!(apply_schedule_offset(15, -5), 10);
        assert_eq!(apply_schedule_offset(15, 5), 20);
        assert_eq!(derive_base_brightness(2, 5), 0);
    }
}
