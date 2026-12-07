//! Единая полупрозрачная серая палитра Egoist (iOS-стекло / Windows 11 Acrylic).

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

/// Тёплая полупрозрачная серая вуаль поверх системного Acrylic DWM.
pub const BG_GLASS_TINT: D2D1_COLOR_F = rgba(42, 44, 50, 0.44);
/// Фоллбэк без системного Acrylic (мягкий тёпло-серый).
pub const BG_SURFACE: D2D1_COLOR_F = rgb(36, 38, 44);
pub const BG_HOVER: D2D1_COLOR_F = rgba(255, 255, 255, 0.11);
pub const BG_CHIP: D2D1_COLOR_F = rgba(255, 255, 255, 0.075);
pub const DIVIDER: D2D1_COLOR_F = rgba(255, 255, 255, 0.095);
pub const TRACK_BG: D2D1_COLOR_F = rgba(255, 255, 255, 0.17);
pub const ICON_BADGE_BG: D2D1_COLOR_F = rgb(30, 33, 40);

pub const TEXT_PRIMARY: D2D1_COLOR_F = rgb(246, 247, 249);
pub const TEXT_SECONDARY: D2D1_COLOR_F = rgba(246, 247, 249, 0.74);
pub const TEXT_MUTED: D2D1_COLOR_F = rgba(246, 247, 249, 0.54);

pub const LIME: D2D1_COLOR_F = rgb(184, 255, 44);
pub const LIME_SOFT: D2D1_COLOR_F = rgba(184, 255, 44, 0.18);
pub const AMBER: D2D1_COLOR_F = rgb(255, 196, 98);
pub const AMBER_SOFT: D2D1_COLOR_F = rgba(255, 196, 98, 0.19);
pub const RED: D2D1_COLOR_F = rgb(255, 98, 86);

/// Цвет тонкой стеклянной DWM-рамки окна Win11 в формате `0x00BBGGRR` (`#4A4D52`).
pub const DWM_BORDER_COLORREF: u32 = 0x0052_4D4A;

/// Контрастный цвет текста и иконки на панели задач с учётом темы Windows.
pub fn taskbar_fg(light_taskbar: bool) -> D2D1_COLOR_F {
    if light_taskbar {
        rgb(24, 27, 32)
    } else {
        TEXT_PRIMARY
    }
}

/// Приглушённый цвет на панели задач.
pub fn taskbar_muted(light_taskbar: bool) -> D2D1_COLOR_F {
    if light_taskbar {
        rgba(24, 27, 32, 0.52)
    } else {
        rgba(246, 247, 249, 0.52)
    }
}
