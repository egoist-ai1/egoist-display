pub mod config;
pub mod layout;
pub mod model;
pub mod schedule;

pub use config::{AppConfig, DisplayMode};
pub use layout::{
    calc_taskbar_left, calc_taskbar_left_with_dock, clamp_popup_rect, PopupRect, RectI, SizeI,
};
pub use model::{
    apply_delta, denormalize_level, disambiguate_names, map_known_model_name, normalize_level,
    parse_hardware_key_from_device_path, slider_x_to_percent, ConnectionKind, MonitorSnapshot,
};
pub use schedule::{
    apply_schedule_offset, build_eye_care_ramp, compose_eye_care_ramp, compute_night_factor,
    compute_schedule_offset, derive_base_brightness, effective_eye_care_factor,
    effective_eye_care_pct, schedule_phase_label_ru, slider_x_to_range, EyeCareConfig,
    ScheduleConfig, EYE_CARE_MAX_PCT,
};
