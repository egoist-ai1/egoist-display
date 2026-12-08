//! Единая тёмная палитра Egoist DS (режим Lagom) поверх Windows 11 Acrylic.
//! Значения соответствуют `tokens/tokens.json` v1.2.0.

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

/// Глубокая база `graphite-900` (`#0E0E0F`) — инверсный текст и сердцевина ползунка.
pub const BG_DEEP: D2D1_COLOR_F = rgb(14, 14, 15);
/// Плотная тёпло-графитовая вуаль поверх системного Acrylic DWM (`#0E0E0F` @ 88% -> визуально `#141416`).
pub const BG_GLASS_TINT: D2D1_COLOR_F = rgba(14, 14, 15, 0.88);
/// Фоллбэк без системного Acrylic — `surface-1` / `graphite-850` (`#141416`).
pub const BG_SURFACE: D2D1_COLOR_F = rgb(20, 20, 22);
/// Ступень чипов и подкарточек — `surface-2` / `graphite-800` (`#1C1C1E`).
pub const SURFACE_2: D2D1_COLOR_F = rgb(28, 28, 30);
/// Ступень наведения и активного тумблера — `surface-3` / `graphite-700` (`#26262A`).
pub const SURFACE_3: D2D1_COLOR_F = rgb(38, 38, 42);
/// Наведение на уже активный чип (`#303034`).
pub const SURFACE_ACTIVE_HOVER: D2D1_COLOR_F = rgb(48, 48, 52);

/// Мягкий hover для призрачных кнопок (`#14EDEBE6`, как в меню «Пуск»).
pub const BG_HOVER: D2D1_COLOR_F = rgba(237, 235, 230, 0.08);
/// Контур чипов и карточек — `line` / `graphite-700` (`#26262A`).
pub const LINE: D2D1_COLOR_F = rgb(38, 38, 42);
/// Усиленный контур при наведении/активности — `line-strong` / `graphite-600` (`#3A3A3D`).
pub const LINE_STRONG: D2D1_COLOR_F = rgb(58, 58, 61);
/// Внутренний разделитель внутри поверхности.
pub const DIVIDER: D2D1_COLOR_F = rgba(237, 235, 230, 0.085);
/// Дорожка ползунка (`#26262A`).
pub const TRACK_BG: D2D1_COLOR_F = rgb(38, 38, 42);
/// Фон иконки в системном трее (`#141416`).
pub const ICON_BADGE_BG: D2D1_COLOR_F = BG_SURFACE;

/// Основной текст и инверсный фон — `graphite-100` (`#EDEBE6`).
pub const TEXT_PRIMARY: D2D1_COLOR_F = rgb(237, 235, 230);
/// Подсветка активного ползунка при перетаскивании — `graphite-50` (`#F5F5F2`).
pub const TEXT_BRIGHT: D2D1_COLOR_F = rgb(245, 245, 242);
/// Приглушённый hover для инверсной кнопки — `graphite-200` (`#D6D5D0`).
pub const INVERSE_HOVER: D2D1_COLOR_F = rgb(214, 213, 208);
/// Вторичный текст — `graphite-300` (`#B5B3AD`).
pub const TEXT_SECONDARY: D2D1_COLOR_F = rgb(181, 179, 173);
/// Подписи и метаданные — `graphite-400` (`#8C8A85`).
pub const TEXT_MUTED: D2D1_COLOR_F = rgb(140, 138, 133);
/// Слабый/скрытый элемент — `graphite-500` (`#646460`).
pub const TEXT_FAINT: D2D1_COLOR_F = rgb(100, 100, 96);
/// Текст на инверсной светлой плашке — `graphite-900` (`#0E0E0F`).
pub const TEXT_INVERSE: D2D1_COLOR_F = BG_DEEP;

/// Семантический успех/активный индикатор — `success-500` (`#6FD08C`).
pub const SUCCESS: D2D1_COLOR_F = rgb(111, 208, 140);
/// Благородный тёплый янтарь для «Тёплого тона» (`#EBB35C`).
pub const AMBER: D2D1_COLOR_F = rgb(235, 179, 92);
/// Семантическая опасность/ошибка — `danger-500` (`#FF5A4E`).
pub const RED: D2D1_COLOR_F = rgb(255, 90, 78);
/// Мягкая подложка опасного действия при наведении.
pub const RED_SOFT: D2D1_COLOR_F = rgba(255, 90, 78, 0.14);

/// Цвет тонкой DWM-рамки окна Win11 в формате `0x00BBGGRR` (`#26262A` = `--line`).
pub const DWM_BORDER_COLORREF: u32 = 0x002A_2626;

/// Контрастный цвет текста и иконки на панели задач с учётом темы Windows.
pub fn taskbar_fg(light_taskbar: bool) -> D2D1_COLOR_F {
    if light_taskbar {
        BG_DEEP
    } else {
        TEXT_PRIMARY
    }
}

/// Приглушённый цвет на панели задач.
pub fn taskbar_muted(light_taskbar: bool) -> D2D1_COLOR_F {
    if light_taskbar {
        TEXT_FAINT
    } else {
        TEXT_MUTED
    }
}

/// Подложка наведения виджета на панели задач (`#14EDEBE6` в тёмной теме).
pub fn taskbar_hover_bg(light_taskbar: bool) -> D2D1_COLOR_F {
    if light_taskbar {
        rgba(14, 14, 15, 0.07)
    } else {
        BG_HOVER
    }
}
