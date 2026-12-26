//! Native system tray icon and context menu on a dedicated Win32 message loop.

use super::{NativeSignal, Notify, wide};
use std::{
    cell::Cell,
    ptr,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

const CLASS_NAME: PCWSTR = w!("Raptim.TrayHost");
const WM_TRAY_CALLBACK: u32 = WM_APP + 21;
const WM_TRAY_TIP: u32 = WM_APP + 22;
const CMD_SHOW: u32 = 1;
const CMD_RESTORE: u32 = 2;
const CMD_PAUSE_HIDE: u32 = 3;
const CMD_PAUSE_PROTECTION: u32 = 4;
const CMD_SETTINGS: u32 = 5;
const CMD_QUIT: u32 = 6;
/// Bounded window for the UI thread to flush `save_window(true)` & quit on `WM_ENDSESSION`.
const SESSION_END_WAIT: Duration = Duration::from_millis(2500);

struct TrayState {
    paused: AtomicBool,
    bypass: AtomicBool,
    tooltip: Mutex<String>,
    session_end_ack: (Mutex<bool>, Condvar),
}

impl TrayState {
    fn new() -> Self {
        Self {
            paused: AtomicBool::new(false),
            bypass: AtomicBool::new(false),
            tooltip: Mutex::new("Raptim".into()),
            session_end_ack: (Mutex::new(false), Condvar::new()),
        }
    }

    fn reset_session_ending(&self) {
        let mut acked = self.session_end_ack.0.lock().unwrap();
        *acked = false;
    }

    fn ack_session_ending(&self) {
        let mut acked = self.session_end_ack.0.lock().unwrap();
        *acked = true;
        self.session_end_ack.1.notify_all();
    }

    fn wait_session_ending_ack(&self, timeout: Duration) -> bool {
        let guard = self.session_end_ack.0.lock().unwrap();
        let (guard, _) = self
            .session_end_ack
            .1
            .wait_timeout_while(guard, timeout, |acked| !*acked)
            .unwrap();
        *guard
    }
}

pub struct Tray {
    hwnd: HWND,
    state: Arc<TrayState>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Tray {
    pub fn new(notify: Notify) -> Result<Self, String> {
        let state = Arc::new(TrayState::new());
        let (ready, receiver) = mpsc::sync_channel(1);
        let worker_state = Arc::clone(&state);
        let worker = thread::Builder::new()
            .name("Raptim tray".into())
            .stack_size(256 * 1024)
            .spawn(move || {
                if let Err(error) = run_tray(notify, worker_state, &ready) {
                    let _ = ready.send(Err(error));
                }
            })
            .map_err(|error| error.to_string())?;
        match receiver
            .recv()
            .map_err(|error| error.to_string())
            .and_then(|result| result)
        {
            Ok(hwnd) => Ok(Self {
                hwnd: HWND(hwnd as _),
                state,
                worker: Some(worker),
            }),
            Err(error) => {
                let _ = worker.join();
                Err(error)
            }
        }
    }

    pub fn set_states(&self, paused: bool, protection_bypassed: bool) {
        self.state.paused.store(paused, Ordering::Relaxed);
        self.state
            .bypass
            .store(protection_bypassed, Ordering::Relaxed);
    }

    pub fn set_tooltip(&self, text: &str) {
        let mut units = 0;
        let end = text
            .char_indices()
            .find_map(|(index, ch)| {
                units += ch.len_utf16();
                (ch == '\0' || units > 127).then_some(index)
            })
            .unwrap_or(text.len());
        {
            let mut tooltip = self.state.tooltip.lock().unwrap();
            if tooltip.as_str() == &text[..end] {
                return;
            }
            tooltip.clear();
            tooltip.push_str(&text[..end]);
        }
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_TRAY_TIP, WPARAM(0), LPARAM(0));
        }
    }

    /// Signals the tray thread that session-end cleanup (`save_window(true)` + shutdown)
    /// completed, releasing `WM_ENDSESSION` immediately instead of waiting for the timeout.
    pub fn ack_session_ending(&self) {
        self.state.ack_session_ending();
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // Unblock any in-flight `WM_ENDSESSION` wait before posting `WM_CLOSE` and joining.
        self.state.ack_session_ending();
        unsafe {
            // A menu has a nested message loop. Cancel it so the worker can finish closing.
            let _ = SendNotifyMessageW(self.hwnd, WM_CANCELMODE, WPARAM(0), LPARAM(0));
            if PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).is_err() {
                let _ = SendNotifyMessageW(self.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            let _ = worker.join();
        }
    }
}

struct TrayClass(HINSTANCE);
impl TrayClass {
    fn register(instance: HINSTANCE) -> windows::core::Result<Self> {
        let class = WNDCLASSW {
            lpfnWndProc: Some(tray_proc),
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if unsafe { RegisterClassW(&class) } == 0 {
            return Err(windows::core::Error::from_thread());
        }
        Ok(Self(instance))
    }
}
impl Drop for TrayClass {
    fn drop(&mut self) {
        unsafe {
            let _ = UnregisterClassW(CLASS_NAME, Some(self.0));
        }
    }
}

struct TrayIcon {
    handle: HICON,
    owned: bool,
}
impl TrayIcon {
    fn load(instance: HINSTANCE) -> windows::core::Result<Self> {
        unsafe {
            let resource = PCWSTR(ptr::without_provenance(1));
            if let Ok(handle) = LoadImageW(
                Some(instance),
                resource,
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_DEFAULTCOLOR,
            ) {
                return Ok(Self {
                    handle: HICON(handle.0),
                    owned: true,
                });
            }
            Ok(Self {
                handle: LoadIconW(None, IDI_APPLICATION)?,
                owned: false,
            })
        }
    }
}
impl Drop for TrayIcon {
    fn drop(&mut self) {
        if self.owned {
            unsafe {
                let _ = DestroyIcon(self.handle);
            }
        }
    }
}

struct TrayHost {
    notify: Notify,
    state: Arc<TrayState>,
    icon: TrayIcon,
    taskbar_created: u32,
    menu_open: Cell<bool>,
}

impl TrayHost {
    fn notify_icon(&self, hwnd: HWND, message: NOTIFY_ICON_MESSAGE) -> bool {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        if message == NIM_ADD {
            data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            data.uCallbackMessage = WM_TRAY_CALLBACK;
            data.hIcon = self.icon.handle;
        } else if message == NIM_MODIFY {
            data.uFlags = NIF_TIP;
        }
        if message != NIM_DELETE {
            let tooltip = self.state.tooltip.lock().unwrap();
            for (slot, unit) in data.szTip.iter_mut().zip(tooltip.encode_utf16()) {
                *slot = unit;
            }
        }
        unsafe { Shell_NotifyIconW(message, &data).as_bool() }
    }
}

fn run_tray(
    notify: Notify,
    state: Arc<TrayState>,
    ready: &mpsc::SyncSender<Result<usize, String>>,
) -> Result<(), String> {
    let instance = unsafe { GetModuleHandleW(None) }
        .map_err(|error| error.to_string())?
        .into();
    let _class = TrayClass::register(instance).map_err(|error| error.to_string())?;
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    if taskbar_created == 0 {
        return Err(windows::core::Error::from_thread().to_string());
    }
    let host = TrayHost {
        notify,
        state,
        icon: TrayIcon::load(instance).map_err(|error| error.to_string())?,
        taskbar_created,
        menu_open: Cell::new(false),
    };
    // Explorer broadcasts TaskbarCreated only to top-level windows. The host stays in
    // scope at a stable address until the window is destroyed on this thread.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS_NAME,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            Some(ptr::from_ref(&host).cast()),
        )
    }
    .map_err(|error| error.to_string())?;
    if !host.notify_icon(hwnd, NIM_ADD) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return Err(crate::i18n::t("无法添加托盘图标", "Failed to add the tray icon.").into());
    }
    if ready.send(Ok(hwnd.0 as usize)).is_ok() {
        unsafe {
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = DestroyWindow(hwnd);
        }
    }
    Ok(())
}

unsafe extern "system" fn tray_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let host = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const TrayHost;
        let Some(host) = host.as_ref() else {
            return DefWindowProcW(hwnd, message, wparam, lparam);
        };
        match message {
            message if message == host.taskbar_created => {
                host.notify_icon(hwnd, NIM_ADD);
            }
            WM_TRAY_CALLBACK if wparam.0 == 1 => match lparam.0 as u32 {
                WM_LBUTTONUP => (host.notify)(NativeSignal::TrayShow),
                WM_RBUTTONUP | WM_CONTEXTMENU if !host.menu_open.replace(true) => {
                    let signal = popup_menu(hwnd, &host.state);
                    host.menu_open.set(false);
                    if let Some(signal) = signal {
                        (host.notify)(signal);
                    }
                }
                _ => {}
            },
            WM_TRAY_TIP => {
                host.notify_icon(hwnd, NIM_MODIFY);
            }
            WM_ENDSESSION if wparam.0 != 0 => {
                host.state.reset_session_ending();
                (host.notify)(NativeSignal::SessionEnding);
                let _ = host.state.wait_session_ending_ack(SESSION_END_WAIT);
            }
            WM_CLOSE => {
                if host.menu_open.get() {
                    let _ = EndMenu();
                }
                let _ = DestroyWindow(hwnd);
            }
            WM_DESTROY => {
                host.notify_icon(hwnd, NIM_DELETE);
                PostQuitMessage(0);
            }
            WM_NCDESTROY => {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                return DefWindowProcW(hwnd, message, wparam, lparam);
            }
            _ => return DefWindowProcW(hwnd, message, wparam, lparam),
        }
        LRESULT(0)
    }
}

fn popup_menu(hwnd: HWND, state: &TrayState) -> Option<NativeSignal> {
    use crate::i18n::t;

    struct Popup(HMENU);
    impl Drop for Popup {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyMenu(self.0);
            }
        }
    }

    let actions = [
        (CMD_SHOW, "显示 Raptim", "Show Raptim", false),
        (
            CMD_RESTORE,
            "恢复窗口位置",
            "Restore Window Position",
            false,
        ),
        (0, "", "", false),
        (
            CMD_PAUSE_HIDE,
            "暂停自动隐藏",
            "Pause Auto-Hide",
            state.paused.load(Ordering::Relaxed),
        ),
        (
            CMD_PAUSE_PROTECTION,
            "暂停游戏勿扰",
            "Pause Game DND",
            state.bypass.load(Ordering::Relaxed),
        ),
        (0, "", "", false),
        (CMD_SETTINGS, "设置", "Settings", false),
        (0, "", "", false),
        (CMD_QUIT, "退出", "Quit", false),
    ];
    let command = unsafe {
        let menu = Popup(CreatePopupMenu().ok()?);
        for (id, zh, en, checked) in actions {
            if id == 0 {
                AppendMenuW(menu.0, MF_SEPARATOR, 0, PCWSTR::null()).ok()?;
            } else {
                let text = wide(t(zh, en));
                let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
                AppendMenuW(menu.0, flags, id as usize, PCWSTR(text.as_ptr())).ok()?;
            }
        }
        let _ = SetForegroundWindow(hwnd);
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor).ok()?;
        let command = TrackPopupMenuEx(
            menu.0,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY).0,
            cursor.x,
            cursor.y,
            hwnd,
            None,
        )
        .0 as u32;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        command
    };
    match command {
        CMD_SHOW => Some(NativeSignal::TrayShow),
        CMD_RESTORE => Some(NativeSignal::TrayRestorePosition),
        CMD_PAUSE_HIDE => Some(NativeSignal::TrayTogglePin),
        CMD_PAUSE_PROTECTION => Some(NativeSignal::TrayToggleProtectionBypass),
        CMD_SETTINGS => Some(NativeSignal::TraySettings),
        CMD_QUIT => Some(NativeSignal::TrayQuit),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn session_ending_ack_wakes_immediately_and_times_out_when_unacked() {
        let state = Arc::new(TrayState::new());
        state.reset_session_ending();
        let start = Instant::now();
        assert!(!state.wait_session_ending_ack(Duration::from_millis(30)));
        assert!(start.elapsed() >= Duration::from_millis(20));

        state.reset_session_ending();
        let notifier = Arc::clone(&state);
        let handle = thread::spawn(move || {
            thread::sleep(Duration::from_millis(25));
            notifier.ack_session_ending();
        });
        let start = Instant::now();
        assert!(state.wait_session_ending_ack(Duration::from_secs(2)));
        assert!(start.elapsed() < Duration::from_millis(500));
        handle.join().unwrap();
    }
}
