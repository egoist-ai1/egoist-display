//! Чтение и установка яркости мониторов через Win32 DisplayConfig и DDC/CI (`dxva2.dll`).
//!
//! Особенность: намеренно не вызывает `GetMonitorCapabilities()` (на некоторых мониторах Xiaomi,
//! в частности `XMI27B2`, падает с `0xC0262587`) и не отправляет VCP `0xD6` (управление питанием).

use display_core::{
    denormalize_level, disambiguate_names, map_known_model_name, normalize_level,
    parse_hardware_key_from_device_path, ConnectionKind, MonitorSnapshot,
};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes,
    GetMonitorBrightness, GetMonitorContrast, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, GetVCPFeatureAndVCPFeatureReply, QueryDisplayConfig,
    SetMonitorBrightness, SetVCPFeature, DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_DEVICE_INFO_TYPE,
    DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI,
    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
    DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
    DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY, PHYSICAL_MONITOR, QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::{HANDLE, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, DEVMODEW, ENUM_CURRENT_SETTINGS,
    HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};

const VCP_BRIGHTNESS: u8 = 0x10;
const VCP_CONTRAST: u8 = 0x12;

/// Win11 24H2+ `DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2` (`type = 15`),
/// позволяющий отличить SDR (`0`) и 10-bit WCG/ACM (`1`) от реального HDR (`2`).
const DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2: DISPLAYCONFIG_DEVICE_INFO_TYPE =
    DISPLAYCONFIG_DEVICE_INFO_TYPE(15);

#[repr(C)]
#[derive(Default)]
struct DisplayConfigGetAdvancedColorInfo2 {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
    color_encoding: i32,
    bits_per_color_channel: u32,
    active_color_mode: i32,
}

static BRIGHTNESS_BOUNDS: OnceLock<Mutex<HashMap<String, (u32, u32)>>> = OnceLock::new();

fn bounds_cache() -> &'static Mutex<HashMap<String, (u32, u32)>> {
    BRIGHTNESS_BOUNDS.get_or_init(|| Mutex::new(HashMap::new()))
}

struct PhysicalMonitorsGuard(Vec<PHYSICAL_MONITOR>);

impl Drop for PhysicalMonitorsGuard {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            unsafe {
                let _ = DestroyPhysicalMonitors(&self.0);
            }
        }
    }
}

fn utf16_z_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
}

fn map_connection(tech: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> ConnectionKind {
    if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL
        || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL
    {
        ConnectionKind::DisplayPort
    } else if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI {
        ConnectionKind::Hdmi
    } else if tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
        || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
        || tech == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
    {
        ConnectionKind::Internal
    } else {
        ConnectionKind::Other
    }
}

#[derive(Debug, Clone)]
struct DisplayPathMeta {
    friendly_name: String,
    device_path: String,
    connection: ConnectionKind,
    hdr_supported: bool,
    hdr_enabled: bool,
}

fn query_active_display_paths() -> HashMap<String, DisplayPathMeta> {
    let mut map = HashMap::new();
    let mut path_count = 0u32;
    let mut mode_count = 0u32;
    let sz_err = unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
    };
    if sz_err.0 != 0 || path_count == 0 {
        return map;
    }

    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    let q_err = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if q_err.0 != 0 {
        return map;
    }

    for path in paths.into_iter().take(path_count as usize) {
        let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        if unsafe { DisplayConfigGetDeviceInfo(&mut src.header) } != 0 {
            continue;
        }
        let gdi_name = utf16_z_to_string(&src.viewGdiDeviceName);
        if gdi_name.is_empty() {
            continue;
        }

        let mut tgt = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        let tgt_ok = unsafe { DisplayConfigGetDeviceInfo(&mut tgt.header) } == 0;

        let mut hdr = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                size: std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        let hdr_ok = unsafe { DisplayConfigGetDeviceInfo(&mut hdr.header) } == 0;
        let hdr_bits = if hdr_ok {
            unsafe { hdr.Anonymous.value }
        } else {
            0
        };

        let mut ac2 = DisplayConfigGetAdvancedColorInfo2 {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO_2,
                size: std::mem::size_of::<DisplayConfigGetAdvancedColorInfo2>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        let ac2_ok = unsafe { DisplayConfigGetDeviceInfo(&mut ac2.header) } == 0;

        let hdr_supported = if ac2_ok {
            (ac2.value & 0x40) != 0 || (hdr_bits & 1) != 0
        } else {
            (hdr_bits & 1) != 0
        };
        let hdr_enabled = if ac2_ok {
            ac2.active_color_mode == 2
        } else {
            (hdr_bits & 2) != 0
        };

        let meta = DisplayPathMeta {
            friendly_name: if tgt_ok {
                utf16_z_to_string(&tgt.monitorFriendlyDeviceName)
            } else {
                String::new()
            },
            device_path: if tgt_ok {
                utf16_z_to_string(&tgt.monitorDevicePath)
            } else {
                String::new()
            },
            connection: if tgt_ok {
                map_connection(tgt.outputTechnology)
            } else {
                map_connection(path.targetInfo.outputTechnology)
            },
            hdr_supported,
            hdr_enabled,
        };
        map.entry(gdi_name).or_insert(meta);
    }

    map
}

struct EnumEntry {
    hmon: HMONITOR,
    device_name: String,
    is_primary: bool,
    width: u32,
    height: u32,
}

unsafe extern "system" fn enum_monitors_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let out = &mut *(data.0 as *mut Vec<EnumEntry>);
    let mut mi = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, (&mut mi.monitorInfo as *mut MONITORINFO).cast()).as_bool() {
        let rc = mi.monitorInfo.rcMonitor;
        let w = (rc.right - rc.left).max(0) as u32;
        let h = (rc.bottom - rc.top).max(0) as u32;
        out.push(EnumEntry {
            hmon,
            device_name: utf16_z_to_string(&mi.szDevice),
            is_primary: (mi.monitorInfo.dwFlags & 1) != 0,
            width: w,
            height: h,
        });
    }
    BOOL(1)
}

fn enum_hmonitors() -> Vec<EnumEntry> {
    let mut list = Vec::<EnumEntry>::new();
    let ptr = (&mut list as *mut Vec<EnumEntry>) as isize;
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_monitors_proc), LPARAM(ptr));
    }
    list
}

fn query_refresh_hz(device_name: &str) -> u32 {
    let mut wide: Vec<u16> = device_name.encode_utf16().collect();
    wide.push(0);
    let mut dm = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    if unsafe { EnumDisplaySettingsW(PCWSTR(wide.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm) }
        .as_bool()
    {
        dm.dmDisplayFrequency
    } else {
        0
    }
}

fn open_physical_monitors(hmon: HMONITOR) -> Option<PhysicalMonitorsGuard> {
    let mut count = 0u32;
    if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count) }.is_err() || count == 0
    {
        return None;
    }
    let mut pms = vec![PHYSICAL_MONITOR::default(); count as usize];
    if unsafe { GetPhysicalMonitorsFromHMONITOR(hmon, &mut pms) }.is_err() {
        return None;
    }
    Some(PhysicalMonitorsGuard(pms))
}

fn read_brightness_with_bounds(handle: HANDLE) -> Option<(u8, u32, u32)> {
    let (mut min_v, mut cur_v, mut max_v) = (0u32, 0u32, 0u32);
    if unsafe { GetMonitorBrightness(handle, &mut min_v, &mut cur_v, &mut max_v) } != 0 {
        return Some((normalize_level(cur_v, min_v, max_v), min_v, max_v));
    }
    let (mut cur, mut max) = (0u32, 0u32);
    if unsafe {
        GetVCPFeatureAndVCPFeatureReply(handle, VCP_BRIGHTNESS, None, &mut cur, Some(&mut max))
    } != 0
    {
        let top = max.max(100);
        return Some((normalize_level(cur, 0, top), 0, top));
    }
    None
}

fn read_contrast_percent(handle: HANDLE) -> Option<u8> {
    let (mut min_v, mut cur_v, mut max_v) = (0u32, 0u32, 0u32);
    if unsafe { GetMonitorContrast(handle, &mut min_v, &mut cur_v, &mut max_v) } != 0 {
        return Some(normalize_level(cur_v, min_v, max_v));
    }
    let (mut cur, mut max) = (0u32, 0u32);
    if unsafe {
        GetVCPFeatureAndVCPFeatureReply(handle, VCP_CONTRAST, None, &mut cur, Some(&mut max))
    } != 0
    {
        return Some(normalize_level(cur, 0, max.max(100)));
    }
    None
}

fn write_brightness_percent(device_name: &str, handle: HANDLE, percent: u8) -> bool {
    let target = percent.min(100);
    let cached = bounds_cache()
        .lock()
        .ok()
        .and_then(|g| g.get(device_name).copied());
    if let Some((min_v, max_v)) = cached {
        let raw = denormalize_level(target, min_v, max_v);
        if unsafe { SetMonitorBrightness(handle, raw) } != 0 {
            return true;
        }
    }

    let (mut min_v, mut cur_v, mut max_v) = (0u32, 0u32, 0u32);
    if unsafe { GetMonitorBrightness(handle, &mut min_v, &mut cur_v, &mut max_v) } != 0 {
        if let Ok(mut g) = bounds_cache().lock() {
            g.insert(device_name.to_string(), (min_v, max_v));
        }
        let raw = denormalize_level(target, min_v, max_v);
        if unsafe { SetMonitorBrightness(handle, raw) } != 0 {
            return true;
        }
    }
    let mut cur = 0u32;
    let mut max = 100u32;
    let _ = unsafe {
        GetVCPFeatureAndVCPFeatureReply(handle, VCP_BRIGHTNESS, None, &mut cur, Some(&mut max))
    };
    let top = max.max(100);
    if let Ok(mut g) = bounds_cache().lock() {
        g.insert(device_name.to_string(), (0, top));
    }
    let raw = denormalize_level(target, 0, top);
    unsafe { SetVCPFeature(handle, VCP_BRIGHTNESS, raw) != 0 }
}

/// Перечисляет активные мониторы с их текущими параметрами и яркостью по DDC/CI.
pub fn enumerate_monitors() -> Vec<MonitorSnapshot> {
    let path_meta = query_active_display_paths();
    let entries = enum_hmonitors();
    let mut result = Vec::with_capacity(entries.len());

    for entry in entries {
        let meta = path_meta.get(&entry.device_name);
        let (hardware_id, stable_key) = meta
            .map(|m| parse_hardware_key_from_device_path(&m.device_path))
            .unwrap_or_else(|| (String::new(), entry.device_name.clone()));
        let key = if stable_key.is_empty() {
            entry.device_name.clone()
        } else {
            stable_key
        };
        let edid_name = meta.map(|m| m.friendly_name.as_str()).unwrap_or("");
        let name = map_known_model_name(&hardware_id, edid_name);
        let refresh_hz = query_refresh_hz(&entry.device_name);

        let mut brightness = None;
        let mut contrast = None;
        if let Some(guard) = open_physical_monitors(entry.hmon) {
            for pm in &guard.0 {
                if let Some((b, min_v, max_v)) = read_brightness_with_bounds(pm.hPhysicalMonitor) {
                    brightness = Some(b);
                    if let Ok(mut g) = bounds_cache().lock() {
                        g.insert(entry.device_name.clone(), (min_v, max_v));
                    }
                    contrast = read_contrast_percent(pm.hPhysicalMonitor);
                    break;
                }
            }
        }

        result.push(MonitorSnapshot {
            key,
            device_name: entry.device_name,
            hardware_id,
            name,
            is_primary: entry.is_primary,
            width: entry.width,
            height: entry.height,
            refresh_hz,
            connection: meta.map_or(ConnectionKind::Other, |m| m.connection),
            brightness,
            contrast,
            hdr_supported: meta.is_some_and(|m| m.hdr_supported),
            hdr_enabled: meta.is_some_and(|m| m.hdr_enabled),
            ddc_ok: brightness.is_some(),
            hidden: false,
        });
    }

    result.sort_by(|a, b| b.is_primary.cmp(&a.is_primary).then_with(|| a.key.cmp(&b.key)));
    disambiguate_names(&mut result);
    result
}

/// Задаёт яркость `percent` (`0..=100`) монитору с ключом `target_key`.
pub fn set_brightness_for_key(target_key: &str, percent: u8) -> Result<(), String> {
    let path_meta = query_active_display_paths();
    let entries = enum_hmonitors();

    for entry in entries {
        let key = path_meta
            .get(&entry.device_name)
            .map(|m| parse_hardware_key_from_device_path(&m.device_path).1)
            .filter(|k| !k.is_empty())
            .unwrap_or_else(|| entry.device_name.clone());

        let matches = key.eq_ignore_ascii_case(target_key)
            || entry.device_name.eq_ignore_ascii_case(target_key)
            || key
                .split(':')
                .next()
                .is_some_and(|hw| hw.eq_ignore_ascii_case(target_key));
        if !matches {
            continue;
        }

        let Some(guard) = open_physical_monitors(entry.hmon) else {
            return Err(format!("Не удалось открыть физический монитор для {key}"));
        };
        for pm in &guard.0 {
            if write_brightness_percent(&entry.device_name, pm.hPhysicalMonitor, percent) {
                return Ok(());
            }
        }
        return Err(format!("Монитор {key} отклонил DDC/CI команду яркости"));
    }

    Err(format!("Монитор {target_key} не найден"))
}
