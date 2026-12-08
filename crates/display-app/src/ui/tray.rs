//! Значок в области уведомлений Windows (трей) для режима TrayOnly и иконка приложения.

use crate::ui::d2d::{D2DContext, Surface, TextAlign, Weight};
use crate::ui::icons::draw_sun;
use crate::ui::theme::{rgba, BG_SURFACE, ICON_BADGE_BG, LINE_STRONG, TEXT_PRIMARY};
use display_core::{MonitorSnapshot, RectI};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconGetRect, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
    NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

const TRAY_UID: u32 = 1;

fn copy_wide(dst: &mut [u16], text: &str) {
    dst.fill(0);
    let max_len = dst.len().saturating_sub(1);
    for (i, ch) in text.encode_utf16().take(max_len).enumerate() {
        dst[i] = ch;
    }
}

/// Строит 32×32 значок трея: графитовая капсула с яркой полосой и цифрой яркости.
pub fn build_tray_icon(d2d: &D2DContext, brightness: Option<u8>) -> Option<HICON> {
    let surf = Surface::new_transparent(d2d, 32, 32).ok()?;
    surf.begin(rgba(0, 0, 0, 0.0));

    let outer = D2D_RECT_F {
        left: 2.0,
        top: 2.0,
        right: 30.0,
        bottom: 30.0,
    };
    surf.fill_rounded_rect(outer, 8.0, ICON_BADGE_BG);
    surf.stroke_rounded_rect(outer, 8.0, TEXT_PRIMARY, 1.8);

    if let Some(p) = brightness {
        let fill_w = (20.0 * (p as f32 / 100.0)).max(2.0);
        surf.fill_rounded_rect(
            D2D_RECT_F {
                left: 6.0,
                top: 23.0,
                right: 6.0 + fill_w,
                bottom: 26.0,
            },
            1.5,
            TEXT_PRIMARY,
        );
    }

    let label = brightness.map_or_else(|| "—".to_string(), |p| p.to_string());
    let font_px = if label.chars().count() >= 3 { 10.5 } else { 13.0 };
    if let Ok(fmt) = d2d.text_format(d2d.ui_font_family(), font_px, Weight::Bold, TextAlign::Center)
    {
        surf.draw_text_tabular(
            d2d,
            &label,
            &fmt,
            D2D_RECT_F {
                left: 2.0,
                top: 4.0,
                right: 30.0,
                bottom: 22.0,
            },
            TEXT_PRIMARY,
        );
    }

    surf.end();
    surf.to_icon()
}

/// Фирменная 64×64 иконка приложения Egoist Display (графит Lagom + тёплое солнце `#EDEBE6`).
pub fn build_app_icon(d2d: &D2DContext) -> Option<HICON> {
    let surf = Surface::new_transparent(d2d, 64, 64).ok()?;
    surf.begin(rgba(0, 0, 0, 0.0));
    surf.fill_rounded_rect(
        D2D_RECT_F {
            left: 4.0,
            top: 4.0,
            right: 60.0,
            bottom: 60.0,
        },
        16.0,
        BG_SURFACE,
    );
    surf.stroke_rounded_rect(
        D2D_RECT_F {
            left: 4.0,
            top: 4.0,
            right: 60.0,
            bottom: 60.0,
        },
        16.0,
        LINE_STRONG,
        2.0,
    );
    draw_sun(
        &surf,
        D2D_RECT_F {
            left: 15.0,
            top: 15.0,
            right: 49.0,
            bottom: 49.0,
        },
        TEXT_PRIMARY,
    );
    surf.end();
    surf.to_icon()
}

pub struct TrayController {
    hwnd: HWND,
    callback_msg: u32,
    added: bool,
    current_icon: Option<HICON>,
    last_sig: Option<(Option<u8>, String)>,
}

impl TrayController {
    pub fn new(hwnd: HWND, callback_msg: u32) -> Self {
        Self {
            hwnd,
            callback_msg,
            added: false,
            current_icon: None,
            last_sig: None,
        }
    }

    pub fn set_visible(&mut self, visible: bool, d2d: &D2DContext, monitors: &[MonitorSnapshot]) {
        if !visible {
            self.remove();
            return;
        }

        let primary_b = monitors
            .iter()
            .find(|m| !m.hidden && m.is_primary)
            .or_else(|| monitors.iter().find(|m| !m.hidden))
            .or_else(|| monitors.first())
            .and_then(|m| m.brightness);

        let tip = if monitors.is_empty() {
            "Egoist Display — мониторы не найдены".to_string()
        } else {
            monitors
                .iter()
                .take(4)
                .map(|m| format!("{}: {}", m.name, m.short_percent_text()))
                .collect::<Vec<_>>()
                .join("\n")
        };

        let sig = (primary_b, tip.clone());
        if self.added && self.last_sig.as_ref() == Some(&sig) {
            return;
        }

        let new_icon = build_tray_icon(d2d, primary_b);
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_UID,
            uFlags: NIF_MESSAGE
                | NIF_TIP
                | if new_icon.is_some() {
                    NIF_ICON
                } else {
                    Default::default()
                },
            uCallbackMessage: self.callback_msg,
            hIcon: new_icon.unwrap_or_default(),
            Anonymous: windows::Win32::UI::Shell::NOTIFYICONDATAW_0 {
                uVersion: NOTIFYICON_VERSION_4,
            },
            ..Default::default()
        };
        copy_wide(&mut nid.szTip, &tip);

        let ok = if self.added {
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool()
        } else {
            let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool();
            if added {
                let _ = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &nid) };
                self.added = true;
            }
            added
        };

        if ok {
            if let Some(old) = self.current_icon.take() {
                unsafe {
                    let _ = DestroyIcon(old);
                }
            }
            self.current_icon = new_icon;
            self.last_sig = Some(sig);
        } else if let Some(ico) = new_icon {
            unsafe {
                let _ = DestroyIcon(ico);
            }
        }
    }

    pub fn icon_rect(&self) -> Option<RectI> {
        if !self.added {
            return None;
        }
        let nid = NOTIFYICONIDENTIFIER {
            cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_UID,
            ..Default::default()
        };
        let r = unsafe { Shell_NotifyIconGetRect(&nid) }.ok()?;
        Some(RectI {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        })
    }

    pub fn remove(&mut self) {
        if self.added {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: TRAY_UID,
                ..Default::default()
            };
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
            self.added = false;
        }
        if let Some(old) = self.current_icon.take() {
            unsafe {
                let _ = DestroyIcon(old);
            }
        }
        self.last_sig = None;
    }
}

impl Drop for TrayController {
    fn drop(&mut self) {
        self.remove();
    }
}
