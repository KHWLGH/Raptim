//! Decoupled native edge-hover sensor (Raw Input `RIDEV_INPUTSINK` with automatic `SetTimer`
//! fallback under RDP or registration failure) and click-through GDI edge strip overlay.
//!
//! Spawns zero background threads and creates zero HWNDs until the first docked collapse
//! configures `EdgeWatcher`. While armed at rest with the mouse stationary, Raw Input delivers
//! zero wakeups; mouse movement bursts are throttled to 12 ms.

use super::{NativeSignal, Notify, monitors};
use crate::{
    docking::{self, Edge},
    windowing::Rect,
};
use std::{
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY, DWMWA_TRANSITIONS_FORCEDISABLED,
                DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
            },
            Gdi::{
                BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, GetStockObject,
                InvalidateRect, NULL_PEN, PAINTSTRUCT, RoundRect, SelectObject, UpdateWindow,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::{RAWINPUTDEVICE, RIDEV_INPUTSINK, RIDEV_REMOVE, RegisterRawInputDevices},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const SENSOR_CLASS: PCWSTR = w!("Raptim.EdgeSensor");
const STRIP_CLASS: PCWSTR = w!("Raptim.EdgeStrip");

const WM_APP_RECONFIG: u32 = WM_APP + 31;
const TIMER_DWELL: usize = 1;
const TIMER_VERIFY: usize = 2;
const TIMER_POLL: usize = 3;
const TIMER_TRAILING: usize = 4;

const INPUT_THROTTLE: Duration = Duration::from_millis(12);
const VERIFY_INTERVAL_MS: u32 = 32;
const POLL_FALLBACK_MS: u32 = 32;
const TRAILING_INTERVAL_MS: u32 = 16;

const HID_USAGE_PAGE_GENERIC: u16 = 0x01;
const HID_USAGE_GENERIC_MOUSE: u16 = 0x02;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdgeWatchConfig {
    pub generation: u64,
    pub hotzone: docking::RevealHotzone,
    pub hover_enabled: bool,
    pub reveal_delay_ms: u32,
    pub strip_rect: Option<Rect>,
    pub edge: Edge,
    pub dark: bool,
    pub os_scale_x100: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HoverPhase {
    Idle,
    AwaitExit,
    Dwelling { since: Instant },
    Triggered,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HoverAction {
    Noop,
    ArmDwell(u32),
    DisarmDwell,
    Reveal(u64),
}

struct EdgeHoverMachine {
    active: Option<(u64, docking::RevealHotzone, bool, u32)>,
    phase: HoverPhase,
}

impl Default for EdgeHoverMachine {
    fn default() -> Self {
        Self {
            active: None,
            phase: HoverPhase::Idle,
        }
    }
}

impl EdgeHoverMachine {
    fn reconfigure(&mut self, config: Option<&EdgeWatchConfig>, cursor: Option<(i32, i32)>) {
        let prev_gen = self.active.map(|a| a.0);
        let next = config.map(|c| (c.generation, c.hotzone, c.hover_enabled, c.reveal_delay_ms));
        if next != self.active {
            self.active = next;
            self.phase = match config {
                Some(c)
                    if (Some(c.generation) != prev_gen || self.phase == HoverPhase::AwaitExit)
                        && c.hover_enabled
                        && cursor.is_some_and(|p| c.hotzone.contains(p)) =>
                {
                    HoverPhase::AwaitExit
                }
                _ => HoverPhase::Idle,
            };
        }
    }

    fn sample(
        &mut self,
        cursor: Option<(i32, i32)>,
        button_down: bool,
        now: Instant,
    ) -> HoverAction {
        let Some((generation, hotzone, hover_enabled, delay_ms)) = self.active else {
            self.phase = HoverPhase::Idle;
            return HoverAction::Noop;
        };
        if self.phase == HoverPhase::AwaitExit && hover_enabled {
            // A mouse down/up (or an inaccessible input desktop) is not a departure.
            // Explicit dismissal can settle while a button is still held.
            if cursor.is_some_and(|p| !hotzone.contains(p)) {
                self.phase = HoverPhase::Idle;
            }
            return HoverAction::Noop;
        }
        if !hover_enabled || button_down || cursor.is_none_or(|p| !hotzone.contains(p)) {
            let was_dwelling = matches!(self.phase, HoverPhase::Dwelling { .. });
            self.phase = HoverPhase::Idle;
            return if was_dwelling {
                HoverAction::DisarmDwell
            } else {
                HoverAction::Noop
            };
        }
        match self.phase {
            HoverPhase::Idle => {
                if delay_ms == 0 {
                    self.phase = HoverPhase::Triggered;
                    HoverAction::Reveal(generation)
                } else {
                    self.phase = HoverPhase::Dwelling { since: now };
                    HoverAction::ArmDwell(delay_ms)
                }
            }
            HoverPhase::Dwelling { since } => {
                if now.saturating_duration_since(since)
                    >= Duration::from_millis(u64::from(delay_ms))
                {
                    self.phase = HoverPhase::Triggered;
                    HoverAction::Reveal(generation)
                } else {
                    HoverAction::Noop
                }
            }
            HoverPhase::Triggered | HoverPhase::AwaitExit => HoverAction::Noop,
        }
    }

    fn dwell_tick(
        &mut self,
        cursor: Option<(i32, i32)>,
        button_down: bool,
        now: Instant,
    ) -> HoverAction {
        let Some((generation, hotzone, hover_enabled, delay_ms)) = self.active else {
            self.phase = HoverPhase::Idle;
            return HoverAction::DisarmDwell;
        };
        if self.phase == HoverPhase::AwaitExit && hover_enabled {
            if cursor.is_some_and(|p| !hotzone.contains(p)) {
                self.phase = HoverPhase::Idle;
            }
            return HoverAction::DisarmDwell;
        }
        if !hover_enabled || button_down || cursor.is_none_or(|p| !hotzone.contains(p)) {
            self.phase = HoverPhase::Idle;
            return HoverAction::DisarmDwell;
        }
        match self.phase {
            HoverPhase::Dwelling { since } => {
                let elapsed = now.saturating_duration_since(since);
                let target = Duration::from_millis(u64::from(delay_ms));
                if elapsed >= target {
                    self.phase = HoverPhase::Triggered;
                    HoverAction::Reveal(generation)
                } else {
                    let rem = target.saturating_sub(elapsed).as_millis() as u32;
                    HoverAction::ArmDwell(rem.max(16))
                }
            }
            HoverPhase::Idle => self.sample(cursor, button_down, now),
            HoverPhase::Triggered | HoverPhase::AwaitExit => HoverAction::DisarmDwell,
        }
    }
}

pub struct EdgeWatcher {
    notify: Notify,
    shared: Arc<Mutex<Option<EdgeWatchConfig>>>,
    last_config: Option<EdgeWatchConfig>,
    sensor_hwnd: isize,
    worker: Option<thread::JoinHandle<()>>,
    start_failed: bool,
}

impl EdgeWatcher {
    pub fn new(notify: Notify) -> Self {
        Self {
            notify,
            shared: Arc::new(Mutex::new(None)),
            last_config: None,
            sensor_hwnd: 0,
            worker: None,
            start_failed: false,
        }
    }

    pub fn configure(&mut self, config: Option<EdgeWatchConfig>) {
        if config == self.last_config {
            return;
        }
        self.last_config = config.clone();
        *self.shared.lock().unwrap() = config.clone();

        if config.is_none() && self.worker.is_none() {
            return;
        }
        if self.worker.is_none() && !self.start_failed {
            self.start_worker();
        }
        if self.sensor_hwnd != 0 {
            unsafe {
                let hwnd = HWND(self.sensor_hwnd as _);
                let sent = SendMessageTimeoutW(
                    hwnd,
                    WM_APP_RECONFIG,
                    WPARAM(0),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG | SMTO_BLOCK,
                    50,
                    None,
                );
                if sent.0 == 0 {
                    let _ = PostMessageW(Some(hwnd), WM_APP_RECONFIG, WPARAM(0), LPARAM(0));
                }
            }
        }
    }

    fn start_worker(&mut self) {
        let notify = Arc::clone(&self.notify);
        let shared = Arc::clone(&self.shared);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<isize, String>>(1);
        match thread::Builder::new()
            .name("edge-dock-watcher".into())
            .stack_size(128 * 1024)
            .spawn(move || run_edge_watcher(notify, shared, ready_tx))
        {
            Ok(handle) => match ready_rx.recv() {
                Ok(Ok(hwnd)) => {
                    self.sensor_hwnd = hwnd;
                    self.worker = Some(handle);
                }
                _ => {
                    let _ = handle.join();
                    self.start_failed = true;
                }
            },
            Err(_) => {
                self.start_failed = true;
            }
        }
    }
}

impl Drop for EdgeWatcher {
    fn drop(&mut self) {
        if self.sensor_hwnd != 0 {
            unsafe {
                let hwnd = HWND(self.sensor_hwnd as _);
                if PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).is_err() {
                    let _ = SendNotifyMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        }
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            let _ = worker.join();
        }
    }
}

struct ClassReg {
    name: PCWSTR,
    instance: HINSTANCE,
}

impl ClassReg {
    fn register(
        name: PCWSTR,
        instance: HINSTANCE,
        wnd_proc: WNDPROC,
    ) -> windows::core::Result<Self> {
        let wc = WNDCLASSW {
            lpfnWndProc: wnd_proc,
            hInstance: instance,
            lpszClassName: name,
            ..Default::default()
        };
        if unsafe { RegisterClassW(&wc) } == 0 {
            return Err(windows::core::Error::from_thread());
        }
        Ok(Self { name, instance })
    }
}

impl Drop for ClassReg {
    fn drop(&mut self) {
        unsafe {
            let _ = UnregisterClassW(self.name, Some(self.instance));
        }
    }
}

#[derive(Clone, Copy)]
struct StripStyle {
    edge: Edge,
    dark: bool,
    os_scale_x100: u16,
}

impl Default for StripStyle {
    fn default() -> Self {
        Self {
            edge: Edge::Right,
            dark: false,
            os_scale_x100: 100,
        }
    }
}

struct WatcherState {
    notify: Notify,
    shared: Arc<Mutex<Option<EdgeWatchConfig>>>,
    strip_hwnd: HWND,
    strip_style: StripStyle,
    machine: EdgeHoverMachine,
    raw_registered: bool,
    poll_armed: bool,
    dwell_armed: bool,
    verify_armed: bool,
    trailing_armed: bool,
    last_sample: Option<Instant>,
}

impl WatcherState {
    fn apply_config(&mut self, sensor_hwnd: HWND) {
        let config = self.shared.lock().unwrap().clone();
        self.machine
            .reconfigure(config.as_ref(), monitors::try_cursor());

        // Update click-through visual indicator strip.
        match config.as_ref().and_then(|c| c.strip_rect.map(|r| (c, r))) {
            Some((cfg, r)) => {
                self.strip_style = StripStyle {
                    edge: cfg.edge,
                    dark: cfg.dark,
                    os_scale_x100: cfg.os_scale_x100.max(50),
                };
                unsafe {
                    let _ = SetWindowPos(
                        self.strip_hwnd,
                        Some(HWND_TOPMOST),
                        r.x,
                        r.y,
                        r.width.max(1),
                        r.height.max(1),
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                    let _ = InvalidateRect(Some(self.strip_hwnd), None, false);
                    let _ = UpdateWindow(self.strip_hwnd);
                }
            }
            None => unsafe {
                let _ = ShowWindow(self.strip_hwnd, SW_HIDE);
            },
        }

        // Update input sensing (`RIDEV_INPUTSINK` preferred, `SetTimer` fallback for RDP/failure).
        let want_hover = config.as_ref().is_some_and(|c| c.hover_enabled);
        if want_hover {
            let is_remote = unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 };
            if !is_remote && !self.raw_registered {
                self.raw_registered = register_raw_mouse(sensor_hwnd);
            }
            if is_remote && self.raw_registered {
                unregister_raw_mouse();
                self.raw_registered = false;
            }
            if self.raw_registered {
                self.set_poll(sensor_hwnd, false);
            } else {
                self.set_poll(sensor_hwnd, true);
            }
            self.last_sample = None;
            self.run_sample(sensor_hwnd, Instant::now());
        } else {
            self.disarm_dwell(sensor_hwnd);
            self.disarm_trailing(sensor_hwnd);
            self.set_poll(sensor_hwnd, false);
            if self.raw_registered {
                unregister_raw_mouse();
                self.raw_registered = false;
            }
        }
    }

    fn set_poll(&mut self, hwnd: HWND, active: bool) {
        if self.poll_armed == active {
            return;
        }
        self.poll_armed = active;
        unsafe {
            if active {
                let _ = SetTimer(Some(hwnd), TIMER_POLL, POLL_FALLBACK_MS, None);
            } else {
                let _ = KillTimer(Some(hwnd), TIMER_POLL);
            }
        }
    }

    fn arm_dwell(&mut self, hwnd: HWND, delay_ms: u32) {
        let elapse = delay_ms.max(16);
        self.dwell_armed = true;
        unsafe {
            let _ = SetTimer(Some(hwnd), TIMER_DWELL, elapse, None);
            if !self.verify_armed {
                self.verify_armed = true;
                let _ = SetTimer(Some(hwnd), TIMER_VERIFY, VERIFY_INTERVAL_MS, None);
            }
        }
    }

    fn disarm_dwell(&mut self, hwnd: HWND) {
        unsafe {
            if self.dwell_armed {
                self.dwell_armed = false;
                let _ = KillTimer(Some(hwnd), TIMER_DWELL);
            }
            if self.verify_armed {
                self.verify_armed = false;
                let _ = KillTimer(Some(hwnd), TIMER_VERIFY);
            }
        }
    }

    fn arm_trailing(&mut self, hwnd: HWND) {
        if self.trailing_armed {
            return;
        }
        self.trailing_armed = true;
        unsafe {
            let _ = SetTimer(Some(hwnd), TIMER_TRAILING, TRAILING_INTERVAL_MS, None);
        }
    }

    fn disarm_trailing(&mut self, hwnd: HWND) {
        if !self.trailing_armed {
            return;
        }
        self.trailing_armed = false;
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_TRAILING);
        }
    }

    fn dispatch_action(&mut self, hwnd: HWND, action: HoverAction) {
        match action {
            HoverAction::Noop => {}
            HoverAction::ArmDwell(ms) => self.arm_dwell(hwnd, ms),
            HoverAction::DisarmDwell => self.disarm_dwell(hwnd),
            HoverAction::Reveal(generation) => {
                self.disarm_dwell(hwnd);
                (self.notify)(NativeSignal::EdgeHoverReveal(generation));
            }
        }
    }

    fn run_sample(&mut self, hwnd: HWND, now: Instant) {
        let cursor = monitors::try_cursor();
        let button_down = monitors::any_mouse_button_down();
        let action = self.machine.sample(cursor, button_down, now);
        self.dispatch_action(hwnd, action);
    }

    fn run_dwell_tick(&mut self, hwnd: HWND, now: Instant) {
        let cursor = monitors::try_cursor();
        let button_down = monitors::any_mouse_button_down();
        let action = self.machine.dwell_tick(cursor, button_down, now);
        self.dispatch_action(hwnd, action);
    }
}

fn register_raw_mouse(target: HWND) -> bool {
    let device = RAWINPUTDEVICE {
        usUsagePage: HID_USAGE_PAGE_GENERIC,
        usUsage: HID_USAGE_GENERIC_MOUSE,
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: target,
    };
    unsafe {
        RegisterRawInputDevices(&[device], std::mem::size_of::<RAWINPUTDEVICE>() as u32).is_ok()
    }
}

fn unregister_raw_mouse() {
    // Win32 requires `hwndTarget == NULL` when passing `RIDEV_REMOVE`.
    let device = RAWINPUTDEVICE {
        usUsagePage: HID_USAGE_PAGE_GENERIC,
        usUsage: HID_USAGE_GENERIC_MOUSE,
        dwFlags: RIDEV_REMOVE,
        hwndTarget: HWND::default(),
    };
    unsafe {
        let _ = RegisterRawInputDevices(&[device], std::mem::size_of::<RAWINPUTDEVICE>() as u32);
    }
}

fn run_edge_watcher(
    notify: Notify,
    shared: Arc<Mutex<Option<EdgeWatchConfig>>>,
    ready: mpsc::SyncSender<Result<isize, String>>,
) {
    let init = (|| -> Result<(HINSTANCE, ClassReg, ClassReg, HWND, HWND), String> {
        let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }
            .map_err(|e| e.to_string())?
            .into();
        let sensor_class = ClassReg::register(SENSOR_CLASS, instance, Some(sensor_proc))
            .map_err(|e| e.to_string())?;
        let strip_class = ClassReg::register(STRIP_CLASS, instance, Some(strip_proc))
            .map_err(|e| e.to_string())?;

        let strip_hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_LAYERED,
                STRIP_CLASS,
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .map_err(|e| e.to_string())?;

        unsafe {
            let no_transitions = windows::core::BOOL::from(true);
            let _ = DwmSetWindowAttribute(
                strip_hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&raw const no_transitions).cast(),
                4,
            );
            let policy = DWMNCRP_DISABLED;
            let _ = DwmSetWindowAttribute(
                strip_hwnd,
                DWMWA_NCRENDERING_POLICY,
                (&raw const policy).cast(),
                4,
            );
            let corner = DWMWCP_DONOTROUND;
            let _ = DwmSetWindowAttribute(
                strip_hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corner).cast(),
                4,
            );
            let _ = SetLayeredWindowAttributes(strip_hwnd, COLORREF(0), 235, LWA_ALPHA);
        }

        let sensor_hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                SENSOR_CLASS,
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .map_err(|e| {
            unsafe {
                let _ = DestroyWindow(strip_hwnd);
            }
            e.to_string()
        })?;

        Ok((instance, sensor_class, strip_class, sensor_hwnd, strip_hwnd))
    })();

    let (_instance, _sensor_class, _strip_class, sensor_hwnd, strip_hwnd) = match init {
        Ok(tuple) => tuple,
        Err(err) => {
            let _ = ready.send(Err(err));
            return;
        }
    };

    let mut state = Box::new(WatcherState {
        notify,
        shared,
        strip_hwnd,
        strip_style: StripStyle::default(),
        machine: EdgeHoverMachine::default(),
        raw_registered: false,
        poll_armed: false,
        dwell_armed: false,
        verify_armed: false,
        trailing_armed: false,
        last_sample: None,
    });
    let state_ptr: *mut WatcherState = &mut *state;
    unsafe {
        SetWindowLongPtrW(sensor_hwnd, GWLP_USERDATA, state_ptr as isize);
        SetWindowLongPtrW(strip_hwnd, GWLP_USERDATA, state_ptr as isize);
    }

    let mut msg = MSG::default();
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }
    state.apply_config(sensor_hwnd);
    let _ = ready.send(Ok(sensor_hwnd.0 as isize));

    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    state.disarm_dwell(sensor_hwnd);
    state.disarm_trailing(sensor_hwnd);
    state.set_poll(sensor_hwnd, false);
    if state.raw_registered {
        unregister_raw_mouse();
        state.raw_registered = false;
    }
    unsafe {
        SetWindowLongPtrW(sensor_hwnd, GWLP_USERDATA, 0);
        SetWindowLongPtrW(strip_hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(strip_hwnd);
        if IsWindow(Some(sensor_hwnd)).as_bool() {
            let _ = DestroyWindow(sensor_hwnd);
        }
    }
}

unsafe extern "system" fn sensor_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WatcherState;
        match message {
            WM_APP_RECONFIG if !state.is_null() => {
                (*state).apply_config(hwnd);
                LRESULT(0)
            }
            WM_INPUT => {
                if !state.is_null() {
                    let now = Instant::now();
                    let due = (*state)
                        .last_sample
                        .is_none_or(|prev| now.saturating_duration_since(prev) >= INPUT_THROTTLE);
                    if due {
                        (*state).disarm_trailing(hwnd);
                        (*state).last_sample = Some(now);
                        (*state).run_sample(hwnd, now);
                    } else {
                        (*state).arm_trailing(hwnd);
                    }
                }
                // Always forward WM_INPUT to DefWindowProcW so the OS frees the input buffer.
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
            WM_TIMER if !state.is_null() => {
                let now = Instant::now();
                match wparam.0 {
                    TIMER_DWELL => {
                        (*state).dwell_armed = false;
                        let _ = KillTimer(Some(hwnd), TIMER_DWELL);
                        (*state).run_dwell_tick(hwnd, now);
                    }
                    TIMER_TRAILING => {
                        (*state).trailing_armed = false;
                        let _ = KillTimer(Some(hwnd), TIMER_TRAILING);
                        (*state).last_sample = Some(now);
                        (*state).run_sample(hwnd, now);
                    }
                    TIMER_VERIFY => {
                        (*state).run_sample(hwnd, now);
                    }
                    TIMER_POLL => {
                        (*state).run_sample(hwnd, now);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16))
}

unsafe extern "system" fn strip_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WatcherState;
                let style = if state.is_null() {
                    StripStyle::default()
                } else {
                    (*state).strip_style
                };
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut cr = RECT::default();
                if GetClientRect(hwnd, &mut cr).is_ok() {
                    let w = (cr.right - cr.left).max(1);
                    let h = (cr.bottom - cr.top).max(1);
                    if style.edge.is_corner() {
                        let accent = if style.dark {
                            rgb(96, 205, 255)
                        } else {
                            rgb(0, 103, 192)
                        };
                        let brush = CreateSolidBrush(accent);
                        let _ = FillRect(hdc, &cr, brush);
                        let _ = DeleteObject(brush.into());
                    } else {
                        let (fill, stroke, pill) = if style.dark {
                            (rgb(39, 46, 54), rgb(69, 107, 133), rgb(132, 168, 192))
                        } else {
                            (rgb(234, 239, 245), rgb(139, 175, 208), rgb(108, 128, 148))
                        };
                        let bg_brush = CreateSolidBrush(fill);
                        let _ = FillRect(hdc, &cr, bg_brush);
                        let _ = DeleteObject(bg_brush.into());

                        // 1 physical px stroke along the inner edge keeps even 1 px strips crisp.
                        let border_rect = match style.edge {
                            Edge::Left => RECT {
                                left: (cr.right - 1).max(cr.left),
                                ..cr
                            },
                            Edge::Right => RECT {
                                right: (cr.left + 1).min(cr.right),
                                ..cr
                            },
                            Edge::Top => RECT {
                                top: (cr.bottom - 1).max(cr.top),
                                ..cr
                            },
                            _ => cr,
                        };
                        let stroke_brush = CreateSolidBrush(stroke);
                        let _ = FillRect(hdc, &border_rect, stroke_brush);
                        let _ = DeleteObject(stroke_brush.into());

                        let thickness = match style.edge {
                            Edge::Top => h,
                            _ => w,
                        };
                        if thickness >= 3 {
                            let scale = f32::from(style.os_scale_x100.max(50)) / 100.0;
                            let pill_t =
                                (thickness - 2).clamp(1, (2.5 * scale).round().max(1.0) as i32);
                            let (pl, pt, pr, pb) = match style.edge {
                                Edge::Top => {
                                    let len =
                                        ((w as f32 * 0.24).round() as i32).clamp(24, 56).min(w);
                                    let x = (w - len) / 2;
                                    let y = (h - pill_t) / 2;
                                    (x, y, x + len, y + pill_t)
                                }
                                _ => {
                                    let len =
                                        ((h as f32 * 0.24).round() as i32).clamp(24, 56).min(h);
                                    let x = (w - pill_t) / 2;
                                    let y = (h - len) / 2;
                                    (x, y, x + pill_t, y + len)
                                }
                            };
                            let pill_brush = CreateSolidBrush(pill);
                            let old_brush = SelectObject(hdc, pill_brush.into());
                            let old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
                            let _ = RoundRect(hdc, pl, pt, pr, pb, pill_t, pill_t);
                            SelectObject(hdc, old_pen);
                            SelectObject(hdc, old_brush);
                            let _ = DeleteObject(pill_brush.into());
                        }
                    }
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(generation: u64, hover_enabled: bool, delay_ms: u32) -> EdgeWatchConfig {
        EdgeWatchConfig {
            generation,
            hotzone: docking::RevealHotzone::single(Rect {
                x: 1914,
                y: 200,
                width: 6,
                height: 500,
            }),
            hover_enabled,
            reveal_delay_ms: delay_ms,
            strip_rect: None,
            edge: Edge::Right,
            dark: false,
            os_scale_x100: 100,
        }
    }

    #[test]
    fn hover_machine_handles_dwell_cancel_button_guard_and_rearm() {
        let mut m = EdgeHoverMachine::default();
        let t0 = Instant::now();
        let inside = Some((1919, 300));
        let outside = Some((1800, 300));

        m.reconfigure(Some(&cfg(1, true, 120)), outside);
        assert_eq!(m.sample(outside, false, t0), HoverAction::Noop);

        // Entering hotzone arms dwell.
        assert_eq!(m.sample(inside, false, t0), HoverAction::ArmDwell(120));
        // Leaving before delay disarms dwell cleanly.
        assert_eq!(
            m.sample(outside, false, t0 + Duration::from_millis(60)),
            HoverAction::DisarmDwell
        );

        // Inaccessible input desktop (None) blocks and disarms dwell.
        assert_eq!(
            m.sample(inside, false, t0 + Duration::from_millis(70)),
            HoverAction::ArmDwell(120)
        );
        assert_eq!(
            m.sample(None, false, t0 + Duration::from_millis(80)),
            HoverAction::DisarmDwell
        );
        assert_eq!(
            m.sample(None, false, t0 + Duration::from_millis(90)),
            HoverAction::Noop
        );

        // Re-entering and dwelling full duration fires Reveal(gen) once.
        assert_eq!(
            m.sample(inside, false, t0 + Duration::from_millis(100)),
            HoverAction::ArmDwell(120)
        );
        assert_eq!(
            m.dwell_tick(inside, false, t0 + Duration::from_millis(150)),
            HoverAction::ArmDwell(70)
        );
        assert_eq!(
            m.dwell_tick(inside, false, t0 + Duration::from_millis(220)),
            HoverAction::Reveal(1)
        );
        // Staying in hotzone does not spam duplicate reveals.
        assert_eq!(
            m.sample(inside, false, t0 + Duration::from_millis(300)),
            HoverAction::Noop
        );

        // Leaving and re-entering re-arms cleanly.
        assert_eq!(
            m.sample(outside, false, t0 + Duration::from_millis(350)),
            HoverAction::Noop
        );
        // Held mouse button blocks dwell.
        assert_eq!(
            m.sample(inside, true, t0 + Duration::from_millis(400)),
            HoverAction::Noop
        );
        // Zero delay triggers immediately when armed from outside hotzone.
        m.reconfigure(Some(&cfg(2, true, 0)), outside);
        assert_eq!(
            m.sample(inside, false, t0 + Duration::from_millis(450)),
            HoverAction::Reveal(2)
        );
        // Disabling hover suppresses reveals completely.
        m.reconfigure(Some(&cfg(3, false, 0)), outside);
        assert_eq!(
            m.sample(inside, false, t0 + Duration::from_millis(500)),
            HoverAction::Noop
        );
        // Arming a new generation while cursor is already inside hotzone suppresses bounce-back
        // until the cursor leaves and re-enters.
        m.reconfigure(Some(&cfg(4, true, 0)), inside);
        assert_eq!(
            m.sample(inside, false, t0 + Duration::from_millis(550)),
            HoverAction::Noop
        );
        assert_eq!(
            m.sample(outside, false, t0 + Duration::from_millis(600)),
            HoverAction::Noop
        );
        assert_eq!(
            m.sample(inside, false, t0 + Duration::from_millis(650)),
            HoverAction::Reveal(4)
        );
    }

    #[test]
    fn newly_armed_hotzone_requires_actual_exit_even_if_button_released() {
        for corner_only in [false, true] {
            let work = Rect {
                x: -1920,
                y: 40,
                width: 1920,
                height: 1040,
            };
            let anchor = docking::DockAnchor::new(
                Edge::TopRight,
                Rect {
                    width: 396,
                    height: 540,
                    ..work
                },
                work,
                1.5,
                "Test".into(),
            );
            let hotzone = anchor.reveal_hotzone_for_scope(1, corner_only);
            let inside = Some((hotzone.primary.x, hotzone.primary.y));
            let outside = Some((work.x + 20, work.y + 40));
            let config = EdgeWatchConfig {
                hotzone,
                edge: Edge::TopRight,
                ..cfg(1, true, 0)
            };
            let t0 = Instant::now();
            let mut m = EdgeHoverMachine::default();
            m.reconfigure(Some(&config), inside);
            assert_eq!(m.sample(inside, true, t0), HoverAction::Noop);
            assert_eq!(m.sample(inside, false, t0), HoverAction::Noop);
            assert_eq!(m.sample(None, false, t0), HoverAction::Noop);
            assert_eq!(m.dwell_tick(inside, false, t0), HoverAction::DisarmDwell);
            assert_eq!(m.sample(inside, false, t0), HoverAction::Noop);
            assert_eq!(m.sample(outside, false, t0), HoverAction::Noop);
            assert_eq!(m.sample(inside, false, t0), HoverAction::Reveal(1));
        }
    }

    #[test]
    fn bottom_left_corner_hotzone_triggers_tip_and_side_strip_but_ignores_taskbar() {
        let bounds = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let visible = Rect {
            x: 0,
            y: 500,
            width: 400,
            height: 540,
        };
        let config = EdgeWatchConfig {
            generation: 1,
            hotzone: docking::reveal_hotzone_region(
                Edge::BottomLeft,
                visible,
                work,
                bounds,
                1,
                1.0,
            ),
            hover_enabled: true,
            reveal_delay_ms: 0,
            strip_rect: None,
            edge: Edge::BottomLeft,
            dark: false,
            os_scale_x100: 100,
        };
        let mut m = EdgeHoverMachine::default();
        let t0 = Instant::now();
        let outside = Some((500, 700));

        // Taskbar Start-button area must never trigger reveal.
        m.reconfigure(Some(&config), outside);
        assert_eq!(m.sample(Some((40, 1060)), false, t0), HoverAction::Noop);
        assert_eq!(m.sample(Some((120, 1060)), false, t0), HoverAction::Noop);

        // Corner tip behind the taskbar triggers reveal.
        assert_eq!(m.sample(Some((0, 1079)), false, t0), HoverAction::Reveal(1));

        // Mid-left vertical side strip also triggers reveal after re-arming.
        m.reconfigure(
            Some(&EdgeWatchConfig {
                generation: 2,
                ..config
            }),
            outside,
        );
        assert_eq!(m.sample(Some((0, 750)), false, t0), HoverAction::Reveal(2));
    }

    #[test]
    fn edge_watcher_stays_lazy_until_configured() {
        let notify: Notify = Arc::new(|_| {});
        let mut watcher = EdgeWatcher::new(notify);
        watcher.configure(None);
        assert!(watcher.worker.is_none());
        assert_eq!(watcher.sensor_hwnd, 0);
    }
}
