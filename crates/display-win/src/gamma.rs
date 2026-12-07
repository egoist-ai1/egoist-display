//! Управление защитой глаз (снижением синей составляющей) через 16-битный LUT `SetDeviceGammaRamp`.

use crate::logging::{gamma_backup_path, log_line};
use display_core::{build_eye_care_ramp, compose_eye_care_ramp};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::c_void;
use std::fs;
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

#[derive(Serialize, Deserialize)]
struct GammaRampBackup {
    red: Vec<u16>,
    green: Vec<u16>,
    blue: Vec<u16>,
}

impl GammaRamp {
    fn to_backup(self) -> GammaRampBackup {
        GammaRampBackup {
            red: self.red.to_vec(),
            green: self.green.to_vec(),
            blue: self.blue.to_vec(),
        }
    }

    fn from_backup(b: GammaRampBackup) -> Option<Self> {
        let red: [u16; 256] = b.red.try_into().ok()?;
        let green: [u16; 256] = b.green.try_into().ok()?;
        let blue: [u16; 256] = b.blue.try_into().ok()?;
        Some(Self { red, green, blue })
    }
}

fn load_backup_map() -> HashMap<String, GammaRamp> {
    let path = gamma_backup_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return HashMap::new();
    };
    let Ok(parsed) = serde_json::from_str::<BTreeMap<String, GammaRampBackup>>(&raw) else {
        return HashMap::new();
    };
    let mut out = HashMap::new();
    for (dev, entry) in parsed {
        if let Some(ramp) = GammaRamp::from_backup(entry) {
            out.insert(dev, ramp);
        }
    }
    out
}

fn save_backup_map(originals: &HashMap<String, GammaRamp>) {
    let path = gamma_backup_path();
    let mut merged = load_backup_map();
    for (k, v) in originals {
        merged.insert(k.clone(), *v);
    }
    if merged.is_empty() {
        let _ = fs::remove_file(path);
        return;
    }
    let map: BTreeMap<String, GammaRampBackup> = merged
        .iter()
        .map(|(k, v)| (k.clone(), v.to_backup()))
        .collect();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(&map) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, json).is_ok() {
            let _ = fs::rename(&tmp, path);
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
    failed_logged: HashSet<String>,
}

impl GammaController {
    pub fn new() -> Self {
        Self::default()
    }

    /// Сбрасывает кэш применённой гаммы (после сна или смены конфигурации экранов).
    pub fn invalidate_cache(&mut self) {
        self.last_applied.clear();
        self.failed_logged.clear();
    }

    /// Применяет защиту глаз ко всем переданным мониторам поверх исходных калибровочных кривых;
    /// при `factor == 0.0` или `strength_pct == 0` восстанавливает исходную гамму.
    pub fn apply_all(&mut self, device_names: &[String], strength_pct: u8, factor: f32) {
        let factor_clamped = factor.clamp(0.0, 1.0);
        if strength_pct == 0 || factor_clamped <= 0.0001 {
            self.restore_all();
            return;
        }

        let factor_quant = (factor_clamped * 1000.0).round() as u16;
        let mut disk_backup: Option<HashMap<String, GammaRamp>> = None;
        let mut backup_dirty = false;

        for dev in device_names {
            if self.last_applied.get(dev) == Some(&(strength_pct, factor_quant)) {
                continue;
            }
            let Some(dc) = open_monitor_dc(dev) else {
                continue;
            };
            if !self.originals.contains_key(dev) {
                let disk = disk_backup.get_or_insert_with(load_backup_map);
                if let Some(prev_orig) = disk.get(dev).copied() {
                    self.originals.insert(dev.clone(), prev_orig);
                } else {
                    let mut orig = GammaRamp::default();
                    let loaded = if unsafe {
                        GetDeviceGammaRamp(dc.0, (&mut orig as *mut GammaRamp).cast::<c_void>())
                    }
                    .as_bool()
                    {
                        orig
                    } else {
                        let (r0, g0, b0) = build_eye_care_ramp(0, 0.0);
                        GammaRamp {
                            red: r0,
                            green: g0,
                            blue: b0,
                        }
                    };
                    self.originals.insert(dev.clone(), loaded);
                    backup_dirty = true;
                }
            }

            let orig = self.originals[dev];
            let (r, g, b) =
                compose_eye_care_ramp(&(orig.red, orig.green, orig.blue), strength_pct, factor_clamped);
            let target = GammaRamp {
                red: r,
                green: g,
                blue: b,
            };

            let ok = unsafe {
                SetDeviceGammaRamp(dc.0, (&target as *const GammaRamp).cast::<c_void>())
            }
            .as_bool();
            if ok {
                self.last_applied
                    .insert(dev.clone(), (strength_pct, factor_quant));
                self.failed_logged.remove(dev);
            } else {
                self.last_applied.remove(dev);
                if self.failed_logged.insert(dev.clone()) {
                    log_line(&format!(
                        "SetDeviceGammaRamp отклонён системой для {dev} (возможно, включён HDR или эксклюзивный полноэкранный режим)"
                    ));
                }
            }
        }

        if backup_dirty {
            save_backup_map(&self.originals);
        }
    }

    /// Возвращает сохранённые исходные гамма-кривые всем ранее затронутым мониторам.
    pub fn restore_all(&mut self) {
        if self.originals.is_empty() {
            self.originals = load_backup_map();
        }
        if !self.originals.is_empty() {
            let entries: Vec<(String, GammaRamp)> = self.originals.drain().collect();
            for (dev, orig) in entries {
                if let Some(dc) = open_monitor_dc(&dev) {
                    let _ = unsafe {
                        SetDeviceGammaRamp(dc.0, (&orig as *const GammaRamp).cast::<c_void>())
                    };
                }
            }
        }
        self.last_applied.clear();
        self.failed_logged.clear();
        let _ = fs::remove_file(gamma_backup_path());
    }
}

impl Drop for GammaController {
    fn drop(&mut self) {
        self.restore_all();
    }
}
