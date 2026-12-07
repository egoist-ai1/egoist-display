//! Стеклянное (Win11 Acrylic / iOS) всплывающее меню Egoist Display:
//! ползунки яркости, связка, пресеты, плавное расписание 07:00–17:00 (±5%) и защита глаз 10%.

use crate::ui::d2d::{D2DContext, Surface, TextAlign, Weight};
use crate::ui::icons::{draw_eye, draw_link, draw_monitor, draw_refresh, draw_warmth};
use crate::ui::theme::{
    AMBER, AMBER_SOFT, BG_CHIP, BG_GLASS_TINT, BG_HOVER, BG_SURFACE, DIVIDER, LIME, LIME_SOFT, RED,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, TRACK_BG,
};
use crate::ui::{apply_win11_card_chrome, monitor_work_area, trim_working_set};
use display_core::{
    apply_delta, clamp_popup_rect, compute_night_factor, effective_eye_care_pct,
    schedule_phase_label_ru, slider_x_to_percent, slider_x_to_range, AppConfig, DisplayMode,
    MonitorSnapshot, RectI, SizeI, EYE_CARE_MAX_PCT,
};
use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, EndPaint, InvalidateRect, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_ESCAPE, VK_LEFT, VK_RIGHT, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW,
    IsWindowVisible, LoadCursorW, PostMessageW, RegisterClassExW, SetForegroundWindow,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW, GWLP_USERDATA, HWND_TOPMOST,
    IDC_ARROW, SWP_SHOWWINDOW, SW_HIDE, WA_INACTIVE, WM_ACTIVATE, WM_CANCELMODE, WM_CAPTURECHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCCREATE, WM_PAINT, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows_numerics::Vector2;

const PRESETS: [u8; 4] = [5, 30, 65, 100];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlyoutAction {
    SetBrightness { key: String, percent: u8 },
    SetAllBrightness(u8),
    ToggleLinked,
    ToggleSchedule,
    ToggleEyeCare,
    SetEyeCareStrength(u8),
    AdjustEyeCareStrength(i8),
    Refresh,
    ToggleHidden(String),
    ToggleDisplayMode,
    ToggleAutostart,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum HitTarget {
    ToggleLinked,
    Refresh,
    ToggleEye(String),
    Slider { key: String, index: usize },
    EyeCareSlider,
    Preset(u8),
    ToggleSchedule,
    ToggleEyeCare,
    DisplayMode,
    Autostart,
    Quit,
}

#[derive(Debug, Clone)]
struct HitZone {
    rect: D2D_RECT_F,
    track_left: f32,
    track_right: f32,
    target: HitTarget,
}

#[derive(Debug, Clone)]
enum DragTarget {
    Brightness { key: String, left: f32, right: f32 },
    EyeCare { left: f32, right: f32 },
}

struct FlyoutState {
    d2d: Rc<D2DContext>,
    notify_hwnd: HWND,
    action_msg: u32,
    monitors: Vec<MonitorSnapshot>,
    config: AppConfig,
    minute_of_day: u16,
    autostart_on: bool,
    dpi: u32,
    acrylic: bool,
    hover_idx: Option<usize>,
    drag: Option<DragTarget>,
    scroll_y: f32,
    max_scroll_y: f32,
    zones: Vec<HitZone>,
    last_anchor: Option<RectI>,
    surface: Option<Surface>,
    last_closed_at: Option<Instant>,
    pending_actions: Vec<FlyoutAction>,
}

pub struct FlyoutWindow {
    hwnd: HWND,
    state: Box<RefCell<FlyoutState>>,
}

impl FlyoutWindow {
    pub fn new(
        d2d: Rc<D2DContext>,
        notify_hwnd: HWND,
        action_msg: u32,
        dpi: u32,
    ) -> windows::core::Result<Self> {
        let hinst = unsafe { GetModuleHandleW(None)? };
        let class_name = w!("EgoistDisplay_Flyout");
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

        let mut state = Box::new(RefCell::new(FlyoutState {
            d2d,
            notify_hwnd,
            action_msg,
            monitors: Vec::new(),
            config: AppConfig::default(),
            minute_of_day: 720,
            autostart_on: false,
            dpi: dpi.max(96),
            acrylic: false,
            hover_idx: None,
            drag: None,
            scroll_y: 0.0,
            max_scroll_y: 0.0,
            zones: Vec::new(),
            last_anchor: None,
            surface: None,
            last_closed_at: None,
            pending_actions: Vec::new(),
        }));

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class_name,
                w!("Egoist Display"),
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

    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) }.as_bool()
    }

    pub fn just_closed(&self) -> bool {
        self.state
            .borrow()
            .last_closed_at
            .is_some_and(|t| t.elapsed().as_millis() < 260)
    }

    pub fn show(
        &self,
        anchor: RectI,
        monitors: &[MonitorSnapshot],
        config: &AppConfig,
        minute_of_day: u16,
        autostart_on: bool,
        dpi: u32,
    ) {
        let (w_px, h_px) = {
            let mut st = self.state.borrow_mut();
            st.monitors = monitors.to_vec();
            st.config = config.clone();
            st.minute_of_day = minute_of_day;
            st.autostart_on = autostart_on;
            st.dpi = dpi.max(96);
            st.hover_idx = None;
            st.drag = None;
            st.scroll_y = 0.0;
            st.last_anchor = Some(anchor);
            let (w, h, content_h, body_h) = calc_flyout_layout(&st.monitors, st.dpi);
            st.max_scroll_y = (content_h - body_h).max(0.0);
            (w, h)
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
                SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(self.hwnd);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn update_data(
        &self,
        monitors: &[MonitorSnapshot],
        config: &AppConfig,
        minute_of_day: u16,
        autostart_on: bool,
    ) {
        if !self.is_visible() {
            return;
        }
        let resize_rect = {
            let mut st = self.state.borrow_mut();
            st.monitors = monitors.to_vec();
            st.config = config.clone();
            st.minute_of_day = minute_of_day;
            st.autostart_on = autostart_on;
            let (w_px, h_px, content_h, body_h) = calc_flyout_layout(&st.monitors, st.dpi);
            st.max_scroll_y = (content_h - body_h).max(0.0);
            st.scroll_y = st.scroll_y.clamp(0.0, st.max_scroll_y);

            let mut cr = RECT::default();
            let _ = unsafe { GetClientRect(self.hwnd, &mut cr) };
            let cur_w = cr.right - cr.left;
            let cur_h = cr.bottom - cr.top;
            if let Some(anchor) = st.last_anchor.filter(|_| cur_w != w_px || cur_h != h_px) {
                let work = monitor_work_area(anchor);
                let margin = (12 * st.dpi as i32) / 96;
                Some(clamp_popup_rect(
                    anchor,
                    SizeI {
                        width: w_px,
                        height: h_px,
                    },
                    work,
                    margin,
                ))
            } else {
                None
            }
        };
        if let Some(rect) = resize_rect {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
                );
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn hide(&self) {
        let had_drag = {
            let mut st = self.state.borrow_mut();
            st.last_closed_at = Some(Instant::now());
            st.surface = None;
            st.drag.take().is_some()
        };
        if had_drag {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        trim_working_set();
    }

    pub fn take_actions(&self) -> Vec<FlyoutAction> {
        std::mem::take(&mut self.state.borrow_mut().pending_actions)
    }
}

impl Drop for FlyoutWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn px(v: f32, dpi: u32) -> f32 {
    v * (dpi as f32 / 96.0)
}

fn calc_content_height(monitors: &[MonitorSnapshot], dpi: u32) -> f32 {
    if monitors.is_empty() {
        return px(58.0, dpi);
    }
    let row_h = px(70.0, dpi);
    let gap = px(12.0, dpi);
    (monitors.len() as f32) * row_h + ((monitors.len() - 1) as f32) * gap
}

fn calc_flyout_layout(monitors: &[MonitorSnapshot], dpi: u32) -> (i32, i32, f32, f32) {
    let width = px(320.0, dpi);
    let pad_y = px(14.0, dpi);
    let header_h = px(28.0, dpi);
    let eye_slider_h = px(62.0, dpi);
    let presets_h = px(26.0, dpi);
    let modes_h = px(30.0, dpi);
    let footer_h = px(30.0, dpi);

    let content_h = calc_content_height(monitors, dpi);
    let body_h = content_h.min(px(280.0, dpi));

    let total_h = pad_y
        + header_h
        + px(12.0, dpi)
        + body_h
        + px(10.0, dpi)
        + eye_slider_h
        + px(10.0, dpi)
        + presets_h
        + px(8.0, dpi)
        + modes_h
        + px(14.0, dpi)
        + footer_h
        + pad_y;
    (width.round() as i32, total_h.round() as i32, content_h, body_h)
}

fn contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
}

fn format_monitor_meta(m: &MonitorSnapshot, is_hidden: bool) -> String {
    let mut parts = Vec::new();
    if m.is_primary {
        parts.push("Основной".to_string());
    } else if m.is_portrait() {
        parts.push("Портрет".to_string());
    }
    parts.push(m.connection.label_ru().to_string());
    parts.push(m.resolution_text());
    if m.hdr_enabled {
        parts.push("HDR".to_string());
    }
    if !m.ddc_ok {
        parts.push("DDC/CI недоступен".to_string());
    }
    if is_hidden {
        parts.push("скрыт".to_string());
    }
    parts.join(" · ")
}

fn count_label_ru(n: usize) -> String {
    match n {
        0 => "нет".to_string(),
        1 => "1 экран".to_string(),
        2..=4 => format!("{n} экрана"),
        _ => format!("{n} экранов"),
    }
}

fn push_action(st: &mut FlyoutState, action: FlyoutAction) {
    st.pending_actions.push(action);
    let _ = unsafe { PostMessageW(Some(st.notify_hwnd), st.action_msg, WPARAM(0), LPARAM(0)) };
}

fn paint_flyout(hwnd: HWND, st: &mut FlyoutState) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    let mut cr = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut cr) };
    let w = (cr.right - cr.left).max(1);
    let h = (cr.bottom - cr.top).max(1);
    let dpi = st.dpi;

    st.zones.clear();

    let need_new = st
        .surface
        .as_ref()
        .is_none_or(|s| s.width != w || s.height != h);
    if need_new {
        st.surface = if st.acrylic {
            Surface::new_transparent(&st.d2d, w, h).ok()
        } else {
            Surface::new_opaque(&st.d2d, w, h).ok()
        };
    }

    if let Some(surf) = st.surface.take() {
        surf.begin(if st.acrylic { BG_GLASS_TINT } else { BG_SURFACE });

        let pad_x = px(16.0, dpi);
        let pad_y = px(14.0, dpi);
        let disp = st.d2d.display_font_family();
        let ui = st.d2d.ui_font_family();

        let fmt_title = st
            .d2d
            .text_format(disp, px(13.5, dpi), Weight::SemiBold, TextAlign::Left)
            .ok();
        let fmt_count = st
            .d2d
            .text_format(ui, px(11.5, dpi), Weight::Regular, TextAlign::Right)
            .ok();
        let fmt_name = st
            .d2d
            .text_format(ui, px(13.5, dpi), Weight::Medium, TextAlign::Left)
            .ok();
        let fmt_meta = st
            .d2d
            .text_format(ui, px(11.5, dpi), Weight::Regular, TextAlign::Left)
            .ok();
        let fmt_pct = st
            .d2d
            .text_format(disp, px(15.5, dpi), Weight::SemiBold, TextAlign::Right)
            .ok();
        let fmt_btn = st
            .d2d
            .text_format(ui, px(12.0, dpi), Weight::Medium, TextAlign::Center)
            .ok();

        // Шапка
        let header_h = px(28.0, dpi);
        let btn_sz = px(26.0, dpi);
        let ref_btn = D2D_RECT_F {
            left: w as f32 - pad_x - btn_sz,
            top: pad_y + px(1.0, dpi),
            right: w as f32 - pad_x,
            bottom: pad_y + px(1.0, dpi) + btn_sz,
        };
        let link_btn = D2D_RECT_F {
            left: ref_btn.left - px(4.0, dpi) - btn_sz,
            top: ref_btn.top,
            right: ref_btn.left - px(4.0, dpi),
            bottom: ref_btn.bottom,
        };

        if let Some(ref ft) = fmt_title {
            surf.draw_text(
                "Egoist Display",
                ft,
                D2D_RECT_F {
                    left: pad_x,
                    top: pad_y,
                    right: pad_x + px(132.0, dpi),
                    bottom: pad_y + header_h,
                },
                TEXT_PRIMARY,
            );
        }
        if let Some(ref fc) = fmt_count {
            surf.draw_text(
                &count_label_ru(st.monitors.len()),
                fc,
                D2D_RECT_F {
                    left: pad_x + px(124.0, dpi),
                    top: pad_y,
                    right: link_btn.left - px(8.0, dpi),
                    bottom: pad_y + header_h,
                },
                TEXT_MUTED,
            );
        }

        let link_idx = st.zones.len();
        st.zones.push(HitZone {
            rect: link_btn,
            track_left: 0.0,
            track_right: 0.0,
            target: HitTarget::ToggleLinked,
        });
        if st.config.linked {
            surf.fill_rounded_rect(link_btn, px(7.0, dpi), LIME_SOFT);
        } else if st.hover_idx == Some(link_idx) {
            surf.fill_rounded_rect(link_btn, px(7.0, dpi), BG_HOVER);
        }
        draw_link(
            &surf,
            D2D_RECT_F {
                left: link_btn.left + px(5.0, dpi),
                top: link_btn.top + px(5.0, dpi),
                right: link_btn.right - px(5.0, dpi),
                bottom: link_btn.bottom - px(5.0, dpi),
            },
            if st.config.linked {
                LIME
            } else if st.hover_idx == Some(link_idx) {
                TEXT_PRIMARY
            } else {
                TEXT_SECONDARY
            },
        );

        let ref_idx = st.zones.len();
        st.zones.push(HitZone {
            rect: ref_btn,
            track_left: 0.0,
            track_right: 0.0,
            target: HitTarget::Refresh,
        });
        if st.hover_idx == Some(ref_idx) {
            surf.fill_rounded_rect(ref_btn, px(7.0, dpi), BG_HOVER);
        }
        draw_refresh(
            &st.d2d,
            &surf,
            D2D_RECT_F {
                left: ref_btn.left + px(5.5, dpi),
                top: ref_btn.top + px(5.5, dpi),
                right: ref_btn.right - px(5.5, dpi),
                bottom: ref_btn.bottom - px(5.5, dpi),
            },
            if st.hover_idx == Some(ref_idx) {
                LIME
            } else {
                TEXT_SECONDARY
            },
        );

        let head_div_y = (pad_y + header_h + px(4.0, dpi)).round();
        surf.fill_rect(
            D2D_RECT_F {
                left: pad_x,
                top: head_div_y,
                right: w as f32 - pad_x,
                bottom: head_div_y + 1.0,
            },
            DIVIDER,
        );

        let footer_btn_h = px(30.0, dpi);
        let footer_div_y = (h as f32 - pad_y - footer_btn_h - px(7.0, dpi)).round();
        let modes_h = px(30.0, dpi);
        let modes_top = footer_div_y - px(7.0, dpi) - modes_h;
        let presets_h = px(26.0, dpi);
        let presets_top = modes_top - px(8.0, dpi) - presets_h;
        let eye_slider_h = px(62.0, dpi);
        let eye_section_top = presets_top - px(10.0, dpi) - eye_slider_h;
        let body_top = head_div_y + px(8.0, dpi);
        let body_bottom = (eye_section_top - px(10.0, dpi)).max(body_top + 1.0);
        let body_h = body_bottom - body_top;
        let content_h = calc_content_height(&st.monitors, dpi);
        let max_scroll = (content_h - body_h).max(0.0);
        st.max_scroll_y = max_scroll;
        st.scroll_y = st.scroll_y.clamp(0.0, max_scroll);

        let body_clip = D2D_RECT_F {
            left: 0.0,
            top: body_top,
            right: w as f32,
            bottom: body_bottom,
        };
        surf.push_clip(body_clip);

        let row_h = px(70.0, dpi);
        let gap = px(12.0, dpi);
        let mut y = body_top - st.scroll_y;

        if st.monitors.is_empty() {
            if let Some(ref fnm) = fmt_name {
                surf.draw_text(
                    "Мониторы не найдены",
                    fnm,
                    D2D_RECT_F {
                        left: pad_x,
                        top: y + px(4.0, dpi),
                        right: w as f32 - pad_x,
                        bottom: y + px(26.0, dpi),
                    },
                    TEXT_SECONDARY,
                );
            }
            if let Some(ref fm) = fmt_meta {
                surf.draw_text(
                    "Нажмите ↻ для повторного поиска экранов",
                    fm,
                    D2D_RECT_F {
                        left: pad_x,
                        top: y + px(26.0, dpi),
                        right: w as f32 - pad_x,
                        bottom: y + px(46.0, dpi),
                    },
                    TEXT_MUTED,
                );
            }
        } else {
            for (i, m) in st.monitors.iter().enumerate() {
                if y + row_h < body_top {
                    y += row_h + gap;
                    continue;
                }
                if y > body_bottom {
                    break;
                }
                if i > 0 {
                    let div_y = (y - gap * 0.5).round();
                    if div_y >= body_top && div_y <= body_bottom {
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
                }

                let is_hidden = st.config.hidden_keys.contains(&m.key);
                let eye_rect = D2D_RECT_F {
                    left: pad_x - px(2.0, dpi),
                    top: y + px(2.0, dpi),
                    right: pad_x + px(23.0, dpi),
                    bottom: y + px(27.0, dpi),
                };
                let hit_top = eye_rect.top.max(body_top);
                let hit_bottom = eye_rect.bottom.min(body_bottom);
                let eye_hovered = if hit_bottom - hit_top >= px(6.0, dpi) {
                    let eye_idx = st.zones.len();
                    st.zones.push(HitZone {
                        rect: D2D_RECT_F {
                            left: eye_rect.left,
                            top: hit_top,
                            right: eye_rect.right,
                            bottom: hit_bottom,
                        },
                        track_left: 0.0,
                        track_right: 0.0,
                        target: HitTarget::ToggleEye(m.key.clone()),
                    });
                    st.hover_idx == Some(eye_idx)
                } else {
                    false
                };
                if eye_hovered {
                    surf.fill_rounded_rect(eye_rect, px(7.0, dpi), BG_HOVER);
                }

                let glyph_box = D2D_RECT_F {
                    left: eye_rect.left + px(4.5, dpi),
                    top: eye_rect.top + px(4.5, dpi),
                    right: eye_rect.right - px(4.5, dpi),
                    bottom: eye_rect.bottom - px(4.5, dpi),
                };
                if eye_hovered || is_hidden {
                    draw_eye(
                        &st.d2d,
                        &surf,
                        glyph_box,
                        is_hidden,
                        if is_hidden { TEXT_MUTED } else { TEXT_PRIMARY },
                    );
                } else {
                    draw_monitor(&surf, glyph_box, m.is_portrait(), TEXT_PRIMARY);
                }

                let pct_w = px(50.0, dpi);
                let name_left = eye_rect.right + px(7.0, dpi);
                let name_right = w as f32 - pad_x - pct_w - px(8.0, dpi);

                let is_dragging_this = matches!(
                    st.drag,
                    Some(DragTarget::Brightness { ref key, .. }) if key == &m.key
                );

                let slider_top = y + px(44.0, dpi);
                let slider_bottom = slider_top + px(24.0, dpi);
                let knob_r = px(6.5, dpi);
                let track_left = pad_x + knob_r;
                let track_right = (w as f32 - pad_x - knob_r).max(track_left + 10.0);

                let mut slider_hovered = false;
                if m.ddc_ok {
                    let s_hit_top = slider_top.max(body_top);
                    let s_hit_bottom = slider_bottom.min(body_bottom);
                    if s_hit_bottom - s_hit_top >= px(8.0, dpi) {
                        let s_idx = st.zones.len();
                        st.zones.push(HitZone {
                            rect: D2D_RECT_F {
                                left: pad_x,
                                top: s_hit_top,
                                right: w as f32 - pad_x,
                                bottom: s_hit_bottom,
                            },
                            track_left,
                            track_right,
                            target: HitTarget::Slider {
                                key: m.key.clone(),
                                index: i,
                            },
                        });
                        slider_hovered = st.hover_idx == Some(s_idx);
                    }
                }

                let active_accent =
                    is_dragging_this || slider_hovered || (st.config.linked && m.ddc_ok);
                let pct_color = if !m.ddc_ok {
                    RED
                } else if is_hidden {
                    TEXT_MUTED
                } else if active_accent {
                    LIME
                } else {
                    TEXT_PRIMARY
                };

                if let Some(ref fp) = fmt_pct {
                    surf.draw_text_tabular(
                        &st.d2d,
                        &m.short_percent_text(),
                        fp,
                        D2D_RECT_F {
                            left: w as f32 - pad_x - pct_w,
                            top: y,
                            right: w as f32 - pad_x,
                            bottom: y + px(22.0, dpi),
                        },
                        pct_color,
                    );
                }

                if let Some(ref fnm) = fmt_name {
                    surf.draw_text(
                        &m.name,
                        fnm,
                        D2D_RECT_F {
                            left: name_left,
                            top: y,
                            right: name_right,
                            bottom: y + px(21.0, dpi),
                        },
                        if is_hidden {
                            TEXT_SECONDARY
                        } else {
                            TEXT_PRIMARY
                        },
                    );
                }

                if let Some(ref fm) = fmt_meta {
                    surf.draw_text(
                        &format_monitor_meta(m, is_hidden),
                        fm,
                        D2D_RECT_F {
                            left: name_left,
                            top: y + px(21.0, dpi),
                            right: w as f32 - pad_x,
                            bottom: y + px(38.0, dpi),
                        },
                        if m.ddc_ok { TEXT_MUTED } else { RED },
                    );
                }

                // Стеклянный ползунок (5 px трек + 13–14 px объёмный бегунок)
                let track_cy = (slider_top + slider_bottom) * 0.5;
                let track_h = px(5.0, dpi);
                let track_rect = D2D_RECT_F {
                    left: track_left,
                    top: track_cy - track_h * 0.5,
                    right: track_right,
                    bottom: track_cy + track_h * 0.5,
                };
                surf.fill_rounded_rect(track_rect, track_h * 0.5, TRACK_BG);

                if let Some(pct) = m.brightness {
                    let frac = (pct as f32 / 100.0).clamp(0.0, 1.0);
                    let knob_x = track_left + (track_right - track_left) * frac;
                    let fill_col = if active_accent { LIME } else { TEXT_PRIMARY };
                    if knob_x > track_left + 1.0 {
                        surf.fill_rounded_rect(
                            D2D_RECT_F {
                                left: track_left,
                                top: track_rect.top,
                                right: knob_x,
                                bottom: track_rect.bottom,
                            },
                            track_h * 0.5,
                            fill_col,
                        );
                    }
                    let r_draw = if is_dragging_this || slider_hovered {
                        knob_r + px(0.8, dpi)
                    } else {
                        knob_r
                    };
                    let center = Vector2 {
                        X: knob_x,
                        Y: track_cy,
                    };
                    surf.fill_ellipse(center, r_draw, r_draw, fill_col);
                    surf.fill_ellipse(center, r_draw * 0.42, r_draw * 0.42, BG_SURFACE);
                }

                y += row_h + gap;
            }
        }

        if max_scroll > 0.5 {
            let thumb_h = ((body_h / content_h) * body_h)
                .max(px(20.0, dpi))
                .min(body_h);
            let thumb_top = body_top + (st.scroll_y / max_scroll) * (body_h - thumb_h);
            let sb_x = w as f32 - px(5.0, dpi);
            surf.fill_rounded_rect(
                D2D_RECT_F {
                    left: sb_x,
                    top: thumb_top,
                    right: sb_x + px(2.5, dpi),
                    bottom: thumb_top + thumb_h,
                },
                px(1.25, dpi),
                TEXT_MUTED,
            );
        }

        surf.pop_clip();

        // Фиксированный слайдер «Тёплый тон» (снижение синего 0..=40%)
        let eye_div_y = (eye_section_top - px(5.0, dpi)).round();
        surf.fill_rect(
            D2D_RECT_F {
                left: pad_x,
                top: eye_div_y,
                right: w as f32 - pad_x,
                bottom: eye_div_y + 1.0,
            },
            DIVIDER,
        );

        let eff_pct = effective_eye_care_pct(&st.config.eye_care, &st.config.schedule, st.minute_of_day);
        let is_dragging_eye = matches!(st.drag, Some(DragTarget::EyeCare { .. }));
        let warm_btn = D2D_RECT_F {
            left: pad_x - px(2.0, dpi),
            top: eye_section_top + px(2.0, dpi),
            right: pad_x + px(23.0, dpi),
            bottom: eye_section_top + px(27.0, dpi),
        };
        let warm_btn_idx = st.zones.len();
        st.zones.push(HitZone {
            rect: warm_btn,
            track_left: 0.0,
            track_right: 0.0,
            target: HitTarget::ToggleEyeCare,
        });
        let warm_hovered = st.hover_idx == Some(warm_btn_idx);
        if warm_hovered {
            surf.fill_rounded_rect(warm_btn, px(7.0, dpi), BG_HOVER);
        }
        draw_warmth(
            &st.d2d,
            &surf,
            D2D_RECT_F {
                left: warm_btn.left + px(4.5, dpi),
                top: warm_btn.top + px(4.5, dpi),
                right: warm_btn.right - px(4.5, dpi),
                bottom: warm_btn.bottom - px(4.5, dpi),
            },
            if eff_pct > 0 {
                AMBER
            } else if warm_hovered {
                TEXT_PRIMARY
            } else {
                TEXT_SECONDARY
            },
        );

        let eye_pct_w = px(56.0, dpi);
        let eye_name_left = warm_btn.right + px(7.0, dpi);
        let eye_name_right = w as f32 - pad_x - eye_pct_w - px(8.0, dpi);
        if let Some(ref fnm) = fmt_name {
            surf.draw_text(
                "Тёплый тон",
                fnm,
                D2D_RECT_F {
                    left: eye_name_left,
                    top: eye_section_top,
                    right: eye_name_right,
                    bottom: eye_section_top + px(20.0, dpi),
                },
                if eff_pct > 0 {
                    TEXT_PRIMARY
                } else {
                    TEXT_SECONDARY
                },
            );
        }

        let eye_sub = if st.config.eye_care.enabled && st.config.eye_care.only_at_night {
            if eff_pct == 0 {
                "Авто 17:00–07:00 · ждёт вечера"
            } else if eff_pct < st.config.eye_care.strength_pct {
                "Авто 17:00–07:00 · переход"
            } else {
                "Авто 17:00–07:00 · активно"
            }
        } else if st.config.eye_care.enabled {
            "Снижение синего · вручную"
        } else {
            "Снижение синего · выкл"
        };
        if let Some(ref fm) = fmt_meta {
            surf.draw_text(
                eye_sub,
                fm,
                D2D_RECT_F {
                    left: eye_name_left,
                    top: eye_section_top + px(20.0, dpi),
                    right: eye_name_right,
                    bottom: eye_section_top + px(36.0, dpi),
                },
                TEXT_MUTED,
            );
        }

        let eye_pct_lbl = if eff_pct > 0 {
            format!("−{eff_pct}%")
        } else {
            "0%".to_string()
        };
        if let Some(ref fp) = fmt_pct {
            surf.draw_text_tabular(
                &st.d2d,
                &eye_pct_lbl,
                fp,
                D2D_RECT_F {
                    left: w as f32 - pad_x - eye_pct_w,
                    top: eye_section_top,
                    right: w as f32 - pad_x,
                    bottom: eye_section_top + px(22.0, dpi),
                },
                if eff_pct > 0 || is_dragging_eye {
                    AMBER
                } else {
                    TEXT_MUTED
                },
            );
        }

        let eye_slider_top = eye_section_top + px(38.0, dpi);
        let eye_slider_bottom = eye_section_top + px(62.0, dpi);
        let eye_knob_r = px(6.5, dpi);
        let eye_track_left = pad_x + eye_knob_r;
        let eye_track_right = (w as f32 - pad_x - eye_knob_r).max(eye_track_left + 10.0);
        let eye_slider_idx = st.zones.len();
        st.zones.push(HitZone {
            rect: D2D_RECT_F {
                left: pad_x,
                top: eye_slider_top,
                right: w as f32 - pad_x,
                bottom: eye_slider_bottom,
            },
            track_left: eye_track_left,
            track_right: eye_track_right,
            target: HitTarget::EyeCareSlider,
        });
        let eye_slider_hovered = st.hover_idx == Some(eye_slider_idx);

        let eye_cy = (eye_slider_top + eye_slider_bottom) * 0.5;
        let eye_track_h = px(5.0, dpi);
        let eye_track_rect = D2D_RECT_F {
            left: eye_track_left,
            top: eye_cy - eye_track_h * 0.5,
            right: eye_track_right,
            bottom: eye_cy + eye_track_h * 0.5,
        };
        surf.fill_rounded_rect(eye_track_rect, eye_track_h * 0.5, TRACK_BG);

        let eye_frac = (eff_pct as f32 / f32::from(EYE_CARE_MAX_PCT)).clamp(0.0, 1.0);
        let eye_knob_x = eye_track_left + (eye_track_right - eye_track_left) * eye_frac;
        let active_eye = eff_pct > 0 || is_dragging_eye || eye_slider_hovered;
        let eye_fill_col = if active_eye { AMBER } else { TEXT_SECONDARY };
        if eye_knob_x > eye_track_left + 1.0 {
            surf.fill_rounded_rect(
                D2D_RECT_F {
                    left: eye_track_left,
                    top: eye_track_rect.top,
                    right: eye_knob_x,
                    bottom: eye_track_rect.bottom,
                },
                eye_track_h * 0.5,
                eye_fill_col,
            );
        }
        let eye_r_draw = if is_dragging_eye || eye_slider_hovered {
            eye_knob_r + px(0.8, dpi)
        } else {
            eye_knob_r
        };
        let eye_center = Vector2 {
            X: eye_knob_x,
            Y: eye_cy,
        };
        surf.fill_ellipse(eye_center, eye_r_draw, eye_r_draw, eye_fill_col);
        surf.fill_ellipse(eye_center, eye_r_draw * 0.42, eye_r_draw * 0.42, BG_SURFACE);

        // Быстрые пресеты: 5% · 30% · 65% · 100%
        let inner_w = w as f32 - pad_x * 2.0;
        let preset_gap = px(6.0, dpi);
        let preset_w = (inner_w - preset_gap * 3.0) / 4.0;
        let all_match = |target: u8| {
            let mut has_any = false;
            for m in &st.monitors {
                if m.ddc_ok {
                    has_any = true;
                    if m.brightness != Some(target) {
                        return false;
                    }
                }
            }
            has_any
        };
        for (idx_p, &val) in PRESETS.iter().enumerate() {
            let left = pad_x + (preset_w + preset_gap) * idx_p as f32;
            let p_rect = D2D_RECT_F {
                left,
                top: presets_top,
                right: left + preset_w,
                bottom: presets_top + presets_h,
            };
            let z_idx = st.zones.len();
            st.zones.push(HitZone {
                rect: p_rect,
                track_left: 0.0,
                track_right: 0.0,
                target: HitTarget::Preset(val),
            });
            let active = all_match(val);
            let hov = st.hover_idx == Some(z_idx);
            let bg = if active {
                LIME_SOFT
            } else if hov {
                BG_HOVER
            } else {
                BG_CHIP
            };
            surf.fill_rounded_rect(p_rect, px(8.0, dpi), bg);
            if let Some(ref fb) = fmt_btn {
                surf.draw_text(
                    &format!("{val}%"),
                    fb,
                    p_rect,
                    if active {
                        LIME
                    } else if hov {
                        TEXT_PRIMARY
                    } else {
                        TEXT_SECONDARY
                    },
                );
            }
        }

        // Два стеклянных тумблера: Авто 07–17 (±5%) и Защита глаз (10% по умолчанию)
        let mode_gap = px(6.0, dpi);
        let mode_w = (inner_w - mode_gap) * 0.5;
        let sched_rect = D2D_RECT_F {
            left: pad_x,
            top: modes_top,
            right: pad_x + mode_w,
            bottom: modes_top + modes_h,
        };
        let eye_care_rect = D2D_RECT_F {
            left: pad_x + mode_w + mode_gap,
            top: modes_top,
            right: w as f32 - pad_x,
            bottom: modes_top + modes_h,
        };
        let sched_lbl = if st.config.schedule.enabled {
            schedule_phase_label_ru(&st.config.schedule, st.minute_of_day)
        } else {
            "Авто 07–17".to_string()
        };
        let eye_lbl = if st.config.eye_care.enabled && st.config.eye_care.only_at_night {
            format!("Ночь −{}%", st.config.eye_care.strength_pct)
        } else {
            format!("Глаза −{}%", st.config.eye_care.strength_pct)
        };
        let chips = [
            (
                sched_rect,
                sched_lbl,
                st.config.schedule.enabled,
                HitTarget::ToggleSchedule,
                LIME,
                LIME_SOFT,
            ),
            (
                eye_care_rect,
                eye_lbl,
                st.config.eye_care.enabled,
                HitTarget::ToggleEyeCare,
                AMBER,
                AMBER_SOFT,
            ),
        ];
        for (rect, lbl, active, target, accent, accent_soft) in chips {
            let z_idx = st.zones.len();
            st.zones.push(HitZone {
                rect,
                track_left: 0.0,
                track_right: 0.0,
                target,
            });
            let hov = st.hover_idx == Some(z_idx);
            let bg = if active {
                accent_soft
            } else if hov {
                BG_HOVER
            } else {
                BG_CHIP
            };
            surf.fill_rounded_rect(rect, px(8.0, dpi), bg);
            if active {
                let dot_r = px(2.5, dpi);
                surf.fill_ellipse(
                    Vector2 {
                        X: rect.left + px(11.0, dpi),
                        Y: (rect.top + rect.bottom) * 0.5,
                    },
                    dot_r,
                    dot_r,
                    accent,
                );
            }
            if let Some(ref fb) = fmt_btn {
                let text_rect = if active {
                    D2D_RECT_F {
                        left: rect.left + px(11.0, dpi),
                        top: rect.top,
                        right: rect.right,
                        bottom: rect.bottom,
                    }
                } else {
                    rect
                };
                surf.draw_text(
                    &lbl,
                    fb,
                    text_rect,
                    if active {
                        accent
                    } else if hov {
                        TEXT_PRIMARY
                    } else {
                        TEXT_SECONDARY
                    },
                );
            }
        }

        // Нижняя панель действий
        surf.fill_rect(
            D2D_RECT_F {
                left: pad_x,
                top: footer_div_y,
                right: w as f32 - pad_x,
                bottom: footer_div_y + 1.0,
            },
            DIVIDER,
        );

        let btn_top = footer_div_y + px(6.0, dpi);
        let btn_gap = px(6.0, dpi);
        let w_mode = (inner_w - btn_gap * 2.0) * 0.34;
        let w_auto = (inner_w - btn_gap * 2.0) * 0.40;

        let mode_lbl = match st.config.display_mode {
            DisplayMode::TaskbarWidget => "Панель",
            DisplayMode::TrayOnly => "Трей",
        };
        let buttons = [
            (
                D2D_RECT_F {
                    left: pad_x,
                    top: btn_top,
                    right: pad_x + w_mode,
                    bottom: btn_top + footer_btn_h,
                },
                mode_lbl,
                st.config.display_mode == DisplayMode::TaskbarWidget,
                HitTarget::DisplayMode,
                false,
            ),
            (
                D2D_RECT_F {
                    left: pad_x + w_mode + btn_gap,
                    top: btn_top,
                    right: pad_x + w_mode + btn_gap + w_auto,
                    bottom: btn_top + footer_btn_h,
                },
                "Автозапуск",
                st.autostart_on,
                HitTarget::Autostart,
                false,
            ),
            (
                D2D_RECT_F {
                    left: pad_x + w_mode + btn_gap + w_auto + btn_gap,
                    top: btn_top,
                    right: w as f32 - pad_x,
                    bottom: btn_top + footer_btn_h,
                },
                "Выход",
                false,
                HitTarget::Quit,
                true,
            ),
        ];

        for (rect, label, active, target, is_danger) in buttons {
            let z_idx = st.zones.len();
            st.zones.push(HitZone {
                rect,
                track_left: 0.0,
                track_right: 0.0,
                target,
            });
            let hovered = st.hover_idx == Some(z_idx);
            if hovered {
                surf.fill_rounded_rect(rect, px(8.0, dpi), BG_HOVER);
            }
            let txt_col = if is_danger && hovered {
                RED
            } else if active || hovered {
                TEXT_PRIMARY
            } else {
                TEXT_SECONDARY
            };
            if active {
                let dot_r = px(2.5, dpi);
                surf.fill_ellipse(
                    Vector2 {
                        X: rect.left + px(11.0, dpi),
                        Y: (rect.top + rect.bottom) * 0.5,
                    },
                    dot_r,
                    dot_r,
                    LIME,
                );
            }
            if let Some(ref fb) = fmt_btn {
                let text_rect = if active {
                    D2D_RECT_F {
                        left: rect.left + px(11.0, dpi),
                        top: rect.top,
                        right: rect.right,
                        bottom: rect.bottom,
                    }
                } else {
                    rect
                };
                surf.draw_text(label, fb, text_rect, txt_col);
            }
        }

        surf.end();
        unsafe {
            let _ = BitBlt(hdc, 0, 0, w, h, Some(surf.hdc), 0, 0, SRCCOPY);
        }
        st.surface = Some(surf);
    }

    unsafe {
        let _ = EndPaint(hwnd, &ps);
    }
}

fn apply_slider_drag(st: &mut FlyoutState, key: &str, x: f32, left: f32, right: f32) -> bool {
    let target_pct = slider_x_to_percent(x, left, right);
    let current = st
        .monitors
        .iter()
        .find(|m| m.key == key)
        .and_then(|m| m.brightness);
    if current == Some(target_pct) {
        return false;
    }

    if st.config.linked {
        let delta = current.map(|c| target_pct as i16 - c as i16).unwrap_or(0);
        let updates: Vec<(String, u8)> = st
            .monitors
            .iter()
            .filter(|m| m.ddc_ok)
            .map(|m| {
                let new_v = if m.key == key {
                    target_pct
                } else if let Some(b) = m.brightness {
                    apply_delta(b, delta)
                } else {
                    target_pct
                };
                (m.key.clone(), new_v)
            })
            .collect();
        for (k, v) in updates {
            if let Some(m) = st.monitors.iter_mut().find(|x| x.key == k) {
                m.brightness = Some(v);
            }
            push_action(st, FlyoutAction::SetBrightness { key: k, percent: v });
        }
    } else {
        if let Some(m) = st.monitors.iter_mut().find(|x| x.key == key) {
            m.brightness = Some(target_pct);
        }
        push_action(
            st,
            FlyoutAction::SetBrightness {
                key: key.to_string(),
                percent: target_pct,
            },
        );
    }
    true
}

fn apply_eye_care_pct(st: &mut FlyoutState, pct: u8) {
    let clamped = pct.min(EYE_CARE_MAX_PCT);
    if clamped == 0 {
        st.config.eye_care.enabled = false;
        st.config.eye_care.only_at_night = false;
    } else {
        let prev_only_night = st.config.eye_care.only_at_night;
        st.config.eye_care.strength_pct = clamped;
        st.config.eye_care.enabled = true;
        st.config.eye_care.only_at_night = st.config.schedule.enabled
            && prev_only_night
            && compute_night_factor(&st.config.schedule, st.minute_of_day) >= 0.99;
    }
    push_action(st, FlyoutAction::SetEyeCareStrength(clamped));
}

fn apply_eye_care_drag(st: &mut FlyoutState, x: f32, left: f32, right: f32) -> bool {
    let pct = slider_x_to_range(x, left, right, EYE_CARE_MAX_PCT);
    let current = effective_eye_care_pct(&st.config.eye_care, &st.config.schedule, st.minute_of_day);
    if current == 0 && pct == 0 && st.config.eye_care.enabled && st.config.eye_care.only_at_night {
        return false;
    }
    if current == pct && (pct == 0) == !st.config.eye_care.enabled {
        return false;
    }
    apply_eye_care_pct(st, pct);
    true
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<FlyoutState>;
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
            if let Some(cell) = ptr.as_ref() {
                paint_flyout(hwnd, &mut cell.borrow_mut());
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_LBUTTONDOWN => {
            if let Some(cell) = ptr.as_ref() {
                let x = (lp.0 & 0xFFFF) as i16 as f32;
                let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
                let mut started = false;
                {
                    let mut st = cell.borrow_mut();
                    let mut hit_drag = None;
                    for z in &st.zones {
                        if contains(z.rect, x, y) {
                            match z.target {
                                HitTarget::Slider { ref key, .. } => {
                                    hit_drag = Some(DragTarget::Brightness {
                                        key: key.clone(),
                                        left: z.track_left,
                                        right: z.track_right,
                                    });
                                }
                                HitTarget::EyeCareSlider => {
                                    hit_drag = Some(DragTarget::EyeCare {
                                        left: z.track_left,
                                        right: z.track_right,
                                    });
                                }
                                _ => {}
                            }
                            break;
                        }
                    }
                    if let Some(drag) = hit_drag {
                        st.drag = Some(drag.clone());
                        started = match drag {
                            DragTarget::Brightness { key, left, right } => {
                                apply_slider_drag(&mut st, &key, x, left, right)
                            }
                            DragTarget::EyeCare { left, right } => {
                                apply_eye_care_drag(&mut st, x, left, right)
                            }
                        };
                    }
                }
                if cell.borrow().drag.is_some() {
                    let _ = SetCapture(hwnd);
                    if started {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(cell) = ptr.as_ref() {
                let x = (lp.0 & 0xFFFF) as i16 as f32;
                let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
                let mut st = cell.borrow_mut();

                if let Some(drag) = st.drag.clone() {
                    let changed = match drag {
                        DragTarget::Brightness { key, left, right } => {
                            apply_slider_drag(&mut st, &key, x, left, right)
                        }
                        DragTarget::EyeCare { left, right } => {
                            apply_eye_care_drag(&mut st, x, left, right)
                        }
                    };
                    if changed {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    return LRESULT(0);
                }

                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                let next_hover = st.zones.iter().position(|z| contains(z.rect, x, y));
                if next_hover != st.hover_idx {
                    st.hover_idx = next_hover;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(cell) = ptr.as_ref() {
                let mut st = cell.borrow_mut();
                if st.drag.is_none() && st.hover_idx.take().is_some() {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Some(cell) = ptr.as_ref() {
                let mut st = cell.borrow_mut();
                let delta = ((wp.0 >> 16) as u16) as i16;
                let steps = delta / 120;
                if steps != 0 {
                    let hovered_target = st
                        .hover_idx
                        .and_then(|idx| st.zones.get(idx))
                        .map(|z| z.target.clone());
                    match hovered_target {
                        Some(HitTarget::Slider { key, .. }) => {
                            let fine = (GetKeyState(i32::from(VK_SHIFT.0)) as u16 & 0x8000) != 0;
                            let step = if fine { 1 } else { st.config.wheel_step as i16 };
                            if let Some(cur) = st
                                .monitors
                                .iter()
                                .find(|m| m.key == key)
                                .and_then(|m| m.brightness)
                            {
                                let next = apply_delta(cur, steps * step);
                                if st.config.linked {
                                    let d = next as i16 - cur as i16;
                                    let list: Vec<(String, u8)> = st
                                        .monitors
                                        .iter()
                                        .filter(|m| m.ddc_ok)
                                        .map(|m| {
                                            let v = m
                                                .brightness
                                                .map_or(next, |b| apply_delta(b, d));
                                            (m.key.clone(), v)
                                        })
                                        .collect();
                                    for (k, v) in list {
                                        if let Some(m) =
                                            st.monitors.iter_mut().find(|x| x.key == k)
                                        {
                                            m.brightness = Some(v);
                                        }
                                        push_action(
                                            &mut st,
                                            FlyoutAction::SetBrightness { key: k, percent: v },
                                        );
                                    }
                                } else {
                                    if let Some(m) = st.monitors.iter_mut().find(|x| x.key == key)
                                    {
                                        m.brightness = Some(next);
                                    }
                                    push_action(
                                        &mut st,
                                        FlyoutAction::SetBrightness { key, percent: next },
                                    );
                                }
                                let _ = InvalidateRect(Some(hwnd), None, false);
                            }
                        }
                        Some(HitTarget::EyeCareSlider) => {
                            let fine = (GetKeyState(i32::from(VK_SHIFT.0)) as u16 & 0x8000) != 0;
                            let step = if fine { 1 } else { 5i16 };
                            let cur = effective_eye_care_pct(
                                &st.config.eye_care,
                                &st.config.schedule,
                                st.minute_of_day,
                            );
                            let next = (i16::from(cur) + steps * step)
                                .clamp(0, i16::from(EYE_CARE_MAX_PCT)) as u8;
                            apply_eye_care_pct(&mut st, next);
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                        Some(HitTarget::ToggleEyeCare) => {
                            let fine = (GetKeyState(i32::from(VK_SHIFT.0)) as u16 & 0x8000) != 0;
                            let step = if fine { 1 } else { 5i16 };
                            let delta_pct = (steps * step).clamp(-35, 35) as i8;
                            push_action(&mut st, FlyoutAction::AdjustEyeCareStrength(delta_pct));
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                        _ if st.max_scroll_y > 0.5 => {
                            let step = px(36.0, st.dpi);
                            let delta_f = (delta as f32 / 120.0) * step;
                            st.scroll_y = (st.scroll_y - delta_f).clamp(0.0, st.max_scroll_y);
                            st.hover_idx = None;
                            let _ = InvalidateRect(Some(hwnd), None, false);
                        }
                        _ => {}
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(cell) = ptr.as_ref() {
                let was_dragging = {
                    let mut st = cell.borrow_mut();
                    st.drag.take().is_some()
                };
                if was_dragging {
                    let _ = ReleaseCapture();
                    let _ = InvalidateRect(Some(hwnd), None, false);
                    return LRESULT(0);
                }

                let x = (lp.0 & 0xFFFF) as i16 as f32;
                let y = ((lp.0 >> 16) & 0xFFFF) as i16 as f32;
                let mut st = cell.borrow_mut();
                let hit = st
                    .zones
                    .iter()
                    .find(|z| contains(z.rect, x, y))
                    .map(|z| z.target.clone());
                if let Some(target) = hit {
                    let action = match target {
                        HitTarget::ToggleLinked => FlyoutAction::ToggleLinked,
                        HitTarget::Refresh => FlyoutAction::Refresh,
                        HitTarget::ToggleEye(key) => FlyoutAction::ToggleHidden(key),
                        HitTarget::Slider { .. } | HitTarget::EyeCareSlider => return LRESULT(0),
                        HitTarget::Preset(val) => {
                            for m in &mut st.monitors {
                                if m.ddc_ok {
                                    m.brightness = Some(val);
                                }
                            }
                            FlyoutAction::SetAllBrightness(val)
                        }
                        HitTarget::ToggleSchedule => FlyoutAction::ToggleSchedule,
                        HitTarget::ToggleEyeCare => FlyoutAction::ToggleEyeCare,
                        HitTarget::DisplayMode => FlyoutAction::ToggleDisplayMode,
                        HitTarget::Autostart => FlyoutAction::ToggleAutostart,
                        HitTarget::Quit => FlyoutAction::Quit,
                    };
                    push_action(&mut st, action);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            if let Some(cell) = ptr.as_ref() {
                let mut st = cell.borrow_mut();
                if st.drag.take().is_some() {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wp.0 as u16;
            if vk == VK_ESCAPE.0 {
                let had_drag = ptr
                    .as_ref()
                    .is_some_and(|cell| cell.borrow_mut().drag.take().is_some());
                if had_drag {
                    let _ = ReleaseCapture();
                }
                if let Some(cell) = ptr.as_ref() {
                    let mut st = cell.borrow_mut();
                    st.last_closed_at = Some(Instant::now());
                    st.surface = None;
                }
                let _ = ShowWindow(hwnd, SW_HIDE);
                trim_working_set();
            } else if vk == VK_LEFT.0 || vk == VK_RIGHT.0 {
                if let Some(cell) = ptr.as_ref() {
                    let mut st = cell.borrow_mut();
                    let sign = if vk == VK_RIGHT.0 { 1i16 } else { -1i16 };
                    let hovered = st.hover_idx.and_then(|idx| st.zones.get(idx)).map(|z| z.target.clone());
                    if matches!(hovered, Some(HitTarget::EyeCareSlider)) {
                        let fine = (GetKeyState(i32::from(VK_SHIFT.0)) as u16 & 0x8000) != 0;
                        let delta = if fine { 1i16 } else { 5i16 } * sign;
                        let cur = effective_eye_care_pct(
                            &st.config.eye_care,
                            &st.config.schedule,
                            st.minute_of_day,
                        );
                        let next = (i16::from(cur) + delta)
                            .clamp(0, i16::from(EYE_CARE_MAX_PCT)) as u8;
                        apply_eye_care_pct(&mut st, next);
                        let _ = InvalidateRect(Some(hwnd), None, false);
                        return LRESULT(0);
                    }
                    let step = st.config.wheel_step as i16 * sign;
                    let target_idx = match hovered {
                        Some(HitTarget::Slider { index, .. }) => Some(index),
                        _ => None,
                    };
                    if let Some(idx) = target_idx.filter(|_| !st.config.linked) {
                        if let Some(m) = st.monitors.get_mut(idx) {
                            if m.ddc_ok {
                                if let Some(b) = m.brightness {
                                    let next = apply_delta(b, step);
                                    m.brightness = Some(next);
                                    let key = m.key.clone();
                                    push_action(
                                        &mut st,
                                        FlyoutAction::SetBrightness { key, percent: next },
                                    );
                                    let _ = InvalidateRect(Some(hwnd), None, false);
                                }
                            }
                        }
                    } else {
                        let updates: Vec<(String, u8)> = st
                            .monitors
                            .iter()
                            .filter(|m| m.ddc_ok)
                            .filter_map(|m| {
                                m.brightness.map(|b| (m.key.clone(), apply_delta(b, step)))
                            })
                            .collect();
                        for (k, v) in updates {
                            if let Some(m) = st.monitors.iter_mut().find(|x| x.key == k) {
                                m.brightness = Some(v);
                            }
                            push_action(
                                &mut st,
                                FlyoutAction::SetBrightness { key: k, percent: v },
                            );
                        }
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                let had_drag = ptr
                    .as_ref()
                    .is_some_and(|cell| cell.borrow_mut().drag.take().is_some());
                if had_drag {
                    let _ = ReleaseCapture();
                }
                if let Some(cell) = ptr.as_ref() {
                    let mut st = cell.borrow_mut();
                    st.last_closed_at = Some(Instant::now());
                    st.surface = None;
                }
                let _ = ShowWindow(hwnd, SW_HIDE);
                trim_working_set();
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
