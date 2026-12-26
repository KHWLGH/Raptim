//! Dedicated low-level mouse hook thread for middle-click and passive shell double-click summon detection.
use super::*;
use crate::summon::{
    DoubleClickMachine, DoubleClickMetrics, DoubleClickZone, MouseHookConfig, SummonTrigger,
    is_desktop_blank_control, is_taskbar_blank_control,
};
use std::sync::OnceLock;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};

const MOUSE_HOOK_CONTROL: u32 = WM_APP + 12;
const MOUSE_HOOK_TRIGGER: u32 = WM_APP + 13;
const MOUSE_HOOK_ARM_TIMER: u32 = WM_APP + 14;
const MOUSE_HOOK_REPLAY_CLICK: u32 = WM_APP + 16;
const MOUSE_HOOK_REPLAY_DOWN: u32 = WM_APP + 17;

/// Tagged onto synthesized replay `MOUSEINPUT.dwExtraInfo` so our own hook passes
/// replayed clicks straight through without re-entering gesture recognition.
const RAPTIM_REPLAY_MAGIC: usize = 0x5250_4D43;

pub const MAX_DRAG_PX: i32 = 6;
pub const SHORT_CLICK_MAX_MS: u32 = 600;
pub const LONG_PRESS_THRESHOLD_MS: u32 = 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    OwnWindow,
    Desktop,
    Taskbar,
    OtherApp,
    ElevatedApp,
}

impl TargetKind {
    pub const fn is_desktop_or_taskbar(self) -> bool {
        matches!(self, Self::Desktop | Self::Taskbar)
    }

    pub const fn double_click_zone(self) -> Option<DoubleClickZone> {
        match self {
            Self::Desktop => Some(DoubleClickZone::Desktop),
            Self::Taskbar => Some(DoubleClickZone::Taskbar),
            _ => None,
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
        config: MouseHookConfig,
        target: TargetKind,
        modifiers_down: bool,
    ) -> HookDecision {
        if !config.middle_click || modifiers_down {
            self.state = GestureState::Idle;
            return HookDecision::pass();
        }
        if config.middle_desktop_taskbar_only
            && !(target == TargetKind::OwnWindow || target.is_desktop_or_taskbar())
        {
            self.state = GestureState::Idle;
            return HookDecision::pass();
        }
        if config.middle_long_press {
            if target == TargetKind::ElevatedApp {
                self.state = GestureState::Idle;
                return HookDecision::pass();
            }
            self.next_gen = self.next_gen.wrapping_add(1).max(1);
            let epoch = self.next_gen;
            self.state = GestureState::PendingIntercept { x, y, epoch };
            return HookDecision::swallow(SideEffect::ArmTimer(epoch));
        }

        let swallow_pair = target == TargetKind::OwnWindow || target.is_desktop_or_taskbar();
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

type BlankHitTestItem = (POINT, DoubleClickZone);
type BlankHitTestSender = mpsc::SyncSender<BlankHitTestItem>;

struct HookThreadState {
    machine: MiddleClickMachine,
    dblclick: DoubleClickMachine,
    dblclick_metrics: DoubleClickMetrics,
    config: MouseHookConfig,
    thread_id: u32,
    hittest_tx: Option<BlankHitTestSender>,
}

thread_local! {
    static HOOK_STATE: RefCell<HookThreadState> = const {
        RefCell::new(HookThreadState {
            machine: MiddleClickMachine::new(),
            dblclick: DoubleClickMachine::new(),
            dblclick_metrics: DoubleClickMetrics {
                max_interval_ms: 500,
                max_dx: 4,
                max_dy: 4,
            },
            config: MouseHookConfig {
                middle_click: false,
                middle_long_press: true,
                middle_desktop_taskbar_only: false,
                double_click_desktop: false,
                double_click_taskbar: false,
            },
            thread_id: 0,
            hittest_tx: None,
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

#[inline]
fn eq_wide_ascii(wide: &[u16], ascii: &str) -> bool {
    wide.len() == ascii.len()
        && wide
            .iter()
            .zip(ascii.bytes())
            .all(|(&w, b)| w == u16::from(b))
}

fn classify_shell_class_wide(
    hwnd_class: &[u16],
    root_class: &[u16],
    root_has_shelldll: bool,
) -> Option<DoubleClickZone> {
    if eq_wide_ascii(root_class, "Shell_TrayWnd")
        || eq_wide_ascii(root_class, "Shell_SecondaryTrayWnd")
    {
        Some(DoubleClickZone::Taskbar)
    } else if eq_wide_ascii(root_class, "Progman")
        || (eq_wide_ascii(root_class, "WorkerW")
            && (root_has_shelldll
                || eq_wide_ascii(hwnd_class, "SysListView32")
                || eq_wide_ascii(hwnd_class, "SHELLDLL_DefView")
                || eq_wide_ascii(hwnd_class, "WorkerW")))
    {
        Some(DoubleClickZone::Desktop)
    } else {
        None
    }
}

#[cfg(test)]
fn classify_shell_class(
    hwnd_class: &str,
    root_class: &str,
    root_has_shelldll: bool,
) -> Option<DoubleClickZone> {
    let hwnd_w: Vec<u16> = hwnd_class.encode_utf16().collect();
    let root_w: Vec<u16> = root_class.encode_utf16().collect();
    classify_shell_class_wide(&hwnd_w, &root_w, root_has_shelldll)
}

#[inline]
unsafe fn window_class_wide(hwnd: HWND, buf: &mut [u16; 64]) -> usize {
    unsafe { GetClassNameW(hwnd, buf).max(0) as usize }
}

unsafe fn classify_target_at(pt: POINT, check_uipi: bool) -> TargetKind {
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

    let mut root_buf = [0u16; 64];
    let root_len = unsafe { window_class_wide(root, &mut root_buf) };
    let root_class = &root_buf[..root_len];

    let mut hwnd_buf = [0u16; 64];
    let hwnd_class = if hwnd == root {
        root_class
    } else {
        let hwnd_len = unsafe { window_class_wide(hwnd, &mut hwnd_buf) };
        &hwnd_buf[..hwnd_len]
    };
    let root_has_shelldll = eq_wide_ascii(root_class, "WorkerW")
        && unsafe { FindWindowExW(Some(root), None, w!("SHELLDLL_DefView"), None) }
            .is_ok_and(|h| !h.0.is_null());
    if let Some(zone) = classify_shell_class_wide(hwnd_class, root_class, root_has_shelldll) {
        return match zone {
            DoubleClickZone::Desktop => TargetKind::Desktop,
            DoubleClickZone::Taskbar => TargetKind::Taskbar,
        };
    }

    if check_uipi && pid != 0 && is_target_elevated_for_uipi(pid) {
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

fn system_double_click_metrics() -> DoubleClickMetrics {
    unsafe {
        let interval = GetDoubleClickTime().clamp(100, 1500);
        let dx = (GetSystemMetrics(SM_CXDOUBLECLK) / 2).max(4);
        let dy = (GetSystemMetrics(SM_CYDOUBLECLK) / 2).max(4);
        DoubleClickMetrics {
            max_interval_ms: interval,
            max_dx: dx,
            max_dy: dy,
        }
    }
}

struct ComApartmentGuard(bool);

impl Drop for ComApartmentGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn is_blank_shell_point(automation: &IUIAutomation, pt: POINT, zone: DoubleClickZone) -> bool {
    let Ok(elem) = (unsafe { automation.ElementFromPoint(pt) }) else {
        return false;
    };
    let Ok(control_type) = (unsafe { elem.CurrentControlType() }) else {
        return false;
    };
    let class_name = unsafe { elem.CurrentClassName() }
        .map(|s| s.to_string())
        .unwrap_or_default();
    match zone {
        DoubleClickZone::Desktop => is_desktop_blank_control(control_type.0, &class_name),
        DoubleClickZone::Taskbar => {
            let automation_id = unsafe { elem.CurrentAutomationId() }
                .map(|s| s.to_string())
                .unwrap_or_default();
            is_taskbar_blank_control(control_type.0, &class_name, &automation_id)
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

        let (need_target, check_uipi) = match msg {
            WM_MBUTTONDOWN => HOOK_STATE.with(|cell| {
                let cfg = cell.borrow().config;
                (
                    cfg.middle_click,
                    cfg.middle_click && cfg.middle_long_press && !cfg.middle_desktop_taskbar_only,
                )
            }),
            WM_LBUTTONDOWN | WM_LBUTTONUP => {
                let dbl = HOOK_STATE.with(|cell| cell.borrow().config.double_click_enabled());
                (dbl, false)
            }
            _ => (false, false),
        };
        let target = if need_target {
            Some(unsafe { classify_target_at(info.pt, check_uipi) })
        } else {
            None
        };

        let (decision, tid, dbl_hit) = HOOK_STATE.with(|cell| {
            let mut state = cell.borrow_mut();
            let tid = state.thread_id;
            let config = state.config;
            let mut dbl_hit: Option<(POINT, DoubleClickZone, BlankHitTestSender)> = None;
            let decision = match msg {
                WM_MBUTTONDOWN => {
                    state.dblclick.on_cancel();
                    if config.middle_click {
                        let modifiers = unsafe { any_modifier_down() };
                        let target = target.unwrap_or(TargetKind::OtherApp);
                        state
                            .machine
                            .on_down(info.pt.x, info.pt.y, info.time, config, target, modifiers)
                    } else {
                        HookDecision::pass()
                    }
                }
                WM_MOUSEMOVE => {
                    if config.double_click_enabled() && state.dblclick.is_tracking_move() {
                        let metrics = state.dblclick_metrics;
                        state.dblclick.on_move(info.pt.x, info.pt.y, metrics);
                    }
                    if config.middle_click && state.machine.is_tracking_move() {
                        state.machine.on_move(info.pt.x, info.pt.y)
                    } else {
                        HookDecision::pass()
                    }
                }
                WM_MOUSEWHEEL | WM_MOUSEHWHEEL | WM_RBUTTONDOWN => {
                    state.dblclick.on_cancel();
                    if config.middle_click {
                        state.machine.on_cancel()
                    } else {
                        HookDecision::pass()
                    }
                }
                WM_LBUTTONDOWN => {
                    if config.double_click_enabled() {
                        let zone = target
                            .and_then(TargetKind::double_click_zone)
                            .filter(|&z| config.zone_enabled(z));
                        let modifiers = unsafe { any_modifier_down() };
                        let metrics = system_double_click_metrics();
                        state.dblclick_metrics = metrics;
                        state.dblclick.on_left_down(
                            info.pt.x, info.pt.y, info.time, zone, modifiers, metrics,
                        );
                    }
                    if config.middle_click {
                        state.machine.on_cancel()
                    } else {
                        HookDecision::pass()
                    }
                }
                WM_LBUTTONUP => {
                    if config.double_click_enabled() {
                        let zone = target
                            .and_then(TargetKind::double_click_zone)
                            .filter(|&z| config.zone_enabled(z));
                        let modifiers = unsafe { any_modifier_down() };
                        let metrics = state.dblclick_metrics;
                        if let Some(hit_zone) = state
                            .dblclick
                            .on_left_up(info.pt.x, info.pt.y, info.time, zone, modifiers, metrics)
                            && config.zone_enabled(hit_zone)
                            && let Some(tx) = state.hittest_tx.as_ref()
                        {
                            dbl_hit = Some((info.pt, hit_zone, tx.clone()));
                        }
                    }
                    HookDecision::pass()
                }
                WM_MBUTTONUP => {
                    if config.middle_click {
                        let modifiers = unsafe { any_modifier_down() };
                        state
                            .machine
                            .on_up(info.pt.x, info.pt.y, info.time, modifiers)
                    } else {
                        HookDecision::pass()
                    }
                }
                _ => HookDecision::pass(),
            };
            (decision, tid, dbl_hit)
        });

        // Non-blocking offload to the dedicated UIA blank hit-test worker thread so Explorer
        // stalls can never trigger `LowLevelHooksTimeout` unhooking.
        if let Some((pt, zone, tx)) = dbl_hit {
            let _ = tx.try_send((pt, zone));
        }

        if tid != 0 {
            unsafe {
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

struct HookRequest {
    config: MouseHookConfig,
    hittest_tx: Option<mpsc::SyncSender<(POINT, DoubleClickZone)>>,
    reply: Option<mpsc::SyncSender<Result<(), String>>>,
}

fn should_send_hook_config(
    applied: Option<MouseHookConfig>,
    attempted: Option<MouseHookConfig>,
    next: MouseHookConfig,
    force: bool,
) -> bool {
    if force {
        return true;
    }
    applied != Some(next) && attempted != Some(next)
}

struct BlankHitTestWorker {
    sender: Option<mpsc::SyncSender<(POINT, DoubleClickZone)>>,
    join: Option<thread::JoinHandle<()>>,
}

impl Drop for BlankHitTestWorker {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct MouseHookWorker {
    thread_id: u32,
    join: Option<thread::JoinHandle<()>>,
    sender: mpsc::Sender<HookRequest>,
}

/// Manages a lazily-created `WH_MOUSE_LL` worker thread for middle-click and shell double-click
/// summoning, plus a separate lazily-created UIA blank-area hit-test worker thread.
pub struct MouseHook {
    notify: Notify,
    worker: Option<MouseHookWorker>,
    hittest: Option<BlankHitTestWorker>,
    applied: Option<MouseHookConfig>,
    attempted: Option<MouseHookConfig>,
    installed: Arc<std::sync::atomic::AtomicBool>,
    desktop_enabled: Arc<std::sync::atomic::AtomicBool>,
    taskbar_enabled: Arc<std::sync::atomic::AtomicBool>,
}

impl MouseHook {
    pub fn new(notify: Notify) -> Self {
        let initial = MouseHookConfig::default();
        Self {
            notify,
            worker: None,
            hittest: None,
            applied: Some(initial),
            attempted: None,
            installed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            desktop_enabled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            taskbar_enabled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    fn ensure_hittest_worker(&mut self) -> Option<mpsc::SyncSender<(POINT, DoubleClickZone)>> {
        if let Some(ref worker) = self.hittest {
            return worker.sender.clone();
        }
        let (tx, rx) = mpsc::sync_channel::<(POINT, DoubleClickZone)>(4);
        let notify = Arc::clone(&self.notify);
        let installed = Arc::clone(&self.installed);
        let desktop_on = Arc::clone(&self.desktop_enabled);
        let taskbar_on = Arc::clone(&self.taskbar_enabled);
        let join = thread::Builder::new()
            .name("edge-blank-hittest".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
                let _com = ComApartmentGuard(com_ok);
                let mut automation: Option<IUIAutomation> = None;
                while let Ok((pt, zone)) = rx.recv() {
                    if !installed.load(Ordering::Acquire) {
                        continue;
                    }
                    let zone_on = match zone {
                        DoubleClickZone::Desktop => desktop_on.load(Ordering::Acquire),
                        DoubleClickZone::Taskbar => taskbar_on.load(Ordering::Acquire),
                    };
                    if !zone_on {
                        continue;
                    }
                    let current_zone = unsafe { classify_target_at(pt, false) }.double_click_zone();
                    if current_zone != Some(zone) {
                        continue;
                    }
                    if automation.is_none() {
                        automation = unsafe {
                            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()
                        };
                    }
                    let Some(uia) = automation.as_ref() else {
                        continue;
                    };
                    if is_blank_shell_point(uia, pt, zone)
                        && installed.load(Ordering::Acquire)
                        && match zone {
                            DoubleClickZone::Desktop => desktop_on.load(Ordering::Acquire),
                            DoubleClickZone::Taskbar => taskbar_on.load(Ordering::Acquire),
                        }
                    {
                        notify(NativeSignal::Summon(zone.trigger()));
                    }
                }
            })
            .ok()?;
        let clone = tx.clone();
        self.hittest = Some(BlankHitTestWorker {
            sender: Some(tx),
            join: Some(join),
        });
        Some(clone)
    }

    fn sync_zone_flags(&self, config: MouseHookConfig) {
        self.desktop_enabled
            .store(config.double_click_desktop, Ordering::Release);
        self.taskbar_enabled
            .store(config.double_click_taskbar, Ordering::Release);
    }

    fn spawn_worker(&mut self) -> bool {
        let (tx, rx) = mpsc::sync_channel(1);
        let (sender, receiver) = mpsc::channel::<HookRequest>();
        let worker_notify = Arc::clone(&self.notify);
        let worker_installed = Arc::clone(&self.installed);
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
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    match message.message {
                        MOUSE_HOOK_CONTROL => {
                            while let Ok(request) = receiver.try_recv() {
                                let config = request.config;
                                kill_active_timer(&mut active_timer);
                                HOOK_STATE.with(|cell| {
                                    let mut state = cell.borrow_mut();
                                    state.config = config;
                                    state.machine.reset();
                                    state.dblclick.reset();
                                    state.hittest_tx = request.hittest_tx;
                                });
                                let result = if config.any_enabled() {
                                    if hook.is_none() {
                                        match SetWindowsHookExW(
                                            WH_MOUSE_LL,
                                            Some(mouse_hook_proc),
                                            None,
                                            0,
                                        ) {
                                            Ok(installed) => {
                                                hook = Some(installed);
                                                worker_installed.store(true, Ordering::Release);
                                                Ok(())
                                            }
                                            Err(error) => {
                                                worker_installed.store(false, Ordering::Release);
                                                let msg = format!(
                                                    "{}: {error}",
                                                    crate::i18n::t(
                                                        "无法启用鼠标呼出",
                                                        "Could not enable mouse summon"
                                                    )
                                                );
                                                if request.reply.is_none() {
                                                    worker_notify(NativeSignal::StatusMessage(
                                                        msg.clone(),
                                                    ));
                                                }
                                                Err(msg)
                                            }
                                        }
                                    } else {
                                        worker_installed.store(true, Ordering::Release);
                                        Ok(())
                                    }
                                } else {
                                    if let Some(installed) = hook.take() {
                                        let _ = UnhookWindowsHookEx(installed);
                                    }
                                    worker_installed.store(false, Ordering::Release);
                                    Ok(())
                                };
                                if let Some(reply) = request.reply {
                                    let _ = reply.send(result);
                                }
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
                                        worker_notify(NativeSignal::Summon(
                                            SummonTrigger::MiddleClick,
                                        ));
                                    }
                                    SideEffect::ReplayDownOnly(epoch) => {
                                        replay_down(epoch);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        MOUSE_HOOK_TRIGGER => {
                            if hook.is_some() {
                                worker_notify(NativeSignal::Summon(SummonTrigger::MiddleClick));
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
                if let Some(installed) = hook.take() {
                    let _ = UnhookWindowsHookEx(installed);
                }
                worker_installed.store(false, Ordering::Release);
                HOOK_STATE.with(|cell| {
                    let mut state = cell.borrow_mut();
                    state.machine.reset();
                    state.dblclick.reset();
                    state.hittest_tx = None;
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

    /// Synchronously applies `next` on the hook worker, returning an error if `SetWindowsHookExW`
    /// fails. Never poisons the cache on failure so explicit retries always run.
    pub fn configure_checked(&mut self, next: MouseHookConfig) -> Result<(), String> {
        self.attempted = None;
        self.sync_zone_flags(next);
        if self.worker.is_none() && !next.any_enabled() {
            self.applied = Some(next);
            return Ok(());
        }
        if self.worker.is_none() && !self.spawn_worker() {
            return Err(crate::i18n::t(
                "无法启动鼠标呼出监听线程",
                "Could not start mouse summon worker thread",
            )
            .into());
        }
        let hittest_tx = if next.double_click_enabled() {
            self.ensure_hittest_worker()
        } else {
            None
        };
        let Some(worker) = &self.worker else {
            return Err(crate::i18n::t(
                "鼠标呼出监听线程未就绪",
                "Mouse summon worker is not ready",
            )
            .into());
        };
        let (reply, rx) = mpsc::sync_channel(1);
        worker
            .sender
            .send(HookRequest {
                config: next,
                hittest_tx,
                reply: Some(reply),
            })
            .map_err(|e| e.to_string())?;
        unsafe {
            PostThreadMessageW(worker.thread_id, MOUSE_HOOK_CONTROL, WPARAM(0), LPARAM(0))
                .map_err(|e| e.to_string())?;
        }
        match rx.recv_timeout(std::time::Duration::from_secs(2)) {
            Ok(Ok(())) => {
                self.applied = Some(next);
                self.attempted = if next.any_enabled() { Some(next) } else { None };
                Ok(())
            }
            Ok(Err(msg)) => {
                self.applied = None;
                self.attempted = Some(next);
                Err(msg)
            }
            Err(e) => {
                self.applied = None;
                self.attempted = Some(next);
                Err(e.to_string())
            }
        }
    }

    /// Background sync used by startup and protection transitions. Suppresses duplicate retries
    /// while a failure holds, but clears suppression when disabled so leaving Strict protection
    /// retries cleanly.
    pub fn configure(&mut self, next: MouseHookConfig) {
        self.sync_zone_flags(next);
        let effective_applied = self
            .applied
            .filter(|cfg| !cfg.any_enabled() || self.installed.load(Ordering::Acquire));
        if !should_send_hook_config(effective_applied, self.attempted, next, false) {
            return;
        }
        if self.worker.is_none() && !next.any_enabled() {
            self.applied = Some(next);
            self.attempted = None;
            return;
        }
        if self.worker.is_none() && !self.spawn_worker() {
            self.attempted = Some(next);
            return;
        }
        let hittest_tx = if next.double_click_enabled() {
            self.ensure_hittest_worker()
        } else {
            None
        };
        if let Some(worker) = &self.worker
            && worker
                .sender
                .send(HookRequest {
                    config: next,
                    hittest_tx,
                    reply: None,
                })
                .is_ok()
        {
            unsafe {
                let _ =
                    PostThreadMessageW(worker.thread_id, MOUSE_HOOK_CONTROL, WPARAM(0), LPARAM(0));
            }
            if !next.any_enabled() {
                self.applied = Some(next);
                self.attempted = None;
            } else {
                self.applied = Some(next);
                self.attempted = Some(next);
            }
        }
    }

    pub fn set_enabled(&mut self, enabled: bool, long_press: bool, desktop_taskbar_only: bool) {
        self.configure(MouseHookConfig {
            middle_click: enabled,
            middle_long_press: long_press,
            middle_desktop_taskbar_only: desktop_taskbar_only,
            double_click_desktop: false,
            double_click_taskbar: false,
        });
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
        self.hittest.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG_GLOBAL: MouseHookConfig = MouseHookConfig {
        middle_click: true,
        middle_long_press: true,
        middle_desktop_taskbar_only: false,
        double_click_desktop: false,
        double_click_taskbar: false,
    };
    const CLICK_GLOBAL: MouseHookConfig = MouseHookConfig {
        middle_click: true,
        middle_long_press: false,
        middle_desktop_taskbar_only: false,
        double_click_desktop: false,
        double_click_taskbar: false,
    };
    const LONG_SHELL: MouseHookConfig = MouseHookConfig {
        middle_click: true,
        middle_long_press: true,
        middle_desktop_taskbar_only: true,
        double_click_desktop: false,
        double_click_taskbar: false,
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
            m.on_down(10, 20, 3000, LONG_SHELL, TargetKind::Desktop, false)
                .swallow
        );
        m.reset();
        assert!(
            m.on_down(10, 20, 3500, LONG_SHELL, TargetKind::Taskbar, false)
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
        assert_eq!(
            classify_shell_class("MSTaskSwWClass", "Shell_TrayWnd", false),
            Some(DoubleClickZone::Taskbar)
        );
        assert_eq!(
            classify_shell_class("Shell_SecondaryTrayWnd", "Shell_SecondaryTrayWnd", false),
            Some(DoubleClickZone::Taskbar)
        );
        assert_eq!(
            classify_shell_class("SysListView32", "Progman", false),
            Some(DoubleClickZone::Desktop)
        );
        assert_eq!(
            classify_shell_class("SysListView32", "WorkerW", true),
            Some(DoubleClickZone::Desktop)
        );
        assert_eq!(
            classify_shell_class("WorkerW", "WorkerW", false),
            Some(DoubleClickZone::Desktop)
        );
        assert_eq!(
            classify_shell_class("Chrome_WidgetWin_1", "Chrome_WidgetWin_1", false),
            None
        );
        assert_eq!(
            classify_shell_class("Chrome_RenderWidgetHostHWND", "WorkerW", false),
            None
        );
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
    fn hook_config_retry_rules_allow_explicit_retry_after_failure() {
        // Already applied matches -> skip redundant send unless forced.
        assert!(!should_send_hook_config(
            Some(LONG_GLOBAL),
            Some(LONG_GLOBAL),
            LONG_GLOBAL,
            false
        ));
        assert!(should_send_hook_config(
            Some(LONG_GLOBAL),
            Some(LONG_GLOBAL),
            LONG_GLOBAL,
            true
        ));
        // Failed install (applied = None, attempted = Some(LONG_GLOBAL)): background sync avoids
        // spamming, while disabling or explicit force retries cleanly.
        assert!(!should_send_hook_config(
            None,
            Some(LONG_GLOBAL),
            LONG_GLOBAL,
            false
        ));
        assert!(should_send_hook_config(
            None,
            Some(LONG_GLOBAL),
            LONG_GLOBAL,
            true
        ));
        assert!(should_send_hook_config(
            None,
            Some(LONG_GLOBAL),
            CLICK_GLOBAL,
            false
        ));
        // After disabling clears `attempted`, re-enabling retries cleanly.
        assert!(should_send_hook_config(None, None, LONG_GLOBAL, false));
    }
}
