//! Dedicated low-level mouse hook thread for middle-click summon detection.
use super::*;
use std::sync::OnceLock;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};

const MOUSE_HOOK_CONTROL: u32 = WM_APP + 12;
const MOUSE_HOOK_TRIGGER: u32 = WM_APP + 13;
const MOUSE_HOOK_ARM_TIMER: u32 = WM_APP + 14;
const MOUSE_HOOK_CANCEL_TIMER: u32 = WM_APP + 15;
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
    DesktopOrTaskbar,
    OtherApp,
    ElevatedApp,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HookConfig {
    pub enabled: bool,
    pub long_press: bool,
    pub desktop_taskbar_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideEffect {
    None,
    ArmTimer(u64),
    CancelTimer,
    TriggerSummon,
    ReplayClick,
    ReplayDownOnly,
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

    #[allow(clippy::too_many_arguments)]
    pub fn on_down(
        &mut self,
        x: i32,
        y: i32,
        time_ms: u32,
        config: HookConfig,
        target: TargetKind,
        modifiers_down: bool,
        injected: bool,
    ) -> HookDecision {
        if !config.enabled || modifiers_down || injected {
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
                    self.state = GestureState::ReplayedDown;
                    HookDecision {
                        swallow: false,
                        effect: SideEffect::ReplayDownOnly,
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
                self.state = GestureState::ReplayedDown;
                HookDecision {
                    swallow: false,
                    effect: SideEffect::ReplayDownOnly,
                }
            }
            GestureState::ClickTracking { cancelled, .. } => {
                *cancelled = true;
                HookDecision::pass()
            }
            _ => HookDecision::pass(),
        }
    }

    pub fn on_timer(&mut self, timer_gen: u64, modifiers_down: bool) -> HookDecision {
        let GestureState::PendingIntercept { epoch, .. } = self.state else {
            return HookDecision::pass();
        };
        if epoch != timer_gen {
            return HookDecision::pass();
        }
        if modifiers_down {
            self.state = GestureState::ReplayedDown;
            HookDecision {
                swallow: false,
                effect: SideEffect::ReplayDownOnly,
            }
        } else {
            self.state = GestureState::ConsumedHold;
            HookDecision {
                swallow: false,
                effect: SideEffect::TriggerSummon,
            }
        }
    }

    pub fn on_up(
        &mut self,
        x: i32,
        y: i32,
        time_ms: u32,
        modifiers_down: bool,
        injected: bool,
    ) -> HookDecision {
        match std::mem::replace(&mut self.state, GestureState::Idle) {
            GestureState::PendingIntercept { .. } => HookDecision::swallow(if injected {
                SideEffect::CancelTimer
            } else {
                SideEffect::ReplayClick
            }),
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
                    && !injected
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
    config: HookConfig,
    thread_id: u32,
}

thread_local! {
    static HOOK_STATE: RefCell<HookThreadState> = const {
        RefCell::new(HookThreadState {
            machine: MiddleClickMachine::new(),
            config: HookConfig {
                enabled: false,
                long_press: true,
                desktop_taskbar_only: false,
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

fn is_target_elevated_for_uipi(pid: u32) -> bool {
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

        let (decision, tid) = HOOK_STATE.with(|cell| {
            let mut state = cell.borrow_mut();
            let tid = state.thread_id;
            let config = state.config;
            let decision = match msg {
                WM_MBUTTONDOWN => {
                    let modifiers = unsafe { any_modifier_down() };
                    let target = target.unwrap_or(TargetKind::OtherApp);
                    state.machine.on_down(
                        info.pt.x, info.pt.y, info.time, config, target, modifiers, false,
                    )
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
                        .on_up(info.pt.x, info.pt.y, info.time, modifiers, false)
                }
                _ => HookDecision::pass(),
            };
            (decision, tid)
        });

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
                    SideEffect::CancelTimer => {
                        let _ =
                            PostThreadMessageW(tid, MOUSE_HOOK_CANCEL_TIMER, WPARAM(0), LPARAM(0));
                    }
                    SideEffect::TriggerSummon => {
                        let _ = PostThreadMessageW(tid, MOUSE_HOOK_TRIGGER, WPARAM(0), LPARAM(0));
                    }
                    SideEffect::ReplayClick => {
                        let _ =
                            PostThreadMessageW(tid, MOUSE_HOOK_REPLAY_CLICK, WPARAM(0), LPARAM(0));
                    }
                    SideEffect::ReplayDownOnly => {
                        let _ =
                            PostThreadMessageW(tid, MOUSE_HOOK_REPLAY_DOWN, WPARAM(0), LPARAM(0));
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
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    match message.message {
                        MOUSE_HOOK_CONTROL => {
                            while let Ok(config) = receiver.try_recv() {
                                kill_active_timer(&mut active_timer);
                                HOOK_STATE.with(|cell| {
                                    let mut state = cell.borrow_mut();
                                    state.config = config;
                                    state.machine.reset();
                                });
                                if config.enabled {
                                    if hook.is_none() {
                                        hook = SetWindowsHookExW(
                                            WH_MOUSE_LL,
                                            Some(mouse_hook_proc),
                                            None,
                                            0,
                                        )
                                        .ok();
                                    }
                                } else if let Some(installed) = hook.take() {
                                    let _ = UnhookWindowsHookEx(installed);
                                }
                            }
                        }
                        MOUSE_HOOK_ARM_TIMER => {
                            let req_gen = message.wParam.0 as u64;
                            kill_active_timer(&mut active_timer);
                            let still_pending = HOOK_STATE.with(|cell| {
                                cell.borrow().machine.active_timer_gen() == Some(req_gen)
                            });
                            if still_pending && hook.is_some() {
                                let id = SetTimer(None, 0, LONG_PRESS_THRESHOLD_MS, None);
                                if id != 0 {
                                    active_timer = Some((id, req_gen));
                                }
                            }
                        }
                        MOUSE_HOOK_CANCEL_TIMER => {
                            kill_active_timer(&mut active_timer);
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
                                    SideEffect::ReplayDownOnly => {
                                        send_middle_button(true, false);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        MOUSE_HOOK_TRIGGER => {
                            kill_active_timer(&mut active_timer);
                            if hook.is_some() {
                                worker_notify(NativeSignal::MiddleClickSummon);
                            }
                        }
                        MOUSE_HOOK_REPLAY_CLICK => {
                            kill_active_timer(&mut active_timer);
                            send_middle_button(true, true);
                        }
                        MOUSE_HOOK_REPLAY_DOWN => {
                            kill_active_timer(&mut active_timer);
                            send_middle_button(true, false);
                        }
                        _ => {}
                    }
                }
                kill_active_timer(&mut active_timer);
                if let Some(installed) = hook.take() {
                    let _ = UnhookWindowsHookEx(installed);
                }
                HOOK_STATE.with(|cell| {
                    let mut state = cell.borrow_mut();
                    state.machine.reset();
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

    pub fn set_enabled(&mut self, enabled: bool, long_press: bool, desktop_taskbar_only: bool) {
        let next = HookConfig {
            enabled,
            long_press,
            desktop_taskbar_only,
        };
        if self.requested == next {
            return;
        }
        if self.worker.is_none() && !enabled {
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
    };
    const CLICK_GLOBAL: HookConfig = HookConfig {
        enabled: true,
        long_press: false,
        desktop_taskbar_only: false,
    };
    const LONG_SHELL: HookConfig = HookConfig {
        enabled: true,
        long_press: true,
        desktop_taskbar_only: true,
    };

    #[test]
    fn long_press_swallows_and_triggers_on_clean_timer() {
        let mut m = MiddleClickMachine::new();
        let down = m.on_down(
            100,
            200,
            1000,
            LONG_GLOBAL,
            TargetKind::OtherApp,
            false,
            false,
        );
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
        let up = m.on_up(106, 194, 1300, false, false);
        assert_eq!(up, HookDecision::swallow(SideEffect::None));
        assert!(!m.is_tracking_move());
    }

    #[test]
    fn short_release_before_timer_replays_full_click() {
        let mut m = MiddleClickMachine::new();
        let down = m.on_down(
            100,
            200,
            1000,
            LONG_GLOBAL,
            TargetKind::OtherApp,
            false,
            false,
        );
        let SideEffect::ArmTimer(epoch) = down.effect else {
            panic!("expected ArmTimer");
        };

        let up = m.on_up(102, 201, 1090, false, false);
        assert_eq!(up, HookDecision::swallow(SideEffect::ReplayClick));
        assert_eq!(m.active_timer_gen(), None);

        // Late timer for that canceled generation must be ignored.
        assert_eq!(m.on_timer(epoch, false), HookDecision::pass());
    }

    #[test]
    fn drag_or_cancel_before_timer_replays_down_and_lets_real_up_pass() {
        let mut m = MiddleClickMachine::new();
        let down = m.on_down(
            100,
            200,
            1000,
            LONG_GLOBAL,
            TargetKind::OtherApp,
            false,
            false,
        );
        let SideEffect::ArmTimer(epoch) = down.effect else {
            panic!("expected ArmTimer");
        };

        let mv = m.on_move(107, 200);
        assert_eq!(
            mv,
            HookDecision {
                swallow: false,
                effect: SideEffect::ReplayDownOnly,
            }
        );
        assert_eq!(m.active_timer_gen(), None);
        assert_eq!(m.on_timer(epoch, false), HookDecision::pass());
        // Physical button release passes straight through to pair with replayed down.
        assert_eq!(m.on_up(140, 200, 1500, false, false), HookDecision::pass());

        // Wheel/other button cancel also replays down and lets real up pass.
        let down2 = m.on_down(
            50,
            50,
            2000,
            LONG_GLOBAL,
            TargetKind::OtherApp,
            false,
            false,
        );
        let SideEffect::ArmTimer(gen2) = down2.effect else {
            panic!("expected ArmTimer");
        };
        assert_eq!(
            m.on_cancel(),
            HookDecision {
                swallow: false,
                effect: SideEffect::ReplayDownOnly,
            }
        );
        assert_eq!(m.on_timer(gen2, false), HookDecision::pass());
        assert_eq!(m.on_up(50, 50, 2200, false, false), HookDecision::pass());
    }

    #[test]
    fn elevated_apps_and_out_of_scope_targets_pass_through() {
        let mut m = MiddleClickMachine::new();
        assert_eq!(
            m.on_down(
                10,
                20,
                1000,
                LONG_GLOBAL,
                TargetKind::ElevatedApp,
                false,
                false
            ),
            HookDecision::pass()
        );
        assert_eq!(m.on_up(10, 20, 1300, false, false), HookDecision::pass());

        assert_eq!(
            m.on_down(10, 20, 2000, LONG_SHELL, TargetKind::OtherApp, false, false),
            HookDecision::pass()
        );
        assert!(
            m.on_down(
                10,
                20,
                3000,
                LONG_SHELL,
                TargetKind::DesktopOrTaskbar,
                false,
                false
            )
            .swallow
        );
        m.reset();
        assert!(
            m.on_down(
                10,
                20,
                4000,
                LONG_SHELL,
                TargetKind::OwnWindow,
                false,
                false
            )
            .swallow
        );
    }

    #[test]
    fn single_click_mode_swallows_own_and_shell_only_and_checks_timeout() {
        let mut m = MiddleClickMachine::new();

        // Other app: passes through to OS/browser cleanly while still triggering on clean short click.
        let d_other = m.on_down(
            100,
            100,
            1000,
            CLICK_GLOBAL,
            TargetKind::OtherApp,
            false,
            false,
        );
        assert!(!d_other.swallow);
        assert_eq!(
            m.on_up(106, 94, 1600, false, false),
            HookDecision {
                swallow: false,
                effect: SideEffect::TriggerSummon,
            }
        );

        // Slow click > 600 ms does not trigger.
        m.on_down(
            100,
            100,
            2000,
            CLICK_GLOBAL,
            TargetKind::OtherApp,
            false,
            false,
        );
        assert_eq!(m.on_up(100, 100, 2601, false, false), HookDecision::pass());

        // OwnWindow / DesktopOrTaskbar swallows down+up pair so click does not leak through.
        let d_own = m.on_down(
            100,
            100,
            3000,
            CLICK_GLOBAL,
            TargetKind::OwnWindow,
            false,
            false,
        );
        assert!(d_own.swallow);
        assert_eq!(
            m.on_up(100, 100, 3120, false, false),
            HookDecision::swallow(SideEffect::TriggerSummon)
        );
    }

    #[test]
    fn stale_generation_modifiers_and_wraparound_are_handled() {
        let mut m = MiddleClickMachine::new();
        let SideEffect::ArmTimer(gen1) = m
            .on_down(
                10,
                10,
                1000,
                LONG_GLOBAL,
                TargetKind::OtherApp,
                false,
                false,
            )
            .effect
        else {
            panic!("expected ArmTimer");
        };
        // Modifier pressed during hold replays down instead of triggering summon.
        assert_eq!(
            m.on_timer(gen1, true),
            HookDecision {
                swallow: false,
                effect: SideEffect::ReplayDownOnly,
            }
        );
        assert_eq!(m.on_up(10, 10, 1400, true, false), HookDecision::pass());

        // Single-click u32 timestamp wraparound.
        let down_time = u32::MAX - 100;
        m.on_down(
            200,
            300,
            down_time,
            CLICK_GLOBAL,
            TargetKind::OtherApp,
            false,
            false,
        );
        assert_eq!(
            m.on_up(200, 300, 50, false, false),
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
            false,
        );
        assert_eq!(m.on_up(200, 300, 600, false, false), HookDecision::pass());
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
}
