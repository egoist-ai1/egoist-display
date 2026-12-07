pub mod config;
pub mod layout;
pub mod model;

pub use config::{AppConfig, DisplayMode};
pub use layout::{calc_taskbar_left, clamp_popup_rect, PopupRect, RectI, SizeI};
pub use model::{
    apply_delta, disambiguate_names, map_known_model_name, normalize_level, denormalize_level,
    parse_hardware_key_from_device_path, slider_x_to_percent, ConnectionKind, MonitorSnapshot,
};
