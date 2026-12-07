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

/// Максимальная сила программной защиты глаз (%).
pub const EYE_CARE_MAX_PCT: u8 = 40;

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

/// Эффективный процент снижения синего с учётом расписания (0..=EYE_CARE_MAX_PCT).
pub fn effective_eye_care_pct(
    eye: &EyeCareConfig,
    sched: &ScheduleConfig,
    minute_of_day: u16,
) -> u8 {
    let max_pct = eye.strength_pct.min(EYE_CARE_MAX_PCT);
    (f32::from(max_pct) * effective_eye_care_factor(eye, sched, minute_of_day))
        .round()
        .clamp(0.0, f32::from(EYE_CARE_MAX_PCT)) as u8
}

/// Преобразует X-координату ползунка на полосе `[left .. right]` в значение `0..=max_val`.
pub fn slider_x_to_range(x: f32, left: f32, right: f32, max_val: u8) -> u8 {
    if right <= left {
        return 0;
    }
    let ratio = ((x - left) / (right - left)).clamp(0.0, 1.0);
    (ratio * f32::from(max_val))
        .round()
        .clamp(0.0, f32::from(max_val)) as u8
}

/// Строит 16-битную RGB-таблицу LUT поверх исходной кривой калибровки (`orig`),
/// сохраняя любые пользовательские или профильные LUT-поправки.
pub fn compose_eye_care_ramp(
    orig: &([u16; 256], [u16; 256], [u16; 256]),
    strength_pct: u8,
    factor: f32,
) -> ([u16; 256], [u16; 256], [u16; 256]) {
    let eff = (f32::from(strength_pct.min(EYE_CARE_MAX_PCT)) / 100.0) * factor.clamp(0.0, 1.0);
    if eff <= 0.0001 {
        return *orig;
    }
    let r_scale = 1.0_f32;
    let g_scale = (1.0 - eff * 0.30).clamp(0.5, 1.0);
    let b_scale = (1.0 - eff).clamp(0.5, 1.0);

    let mut r = [0u16; 256];
    let mut g = [0u16; 256];
    let mut b = [0u16; 256];

    for i in 0..256usize {
        r[i] = (f32::from(orig.0[i]) * r_scale).round().clamp(0.0, 65535.0) as u16;
        g[i] = (f32::from(orig.1[i]) * g_scale).round().clamp(0.0, 65535.0) as u16;
        b[i] = (f32::from(orig.2[i]) * b_scale).round().clamp(0.0, 65535.0) as u16;
    }
    (r, g, b)
}

/// Строит 16-битную RGB-таблицу LUT для `SetDeviceGammaRamp`.
/// При `strength_pct == 10` и `factor == 1.0`: `R = 1.00`, `G = 0.97`, `B = 0.90`.
pub fn build_eye_care_ramp(strength_pct: u8, factor: f32) -> ([u16; 256], [u16; 256], [u16; 256]) {
    let mut ident = [0u16; 256];
    for (i, slot) in ident.iter_mut().enumerate() {
        *slot = i as u16 * 257;
    }
    compose_eye_care_ramp(&(ident, ident, ident), strength_pct, factor)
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

    #[test]
    fn effective_eye_care_pct_follows_night_schedule_and_manual_mode() {
        let sched = ScheduleConfig {
            enabled: true,
            ..Default::default()
        };
        let night_eye = EyeCareConfig {
            enabled: true,
            strength_pct: 10,
            only_at_night: true,
        };
        assert_eq!(effective_eye_care_pct(&night_eye, &sched, 12 * 60), 0);
        assert_eq!(effective_eye_care_pct(&night_eye, &sched, 17 * 60 + 15), 5);
        assert_eq!(effective_eye_care_pct(&night_eye, &sched, 17 * 60 + 30), 10);
        assert_eq!(effective_eye_care_pct(&night_eye, &sched, 3 * 60), 10);
        assert_eq!(effective_eye_care_pct(&night_eye, &sched, 7 * 60 + 15), 5);
        assert_eq!(effective_eye_care_pct(&night_eye, &sched, 7 * 60 + 30), 0);

        let manual_eye = EyeCareConfig {
            enabled: true,
            strength_pct: 15,
            only_at_night: false,
        };
        assert_eq!(effective_eye_care_pct(&manual_eye, &sched, 12 * 60), 15);

        let off_eye = EyeCareConfig {
            enabled: false,
            strength_pct: 15,
            only_at_night: false,
        };
        assert_eq!(effective_eye_care_pct(&off_eye, &sched, 3 * 60), 0);
    }

    #[test]
    fn slider_x_to_range_maps_cleanly() {
        assert_eq!(slider_x_to_range(10.0, 10.0, 10.0, 40), 0);
        assert_eq!(slider_x_to_range(0.0, 10.0, 110.0, 40), 0);
        assert_eq!(slider_x_to_range(10.0, 10.0, 110.0, 40), 0);
        assert_eq!(slider_x_to_range(60.0, 10.0, 110.0, 40), 20);
        assert_eq!(slider_x_to_range(110.0, 10.0, 110.0, 40), 40);
        assert_eq!(slider_x_to_range(200.0, 10.0, 110.0, 40), 40);
    }

    #[test]
    fn compose_eye_care_ramp_preserves_custom_calibration() {
        let mut r = [0u16; 256];
        let mut g = [0u16; 256];
        let mut b = [0u16; 256];
        for i in 0..256usize {
            r[i] = i as u16 * 250;
            g[i] = i as u16 * 240;
            b[i] = i as u16 * 230;
        }
        let orig = (r, g, b);
        assert_eq!(compose_eye_care_ramp(&orig, 10, 0.0), orig);

        let (cr, cg, cb) = compose_eye_care_ramp(&orig, 10, 1.0);
        assert_eq!(cr[200], r[200]);
        assert_eq!(cg[200], (f32::from(g[200]) * 0.97).round() as u16);
        assert_eq!(cb[200], (f32::from(b[200]) * 0.90).round() as u16);
    }
}
