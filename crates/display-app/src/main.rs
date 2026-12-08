#![windows_subsystem = "windows"]

mod ui;

use crate::ui::d2d::D2DContext;
use crate::ui::flyout::{FlyoutAction, FlyoutWindow};
use crate::ui::taskbar::TaskbarWidget;
use crate::ui::tooltip::TooltipWindow;
use crate::ui::tray::{build_app_icon, TrayController};
use crate::ui::trim_working_set;
use display_core::{
    apply_delta, apply_schedule_offset, compute_night_factor, compute_schedule_offset,
    derive_base_brightness, effective_eye_care_factor, AppConfig, DisplayMode, MonitorSnapshot,
    RectI, EYE_CARE_MAX_PCT,
};
use display_win::autostart;
use display_win::logging::{config_path, log_line};
use display_win::{enumerate_monitors, set_brightness_for_key, DisplayService, GammaController};
use std::cell::RefCell;
use std::ffi::c_void;
use std::fs::OpenOptions;
use std::io::Write;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Console::{
    AttachConsole, GetStdHandle, SetConsoleOutputCP, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, FindWindowW,
    GetCursorPos, GetMessageW, GetWindowLongPtrW, KillTimer, PostMessageW, PostQuitMessage,
    RegisterClassExW, RegisterWindowMessageW, SendMessageW, SetTimer, SetWindowLongPtrW,
    TranslateMessage, CREATESTRUCTW, GWLP_USERDATA, HICON, ICON_BIG, ICON_SMALL, MSG,
    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, WM_APP, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_LBUTTONUP, WM_NCCREATE, WM_POWERBROADCAST, WM_RBUTTONUP, WM_SETICON, WM_SETTINGCHANGE,
    WM_TIMER, WNDCLASSEXW,
};

const WM_MONITORS_UPDATE: u32 = WM_APP + 1;
const WM_WIDGET_CLICK: u32 = WM_APP + 2;
const WM_WIDGET_HOVER: u32 = WM_APP + 3;
const WM_WIDGET_LEAVE: u32 = WM_APP + 4;
const WM_WIDGET_WHEEL: u32 = WM_APP + 5;
const WM_FLYOUT_ACTION: u32 = WM_APP + 6;
const WM_TRAY_CALLBACK: u32 = WM_APP + 7;

const TIMER_REPOSITION_ID: usize = 1;
const TIMER_DEBOUNCE_REFRESH_ID: usize = 2;
const TIMER_SCHEDULE_ID: usize = 4;
const TIMER_DEBOUNCE_SAVE_ID: usize = 5;

const NIN_SELECT: u32 = 0x0400;
const NIN_KEYSELECT: u32 = 0x0401;
const NIN_POPUPOPEN: u32 = 0x0406;
const NIN_POPUPCLOSE: u32 = 0x0407;

static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);

const HOST_CLASS_NAME: windows::core::PCWSTR = w!("EgoistDisplay_Host");

fn local_minute_of_day() -> u16 {
    let st = unsafe { GetLocalTime() };
    st.wHour * 60 + st.wMinute
}

fn write_cli_line(text: &str) {
    let has_std = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }
        .map(|h| !h.is_invalid() && !h.0.is_null())
        .unwrap_or(false);
    if has_std {
        println!("{text}");
        return;
    }
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS).is_ok() {
            let _ = SetConsoleOutputCP(65001);
        }
    }
    if let Ok(mut con) = OpenOptions::new().write(true).open("CONOUT$") {
        let _ = writeln!(con, "{text}");
    }
}

fn read_system_light_taskbar() -> bool {
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            Some(0),
            KEY_QUERY_VALUE,
            &mut key,
        )
    };
    if status.is_err() {
        return false;
    }
    let mut val = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let res = unsafe {
        RegQueryValueExW(
            key,
            w!("SystemUsesLightTheme"),
            None,
            None,
            Some((&mut val as *mut u32).cast::<u8>()),
            Some(&mut size),
        )
    };
    unsafe {
        let _ = RegCloseKey(key);
    }
    res.is_ok() && val == 1
}

fn run_cli(args: &[String]) -> i32 {
    let first = args[0].as_str();
    match first {
        "--help" | "-h" => {
            write_cli_line(&format!("Egoist Display v{}", env!("CARGO_PKG_VERSION")));
            write_cli_line("Использование:");
            write_cli_line("  EgoistDisplay.exe                       Запуск в панели задач / трее");
            write_cli_line("  EgoistDisplay.exe --list                Показать мониторы и текущую яркость");
            write_cli_line("  EgoistDisplay.exe --set <0-100> [--monitor <ключ|ID>] Задать яркость");
            write_cli_line("  EgoistDisplay.exe --quit                Завершить запущенный экземпляр");
            write_cli_line("  EgoistDisplay.exe --version             Показать версию");
            0
        }
        "--version" | "-v" => {
            write_cli_line(&format!("Egoist Display {}", env!("CARGO_PKG_VERSION")));
            0
        }
        "--quit" => {
            if let Ok(hwnd) = unsafe { FindWindowW(HOST_CLASS_NAME, None) } {
                if !hwnd.0.is_null() {
                    let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                    for _ in 0..50 {
                        std::thread::sleep(Duration::from_millis(60));
                        let still = unsafe { FindWindowW(HOST_CLASS_NAME, None) }
                            .map(|h| !h.0.is_null())
                            .unwrap_or(false);
                        if !still {
                            return 0;
                        }
                    }
                    return 1;
                }
            }
            0
        }
        "--list" => {
            let monitors = enumerate_monitors();
            if monitors.is_empty() {
                write_cli_line("Активные мониторы не обнаружены.");
            } else {
                for m in monitors {
                    let mut meta = vec![m.connection.label_ru().to_string(), m.resolution_text()];
                    if m.is_primary {
                        meta.push("основной".to_string());
                    }
                    if m.is_portrait() {
                        meta.push("портрет".to_string());
                    }
                    if let Some(c) = m.contrast {
                        meta.push(format!("контраст {c}%"));
                    }
                    if m.hdr_enabled {
                        meta.push("HDR вкл".to_string());
                    } else if m.hdr_supported {
                        meta.push("HDR подд.".to_string());
                    }
                    if !m.ddc_ok {
                        meta.push("DDC/CI недоступен".to_string());
                    }
                    write_cli_line(&format!(
                        "{} [{}] {} ({}) [{}]",
                        m.name,
                        m.key,
                        m.short_percent_text(),
                        meta.join(", "),
                        m.device_name
                    ));
                }
            }
            0
        }
        "--set" => {
            let Some(val_str) = args.get(1) else {
                write_cli_line("Укажите значение яркости 0..100: EgoistDisplay.exe --set 50");
                return 2;
            };
            let Ok(pct) = val_str.parse::<u8>() else {
                write_cli_line("Некорректное число яркости (ожидается 0..100).");
                return 2;
            };
            let pct = pct.min(100);

            let filter = if args.get(2).map(String::as_str) == Some("--monitor") {
                args.get(3).cloned()
            } else {
                None
            };

            let monitors = enumerate_monitors();
            let mut matched = 0usize;
            let mut errors = 0usize;
            for m in monitors {
                if let Some(ref f) = filter {
                    let hit = m.key.eq_ignore_ascii_case(f)
                        || m.hardware_id.eq_ignore_ascii_case(f)
                        || m.device_name.eq_ignore_ascii_case(f)
                        || m.name.to_ascii_lowercase().contains(&f.to_ascii_lowercase());
                    if !hit {
                        continue;
                    }
                }
                matched += 1;
                if let Err(err) = set_brightness_for_key(&m.key, pct) {
                    write_cli_line(&format!("Ошибка для {} [{}]: {err}", m.name, m.key));
                    errors += 1;
                } else {
                    write_cli_line(&format!("{} [{}] -> {pct}%", m.name, m.key));
                }
            }
            if matched == 0 {
                write_cli_line("Подходящие мониторы не найдены.");
                return 1;
            }
            if errors > 0 { 1 } else { 0 }
        }
        _ => {
            write_cli_line(&format!("Неизвестный аргумент: {first}. См. --help."));
            2
        }
    }
}

struct AppState {
    hwnd: HWND,
    d2d: Rc<D2DContext>,
    config: AppConfig,
    monitors: Vec<MonitorSnapshot>,
    inbox: Arc<Mutex<Option<Vec<MonitorSnapshot>>>>,
    widget: Option<TaskbarWidget>,
    tooltip: Option<TooltipWindow>,
    flyout: Option<FlyoutWindow>,
    tray: TrayController,
    service: Option<DisplayService>,
    gamma: GammaController,
    app_icon: Option<HICON>,
    light_theme: bool,
    last_log_sig: String,
    last_tray_toggle: Option<Instant>,
    dirty_config: bool,
    reposition_timer_on: bool,
}

impl AppState {
    fn schedule_config_save(&mut self) {
        self.dirty_config = true;
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER_DEBOUNCE_SAVE_ID, 350, None);
        }
    }

    fn flush_config_save(&mut self) {
        if self.dirty_config {
            self.dirty_config = false;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_DEBOUNCE_SAVE_ID);
            }
            let _ = self.config.save(&config_path());
        }
    }

    fn update_reposition_timer(&mut self) {
        let want = self.config.display_mode == DisplayMode::TaskbarWidget;
        if want == self.reposition_timer_on {
            return;
        }
        self.reposition_timer_on = want;
        unsafe {
            if want {
                SetTimer(Some(self.hwnd), TIMER_REPOSITION_ID, 1000, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_REPOSITION_ID);
            }
        }
    }

    fn current_offset(&self) -> i8 {
        compute_schedule_offset(&self.config.schedule, local_minute_of_day())
    }

    fn apply_eye_care_now(&mut self) {
        let min = local_minute_of_day();
        let factor = effective_eye_care_factor(&self.config.eye_care, &self.config.schedule, min);
        let devs: Vec<String> = self
            .monitors
            .iter()
            .map(|m| m.device_name.clone())
            .collect();
        self.gamma
            .apply_all(&devs, self.config.eye_care.strength_pct, factor);
    }

    fn seed_missing_bases(&mut self) -> bool {
        let offset = self.current_offset();
        let mut changed = false;
        for m in &self.monitors {
            if m.ddc_ok && !self.config.base_brightness.contains_key(&m.key) {
                if let Some(cur) = m.brightness {
                    self.config
                        .base_brightness
                        .insert(m.key.clone(), derive_base_brightness(cur, offset));
                    changed = true;
                }
            }
        }
        changed
    }

    fn apply_schedule_step(&mut self) -> bool {
        if !self.config.schedule.enabled || self.monitors.is_empty() {
            return false;
        }
        let seeded = self.seed_missing_bases();
        let offset = self.current_offset();
        let mut updates = Vec::new();
        for m in &mut self.monitors {
            if !m.ddc_ok {
                continue;
            }
            if let Some(&base) = self.config.base_brightness.get(&m.key) {
                let target = apply_schedule_offset(base, offset);
                if m.brightness != Some(target) {
                    m.brightness = Some(target);
                    updates.push((m.key.clone(), target));
                }
            }
        }
        if !updates.is_empty() {
            if let Some(ref svc) = self.service {
                for (key, pct) in updates {
                    svc.set_brightness(key, pct);
                }
            }
        }
        seeded
    }

    fn sync_ui(&mut self) {
        for m in &mut self.monitors {
            m.hidden = self.config.hidden_keys.contains(&m.key);
        }

        let want_widget = self.config.display_mode == DisplayMode::TaskbarWidget;
        if !want_widget {
            self.widget = None;
        } else if self.widget.as_ref().is_none_or(|w| !w.alive()) {
            self.widget = TaskbarWidget::try_create(
                Rc::clone(&self.d2d),
                self.hwnd,
                WM_WIDGET_CLICK,
                WM_WIDGET_HOVER,
                WM_WIDGET_LEAVE,
                WM_WIDGET_WHEEL,
                self.light_theme,
            );
        }

        if let Some(ref w) = self.widget {
            w.set_items(&self.monitors);
        }

        let show_tray = self.widget.is_none() || self.config.display_mode == DisplayMode::TrayOnly;
        self.tray.set_visible(show_tray, &self.d2d, &self.monitors);
        self.update_reposition_timer();

        if let Some(ref flyout) = self.flyout {
            if flyout.is_visible() {
                flyout.update_data(
                    &self.monitors,
                    &self.config,
                    local_minute_of_day(),
                    autostart::is_enabled(),
                );
            }
        }
    }

    fn sync_widget_and_tray_only(&mut self) {
        for m in &mut self.monitors {
            m.hidden = self.config.hidden_keys.contains(&m.key);
        }
        if let Some(ref w) = self.widget {
            w.set_items(&self.monitors);
        }
        let show_tray = self.widget.is_none() || self.config.display_mode == DisplayMode::TrayOnly;
        self.tray.set_visible(show_tray, &self.d2d, &self.monitors);
    }

    fn current_dpi(&self) -> u32 {
        if let Some(ref w) = self.widget {
            return w.dpi();
        }
        let d = unsafe { GetDpiForWindow(self.hwnd) };
        if d == 0 { 96 } else { d }
    }

    fn anchor_rect(&self, from_tray: bool) -> RectI {
        if from_tray {
            if let Some(rect) = self.tray.icon_rect() {
                return rect;
            }
        } else if let Some(ref w) = self.widget {
            if w.alive() {
                return w.screen_rect();
            }
        }
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        RectI {
            left: pt.x - 16,
            top: pt.y - 20,
            right: pt.x + 16,
            bottom: pt.y + 12,
        }
    }

    fn toggle_flyout(&mut self, from_tray: bool) {
        if let Some(ref tip) = self.tooltip {
            tip.hide();
        }
        let (is_vis, just_closed) = match self.flyout {
            Some(ref f) => (f.is_visible(), f.just_closed()),
            None => return,
        };
        if is_vis {
            if let Some(ref f) = self.flyout {
                f.hide();
            }
            return;
        }
        if just_closed {
            return;
        }

        if let Some(ref svc) = self.service {
            svc.request_refresh();
        }

        let anchor = self.anchor_rect(from_tray);
        let dpi = self.current_dpi();
        if let Some(ref flyout) = self.flyout {
            flyout.show(
                anchor,
                &self.monitors,
                &self.config,
                local_minute_of_day(),
                autostart::is_enabled(),
                dpi,
            );
        }
    }

    fn show_tooltip_at(&mut self, anchor: RectI, dpi: u32) {
        if self.flyout.as_ref().is_some_and(FlyoutWindow::is_visible) {
            return;
        }
        if let Some(ref tip) = self.tooltip {
            tip.show(anchor, &self.monitors, dpi);
        }
    }

    fn show_widget_tooltip(&mut self) {
        let Some((rect, dpi)) = self
            .widget
            .as_ref()
            .filter(|w| w.alive())
            .map(|w| (w.screen_rect(), w.dpi()))
        else {
            return;
        };
        self.show_tooltip_at(rect, dpi);
    }

    fn show_tray_tooltip(&mut self) {
        let anchor = self.anchor_rect(true);
        let dpi = self.current_dpi();
        self.show_tooltip_at(anchor, dpi);
    }

    fn handle_widget_wheel(&mut self, steps: i16) {
        if steps == 0 {
            return;
        }
        let delta = steps * self.config.wheel_step as i16;
        let offset = self.current_offset();
        let has_visible = self.monitors.iter().any(|m| !m.hidden && m.ddc_ok);
        let mut changed = Vec::new();
        for m in &mut self.monitors {
            if !m.ddc_ok {
                continue;
            }
            if has_visible && m.hidden {
                continue;
            }
            if let Some(b) = m.brightness {
                let next = apply_delta(b, delta);
                if next != b {
                    m.brightness = Some(next);
                    changed.push((m.key.clone(), next));
                }
            }
        }
        if changed.is_empty() {
            return;
        }
        let save_bases = self.config.schedule.enabled;
        for (key, pct) in &changed {
            if save_bases {
                self.config
                    .base_brightness
                    .insert(key.clone(), derive_base_brightness(*pct, offset));
            }
        }
        if save_bases {
            let _ = self.config.save(&config_path());
        }
        if let Some(ref svc) = self.service {
            for (key, pct) in changed {
                svc.set_brightness(key, pct);
            }
        }
        self.sync_ui();
    }

    fn handle_flyout_actions(&mut self) {
        let actions = self
            .flyout
            .as_ref()
            .map(FlyoutWindow::take_actions)
            .unwrap_or_default();
        if actions.is_empty() {
            return;
        }
        let mut immediate_save = false;
        let mut debounced_save = false;
        let mut only_light_sync = true;
        let offset = self.current_offset();
        for act in actions {
            match act {
                FlyoutAction::SetBrightness { key, percent } => {
                    if let Some(m) = self.monitors.iter_mut().find(|x| x.key == key) {
                        m.brightness = Some(percent);
                    }
                    if self.config.schedule.enabled {
                        self.config
                            .base_brightness
                            .insert(key.clone(), derive_base_brightness(percent, offset));
                        debounced_save = true;
                    }
                    if let Some(ref svc) = self.service {
                        svc.set_brightness(key, percent);
                    }
                }
                FlyoutAction::SetAllBrightness(percent) => {
                    let targets: Vec<String> = self
                        .monitors
                        .iter_mut()
                        .filter(|m| m.ddc_ok)
                        .map(|m| {
                            m.brightness = Some(percent);
                            m.key.clone()
                        })
                        .collect();
                    if self.config.schedule.enabled {
                        let base = derive_base_brightness(percent, offset);
                        for key in &targets {
                            self.config.base_brightness.insert(key.clone(), base);
                        }
                        immediate_save = true;
                    }
                    if let Some(ref svc) = self.service {
                        for key in targets {
                            svc.set_brightness(key, percent);
                        }
                    }
                    only_light_sync = false;
                }
                FlyoutAction::ToggleLinked => {
                    self.config.linked = !self.config.linked;
                    immediate_save = true;
                    only_light_sync = false;
                }
                FlyoutAction::ToggleSchedule => {
                    self.config.schedule.enabled = !self.config.schedule.enabled;
                    if self.config.schedule.enabled {
                        let off = self.current_offset();
                        for m in &self.monitors {
                            if m.ddc_ok {
                                if let Some(cur) = m.brightness {
                                    self.config
                                        .base_brightness
                                        .insert(m.key.clone(), derive_base_brightness(cur, off));
                                }
                            }
                        }
                        self.config.eye_care.enabled = true;
                        self.config.eye_care.only_at_night = true;
                    } else if self.config.eye_care.only_at_night {
                        self.config.eye_care.enabled = false;
                        self.config.eye_care.only_at_night = false;
                    }
                    self.apply_eye_care_now();
                    immediate_save = true;
                    only_light_sync = false;
                }
                FlyoutAction::ToggleEyeCare => {
                    if !self.config.eye_care.enabled {
                        let min = local_minute_of_day();
                        self.config.eye_care.enabled = true;
                        self.config.eye_care.only_at_night = self.config.schedule.enabled
                            && compute_night_factor(&self.config.schedule, min) >= 0.99;
                    } else {
                        self.config.eye_care.enabled = false;
                        self.config.eye_care.only_at_night = false;
                    }
                    self.apply_eye_care_now();
                    immediate_save = true;
                    only_light_sync = false;
                }
                FlyoutAction::SetEyeCareStrength(pct) => {
                    let clamped = pct.min(EYE_CARE_MAX_PCT);
                    let prev = self.config.eye_care.clone();
                    if clamped == 0 {
                        self.config.eye_care.enabled = false;
                        self.config.eye_care.only_at_night = false;
                    } else {
                        let min = local_minute_of_day();
                        self.config.eye_care.strength_pct = clamped;
                        self.config.eye_care.enabled = true;
                        self.config.eye_care.only_at_night = self.config.schedule.enabled
                            && prev.only_at_night
                            && compute_night_factor(&self.config.schedule, min) >= 0.99;
                    }
                    if self.config.eye_care != prev {
                        self.apply_eye_care_now();
                        debounced_save = true;
                    }
                }
                FlyoutAction::AdjustEyeCareStrength(delta) => {
                    let next = (i16::from(self.config.eye_care.strength_pct) + i16::from(delta))
                        .clamp(1, i16::from(EYE_CARE_MAX_PCT)) as u8;
                    if next != self.config.eye_care.strength_pct {
                        self.config.eye_care.strength_pct = next;
                        if self.config.eye_care.enabled {
                            self.apply_eye_care_now();
                        }
                        debounced_save = true;
                    }
                    only_light_sync = false;
                }
                FlyoutAction::Refresh => {
                    if let Some(ref svc) = self.service {
                        svc.request_refresh();
                    }
                    only_light_sync = false;
                }
                FlyoutAction::ToggleHidden(key) => {
                    self.config.toggle_hidden(&key);
                    immediate_save = true;
                    only_light_sync = false;
                }
                FlyoutAction::ToggleDisplayMode => {
                    self.config.display_mode = match self.config.display_mode {
                        DisplayMode::TaskbarWidget => DisplayMode::TrayOnly,
                        DisplayMode::TrayOnly => DisplayMode::TaskbarWidget,
                    };
                    immediate_save = true;
                    only_light_sync = false;
                }
                FlyoutAction::ToggleAutostart => {
                    let target = !autostart::is_enabled();
                    autostart::set_enabled(target);
                    only_light_sync = false;
                }
                FlyoutAction::Quit => {
                    self.flush_config_save();
                    self.gamma.restore_all();
                    let _ = unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                    return;
                }
            }
        }
        if immediate_save {
            self.dirty_config = false;
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_DEBOUNCE_SAVE_ID);
            }
            let _ = self.config.save(&config_path());
        } else if debounced_save {
            self.schedule_config_save();
        }
        if only_light_sync {
            self.sync_widget_and_tray_only();
        } else {
            self.sync_ui();
        }
    }
}

impl Drop for AppState {
    fn drop(&mut self) {
        self.flush_config_save();
        self.gamma.restore_all();
        self.service = None;
        self.widget = None;
        self.tooltip = None;
        self.flyout = None;
        self.tray.remove();
        if let Some(ico) = self.app_icon.take() {
            unsafe {
                let _ = DestroyIcon(ico);
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        let code = run_cli(&args);
        std::process::exit(code);
    }

    std::panic::set_hook(Box::new(|info| {
        log_line(&format!("PANIC: {info}"));
    }));

    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };

    let mutex = unsafe { CreateMutexW(None, true, w!("Local\\EgoistDisplay_SingleInstance_v1")) };
    if unsafe { windows::Win32::Foundation::GetLastError() } == ERROR_ALREADY_EXISTS {
        log_line("Повторный запуск отклонён: приложение уже запущено");
        unsafe { CoUninitialize() };
        return;
    }
    let _mutex_guard = mutex;

    let Ok(d2d) = D2DContext::new().map(Rc::new) else {
        log_line("Критическая ошибка инициализации Direct2D / DirectWrite");
        unsafe { CoUninitialize() };
        return;
    };

    let Ok(hinst) = (unsafe { GetModuleHandleW(None) }) else {
        unsafe { CoUninitialize() };
        return;
    };

    static HOST_REGISTERED: AtomicBool = AtomicBool::new(false);
    if !HOST_REGISTERED.swap(true, Ordering::SeqCst) {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(host_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: HOST_CLASS_NAME,
            ..Default::default()
        };
        unsafe { RegisterClassExW(&wc) };
    }

    let config = AppConfig::load_or_default(&config_path());
    let light_theme = read_system_light_taskbar();
    let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    TASKBAR_CREATED_MSG.store(taskbar_created_msg, Ordering::Relaxed);

    let inbox: Arc<Mutex<Option<Vec<MonitorSnapshot>>>> = Arc::new(Mutex::new(None));
    let app_icon = build_app_icon(&d2d);

    let state = Box::new(RefCell::new(AppState {
        hwnd: HWND::default(),
        d2d: Rc::clone(&d2d),
        config,
        monitors: Vec::new(),
        inbox: Arc::clone(&inbox),
        widget: None,
        tooltip: None,
        flyout: None,
        tray: TrayController::new(HWND::default(), WM_TRAY_CALLBACK),
        service: None,
        gamma: GammaController::new(),
        app_icon,
        light_theme,
        last_log_sig: String::new(),
        last_tray_toggle: None,
        dirty_config: false,
        reposition_timer_on: false,
    }));

    let state_ptr = Box::into_raw(state);
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            Default::default(),
            HOST_CLASS_NAME,
            w!("Egoist Display"),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinst.into()),
            Some(state_ptr.cast::<c_void>()),
        )
    }) else {
        unsafe { drop(Box::from_raw(state_ptr)) };
        unsafe { CoUninitialize() };
        return;
    };

    if let Some(ico) = app_icon {
        unsafe {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(ico.0 as isize)),
            );
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(ico.0 as isize)),
            );
        }
    }

    let dpi = {
        let mut st = unsafe { &*state_ptr }.borrow_mut();
        st.hwnd = hwnd;
        st.tray = TrayController::new(hwnd, WM_TRAY_CALLBACK);
        st.current_dpi()
    };

    let tooltip = TooltipWindow::new(Rc::clone(&d2d), dpi).ok();
    let flyout = FlyoutWindow::new(Rc::clone(&d2d), hwnd, WM_FLYOUT_ACTION, dpi).ok();

    {
        let mut st = unsafe { &*state_ptr }.borrow_mut();
        st.tooltip = tooltip;
        st.flyout = flyout;
        st.sync_ui();

        let hwnd_raw = hwnd.0 as usize;
        let cb_inbox = Arc::clone(&inbox);
        st.service = Some(DisplayService::start(Arc::new(move |list| {
            if let Ok(mut guard) = cb_inbox.lock() {
                *guard = Some(list);
            }
            let target = HWND(hwnd_raw as *mut c_void);
            let _ = unsafe { PostMessageW(Some(target), WM_MONITORS_UPDATE, WPARAM(0), LPARAM(0)) };
        })));
    }

    unsafe {
        SetTimer(Some(hwnd), TIMER_SCHEDULE_ID, 60_000, None);
    }
    trim_working_set();

    log_line(&format!(
        "Egoist Display v{} запущен (Software Direct2D)",
        env!("CARGO_PKG_VERSION")
    ));

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        let _ = unsafe { TranslateMessage(&msg) };
        unsafe { DispatchMessageW(&msg) };
    }

    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_REPOSITION_ID);
        let _ = KillTimer(Some(hwnd), TIMER_DEBOUNCE_REFRESH_ID);
        let _ = KillTimer(Some(hwnd), TIMER_SCHEDULE_ID);
        let _ = KillTimer(Some(hwnd), TIMER_DEBOUNCE_SAVE_ID);
        drop(Box::from_raw(state_ptr));
        CoUninitialize();
    }
    log_line("Egoist Display завершил работу");
}

unsafe extern "system" fn host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<AppState>;
    if msg == WM_NCCREATE {
        let cs = lp.0 as *const CREATESTRUCTW;
        if !cs.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
        }
        return LRESULT(1);
    }

    let Some(cell) = ptr.as_ref() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };

    let tc_msg = TASKBAR_CREATED_MSG.load(Ordering::Relaxed);
    if msg == tc_msg && msg != 0 {
        let mut st = cell.borrow_mut();
        st.widget = None;
        st.sync_ui();
        return LRESULT(0);
    }

    match msg {
        WM_MONITORS_UPDATE => {
            let mut st = cell.borrow_mut();
            let next = st.inbox.lock().ok().and_then(|mut g| g.take());
            if let Some(list) = next {
                let sig: Vec<String> = list
                    .iter()
                    .map(|m| format!("{}[{}]={}", m.name, m.key, m.short_percent_text()))
                    .collect();
                let joined = sig.join(", ");
                if joined != st.last_log_sig {
                    st.last_log_sig = joined.clone();
                    log_line(&format!("Мониторы ({}): {joined}", list.len()));
                }
                st.monitors = list;
                if st.apply_schedule_step() {
                    let _ = st.config.save(&config_path());
                }
                st.apply_eye_care_now();
                st.sync_ui();
            }
            LRESULT(0)
        }
        WM_WIDGET_CLICK => {
            cell.borrow_mut().toggle_flyout(false);
            LRESULT(0)
        }
        WM_WIDGET_HOVER => {
            cell.borrow_mut().show_widget_tooltip();
            LRESULT(0)
        }
        WM_WIDGET_LEAVE => {
            if let Some(ref tip) = cell.borrow().tooltip {
                tip.hide();
            }
            LRESULT(0)
        }
        WM_WIDGET_WHEEL => {
            let steps = (wp.0 as isize) as i16;
            cell.borrow_mut().handle_widget_wheel(steps);
            LRESULT(0)
        }
        WM_FLYOUT_ACTION => {
            cell.borrow_mut().handle_flyout_actions();
            LRESULT(0)
        }
        WM_TRAY_CALLBACK => {
            let event = (lp.0 & 0xFFFF) as u32;
            match event {
                NIN_POPUPOPEN => {
                    cell.borrow_mut().show_tray_tooltip();
                }
                NIN_POPUPCLOSE => {
                    if let Some(ref tip) = cell.borrow().tooltip {
                        tip.hide();
                    }
                }
                WM_LBUTTONUP | WM_RBUTTONUP | NIN_SELECT | NIN_KEYSELECT => {
                    let mut st = cell.borrow_mut();
                    let recently = st
                        .last_tray_toggle
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(180));
                    if !recently {
                        st.last_tray_toggle = Some(Instant::now());
                        st.toggle_flyout(true);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            let mut st = cell.borrow_mut();
            if wp.0 == TIMER_REPOSITION_ID {
                let want_widget = st.config.display_mode == DisplayMode::TaskbarWidget;
                let detached = if let Some(ref w) = st.widget {
                    !w.reposition()
                } else {
                    false
                };
                if detached {
                    st.widget = None;
                }
                if (detached || st.widget.is_none()) && want_widget {
                    st.sync_ui();
                }
            } else if wp.0 == TIMER_SCHEDULE_ID {
                let save_b = st.apply_schedule_step();
                if save_b {
                    st.schedule_config_save();
                }
                st.apply_eye_care_now();
                st.sync_ui();
            } else if wp.0 == TIMER_DEBOUNCE_SAVE_ID {
                st.flush_config_save();
            } else if wp.0 == TIMER_DEBOUNCE_REFRESH_ID {
                let _ = KillTimer(Some(hwnd), TIMER_DEBOUNCE_REFRESH_ID);
                if let Some(ref svc) = st.service {
                    svc.request_refresh();
                }
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            let mut st = cell.borrow_mut();
            st.gamma.invalidate_cache();
            st.apply_eye_care_now();
            SetTimer(Some(hwnd), TIMER_DEBOUNCE_REFRESH_ID, 450, None);
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            let light = read_system_light_taskbar();
            let mut st = cell.borrow_mut();
            if st.light_theme != light {
                st.light_theme = light;
                if let Some(ref w) = st.widget {
                    w.set_light_theme(light);
                }
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            if wp.0 == PBT_APMRESUMEAUTOMATIC as usize || wp.0 == PBT_APMRESUMESUSPEND as usize {
                let mut st = cell.borrow_mut();
                st.gamma.invalidate_cache();
                st.apply_eye_care_now();
                SetTimer(Some(hwnd), TIMER_DEBOUNCE_REFRESH_ID, 900, None);
            }
            LRESULT(1)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
