//! Чистая геометрия позиционирования всплывающих окон и виджета на панели задач.

/// Прямоугольник в экранных координатах (физические пиксели).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RectI {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl RectI {
    fn width(self) -> i32 {
        (self.right - self.left).max(0)
    }

    fn height(self) -> i32 {
        (self.bottom - self.top).max(0)
    }
}

/// Размеры всплывающего окна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeI {
    pub width: i32,
    pub height: i32,
}

/// Вычисленная позиция и размеры всплывающего окна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PopupRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Вычисляет левую координату виджета в клиентских координатах `Shell_TrayWnd`:
/// если слева от трея уже стоит видимый сосед (`EgoistBattery_TaskbarWidget`), встаёт слева от него с зазором `gap_px`.
pub fn calc_taskbar_left(
    tray_left_client: i32,
    neighbor_left_client: Option<i32>,
    widget_w: i32,
    gap_px: i32,
) -> i32 {
    match neighbor_left_client {
        Some(n_left) => {
            let anchor_left = tray_left_client.min(n_left);
            (anchor_left - widget_w - gap_px.max(1)).max(0)
        }
        None => (tray_left_client - widget_w - 1).max(0),
    }
}

/// Вычисляет левую координату виджета в клиентских координатах `Shell_TrayWnd` с учётом
/// необязательного якоря капсулы трея (`EgoistTrayDock_Anchor`) и соседа (`EgoistBattery_TaskbarWidget`).
///
/// Внутри капсулы (`dock_anchor_left_client = Some(anchor_x)`) опирается на ширину соседа (`neighbor_width_px`),
/// а не на его старый `left`, поэтому при сдвиге системного трея оба виджета перемещаются синхронно за один кадр.
pub fn calc_taskbar_left_with_dock(
    tray_left_client: i32,
    dock_anchor_left_client: Option<i32>,
    neighbor_left_client: Option<i32>,
    neighbor_width_px: Option<i32>,
    widget_w: i32,
    gap_px: i32,
) -> i32 {
    match dock_anchor_left_client {
        Some(anchor_x) => match neighbor_width_px.filter(|&w| w > 0) {
            Some(bat_w) => {
                let bat_left = (anchor_x - bat_w).max(0);
                (bat_left - widget_w - gap_px.max(1)).max(0)
            }
            None => (anchor_x - widget_w).max(0),
        },
        None => calc_taskbar_left(tray_left_client, neighbor_left_client, widget_w, gap_px),
    }
}

/// Позиционирует всплывающее окно (`tooltip` или `flyout`) над или под якорем,
/// зажимая внутри `work_area` с отступом `margin`.
pub fn clamp_popup_rect(anchor: RectI, popup: SizeI, work_area: RectI, margin: i32) -> PopupRect {
    let max_w = (work_area.width() - margin * 2).max(1);
    let max_h = (work_area.height() - margin * 2).max(1);
    let width = popup.width.min(max_w);
    let height = popup.height.min(max_h);

    let anchor_center_x = anchor.left + anchor.width() / 2;
    let ideal_x = anchor_center_x - width / 2;
    let min_x = work_area.left + margin;
    let max_x = (work_area.right - margin - width).max(min_x);
    let x = ideal_x.clamp(min_x, max_x);

    let gap = margin / 2 + 4;
    let above_y = anchor.top - height - gap;
    let below_y = anchor.bottom + gap;
    let min_y = work_area.top + margin;
    let max_y = (work_area.bottom - margin - height).max(min_y);

    let y = if above_y >= min_y {
        above_y
    } else if below_y + height <= work_area.bottom - margin {
        below_y
    } else {
        above_y.clamp(min_y, max_y)
    };

    PopupRect {
        x,
        y,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_widget_to_left_of_egoist_battery_or_tray() {
        // Без соседа — сразу слева от трея
        assert_eq!(calc_taskbar_left(2200, None, 80, 4), 2119);
        // С EgoistBattery на x=2120 — слева от него с зазором 4 px
        assert_eq!(calc_taskbar_left(2200, Some(2120), 80, 4), 2036);
    }

    #[test]
    fn places_widget_inside_dock_capsule_with_or_without_battery() {
        // Внутри капсулы: без EgoistBattery прижимается к якорю, с EgoistBattery (w=58) — с зазором 4 px слева от него
        assert_eq!(
            calc_taskbar_left_with_dock(2000, Some(2290), None, None, 86, 4),
            2204
        );
        assert_eq!(
            calc_taskbar_left_with_dock(2000, Some(2290), Some(2232), Some(58), 86, 4),
            2142
        );
        // Когда системный трей сдвинулся влево (anchor=2258), а EgoistBattery ещё на старом left=2232 (w=58),
        // EgoistDisplay сразу встаёт на финальную позицию 2258 - 58 - 4 - 86 = 2110 без рывка за 2 кадра.
        assert_eq!(
            calc_taskbar_left_with_dock(1968, Some(2258), Some(2232), Some(58), 86, 4),
            2110
        );
        // Когда EgoistBattery расширился под 3 устройства (w=174), EgoistDisplay сдвигается левее
        assert_eq!(
            calc_taskbar_left_with_dock(1900, Some(2290), Some(2116), Some(174), 86, 4),
            2026
        );
        // Без якоря — штатное поведение
        assert_eq!(
            calc_taskbar_left_with_dock(2200, None, Some(2120), Some(80), 80, 4),
            2036
        );
    }

    #[test]
    fn clamps_popup_inside_work_area() {
        let work = RectI {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1392,
        };
        let anchor = RectI {
            left: 2420,
            top: 1392,
            right: 2520,
            bottom: 1440,
        };
        let r = clamp_popup_rect(
            anchor,
            SizeI {
                width: 304,
                height: 240,
            },
            work,
            12,
        );
        assert_eq!(r.x + r.width, 2560 - 12);
        assert!(r.y + r.height < 1392);
    }
}
