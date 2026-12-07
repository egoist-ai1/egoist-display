//! Векторные иконки Direct2D для виджета, тултипа и меню Egoist Display.

use crate::ui::d2d::{D2DContext, Surface};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::ID2D1GeometrySink;
use windows_numerics::Vector2;

fn pt(x: f32, y: f32, ox: f32, oy: f32, scale: f32) -> Vector2 {
    Vector2 {
        X: ox + x * scale,
        Y: oy + y * scale,
    }
}

fn draw_path<F>(
    ctx: &D2DContext,
    surface: &Surface,
    color: D2D1_COLOR_F,
    stroke_px: f32,
    fill: bool,
    build: F,
) where
    F: FnOnce(&ID2D1GeometrySink),
{
    let Ok(path) = ctx.create_path() else { return };
    let Ok(sink) = (unsafe { path.Open() }) else { return };
    build(&sink);
    if unsafe { sink.Close() }.is_err() {
        return;
    }
    surface.draw_geometry_path(&path, color, stroke_px, fill);
}

/// Иконка яркости (солнце с 8 лучами).
pub fn draw_sun(surface: &Surface, rect: D2D_RECT_F, color: D2D1_COLOR_F) {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let side = w.min(h);
    let ox = rect.left + (w - side) * 0.5;
    let oy = rect.top + (h - side) * 0.5;
    let s = side / 16.0;
    let stroke = (1.3 * s).max(1.05);

    surface.draw_ellipse(pt(8.0, 8.0, ox, oy, s), 3.1 * s, 3.1 * s, color, stroke);
    for step in 0..8 {
        let angle = (step as f32) * std::f32::consts::FRAC_PI_4;
        let (sin_a, cos_a) = angle.sin_cos();
        let r0 = 5.1;
        let r1 = 6.7;
        surface.draw_line(
            pt(8.0 + cos_a * r0, 8.0 + sin_a * r0, ox, oy, s),
            pt(8.0 + cos_a * r1, 8.0 + sin_a * r1, ox, oy, s),
            color,
            stroke,
        );
    }
}

/// Минималистичная иконка монитора (поддерживает ландшафт и портрет).
pub fn draw_monitor(surface: &Surface, rect: D2D_RECT_F, is_portrait: bool, color: D2D1_COLOR_F) {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let side = w.min(h);
    let ox = rect.left + (w - side) * 0.5;
    let oy = rect.top + (h - side) * 0.5;
    let s = side / 16.0;
    let stroke = (1.25 * s).max(1.05);

    let screen = if is_portrait {
        D2D_RECT_F {
            left: ox + 4.0 * s,
            top: oy + 1.8 * s,
            right: ox + 12.0 * s,
            bottom: oy + 12.2 * s,
        }
    } else {
        D2D_RECT_F {
            left: ox + 1.8 * s,
            top: oy + 2.8 * s,
            right: ox + 14.2 * s,
            bottom: oy + 11.4 * s,
        }
    };
    surface.stroke_rounded_rect(screen, 1.5 * s, color, stroke);
    let stand_top = if is_portrait { 12.2 } else { 11.4 };
    surface.draw_line(
        pt(8.0, stand_top, ox, oy, s),
        pt(8.0, 14.0, ox, oy, s),
        color,
        stroke,
    );
    surface.draw_line(
        pt(5.2, 14.0, ox, oy, s),
        pt(10.8, 14.0, ox, oy, s),
        color,
        stroke,
    );
}

/// Иконка глаза (показать/скрыть монитор на панели задач).
pub fn draw_eye(
    ctx: &D2DContext,
    surface: &Surface,
    rect: D2D_RECT_F,
    hidden: bool,
    color: D2D1_COLOR_F,
) {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let side = w.min(h);
    let ox = rect.left + (w - side) * 0.5;
    let oy = rect.top + (h - side) * 0.5;
    let s = side / 16.0;
    let stroke = (1.35 * s).max(1.0);

    draw_path(ctx, surface, color, stroke, false, |sink| unsafe {
        sink.BeginFigure(pt(1.5, 8.0, ox, oy, s), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(4.0, 3.6, ox, oy, s),
            point2: pt(12.0, 3.6, ox, oy, s),
            point3: pt(14.5, 8.0, ox, oy, s),
        });
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(12.0, 12.4, ox, oy, s),
            point2: pt(4.0, 12.4, ox, oy, s),
            point3: pt(1.5, 8.0, ox, oy, s),
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    });

    if !hidden {
        surface.fill_ellipse(pt(8.0, 8.0, ox, oy, s), 1.9 * s, 1.9 * s, color);
    } else {
        surface.draw_line(pt(2.6, 13.4, ox, oy, s), pt(13.4, 2.6, ox, oy, s), color, stroke);
    }
}

/// Иконка связки (цепь).
pub fn draw_link(surface: &Surface, rect: D2D_RECT_F, color: D2D1_COLOR_F) {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let side = w.min(h);
    let ox = rect.left + (w - side) * 0.5;
    let oy = rect.top + (h - side) * 0.5;
    let s = side / 16.0;
    let stroke = (1.35 * s).max(1.05);

    surface.stroke_rounded_rect(
        D2D_RECT_F {
            left: ox + 1.8 * s,
            top: oy + 5.6 * s,
            right: ox + 8.6 * s,
            bottom: oy + 10.4 * s,
        },
        2.3 * s,
        color,
        stroke,
    );
    surface.stroke_rounded_rect(
        D2D_RECT_F {
            left: ox + 7.4 * s,
            top: oy + 5.6 * s,
            right: ox + 14.2 * s,
            bottom: oy + 10.4 * s,
        },
        2.3 * s,
        color,
        stroke,
    );
}

/// Иконка обновления (дуга со стрелкой).
pub fn draw_refresh(ctx: &D2DContext, surface: &Surface, rect: D2D_RECT_F, color: D2D1_COLOR_F) {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let side = w.min(h);
    let ox = rect.left + (w - side) * 0.5;
    let oy = rect.top + (h - side) * 0.5;
    let s = side / 16.0;
    let stroke = (1.45 * s).max(1.1);

    draw_path(ctx, surface, color, stroke, false, |sink| unsafe {
        sink.BeginFigure(pt(13.2, 6.2, ox, oy, s), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(11.8, 2.8, ox, oy, s),
            point2: pt(6.5, 2.1, ox, oy, s),
            point3: pt(3.8, 4.9, ox, oy, s),
        });
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(1.5, 7.6, ox, oy, s),
            point2: pt(2.5, 12.6, ox, oy, s),
            point3: pt(7.2, 13.5, ox, oy, s),
        });
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(10.6, 14.1, ox, oy, s),
            point2: pt(13.0, 11.9, ox, oy, s),
            point3: pt(13.5, 9.6, ox, oy, s),
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
    });
    surface.draw_line(pt(10.3, 6.4, ox, oy, s), pt(13.4, 6.5, ox, oy, s), color, stroke);
    surface.draw_line(pt(13.3, 3.3, ox, oy, s), pt(13.4, 6.5, ox, oy, s), color, stroke);
}

/// Иконка тёплого тона / защиты глаз (полумесяц).
pub fn draw_warmth(ctx: &D2DContext, surface: &Surface, rect: D2D_RECT_F, color: D2D1_COLOR_F) {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let side = w.min(h);
    let ox = rect.left + (w - side) * 0.5;
    let oy = rect.top + (h - side) * 0.5;
    let s = side / 16.0;
    let stroke = (1.3 * s).max(1.05);

    draw_path(ctx, surface, color, stroke, false, |sink| unsafe {
        sink.BeginFigure(pt(9.6, 2.2, ox, oy, s), D2D1_FIGURE_BEGIN_HOLLOW);
        // Внешняя дуга (против часовой, левая сторона полумесяца)
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(4.6, 2.4, ox, oy, s),
            point2: pt(1.8, 6.2, ox, oy, s),
            point3: pt(3.2, 10.6, ox, oy, s),
        });
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(4.5, 14.3, ox, oy, s),
            point2: pt(10.1, 14.9, ox, oy, s),
            point3: pt(13.3, 11.4, ox, oy, s),
        });
        // Внутренняя дуга (обратно к вершине)
        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
            point1: pt(9.0, 12.1, ox, oy, s),
            point2: pt(6.5, 6.8, ox, oy, s),
            point3: pt(9.6, 2.2, ox, oy, s),
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    });
}
