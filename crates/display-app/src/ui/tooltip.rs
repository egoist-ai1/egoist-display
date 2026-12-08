//! Полупрозрачная (Win11 Acrylic) всплывающая подсказка Egoist Display.

use crate::ui::d2d::{D2DContext, Surface, TextAlign, Weight};
use crate::ui::icons::draw_monitor;
use crate::ui::theme::{
    BG_GLASS_TINT, BG_SURFACE, DIVIDER, RED, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::ui::{apply_win11_card_chrome, monitor_work_area};
use display_core::{clamp_popup_rect, MonitorSnapshot, RectI, SizeI};
use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, EndPaint, InvalidateRect, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW, LoadCursorW,
    RegisterClassExW, SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW, GWLP_USERDATA,
    HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WM_ERASEBKGND, WM_NCCREATE,
    WM_PAINT, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

struct TooltipState {
    d2d: Rc<D2DContext>,
    monitors: Vec<MonitorSnapshot>,
    dpi: u32,
    acrylic: bool,
}

pub struct TooltipWindow {
    hwnd: HWND,
    state: Box<RefCell<TooltipState>>,
}

impl TooltipWindow {
    pub fn new(d2d: Rc<D2DContext>, dpi: u32) -> windows::core::Result<Self> {
        let hinst = unsafe { GetModuleHandleW(None)? };
        let class_name = w!("EgoistDisplay_Tooltip");
        static REGISTERED: AtomicBool = AtomicBool::new(false);
        if !REGISTERED.swap(true, Ordering::SeqCst) {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            unsafe { RegisterClassExW(&wc) };
        }

        let mut state = Box::new(RefCell::new(TooltipState {
            d2d,
            monitors: Vec::new(),
            dpi: dpi.max(96),
            acrylic: false,
        }));

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                class_name,
                w!(""),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                Some(hinst.into()),
                Some(std::ptr::from_mut(&mut *state).cast::<c_void>()),
            )
        }?;

        state.borrow_mut().acrylic = apply_win11_card_chrome(hwnd);
        Ok(Self { hwnd, state })
    }

    pub fn show(&self, anchor: RectI, monitors: &[MonitorSnapshot], dpi: u32) {
        let (w_px, h_px) = {
            let mut st = self.state.borrow_mut();
            st.monitors = monitors.iter().filter(|m| !m.hidden).cloned().collect();
            if st.monitors.is_empty() {
                st.monitors = monitors.to_vec();
            }
            st.dpi = dpi.max(96);
            calc_size(&st)
        };

        let work = monitor_work_area(anchor);
        let margin = (12 * dpi as i32) / 96;
        let rect = clamp_popup_rect(
            anchor,
            SizeI {
                width: w_px,
                height: h_px,
            },
            work,
            margin,
        );

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}

impl Drop for TooltipWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn px(v: f32, dpi: u32) -> f32 {
    v * (dpi as f32 / 96.0)
}

fn calc_size(st: &TooltipState) -> (i32, i32) {
    let dpi = st.dpi;
    let w = px(292.0, dpi);
    if st.monitors.is_empty() {
        return (px(236.0, dpi).round() as i32, px(46.0, dpi).round() as i32);
    }
    let pad_y = px(12.0, dpi);
    let row_h = px(38.0, dpi);
    let gap = px(10.0, dpi);
    let hint_h = px(18.0, dpi);
    let h = pad_y * 2.0
        + (st.monitors.len() as f32) * row_h
        + ((st.monitors.len() - 1) as f32) * gap
        + px(11.0, dpi)
        + hint_h;
    (w.round() as i32, h.round() as i32)
}

fn format_tooltip_subtitle(m: &MonitorSnapshot) -> String {
    let mut parts = Vec::new();
    if m.is_primary {
        parts.push("Основной".to_string());
    } else if m.is_portrait() {
        parts.push("Портрет".to_string());
    }
    parts.push(m.connection.label_ru().to_string());
    parts.push(m.resolution_text());
    if let Some(c) = m.contrast {
        parts.push(format!("контраст {c}%"));
    }
    if m.hdr_enabled {
        parts.push("HDR".to_string());
    }
    if !m.ddc_ok {
        parts.push("нет DDC/CI".to_string());
    }
    parts.join(" · ")
}

fn paint_tooltip(hwnd: HWND, st: &TooltipState) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    let mut cr = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut cr) };
    let w = (cr.right - cr.left).max(1);
    let h = (cr.bottom - cr.top).max(1);
    let dpi = st.dpi;

    let surf_res = if st.acrylic {
        Surface::new_transparent(&st.d2d, w, h)
    } else {
        Surface::new_opaque(&st.d2d, w, h)
    };

    if let Ok(surf) = surf_res {
        surf.begin(if st.acrylic { BG_GLASS_TINT } else { BG_SURFACE });

        let pad_x = px(14.0, dpi);
        let pad_y = px(12.0, dpi);
        let row_h = px(38.0, dpi);
        let gap = px(10.0, dpi);
        let ui_fam = st.d2d.ui_font_family();

        let fmt_name = st
            .d2d
            .text_format(ui_fam, px(13.0, dpi), Weight::Medium, TextAlign::Left)
            .ok();
        let fmt_sub = st
            .d2d
            .text_format(ui_fam, px(11.5, dpi), Weight::Regular, TextAlign::Left)
            .ok();
        let fmt_pct = st
            .d2d
            .text_format(ui_fam, px(13.5, dpi), Weight::SemiBold, TextAlign::Right)
            .ok();

        if st.monitors.is_empty() {
            if let Some(ref fnm) = fmt_name {
                surf.draw_text(
                    "Мониторы не обнаружены",
                    fnm,
                    D2D_RECT_F {
                        left: pad_x,
                        top: 0.0,
                        right: w as f32 - pad_x,
                        bottom: h as f32,
                    },
                    TEXT_SECONDARY,
                );
            }
        } else {
            let mut y = pad_y;
            for (i, m) in st.monitors.iter().enumerate() {
                if i > 0 {
                    let div_y = (y - gap * 0.5).round();
                    surf.fill_rect(
                        D2D_RECT_F {
                            left: pad_x,
                            top: div_y,
                            right: w as f32 - pad_x,
                            bottom: div_y + 1.0,
                        },
                        DIVIDER,
                    );
                }

                let icon_sz = px(15.0, dpi);
                let icon_rect = D2D_RECT_F {
                    left: pad_x,
                    top: y + px(2.5, dpi),
                    right: pad_x + icon_sz,
                    bottom: y + px(2.5, dpi) + icon_sz,
                };
                draw_monitor(&surf, icon_rect, m.is_portrait(), TEXT_PRIMARY);

                let pct_w = px(44.0, dpi);
                let name_right = w as f32 - pad_x - pct_w - px(8.0, dpi);
                if let Some(ref fnm) = fmt_name {
                    surf.draw_text(
                        &m.name,
                        fnm,
                        D2D_RECT_F {
                            left: icon_rect.right + px(9.0, dpi),
                            top: y,
                            right: name_right,
                            bottom: y + px(20.0, dpi),
                        },
                        TEXT_PRIMARY,
                    );
                }

                if let Some(ref fpct) = fmt_pct {
                    surf.draw_text_tabular(
                        &st.d2d,
                        &m.short_percent_text(),
                        fpct,
                        D2D_RECT_F {
                            left: w as f32 - pad_x - pct_w,
                            top: y,
                            right: w as f32 - pad_x,
                            bottom: y + px(20.0, dpi),
                        },
                        if m.ddc_ok { TEXT_PRIMARY } else { RED },
                    );
                }

                if let Some(ref fsub) = fmt_sub {
                    surf.draw_text_tabular(
                        &st.d2d,
                        &format_tooltip_subtitle(m),
                        fsub,
                        D2D_RECT_F {
                            left: icon_rect.right + px(9.0, dpi),
                            top: y + px(20.0, dpi),
                            right: w as f32 - pad_x,
                            bottom: y + row_h,
                        },
                        TEXT_MUTED,
                    );
                }

                y += row_h + gap;
            }

            let hint_div_y = (y - gap + px(5.0, dpi)).round();
            surf.fill_rect(
                D2D_RECT_F {
                    left: pad_x,
                    top: hint_div_y,
                    right: w as f32 - pad_x,
                    bottom: hint_div_y + 1.0,
                },
                DIVIDER,
            );
            if let Some(ref fsub) = fmt_sub {
                surf.draw_text(
                    "Колесо мыши — быстро менять яркость",
                    fsub,
                    D2D_RECT_F {
                        left: pad_x,
                        top: hint_div_y + px(5.0, dpi),
                        right: w as f32 - pad_x,
                        bottom: h as f32 - pad_y + px(2.0, dpi),
                    },
                    TEXT_MUTED,
                );
            }
        }

        surf.end();
        unsafe {
            let _ = BitBlt(hdc, 0, 0, w, h, Some(surf.hdc), 0, 0, SRCCOPY);
        }
    }

    unsafe {
        let _ = EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = lp.0 as *const CREATESTRUCTW;
            if !cs.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
            }
            LRESULT(1)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<TooltipState>;
            if let Some(cell) = ptr.as_ref() {
                paint_tooltip(hwnd, &cell.borrow());
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
