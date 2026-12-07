//! Единая графитовая палитра Egoist (синхронна с Egoist Battery).

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
}

pub const fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    rgba(r, g, b, 1.0)
}

pub const BG_SURFACE: D2D1_COLOR_F = rgba(16, 18, 22, 0.98);
pub const BG_HOVER: D2D1_COLOR_F = rgba(255, 255, 255, 0.06);
pub const BG_CHIP: D2D1_COLOR_F = rgba(255, 255, 255, 0.045);
pub const DIVIDER: D2D1_COLOR_F = rgba(255, 255, 255, 0.065);
pub const TRACK_BG: D2D1_COLOR_F = rgba(255, 255, 255, 0.10);
pub const ICON_BADGE_BG: D2D1_COLOR_F = rgb(24, 28, 35);

pub const TEXT_PRIMARY: D2D1_COLOR_F = rgb(242, 244, 247);
pub const TEXT_SECONDARY: D2D1_COLOR_F = rgb(156, 163, 175);
pub const TEXT_MUTED: D2D1_COLOR_F = rgb(110, 118, 130);

pub const LIME: D2D1_COLOR_F = rgb(184, 255, 44);
pub const LIME_SOFT: D2D1_COLOR_F = rgba(184, 255, 44, 0.14);
pub const RED: D2D1_COLOR_F = rgb(255, 90, 78);

/// Цвет DWM-рамки окна Win11 в формате `0x00BBGGRR`.
pub const DWM_BORDER_COLORREF: u32 = 0x002E2824;

/// Контрастный цвет текста и иконки на панели задач с учётом темы Windows.
pub fn taskbar_fg(light_taskbar: bool) -> D2D1_COLOR_F {
    if light_taskbar {
        rgb(24, 27, 32)
    } else {
        TEXT_PRIMARY
    }
}

/// Приглушённый цвет разделителей на панели задач.
pub fn taskbar_muted(light_taskbar: bool) -> D2D1_COLOR_F {
    if light_taskbar {
        rgba(24, 27, 32, 0.48)
    } else {
        rgba(242, 244, 247, 0.48)
    }
}
