//! Управление защитой глаз (снижением синей составляющей) через 16-битный LUT `SetDeviceGammaRamp`.

use crate::logging::log_line;
use display_core::build_eye_care_ramp;
use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{CreateDCW, DeleteDC, HDC};
use windows::Win32::UI::ColorSystem::{GetDeviceGammaRamp, SetDeviceGammaRamp};

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct GammaRamp {
    red: [u16; 256],
    green: [u16; 256],
    blue: [u16; 256],
}

impl Default for GammaRamp {
    fn default() -> Self {
        Self {
            red: [0; 256],
            green: [0; 256],
            blue: [0; 256],
        }
    }
}

struct DcGuard(HDC);

impl Drop for DcGuard {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            unsafe {
                let _ = DeleteDC(self.0);
            }
        }
    }
}

fn open_monitor_dc(device_name: &str) -> Option<DcGuard> {
    let mut wide: Vec<u16> = device_name.encode_utf16().collect();
    wide.push(0);
    let hdc = unsafe { CreateDCW(None, PCWSTR(wide.as_ptr()), None, None) };
    if hdc.0.is_null() {
        None
    } else {
        Some(DcGuard(hdc))
    }
}

/// Управляет 16-битной гамма-кривой мониторов с сохранением и гарантированным восстановлением оригинала.
#[derive(Default)]
pub struct GammaController {
    originals: HashMap<String, GammaRamp>,
    last_applied: HashMap<String, (u8, u16)>,
}

impl GammaController {
    pub fn new() -> Self {
        Self::default()
    }

    /// Применяет защиту глаз ко всем переданным мониторам; при `factor == 0.0` или `strength_pct == 0` восстанавливает исходную гамму.
    pub fn apply_all(&mut self, device_names: &[String], strength_pct: u8, factor: f32) {
        let factor_clamped = factor.clamp(0.0, 1.0);
        if strength_pct == 0 || factor_clamped <= 0.0001 {
            self.restore_all();
            return;
        }

        let factor_quant = (factor_clamped * 1000.0).round() as u16;
        let (r, g, b) = build_eye_care_ramp(strength_pct, factor_clamped);
        let target = GammaRamp {
            red: r,
            green: g,
            blue: b,
        };

        for dev in device_names {
            if self.last_applied.get(dev) == Some(&(strength_pct, factor_quant)) {
                continue;
            }
            let Some(dc) = open_monitor_dc(dev) else {
                continue;
            };
            if !self.originals.contains_key(dev) {
                let mut orig = GammaRamp::default();
                if unsafe { GetDeviceGammaRamp(dc.0, (&mut orig as *mut GammaRamp).cast::<c_void>()) }
                    .as_bool()
                {
                    self.originals.insert(dev.clone(), orig);
                } else {
                    let (r0, g0, b0) = build_eye_care_ramp(0, 0.0);
                    self.originals.insert(
                        dev.clone(),
                        GammaRamp {
                            red: r0,
                            green: g0,
                            blue: b0,
                        },
                    );
                }
            }
            let ok = unsafe {
                SetDeviceGammaRamp(dc.0, (&target as *const GammaRamp).cast::<c_void>())
            }
            .as_bool();
            self.last_applied
                .insert(dev.clone(), (strength_pct, factor_quant));
            if !ok {
                log_line(&format!(
                    "SetDeviceGammaRamp отклонён системой для {dev} (возможно, включён HDR или ACM)"
                ));
            }
        }
    }

    /// Возвращает сохранённые исходные гамма-кривые всем ранее затронутым мониторам.
    pub fn restore_all(&mut self) {
        if self.originals.is_empty() {
            self.last_applied.clear();
            return;
        }
        let entries: Vec<(String, GammaRamp)> = self.originals.drain().collect();
        for (dev, orig) in entries {
            if let Some(dc) = open_monitor_dc(&dev) {
                let _ = unsafe {
                    SetDeviceGammaRamp(dc.0, (&orig as *const GammaRamp).cast::<c_void>())
                };
            }
        }
        self.last_applied.clear();
    }
}

impl Drop for GammaController {
    fn drop(&mut self) {
        self.restore_all();
    }
}
