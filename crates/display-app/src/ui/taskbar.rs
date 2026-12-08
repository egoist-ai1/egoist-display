//! Встроенный виджет на панели задач Windows (`Shell_TrayWnd`), слева от `EgoistBattery` или `TrayNotifyWnd`.

use crate::ui::d2d::{D2DContext, Surface, TextAlign, Weight};
use crate::ui::icons::draw_sun;
use crate::ui::theme::{rgba, taskbar_fg, taskbar_hover_bg, taskbar_muted};
use display_core::{calc_taskbar_left_with_dock, MonitorSnapshot, RectI};
use display_win::logging::log_line;
use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::{
    GetDC, ReleaseDC, ScreenToClient, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{WM_MOUSEHOVER, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_HOVER, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, FindWindowW, GetClassNameW,
    GetClientRect, GetWindow, GetWindowLongPtrW, GetWindowRect, IsWindow, IsWindowVisible,
    LoadCursorW, MoveWindow, PostMessageW, RegisterClassExW, RegisterWindowMessageW,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, UpdateLayeredWindow, CREATESTRUCTW, GWLP_USERDATA,
    GW_HWNDPREV, HWND_TOP, IDC_ARROW, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WM_CONTEXTMENU, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SIZE, WNDCLASSEXW,
    WS_CHILD, WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_NOACTIVATE,
};

fn dock_sync_msg() -> u32 {
    static MSG: OnceLock<u32> = OnceLock::new();
    *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(w!("EgoistTrayDock_LayoutSync")) })
}

fn find_dock_anchor_info(taskbar: HWND) -> Option<(HWND, RECT)> {
    let anchor = unsafe { FindWindowExW(Some(taskbar), None, w!("EgoistTrayDock_Anchor"), None) }.ok()?;
    if anchor.0.is_null() || !unsafe { IsWindowVisible(anchor) }.as_bool() {
        return None;
    }
    let mut rect = RECT::default();
    unsafe { GetWindowRect(anchor, &mut rect) }.ok()?;
    Some((anchor, rect))
}

fn notify_dock_peers(taskbar: HWND) {
    if !unsafe { IsWindow(Some(taskbar)) }.as_bool() {
        return;
    }
    let msg = dock_sync_msg();
    if msg == 0 {
        return;
    }
    // Уведомляем и якорь Windhawk-капсулы (даже скрытый), и EgoistBattery (чтобы пересчитал бюджет ширины).
    for cls in [w!("EgoistTrayDock_Anchor"), w!("EgoistBattery_TaskbarWidget")] {
        if let Ok(target) = unsafe { FindWindowExW(Some(taskbar), None, cls, None) } {
            if !target.0.is_null() {
                let _ = unsafe { PostMessageW(Some(target), msg, WPARAM(0), LPARAM(0)) };
            }
        }
    }
}

struct TaskbarState {
    d2d: Rc<D2DContext>,
    taskbar: HWND,
    rebar: Option<HWND>,
    notify_hwnd: HWND,
    click_msg: u32,
    hover_msg: u32,
    leave_msg: u32,
    wheel_msg: u32,
    light_theme: bool,
    hover: bool,
    wheel_accum: i32,
    items: Vec<MonitorSnapshot>,
    width_px: i32,
    height_px: i32,
    last_dpi: u32,
    last_tray_rect: RECT,
    last_anchor_rect: RECT,
    last_anchor_hwnd: HWND,
    last_neighbor_rect: RECT,
    last_bar_rect: RECT,
    last_pos_width: i32,
    last_notified_width: i32,
    docked: bool,
    last_render_key: String,
}

pub struct TaskbarWidget {
    hwnd: HWND,
    state: Box<RefCell<TaskbarState>>,
}

impl TaskbarWidget {
    pub fn try_create(
        d2d: Rc<D2DContext>,
        notify_hwnd: HWND,
        click_msg: u32,
        hover_msg: u32,
        leave_msg: u32,
        wheel_msg: u32,
        light_theme: bool,
    ) -> Option<Self> {
        let taskbar = match unsafe { FindWindowW(w!("Shell_TrayWnd"), None) } {
            Ok(h) if !h.0.is_null() => h,
            other => {
                static LOGGED: AtomicBool = AtomicBool::new(false);
                if !LOGGED.swap(true, Ordering::Relaxed) {
                    log_line(&format!("TaskbarWidget: Shell_TrayWnd не найден ({other:?})"));
                }
                return None;
            }
        };
        match unsafe { FindWindowExW(Some(taskbar), None, w!("TrayNotifyWnd"), None) } {
            Ok(h) if !h.0.is_null() => {}
            other => {
                log_line(&format!("TaskbarWidget: TrayNotifyWnd не найден ({other:?})"));
                return None;
            }
        }

        let mut tb_rect = RECT::default();
        if unsafe { GetWindowRect(taskbar, &mut tb_rect) }.is_err() {
            return None;
        }
        if (tb_rect.bottom - tb_rect.top) > (tb_rect.right - tb_rect.left) {
            return None;
        }

        let is_win11_xaml = unsafe {
            FindWindowExW(
                Some(taskbar),
                None,
                w!("Windows.UI.Composition.DesktopWindowContentBridge"),
                None,
            )
        }
        .map(|h| !h.0.is_null())
        .unwrap_or(false);

        let rebar = if is_win11_xaml {
            None
        } else {
            unsafe { FindWindowExW(Some(taskbar), None, w!("ReBarWindow32"), None) }
                .ok()
                .filter(|h| !h.0.is_null())
        };

        let hinst = unsafe { GetModuleHandleW(None) }.ok()?;
        let class_name = w!("EgoistDisplay_TaskbarWidget");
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

        let dpi = unsafe { GetDpiForWindow(taskbar) }.max(96);
        let mut state = Box::new(RefCell::new(TaskbarState {
            d2d,
            taskbar,
            rebar,
            notify_hwnd,
            click_msg,
            hover_msg,
            leave_msg,
            wheel_msg,
            light_theme,
            hover: false,
            wheel_accum: 0,
            items: Vec::new(),
            width_px: 44,
            height_px: (tb_rect.bottom - tb_rect.top).max(32),
            last_dpi: dpi,
            last_tray_rect: RECT::default(),
            last_anchor_rect: RECT::default(),
            last_anchor_hwnd: HWND::default(),
            last_neighbor_rect: RECT::default(),
            last_bar_rect: RECT::default(),
            last_pos_width: -1,
            last_notified_width: -1,
            docked: find_dock_anchor_info(taskbar).is_some(),
            last_render_key: String::new(),
        }));

        let hwnd = match unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE,
                class_name,
                w!(""),
                WS_CHILD | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                Some(taskbar),
                None,
                Some(hinst.into()),
                Some(std::ptr::from_mut(&mut *state).cast::<c_void>()),
            )
        } {
            Ok(h) if !h.0.is_null() => h,
            Err(e) => {
                log_line(&format!("TaskbarWidget: CreateWindowExW не удался ({e})"));
                return None;
            }
            Ok(_) => {
                log_line("TaskbarWidget: CreateWindowExW вернул NULL");
                return None;
            }
        };

        let widget = Self { hwnd, state };
        if !widget.paint() {
            log_line("UpdateLayeredWindow на Shell_TrayWnd не удался — переключаемся в трей");
            return None;
        }
        widget.reposition();
        unsafe {
            let _ = ShowWindow(widget.hwnd, SW_SHOWNOACTIVATE);
        }
        notify_dock_peers(taskbar);
        log_line(&format!("Виджет прикреплён к Shell_TrayWnd (DPI={dpi})"));
        Some(widget)
    }

    pub fn alive(&self) -> bool {
        let taskbar = self.state.borrow().taskbar;
        if !unsafe { IsWindow(Some(self.hwnd)).as_bool() && IsWindow(Some(taskbar)).as_bool() } {
            return false;
        }
        let mut bar = RECT::default();
        if unsafe { GetWindowRect(taskbar, &mut bar) }.is_err() {
            return false;
        }
        (bar.bottom - bar.top) <= (bar.right - bar.left)
    }

    pub fn dpi(&self) -> u32 {
        let taskbar = self.state.borrow().taskbar;
        let d = unsafe { GetDpiForWindow(taskbar) };
        if d == 0 { 96 } else { d }
    }

    pub fn screen_rect(&self) -> RectI {
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(self.hwnd, &mut r) };
        RectI {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }

    pub fn set_items(&self, monitors: &[MonitorSnapshot]) {
        {
            let mut st = self.state.borrow_mut();
            st.items = monitors.iter().filter(|m| !m.hidden).cloned().collect();
        }
        self.paint();
        self.reposition();
    }

    pub fn set_light_theme(&self, light: bool) {
        {
            let mut st = self.state.borrow_mut();
            if st.light_theme == light {
                return;
            }
            st.light_theme = light;
        }
        self.paint();
    }

    pub fn paint(&self) -> bool {
        paint_widget(self.hwnd, &mut self.state.borrow_mut())
    }

    pub fn reposition(&self) -> bool {
        reposition_widget(self.hwnd, &mut self.state.borrow_mut())
    }
}

impl Drop for TaskbarWidget {
    fn drop(&mut self) {
        let (taskbar, rebar) = {
            let st = self.state.borrow();
            (st.taskbar, st.rebar)
        };
        if let Some(rb) = rebar {
            if unsafe { IsWindow(Some(rb)).as_bool() && IsWindow(Some(taskbar)).as_bool() } {
                let mut r = RECT::default();
                let _ = unsafe { GetClientRect(taskbar, &mut r) };
                let lp = ((r.bottom & 0xFFFF) << 16) | (r.right & 0xFFFF);
                let _ =
                    unsafe { PostMessageW(Some(taskbar), WM_SIZE, WPARAM(0), LPARAM(lp as isize)) };
            }
        }
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
        notify_dock_peers(taskbar);
    }
}

fn px(v: f32, dpi: u32) -> f32 {
    v * (dpi as f32 / 96.0)
}

fn build_widget_label(items: &[MonitorSnapshot]) -> String {
    if items.is_empty() {
        return "—".to_string();
    }
    if items.len() <= 2 {
        return items
            .iter()
            .map(MonitorSnapshot::short_percent_text)
            .collect::<Vec<_>>()
            .join(" · ");
    }
    let vals: Vec<u16> = items
        .iter()
        .filter_map(|m| m.brightness.map(u16::from))
        .collect();
    if vals.is_empty() {
        "—".to_string()
    } else {
        let avg = vals.iter().sum::<u16>() / vals.len() as u16;
        format!("~{avg}%")
    }
}

fn paint_widget(hwnd: HWND, st: &mut TaskbarState) -> bool {
    let mut bar_rect = RECT::default();
    if unsafe { GetClientRect(st.taskbar, &mut bar_rect) }.is_err() {
        return false;
    }
    let bar_h = (bar_rect.bottom - bar_rect.top).max(1);
    let dpi = {
        let d = unsafe { GetDpiForWindow(st.taskbar) };
        if d == 0 { st.last_dpi } else { d }
    };
    st.last_dpi = dpi;

    let label = build_widget_label(&st.items);
    let render_key = format!(
        "dpi={dpi};h={bar_h};hov={};lt={};dk={};empty={};lbl={label}",
        st.hover,
        st.light_theme,
        st.docked,
        st.items.is_empty()
    );
    if render_key == st.last_render_key {
        return true;
    }

    let pad_x = px(8.0, dpi);
    let icon_sz = px(15.0, dpi);
    let icon_gap = px(5.5, dpi);

    let ui_fam = st.d2d.ui_font_family();
    let Ok(fmt_pct) = st
        .d2d
        .text_format(ui_fam, px(12.5, dpi), Weight::Regular, TextAlign::Left)
    else {
        return false;
    };

    let (tw, _) = st.d2d.measure_text_tabular(&label, &fmt_pct);
    let text_w = tw.ceil();
    let total_w = pad_x * 2.0 + icon_sz + icon_gap + text_w;
    let w_px = (total_w.ceil() as i32).max(28);

    let Ok(mut surf) = Surface::new_transparent(&st.d2d, w_px, bar_h) else {
        return false;
    };

    surf.begin(rgba(0, 0, 0, 0.0));

    if st.hover {
        let inset_y = if st.docked {
            px(6.0, dpi)
        } else {
            px(4.5, dpi)
        };
        let pill_bg = taskbar_hover_bg(st.light_theme);
        surf.fill_rounded_rect(
            D2D_RECT_F {
                left: 1.0,
                top: inset_y,
                right: w_px as f32 - 1.0,
                bottom: bar_h as f32 - inset_y,
            },
            px(6.0, dpi),
            pill_bg,
        );
    }

    let mid_y = bar_h as f32 * 0.5;
    let fg = taskbar_fg(st.light_theme);
    let icon_col = if st.items.is_empty() {
        taskbar_muted(st.light_theme)
    } else {
        fg
    };
    let ir = D2D_RECT_F {
        left: pad_x,
        top: mid_y - icon_sz * 0.5,
        right: pad_x + icon_sz,
        bottom: mid_y + icon_sz * 0.5,
    };
    draw_sun(&surf, ir, icon_col);

    let tx = pad_x + icon_sz + icon_gap;
    surf.draw_text_tabular(
        &st.d2d,
        &label,
        &fmt_pct,
        D2D_RECT_F {
            left: tx,
            top: 0.0,
            right: tx + text_w + 4.0,
            bottom: bar_h as f32,
        },
        icon_col,
    );

    surf.end();
    surf.ensure_hit_testable();

    let (sz, src) = surf.layer_params();
    let bf = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let screen = unsafe { GetDC(None) };
    let ok = unsafe {
        UpdateLayeredWindow(
            hwnd,
            Some(screen),
            None,
            Some(&sz),
            Some(surf.hdc),
            Some(&src),
            COLORREF(0),
            Some(&bf),
            ULW_ALPHA,
        )
    };
    unsafe {
        ReleaseDC(None, screen);
    }

    st.width_px = w_px;
    st.height_px = bar_h;
    st.last_pos_width = -1;
    if ok.is_ok() {
        st.last_render_key = render_key;
    }
    ok.is_ok()
}

fn find_battery_neighbor_rect(taskbar: HWND) -> Option<RECT> {
    let neighbor = unsafe {
        FindWindowExW(
            Some(taskbar),
            None,
            w!("EgoistBattery_TaskbarWidget"),
            None,
        )
    }
    .ok()?;
    if neighbor.0.is_null() || !unsafe { IsWindowVisible(neighbor) }.as_bool() {
        return None;
    }
    let mut nr = RECT::default();
    if unsafe { GetWindowRect(neighbor, &mut nr) }.is_err() {
        return None;
    }
    if (nr.right - nr.left) <= 0 {
        return None;
    }
    Some(nr)
}

fn reposition_widget(hwnd: HWND, st: &mut TaskbarState) -> bool {
    if !unsafe { IsWindow(Some(hwnd)).as_bool() && IsWindow(Some(st.taskbar)).as_bool() } {
        return false;
    }
    let dpi = {
        let d = unsafe { GetDpiForWindow(st.taskbar) };
        if d == 0 { st.last_dpi } else { d }
    };

    let mut bar = RECT::default();
    if unsafe { GetWindowRect(st.taskbar, &mut bar) }.is_err() {
        return false;
    }
    if (bar.bottom - bar.top) > (bar.right - bar.left) {
        return false;
    }

    let mut bar_client = RECT::default();
    let bar_client_h = if unsafe { GetClientRect(st.taskbar, &mut bar_client) }.is_ok() {
        (bar_client.bottom - bar_client.top).max(1)
    } else {
        st.height_px
    };

    let Ok(tray) = (unsafe { FindWindowExW(Some(st.taskbar), None, w!("TrayNotifyWnd"), None) })
    else {
        return true;
    };
    if tray.0.is_null() {
        return true;
    }

    let mut tr = RECT::default();
    let _ = unsafe { GetWindowRect(tray, &mut tr) };

    let anchor_info = find_dock_anchor_info(st.taskbar);
    let docked = anchor_info.is_some();
    let anchor_hwnd = anchor_info.map(|(h, _)| h).unwrap_or_default();
    let anchor_rect = anchor_info.map(|(_, r)| r);
    let ar_cmp = anchor_rect.unwrap_or_default();
    if dpi != st.last_dpi || bar_client_h != st.height_px || st.docked != docked {
        st.last_dpi = dpi;
        st.docked = docked;
        paint_widget(hwnd, st);
    }

    let neighbor_rect = find_battery_neighbor_rect(st.taskbar);
    let nr_cmp = neighbor_rect.unwrap_or_default();

    let mut pt_tray = POINT {
        x: tr.left,
        y: bar.top,
    };
    let _ = unsafe { ScreenToClient(st.taskbar, &mut pt_tray) };

    let anchor_left_client = anchor_rect.map(|ar| {
        let mut pt = POINT {
            x: ar.left,
            y: bar.top,
        };
        let _ = unsafe { ScreenToClient(st.taskbar, &mut pt) };
        pt.x
    });

    let neighbor_left_client = neighbor_rect.map(|nr| {
        let mut pt = POINT {
            x: nr.left,
            y: bar.top,
        };
        let _ = unsafe { ScreenToClient(st.taskbar, &mut pt) };
        pt.x
    });
    let neighbor_width_px = neighbor_rect.map(|nr| (nr.right - nr.left).max(0));

    let gap = px(4.0, dpi).round() as i32;
    let left = calc_taskbar_left_with_dock(
        pt_tray.x,
        anchor_left_client,
        neighbor_left_client,
        neighbor_width_px,
        st.width_px,
        gap,
    );

    if !docked {
        if let Some(rb) = st.rebar {
            if unsafe { IsWindow(Some(rb)).as_bool() } {
                let mut rr = RECT::default();
                let _ = unsafe { GetWindowRect(rb, &mut rr) };
                let mut tl = POINT {
                    x: rr.left,
                    y: rr.top,
                };
                let _ = unsafe { ScreenToClient(st.taskbar, &mut tl) };
                if tl.x + (rr.right - rr.left) > left && left > tl.x {
                    let _ = unsafe { MoveWindow(rb, tl.x, tl.y, left - tl.x, rr.bottom - rr.top, true) };
                }
            }
        }
    }

    let mut covered = false;
    let mut cur = hwnd;
    while let Ok(prev) = unsafe { GetWindow(cur, GW_HWNDPREV) } {
        if prev.0.is_null() {
            break;
        }
        let mut cls = [0u16; 64];
        let len = unsafe { GetClassNameW(prev, &mut cls) } as usize;
        let name = String::from_utf16_lossy(&cls[..len]);
        if name == "EgoistDisplay_TaskbarWidget"
            || name == "EgoistBattery_TaskbarWidget"
            || name == "EgoistTrayDock_Anchor"
        {
            cur = prev;
            continue;
        }
        covered = true;
        break;
    }

    let anchor_changed = anchor_hwnd != st.last_anchor_hwnd;
    if !covered
        && !anchor_changed
        && tr == st.last_tray_rect
        && ar_cmp == st.last_anchor_rect
        && nr_cmp == st.last_neighbor_rect
        && bar == st.last_bar_rect
        && st.last_pos_width == st.width_px
    {
        return true;
    }

    st.last_tray_rect = tr;
    st.last_anchor_rect = ar_cmp;
    st.last_anchor_hwnd = anchor_hwnd;
    st.last_neighbor_rect = nr_cmp;
    st.last_bar_rect = bar;
    st.last_pos_width = st.width_px;

    let _ = unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOP),
            left,
            0,
            st.width_px,
            st.height_px,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )
    };
    if anchor_changed || st.width_px != st.last_notified_width {
        st.last_notified_width = st.width_px;
        notify_dock_peers(st.taskbar);
    }
    true
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<TaskbarState>;
    match msg {
        WM_NCCREATE => {
            let cs = lp.0 as *const CREATESTRUCTW;
            if !cs.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
            }
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            if let Some(cell) = ptr.as_ref() {
                let mut st = cell.borrow_mut();
                if !st.hover {
                    st.hover = true;
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_HOVER,
                        hwndTrack: hwnd,
                        dwHoverTime: 220,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    paint_widget(hwnd, &mut st);
                    reposition_widget(hwnd, &mut st);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEHOVER => {
            if let Some(cell) = ptr.as_ref() {
                let st = cell.borrow();
                let _ = PostMessageW(Some(st.notify_hwnd), st.hover_msg, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(cell) = ptr.as_ref() {
                let mut st = cell.borrow_mut();
                st.hover = false;
                let notify = st.notify_hwnd;
                let leave_msg = st.leave_msg;
                paint_widget(hwnd, &mut st);
                reposition_widget(hwnd, &mut st);
                let _ = PostMessageW(Some(notify), leave_msg, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Some(cell) = ptr.as_ref() {
                let delta = i32::from(((wp.0 >> 16) as u16) as i16);
                let mut st = cell.borrow_mut();
                st.wheel_accum += delta;
                let steps = (st.wheel_accum / 120) as isize;
                if steps != 0 {
                    st.wheel_accum -= (steps as i32) * 120;
                    let _ = PostMessageW(
                        Some(st.notify_hwnd),
                        st.wheel_msg,
                        WPARAM(steps as usize),
                        LPARAM(0),
                    );
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_CONTEXTMENU => LRESULT(0),
        WM_LBUTTONUP | WM_RBUTTONUP => {
            if let Some(cell) = ptr.as_ref() {
                let st = cell.borrow();
                let _ = PostMessageW(Some(st.notify_hwnd), st.click_msg, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        other if other != 0 && other == dock_sync_msg() => {
            if let Some(cell) = ptr.as_ref() {
                let mut st = cell.borrow_mut();
                reposition_widget(hwnd, &mut st);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
