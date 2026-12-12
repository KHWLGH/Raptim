//! Dedicated low-level mouse hook thread for middle-click summon detection.
use super::*;
use std::sync::OnceLock;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};

const MOUSE_HOOK_CONTROL: u32 = WM_APP + 12;
const MOUSE_HOOK_TRIGGER: u32 = WM_APP + 13;
const MOUSE_HOOK_ARM_TIMER: u32 = WM_APP + 14;
const MOUSE_HOOK_REPLAY_CLICK: u32 = WM_APP + 16;
const MOUSE_HOOK_REPLAY_DOWN: u32 = WM_APP + 17;
const MOUSE_HOOK_ARM_CORNER_TIMER: u32 = WM_APP + 18;
const MOUSE_HOOK_CANCEL_CORNER_TIMER: u32 = WM_APP + 19;
const MOUSE_HOOK_TRIGGER_CORNER: u32 = WM_APP + 20;
const MOUSE_HOOK_REFRESH_MONITORS: u32 = WM_APP + 21;

/// Tagged onto synthesized replay `MOUSEINPUT.dwExtraInfo` so our own hook passes
/// replayed clicks straight through without re-entering gesture recognition.
const RAPTIM_REPLAY_MAGIC: usize = 0x5250_4D43;

pub const MAX_DRAG_PX: i32 = 6;
pub const SHORT_CLICK_MAX_MS: u32 = 600;
pub const LONG_PRESS_THRESHOLD_MS: u32 = 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    OwnWindow,
    DesktopOrTaskbar,
    OtherApp,
    ElevatedApp,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HookConfig {
    pub enabled: bool,
    pub long_press: bool,
    pub desktop_taskbar_only: bool,
    pub hot_corner_enabled: bool,
    pub hot_corners: u8,
    pub hot_corner_delay_ms: u32,
}

impl HookConfig {
    pub const fn needs_hook(self) -> bool {
        self.enabled
            || (self.hot_corner_enabled && (self.hot_corners & crate::docking::HOT_CORNER_ALL) != 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotCornerEffect {
    None,
    ArmTimer { epoch: u64, delay_ms: u32 },
    CancelTimer,
    Trigger(crate::docking::Corner, (i32, i32)),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum HotCornerState {
    #[default]
    Idle,
    Dwelling {
        corner: crate::docking::Corner,
        monitor: crate::windowing::Rect,
        scale: f32,
        point: (i32, i32),
        epoch: u64,
    },
    Latched {
        corner: crate::docking::Corner,
        monitor: crate::windowing::Rect,
        scale: f32,
    },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HotCornerMachine {
    state: HotCornerState,
    next_gen: u64,
}

impl HotCornerMachine {
    pub const fn new() -> Self {
        Self {
            state: HotCornerState::Idle,
            next_gen: 0,
        }
    }

    pub fn reset(&mut self) {
        self.state = HotCornerState::Idle;
    }

    pub fn active_timer_gen(&self) -> Option<u64> {
        match self.state {
            HotCornerState::Dwelling { epoch, .. } => Some(epoch),
            _ => None,
        }
    }

    pub fn on_button_down(&mut self) -> HotCornerEffect {
        if matches!(self.state, HotCornerState::Dwelling { .. }) {
            self.state = HotCornerState::Idle;
            HotCornerEffect::CancelTimer
        } else {
            HotCornerEffect::None
        }
    }

    pub fn on_move(
        &mut self,
        point: (i32, i32),
        monitors: &[(crate::windowing::Rect, f32)],
        config: HookConfig,
        button_down: bool,
        modifiers_down: bool,
    ) -> HotCornerEffect {
        if !config.hot_corner_enabled || (config.hot_corners & crate::docking::HOT_CORNER_ALL) == 0
        {
            let cancel = matches!(self.state, HotCornerState::Dwelling { .. });
            self.state = HotCornerState::Idle;
            return if cancel {
                HotCornerEffect::CancelTimer
            } else {
                HotCornerEffect::None
            };
        }

        if let HotCornerState::Latched {
            corner,
            monitor,
            scale,
        } = self.state
        {
            if crate::docking::in_hot_corner_release_zone(corner, monitor, scale, point) {
                return HotCornerEffect::None;
            }
            self.state = HotCornerState::Idle;
        }

        let hit = if button_down || modifiers_down {
            None
        } else {
            crate::docking::hit_hot_corner(monitors, point, config.hot_corners)
        };

        match (self.state, hit) {
            (
                HotCornerState::Dwelling {
                    corner: cur_c,
                    monitor: cur_m,
                    scale: cur_s,
                    epoch,
                    ..
                },
                Some((c, m, s)),
            ) if cur_c == c && cur_m == m => {
                self.state = HotCornerState::Dwelling {
                    corner: cur_c,
                    monitor: cur_m,
                    scale: cur_s.max(s),
                    point,
                    epoch,
                };
                HotCornerEffect::None
            }
            (HotCornerState::Dwelling { .. }, None) => {
                self.state = HotCornerState::Idle;
                HotCornerEffect::CancelTimer
            }
            (_, Some((corner, monitor, scale))) => {
                if config.hot_corner_delay_ms == 0 {
                    self.state = HotCornerState::Latched {
                        corner,
                        monitor,
                        scale,
                    };
                    HotCornerEffect::Trigger(corner, crate::docking::corner_anchor(corner, monitor))
                } else {
                    self.next_gen = self.next_gen.wrapping_add(1).max(1);
                    let epoch = self.next_gen;
                    self.state = HotCornerState::Dwelling {
                        corner,
                        monitor,
                        scale,
                        point,
                        epoch,
                    };
                    HotCornerEffect::ArmTimer {
                        epoch,
                        delay_ms: config.hot_corner_delay_ms,
                    }
                }
            }
            _ => HotCornerEffect::None,
        }
    }

    pub fn on_timer(
        &mut self,
        timer_gen: u64,
        point: (i32, i32),
        monitors: &[(crate::windowing::Rect, f32)],
        config: HookConfig,
        button_down: bool,
        modifiers_down: bool,
    ) -> Option<(crate::docking::Corner, (i32, i32))> {
        let HotCornerState::Dwelling {
            corner,
            monitor,
            scale,
            epoch,
            ..
        } = self.state
        else {
            return None;
        };
        if epoch != timer_gen {
            return None;
        }
        if !config.hot_corner_enabled || button_down || modifiers_down {
            self.state = HotCornerState::Idle;
            return None;
        }
        let still_in = crate::docking::hit_hot_corner(monitors, point, config.hot_corners)
            .is_some_and(|(c, m, _)| c == corner && m == monitor);
        if still_in {
            self.state = HotCornerState::Latched {
                corner,
                monitor,
                scale,
            };
            Some((corner, crate::docking::corner_anchor(corner, monitor)))
        } else {
            self.state = HotCornerState::Idle;
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideEffect {
    None,
    ArmTimer(u64),
    TriggerSummon,
    ReplayClick,
    ReplayDownOnly(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HookDecision {
    pub swallow: bool,
    pub effect: SideEffect,
}

impl HookDecision {
    const fn pass() -> Self {
        Self {
            swallow: false,
            effect: SideEffect::None,
        }
    }

    const fn swallow(effect: SideEffect) -> Self {
        Self {
            swallow: true,
            effect,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum GestureState {
    #[default]
    Idle,
    PendingIntercept {
        x: i32,
        y: i32,
        epoch: u64,
    },
    ConsumedHold,
    ReplayQueued(u64),
    ReplayedDown,
    ClickTracking {
        x: i32,
        y: i32,
        down_time: u32,
        swallow_pair: bool,
        cancelled: bool,
    },
}

/// Pure state machine governing passive click tracking, intercepting long-press
/// timer transitions, and short-click/drag replay decisions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MiddleClickMachine {
    state: GestureState,
    next_gen: u64,
}

impl MiddleClickMachine {
    pub const fn new() -> Self {
        Self {
            state: GestureState::Idle,
            next_gen: 0,
        }
    }

    pub fn reset(&mut self) {
        self.state = GestureState::Idle;
    }

    pub fn is_tracking_move(&self) -> bool {
        matches!(
            self.state,
            GestureState::PendingIntercept { .. }
                | GestureState::ClickTracking {
                    cancelled: false,
                    ..
                }
        )
    }

    pub fn active_timer_gen(&self) -> Option<u64> {
        match self.state {
            GestureState::PendingIntercept { epoch, .. } => Some(epoch),
            _ => None,
        }
    }

    pub fn on_down(
        &mut self,
        x: i32,
        y: i32,
        time_ms: u32,
        config: HookConfig,
        target: TargetKind,
        modifiers_down: bool,
    ) -> HookDecision {
        if !config.enabled || modifiers_down {
            self.state = GestureState::Idle;
            return HookDecision::pass();
        }
        if config.desktop_taskbar_only
            && !matches!(target, TargetKind::OwnWindow | TargetKind::DesktopOrTaskbar)
        {
            self.state = GestureState::Idle;
            return HookDecision::pass();
        }
        if config.long_press {
            if target == TargetKind::ElevatedApp {
                self.state = GestureState::Idle;
                return HookDecision::pass();
            }
            self.next_gen = self.next_gen.wrapping_add(1).max(1);
            let epoch = self.next_gen;
            self.state = GestureState::PendingIntercept { x, y, epoch };
            return HookDecision::swallow(SideEffect::ArmTimer(epoch));
        }

        let swallow_pair = matches!(target, TargetKind::OwnWindow | TargetKind::DesktopOrTaskbar);
        self.state = GestureState::ClickTracking {
            x,
            y,
            down_time: time_ms,
            swallow_pair,
            cancelled: false,
        };
        HookDecision {
            swallow: swallow_pair,
            effect: SideEffect::None,
        }
    }

    pub fn on_move(&mut self, x: i32, y: i32) -> HookDecision {
        match &mut self.state {
            GestureState::PendingIntercept { x: dx, y: dy, .. } => {
                if x.abs_diff(*dx) > MAX_DRAG_PX as u32 || y.abs_diff(*dy) > MAX_DRAG_PX as u32 {
                    self.state = GestureState::ReplayQueued(self.next_gen);
                    HookDecision {
                        swallow: false,
                        effect: SideEffect::ReplayDownOnly(self.next_gen),
                    }
                } else {
                    HookDecision::pass()
                }
            }
            GestureState::ClickTracking {
                x: dx,
                y: dy,
                cancelled,
                ..
            } => {
                if x.abs_diff(*dx) > MAX_DRAG_PX as u32 || y.abs_diff(*dy) > MAX_DRAG_PX as u32 {
                    *cancelled = true;
                }
                HookDecision::pass()
            }
            _ => HookDecision::pass(),
        }
    }

    pub fn on_cancel(&mut self) -> HookDecision {
        match &mut self.state {
            GestureState::PendingIntercept { .. } => {
                self.state = GestureState::ReplayQueued(self.next_gen);
                HookDecision {
                    swallow: false,
                    effect: SideEffect::ReplayDownOnly(self.next_gen),
                }
            }
            GestureState::ClickTracking { cancelled, .. } => {
                *cancelled = true;
                HookDecision::pass()
            }
            _ => HookDecision::pass(),
        }
    }

    fn begin_replay(&mut self, epoch: u64) -> bool {
        if self.state != GestureState::ReplayQueued(epoch) {
            return false;
        }
        self.state = GestureState::ReplayedDown;
        true
    }

    pub fn on_timer(&mut self, timer_gen: u64, modifiers_down: bool) -> HookDecision {
        let GestureState::PendingIntercept { epoch, .. } = self.state else {
            return HookDecision::pass();
        };
        if epoch != timer_gen {
            return HookDecision::pass();
        }
        if modifiers_down {
            self.state = GestureState::ReplayQueued(self.next_gen);
            HookDecision {
                swallow: false,
                effect: SideEffect::ReplayDownOnly(self.next_gen),
            }
        } else {
            self.state = GestureState::ConsumedHold;
            HookDecision {
                swallow: false,
                effect: SideEffect::TriggerSummon,
            }
        }
    }

    pub fn on_up(&mut self, x: i32, y: i32, time_ms: u32, modifiers_down: bool) -> HookDecision {
        match std::mem::replace(&mut self.state, GestureState::Idle) {
            GestureState::PendingIntercept { .. } | GestureState::ReplayQueued(_) => {
                HookDecision::swallow(SideEffect::ReplayClick)
            }
            GestureState::ConsumedHold => HookDecision::swallow(SideEffect::None),
            GestureState::ReplayedDown | GestureState::Idle => HookDecision::pass(),
            GestureState::ClickTracking {
                x: dx,
                y: dy,
                down_time,
                swallow_pair,
                cancelled,
            } => {
                let clean = !cancelled
                    && !modifiers_down
                    && x.abs_diff(dx) <= MAX_DRAG_PX as u32
                    && y.abs_diff(dy) <= MAX_DRAG_PX as u32
                    && time_ms.wrapping_sub(down_time) <= SHORT_CLICK_MAX_MS;
                HookDecision {
                    swallow: swallow_pair,
                    effect: if clean {
                        SideEffect::TriggerSummon
                    } else {
                        SideEffect::None
                    },
                }
            }
        }
    }
}

struct HookThreadState {
    machine: MiddleClickMachine,
    hot_corner: HotCornerMachine,
    monitors: Vec<(crate::windowing::Rect, f32)>,
    pending_corner: Option<(crate::docking::Corner, (i32, i32))>,
    config: HookConfig,
    thread_id: u32,
}

thread_local! {
    static HOOK_STATE: RefCell<HookThreadState> = const {
        RefCell::new(HookThreadState {
            machine: MiddleClickMachine::new(),
            hot_corner: HotCornerMachine::new(),
            monitors: Vec::new(),
            pending_corner: None,
            config: HookConfig {
                enabled: false,
                long_press: true,
                desktop_taskbar_only: false,
                hot_corner_enabled: false,
                hot_corners: 0,
                hot_corner_delay_ms: 160,
            },
            thread_id: 0,
        })
    };
}

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn self_elevated() -> bool {
    static ELEVATED: OnceLock<bool> = OnceLock::new();
    *ELEVATED.get_or_init(|| unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let _token = HandleGuard(token);
        let mut elevation = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok()
            && elevation.TokenIsElevated != 0
    })
}

pub(super) fn is_target_elevated_for_uipi(pid: u32) -> bool {
    if self_elevated() {
        return false;
    }
    unsafe {
        let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return true;
        };
        let _proc = HandleGuard(proc_handle);
        let mut token = HANDLE::default();
        if OpenProcessToken(proc_handle, TOKEN_QUERY, &mut token).is_err() {
            return true;
        }
        let _token = HandleGuard(token);
        let mut elevation = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        if GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_err()
        {
            return true;
        }
        elevation.TokenIsElevated != 0
    }
}

fn is_desktop_or_taskbar_class(
    hwnd_class: &str,
    root_class: &str,
    root_has_shelldll: bool,
) -> bool {
    matches!(
        root_class,
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Progman"
    ) || (root_class == "WorkerW"
        && (root_has_shelldll
            || matches!(hwnd_class, "SysListView32" | "SHELLDLL_DefView" | "WorkerW")))
}

unsafe fn window_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf).max(0) as usize };
    String::from_utf16_lossy(&buf[..len])
}

unsafe fn classify_target_at(pt: POINT) -> TargetKind {
    let hwnd = unsafe { WindowFromPoint(pt) };
    if hwnd.0.is_null() {
        return TargetKind::OtherApp;
    }
    let ancestor = unsafe { GetAncestor(hwnd, GA_ROOT) };
    let root = if ancestor.0.is_null() { hwnd } else { ancestor };
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(root, Some(&mut pid));
    }
    if pid == 0 {
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
    }
    if pid != 0 && pid == unsafe { GetCurrentProcessId() } {
        return TargetKind::OwnWindow;
    }

    let root_class = unsafe { window_class_name(root) };
    let hwnd_class = if hwnd == root {
        root_class.clone()
    } else {
        unsafe { window_class_name(hwnd) }
    };
    let root_has_shelldll = root_class == "WorkerW"
        && unsafe { FindWindowExW(Some(root), None, w!("SHELLDLL_DefView"), None) }
            .is_ok_and(|h| !h.0.is_null());
    if is_desktop_or_taskbar_class(&hwnd_class, &root_class, root_has_shelldll) {
        return TargetKind::DesktopOrTaskbar;
    }

    if pid != 0 && is_target_elevated_for_uipi(pid) {
        TargetKind::ElevatedApp
    } else {
        TargetKind::OtherApp
    }
}

unsafe fn any_modifier_down() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .into_iter()
        .any(|vk| unsafe { (GetAsyncKeyState(i32::from(vk.0)) as u16 & 0x8000) != 0 })
}

fn replay_down(epoch: u64) -> bool {
    let pending = HOOK_STATE.with(|cell| cell.borrow_mut().machine.begin_replay(epoch));
    if pending {
        send_middle_button(true, false);
    }
    pending
}

fn send_middle_button(down: bool, up: bool) {
    let mut inputs = [INPUT::default(); 2];
    let mut count = 0usize;
    if down {
        inputs[count] = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MIDDLEDOWN,
                    time: 0,
                    dwExtraInfo: RAPTIM_REPLAY_MAGIC,
                },
            },
        };
        count += 1;
    }
    if up {
        inputs[count] = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MIDDLEUP,
                    time: 0,
                    dwExtraInfo: RAPTIM_REPLAY_MAGIC,
                },
            },
        };
        count += 1;
    }
    if count > 0 {
        unsafe {
            let _ = SendInput(&inputs[..count], std::mem::size_of::<INPUT>() as i32);
        }
    }
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lparam.0 != 0 {
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if info.dwExtraInfo == RAPTIM_REPLAY_MAGIC {
            return unsafe { CallNextHookEx(None, code, wparam, lparam) };
        }
        let injected = (info.flags & LLMHF_INJECTED) != 0;
        let msg = wparam.0 as u32;
        if injected {
            return unsafe { CallNextHookEx(None, code, wparam, lparam) };
        }

        let target = if msg == WM_MBUTTONDOWN {
            Some(unsafe { classify_target_at(info.pt) })
        } else {
            None
        };

        let (decision, corner_effect, tid) = HOOK_STATE.with(|cell| {
            let mut state = cell.borrow_mut();
            let tid = state.thread_id;
            let config = state.config;
            let corner_effect = match msg {
                WM_MOUSEMOVE if config.hot_corner_enabled => {
                    let button_down = any_mouse_button_down();
                    let modifiers = unsafe { any_modifier_down() };
                    let pt = (info.pt.x, info.pt.y);
                    let HookThreadState {
                        hot_corner,
                        monitors,
                        pending_corner,
                        ..
                    } = &mut *state;
                    let effect = hot_corner.on_move(pt, monitors, config, button_down, modifiers);
                    if let HotCornerEffect::Trigger(c, p) = effect {
                        *pending_corner = Some((c, p));
                    }
                    effect
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN if config.hot_corner_enabled => {
                    state.hot_corner.on_button_down()
                }
                _ => HotCornerEffect::None,
            };
            let decision = match msg {
                WM_MBUTTONDOWN => {
                    let modifiers = unsafe { any_modifier_down() };
                    let target = target.unwrap_or(TargetKind::OtherApp);
                    state
                        .machine
                        .on_down(info.pt.x, info.pt.y, info.time, config, target, modifiers)
                }
                WM_MOUSEMOVE => {
                    if state.machine.is_tracking_move() {
                        state.machine.on_move(info.pt.x, info.pt.y)
                    } else {
                        HookDecision::pass()
                    }
                }
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                    state.machine.on_cancel()
                }
                WM_MBUTTONUP => {
                    let modifiers = unsafe { any_modifier_down() };
                    state
                        .machine
                        .on_up(info.pt.x, info.pt.y, info.time, modifiers)
                }
                _ => HookDecision::pass(),
            };
            (decision, corner_effect, tid)
        });

        if tid != 0 {
            unsafe {
                match corner_effect {
                    HotCornerEffect::None => {}
                    HotCornerEffect::ArmTimer { epoch, delay_ms } => {
                        let _ = PostThreadMessageW(
                            tid,
                            MOUSE_HOOK_ARM_CORNER_TIMER,
                            WPARAM(epoch as usize),
                            LPARAM(delay_ms as isize),
                        );
                    }
                    HotCornerEffect::CancelTimer => {
                        let _ = PostThreadMessageW(
                            tid,
                            MOUSE_HOOK_CANCEL_CORNER_TIMER,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                    HotCornerEffect::Trigger(_, _) => {
                        let _ = PostThreadMessageW(
                            tid,
                            MOUSE_HOOK_TRIGGER_CORNER,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
                match decision.effect {
                    SideEffect::None => {}
                    SideEffect::ArmTimer(epoch) => {
                        let _ = PostThreadMessageW(
                            tid,
                            MOUSE_HOOK_ARM_TIMER,
                            WPARAM(epoch as usize),
                            LPARAM(0),
                        );
                    }
                    SideEffect::TriggerSummon => {
                        let _ = PostThreadMessageW(tid, MOUSE_HOOK_TRIGGER, WPARAM(0), LPARAM(0));
                    }
                    SideEffect::ReplayClick => {
                        let _ =
                            PostThreadMessageW(tid, MOUSE_HOOK_REPLAY_CLICK, WPARAM(0), LPARAM(0));
                    }
                    SideEffect::ReplayDownOnly(epoch) => {
                        let _ = PostThreadMessageW(
                            tid,
                            MOUSE_HOOK_REPLAY_DOWN,
                            WPARAM(epoch as usize),
                            LPARAM(0),
                        );
                    }
                }
            }
        }

        if decision.swallow {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe fn kill_active_timer(active: &mut Option<(usize, u64)>) {
    if let Some((timer_id, _)) = active.take() {
        unsafe {
            let _ = KillTimer(None, timer_id);
        }
    }
}

struct MouseHookWorker {
    thread_id: u32,
    join: Option<thread::JoinHandle<()>>,
    sender: mpsc::Sender<HookConfig>,
}

/// Manages a lazily-created `WH_MOUSE_LL` worker thread for middle-click summoning.
pub struct MouseHook {
    notify: Notify,
    worker: Option<MouseHookWorker>,
    requested: HookConfig,
}

impl MouseHook {
    pub fn new(notify: Notify) -> Self {
        Self {
            notify,
            worker: None,
            requested: HookConfig {
                enabled: false,
                long_press: true,
                desktop_taskbar_only: false,
                hot_corner_enabled: false,
                hot_corners: 0,
                hot_corner_delay_ms: 160,
            },
        }
    }

    fn spawn_worker(&mut self) -> bool {
        let (tx, rx) = mpsc::sync_channel(1);
        let (sender, receiver) = mpsc::channel::<HookConfig>();
        let worker_notify = Arc::clone(&self.notify);
        let Ok(join) = thread::Builder::new()
            .name("edge-mouse-hook".into())
            .stack_size(128 * 1024)
            .spawn(move || unsafe {
                let mut message = MSG::default();
                let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                let tid = GetCurrentThreadId();
                HOOK_STATE.with(|cell| {
                    cell.borrow_mut().thread_id = tid;
                });
                let _ = tx.send(tid);
                let mut hook: Option<HHOOK> = None;
                let mut active_timer: Option<(usize, u64)> = None;
                let mut corner_timer: Option<(usize, u64)> = None;
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    match message.message {
                        MOUSE_HOOK_CONTROL => {
                            while let Ok(config) = receiver.try_recv() {
                                kill_active_timer(&mut active_timer);
                                kill_active_timer(&mut corner_timer);
                                let monitors = if config.hot_corner_enabled {
                                    monitors_with_scale()
                                } else {
                                    Vec::new()
                                };
                                HOOK_STATE.with(|cell| {
                                    let mut state = cell.borrow_mut();
                                    state.config = config;
                                    state.monitors = monitors;
                                    state.pending_corner = None;
                                    state.machine.reset();
                                    state.hot_corner.reset();
                                });
                                if config.needs_hook() {
                                    if hook.is_none() {
                                        match SetWindowsHookExW(
                                            WH_MOUSE_LL,
                                            Some(mouse_hook_proc),
                                            None,
                                            0,
                                        ) {
                                            Ok(installed) => hook = Some(installed),
                                            Err(error) => {
                                                worker_notify(NativeSignal::StatusMessage(format!(
                                                    "{}: {error}",
                                                    crate::i18n::t(
                                                        "无法启用鼠标呼出",
                                                        "Could not enable mouse summon"
                                                    )
                                                )))
                                            }
                                        }
                                    }
                                } else if let Some(installed) = hook.take() {
                                    let _ = UnhookWindowsHookEx(installed);
                                }
                            }
                        }
                        MOUSE_HOOK_REFRESH_MONITORS => {
                            let needs =
                                HOOK_STATE.with(|cell| cell.borrow().config.hot_corner_enabled);
                            if needs {
                                let monitors = monitors_with_scale();
                                kill_active_timer(&mut corner_timer);
                                HOOK_STATE.with(|cell| {
                                    let mut state = cell.borrow_mut();
                                    state.monitors = monitors;
                                    state.hot_corner.reset();
                                });
                            }
                        }
                        MOUSE_HOOK_ARM_TIMER => {
                            let req_gen = message.wParam.0 as u64;
                            let still_pending = HOOK_STATE.with(|cell| {
                                cell.borrow().machine.active_timer_gen() == Some(req_gen)
                            });
                            if still_pending && hook.is_some() {
                                kill_active_timer(&mut active_timer);
                                let id = SetTimer(None, 0, LONG_PRESS_THRESHOLD_MS, None);
                                if id != 0 {
                                    active_timer = Some((id, req_gen));
                                }
                            }
                        }
                        MOUSE_HOOK_ARM_CORNER_TIMER => {
                            let req_gen = message.wParam.0 as u64;
                            let delay_ms = (message.lParam.0 as u32).clamp(10, 1000);
                            let still_pending = HOOK_STATE.with(|cell| {
                                cell.borrow().hot_corner.active_timer_gen() == Some(req_gen)
                            });
                            if still_pending && hook.is_some() {
                                kill_active_timer(&mut corner_timer);
                                let id = SetTimer(None, 0, delay_ms, None);
                                if id != 0 {
                                    corner_timer = Some((id, req_gen));
                                }
                            }
                        }
                        MOUSE_HOOK_CANCEL_CORNER_TIMER => {
                            kill_active_timer(&mut corner_timer);
                        }
                        MOUSE_HOOK_TRIGGER_CORNER => {
                            let triggered =
                                HOOK_STATE.with(|cell| cell.borrow_mut().pending_corner.take());
                            if let Some((corner, pt)) = triggered
                                && hook.is_some()
                            {
                                worker_notify(NativeSignal::HotCornerSummon(corner, pt));
                            }
                        }
                        WM_TIMER => {
                            if active_timer.is_some_and(|(id, _)| id == message.wParam.0)
                                && let Some((id, epoch)) = active_timer.take()
                            {
                                let _ = KillTimer(None, id);
                                let decision = HOOK_STATE.with(|cell| {
                                    cell.borrow_mut()
                                        .machine
                                        .on_timer(epoch, any_modifier_down())
                                });
                                match decision.effect {
                                    SideEffect::TriggerSummon if hook.is_some() => {
                                        worker_notify(NativeSignal::MiddleClickSummon);
                                    }
                                    SideEffect::ReplayDownOnly(epoch) => {
                                        replay_down(epoch);
                                    }
                                    _ => {}
                                }
                            } else if corner_timer.is_some_and(|(id, _)| id == message.wParam.0)
                                && let Some((id, epoch)) = corner_timer.take()
                            {
                                let _ = KillTimer(None, id);
                                let pt = cursor();
                                let button_down = any_mouse_button_down();
                                let modifiers = any_modifier_down();
                                let triggered = HOOK_STATE.with(|cell| {
                                    let mut state = cell.borrow_mut();
                                    let config = state.config;
                                    let HookThreadState {
                                        hot_corner,
                                        monitors,
                                        ..
                                    } = &mut *state;
                                    hot_corner.on_timer(
                                        epoch,
                                        pt,
                                        monitors,
                                        config,
                                        button_down,
                                        modifiers,
                                    )
                                });
                                if let Some((corner, pt)) = triggered
                                    && hook.is_some()
                                {
                                    worker_notify(NativeSignal::HotCornerSummon(corner, pt));
                                }
                            }
                        }
                        MOUSE_HOOK_TRIGGER => {
                            if hook.is_some() {
                                worker_notify(NativeSignal::MiddleClickSummon);
                            }
                        }
                        MOUSE_HOOK_REPLAY_CLICK => {
                            send_middle_button(true, true);
                        }
                        MOUSE_HOOK_REPLAY_DOWN => {
                            replay_down(message.wParam.0 as u64);
                        }
                        _ => {}
                    }
                }
                kill_active_timer(&mut active_timer);
                kill_active_timer(&mut corner_timer);
                if let Some(installed) = hook.take() {
                    let _ = UnhookWindowsHookEx(installed);
                }
                HOOK_STATE.with(|cell| {
                    let mut state = cell.borrow_mut();
                    state.machine.reset();
                    state.hot_corner.reset();
                    state.monitors.clear();
                    state.pending_corner = None;
                    state.thread_id = 0;
                });
            })
        else {
            return false;
        };
        let Ok(thread_id) = rx.recv() else {
            let _ = join.join();
            return false;
        };
        self.worker = Some(MouseHookWorker {
            thread_id,
            join: Some(join),
            sender,
        });
        true
    }

    pub fn configure(&mut self, next: HookConfig) {
        if self.requested == next {
            return;
        }
        if self.worker.is_none() && !next.needs_hook() {
            self.requested = next;
            return;
        }
        if self.worker.is_none() && !self.spawn_worker() {
            return;
        }
        if let Some(worker) = &self.worker
            && worker.sender.send(next).is_ok()
        {
            unsafe {
                let _ =
                    PostThreadMessageW(worker.thread_id, MOUSE_HOOK_CONTROL, WPARAM(0), LPARAM(0));
            }
            self.requested = next;
        }
    }

    pub fn set_enabled(&mut self, enabled: bool, long_press: bool, desktop_taskbar_only: bool) {
        self.configure(HookConfig {
            enabled,
            long_press,
            desktop_taskbar_only,
            ..self.requested
        });
    }

    pub fn refresh_monitors(&self) {
        if self.requested.hot_corner_enabled
            && let Some(worker) = &self.worker
        {
            unsafe {
                let _ = PostThreadMessageW(
                    worker.thread_id,
                    MOUSE_HOOK_REFRESH_MONITORS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

impl Drop for MouseHook {
    fn drop(&mut self) {
        if let Some(mut worker) = self.worker.take() {
            unsafe {
                let _ = PostThreadMessageW(worker.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
            if let Some(join) = worker.join.take() {
                let _ = join.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG_GLOBAL: HookConfig = HookConfig {
        enabled: true,
        long_press: true,
        desktop_taskbar_only: false,
        hot_corner_enabled: false,
        hot_corners: 0,
        hot_corner_delay_ms: 160,
    };
    const CLICK_GLOBAL: HookConfig = HookConfig {
        enabled: true,
        long_press: false,
        desktop_taskbar_only: false,
        hot_corner_enabled: false,
        hot_corners: 0,
        hot_corner_delay_ms: 160,
    };
    const LONG_SHELL: HookConfig = HookConfig {
        enabled: true,
        long_press: true,
        desktop_taskbar_only: true,
        hot_corner_enabled: false,
        hot_corners: 0,
        hot_corner_delay_ms: 160,
    };

    #[test]
    fn long_press_swallows_and_triggers_on_clean_timer() {
        let mut m = MiddleClickMachine::new();
        let down = m.on_down(100, 200, 1000, LONG_GLOBAL, TargetKind::OtherApp, false);
        assert!(down.swallow);
        let SideEffect::ArmTimer(epoch) = down.effect else {
            panic!("expected ArmTimer");
        };
        assert!(m.is_tracking_move());

        // Small jitter within MAX_DRAG_PX stays pending.
        let mv = m.on_move(106, 194);
        assert_eq!(mv, HookDecision::pass());
        assert_eq!(m.active_timer_gen(), Some(epoch));

        // Timer fires cleanly: triggers summon without releasing real mouse button to app.
        let timer = m.on_timer(epoch, false);
        assert_eq!(
            timer,
            HookDecision {
                swallow: false,
                effect: SideEffect::TriggerSummon,
            }
        );
        assert!(!m.is_tracking_move());

        // Matching release is swallowed cleanly so browser sees neither down nor up.
        let up = m.on_up(106, 194, 1300, false);
        assert_eq!(up, HookDecision::swallow(SideEffect::None));
        assert!(!m.is_tracking_move());
    }

    #[test]
    fn short_release_before_timer_replays_full_click() {
        let mut m = MiddleClickMachine::new();
        let down = m.on_down(100, 200, 1000, LONG_GLOBAL, TargetKind::OtherApp, false);
        let SideEffect::ArmTimer(epoch) = down.effect else {
            panic!("expected ArmTimer");
        };

        let up = m.on_up(102, 201, 1090, false);
        assert_eq!(up, HookDecision::swallow(SideEffect::ReplayClick));
        assert_eq!(m.active_timer_gen(), None);

        // Late timer for that canceled generation must be ignored.
        assert_eq!(m.on_timer(epoch, false), HookDecision::pass());
    }

    #[test]
    fn drag_or_cancel_before_timer_replays_down_and_lets_real_up_pass() {
        let mut m = MiddleClickMachine::new();
        let down = m.on_down(100, 200, 1000, LONG_GLOBAL, TargetKind::OtherApp, false);
        let SideEffect::ArmTimer(epoch) = down.effect else {
            panic!("expected ArmTimer");
        };

        let mv = m.on_move(107, 200);
        assert_eq!(
            mv,
            HookDecision {
                swallow: false,
                effect: SideEffect::ReplayDownOnly(epoch),
            }
        );
        assert_eq!(m.active_timer_gen(), None);
        assert_eq!(m.on_timer(epoch, false), HookDecision::pass());
        assert!(m.begin_replay(epoch));
        // Physical button release passes straight through to pair with replayed down.
        assert_eq!(m.on_up(140, 200, 1500, false), HookDecision::pass());

        // Wheel/other button cancel also replays down and lets real up pass.
        let down2 = m.on_down(50, 50, 2000, LONG_GLOBAL, TargetKind::OtherApp, false);
        let SideEffect::ArmTimer(gen2) = down2.effect else {
            panic!("expected ArmTimer");
        };
        assert_eq!(
            m.on_cancel(),
            HookDecision {
                swallow: false,
                effect: SideEffect::ReplayDownOnly(gen2),
            }
        );
        assert_eq!(m.on_timer(gen2, false), HookDecision::pass());
        assert_eq!(
            m.on_up(50, 50, 2200, false),
            HookDecision::swallow(SideEffect::ReplayClick)
        );
        assert!(!m.begin_replay(gen2));
    }

    #[test]
    fn elevated_apps_and_out_of_scope_targets_pass_through() {
        let mut m = MiddleClickMachine::new();
        assert_eq!(
            m.on_down(10, 20, 1000, LONG_GLOBAL, TargetKind::ElevatedApp, false),
            HookDecision::pass()
        );
        assert_eq!(m.on_up(10, 20, 1300, false), HookDecision::pass());

        assert_eq!(
            m.on_down(10, 20, 2000, LONG_SHELL, TargetKind::OtherApp, false),
            HookDecision::pass()
        );
        assert!(
            m.on_down(
                10,
                20,
                3000,
                LONG_SHELL,
                TargetKind::DesktopOrTaskbar,
                false
            )
            .swallow
        );
        m.reset();
        assert!(
            m.on_down(10, 20, 4000, LONG_SHELL, TargetKind::OwnWindow, false)
                .swallow
        );
    }

    #[test]
    fn single_click_mode_swallows_own_and_shell_only_and_checks_timeout() {
        let mut m = MiddleClickMachine::new();

        // Other app: passes through to OS/browser cleanly while still triggering on clean short click.
        let d_other = m.on_down(100, 100, 1000, CLICK_GLOBAL, TargetKind::OtherApp, false);
        assert!(!d_other.swallow);
        assert_eq!(
            m.on_up(106, 94, 1600, false),
            HookDecision {
                swallow: false,
                effect: SideEffect::TriggerSummon,
            }
        );

        // Slow click > 600 ms does not trigger.
        m.on_down(100, 100, 2000, CLICK_GLOBAL, TargetKind::OtherApp, false);
        assert_eq!(m.on_up(100, 100, 2601, false), HookDecision::pass());

        // OwnWindow / DesktopOrTaskbar swallows down+up pair so click does not leak through.
        let d_own = m.on_down(100, 100, 3000, CLICK_GLOBAL, TargetKind::OwnWindow, false);
        assert!(d_own.swallow);
        assert_eq!(
            m.on_up(100, 100, 3120, false),
            HookDecision::swallow(SideEffect::TriggerSummon)
        );
    }

    #[test]
    fn stale_generation_modifiers_and_wraparound_are_handled() {
        let mut m = MiddleClickMachine::new();
        let SideEffect::ArmTimer(gen1) = m
            .on_down(10, 10, 1000, LONG_GLOBAL, TargetKind::OtherApp, false)
            .effect
        else {
            panic!("expected ArmTimer");
        };
        // Modifier pressed during hold replays down instead of triggering summon.
        assert_eq!(
            m.on_timer(gen1, true),
            HookDecision {
                swallow: false,
                effect: SideEffect::ReplayDownOnly(gen1),
            }
        );
        assert!(m.begin_replay(gen1));
        assert_eq!(m.on_up(10, 10, 1400, true), HookDecision::pass());

        // Single-click u32 timestamp wraparound.
        let down_time = u32::MAX - 100;
        m.on_down(
            200,
            300,
            down_time,
            CLICK_GLOBAL,
            TargetKind::OtherApp,
            false,
        );
        assert_eq!(
            m.on_up(200, 300, 50, false),
            HookDecision {
                swallow: false,
                effect: SideEffect::TriggerSummon,
            }
        );
        m.on_down(
            200,
            300,
            down_time,
            CLICK_GLOBAL,
            TargetKind::OtherApp,
            false,
        );
        assert_eq!(m.on_up(200, 300, 600, false), HookDecision::pass());
    }

    #[test]
    fn desktop_and_taskbar_class_detection_matches_shell_windows() {
        assert!(is_desktop_or_taskbar_class(
            "MSTaskSwWClass",
            "Shell_TrayWnd",
            false
        ));
        assert!(is_desktop_or_taskbar_class(
            "Shell_SecondaryTrayWnd",
            "Shell_SecondaryTrayWnd",
            false
        ));
        assert!(is_desktop_or_taskbar_class(
            "SysListView32",
            "Progman",
            false
        ));
        assert!(is_desktop_or_taskbar_class(
            "SysListView32",
            "WorkerW",
            true
        ));
        assert!(is_desktop_or_taskbar_class("WorkerW", "WorkerW", false));
        assert!(!is_desktop_or_taskbar_class(
            "Chrome_WidgetWin_1",
            "Chrome_WidgetWin_1",
            false
        ));
        assert!(!is_desktop_or_taskbar_class(
            "Chrome_RenderWidgetHostHWND",
            "WorkerW",
            false
        ));
    }

    #[test]
    fn lazy_init_does_not_spawn_worker_until_enabled() {
        let mut hook = MouseHook::new(Arc::new(|_| {}));
        assert!(hook.worker.is_none());
        hook.set_enabled(false, false, false);
        hook.set_enabled(false, true, true);
        assert!(hook.worker.is_none());
    }

    #[test]
    fn hot_corner_machine_dwells_latches_and_rearms_cleanly() {
        let monitors = [(
            crate::windowing::Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
            1.0,
        )];
        let cfg = HookConfig {
            hot_corner_enabled: true,
            hot_corners: crate::docking::HOT_CORNER_TOP_LEFT
                | crate::docking::HOT_CORNER_BOTTOM_RIGHT,
            hot_corner_delay_ms: 160,
            ..Default::default()
        };
        let mut hc = HotCornerMachine::new();

        // Outside corners does nothing.
        assert_eq!(
            hc.on_move((500, 500), &monitors, cfg, false, false),
            HotCornerEffect::None
        );

        // Mouse button held suppresses corner arming.
        assert_eq!(
            hc.on_move((2, 2), &monitors, cfg, true, false),
            HotCornerEffect::None
        );

        // Entering top-left corner arms timer.
        let HotCornerEffect::ArmTimer { epoch, delay_ms } =
            hc.on_move((2, 2), &monitors, cfg, false, false)
        else {
            panic!("expected ArmTimer");
        };
        assert_eq!(delay_ms, 160);

        // Moving slightly inside the same corner keeps timer armed.
        assert_eq!(
            hc.on_move((5, 5), &monitors, cfg, false, false),
            HotCornerEffect::None
        );

        // Timer fires while still inside corner -> triggers and latches.
        assert_eq!(
            hc.on_timer(epoch, (3, 3), &monitors, cfg, false, false),
            Some((crate::docking::Corner::TopLeft, (0, 0)))
        );

        // Staying in or near release zone does not re-trigger.
        assert_eq!(
            hc.on_move((2, 2), &monitors, cfg, false, false),
            HotCornerEffect::None
        );
        assert_eq!(
            hc.on_move((20, 20), &monitors, cfg, false, false),
            HotCornerEffect::None
        );

        // Leaving release zone re-arms for next entry.
        assert_eq!(
            hc.on_move((60, 60), &monitors, cfg, false, false),
            HotCornerEffect::None
        );
        assert!(matches!(
            hc.on_move((1, 1), &monitors, cfg, false, false),
            HotCornerEffect::ArmTimer { .. }
        ));
        // Button press cancels dwell.
        assert_eq!(hc.on_button_down(), HotCornerEffect::CancelTimer);
        assert_eq!(hc.active_timer_gen(), None);
    }

    #[test]
    fn corner_dwell_does_not_transfer_between_monitors_or_across_modifier_presses() {
        use crate::docking::{Corner, HOT_CORNER_BOTTOM_RIGHT};
        use crate::windowing::Rect;
        let monitors = [
            (
                Rect {
                    x: -960,
                    y: 0,
                    width: 960,
                    height: 720,
                },
                1.5,
            ),
            (
                Rect {
                    x: 0,
                    y: 0,
                    width: 1280,
                    height: 720,
                },
                1.,
            ),
        ];
        let config = HookConfig {
            hot_corner_enabled: true,
            hot_corners: HOT_CORNER_BOTTOM_RIGHT,
            hot_corner_delay_ms: 160,
            ..Default::default()
        };
        assert!(config.needs_hook());
        let mut machine = HotCornerMachine::new();
        let left = (-3, 718);
        let right = (1278, 718);
        machine.on_move(left, &monitors, config, false, false);
        let stale = machine.active_timer_gen().unwrap();
        machine.on_move(right, &monitors, config, false, false);
        let current = machine.active_timer_gen().unwrap();
        assert_ne!(stale, current);
        assert_eq!(
            machine.on_timer(stale, right, &monitors, config, false, false),
            None
        );
        assert_eq!(machine.active_timer_gen(), Some(current));
        assert_eq!(
            machine.on_timer(current, right, &monitors, config, false, true),
            None
        );
        assert_eq!(machine.active_timer_gen(), None);
        machine.on_move(left, &monitors, config, false, false);
        let current = machine.active_timer_gen().unwrap();
        assert_eq!(
            machine.on_timer(current, left, &monitors, config, false, false),
            Some((Corner::BottomRight, (-1, 719)))
        );
    }
}
