use crate::{
    launch::LaunchError,
    model::{Settings, ShowMode, Target},
    policy::{Notification, Protection, Signals, decide},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{Hash, Hasher},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    thread,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES,
        System::{Com::*, Threading::*},
        UI::{
            Accessibility::*, Controls::MARGINS, Input::KeyboardAndMouse::*, Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, PWSTR, w},
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    use windows::Win32::System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        Ole::CF_UNICODETEXT,
    };

    struct ClipboardOwner(HWND);
    impl Drop for ClipboardOwner {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }
    struct ClipboardMemory(HGLOBAL);
    impl Drop for ClipboardMemory {
        fn drop(&mut self) {
            unsafe {
                let _ = GlobalFree(Some(self.0));
            }
        }
    }

    let result = (|| -> windows::core::Result<()> {
        let text = wide(text);
        // With a null owner, EmptyClipboard leaves no owner and SetClipboardData fails.
        let owner = ClipboardOwner(unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )?
        });
        let memory = ClipboardMemory(unsafe {
            GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(text.as_slice()))?
        });
        let buffer = unsafe { GlobalLock(memory.0) }.cast::<u16>();
        if buffer.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr(), buffer, text.len());
            // The final unlock returns FALSE with ERROR_SUCCESS.
            if let Err(error) = GlobalUnlock(memory.0)
                && error.code().is_err()
            {
                return Err(error);
            }
        }

        let mut attempt = 1;
        let _clipboard = loop {
            match unsafe { OpenClipboard(Some(owner.0)) } {
                Ok(()) => break ClipboardGuard,
                Err(error) if attempt == 5 => return Err(error),
                Err(_) => {
                    attempt += 1;
                    thread::sleep(std::time::Duration::from_millis(5));
                }
            }
        };
        unsafe {
            EmptyClipboard()?;
            SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0.0)))?;
        }
        std::mem::forget(memory);
        Ok(())
    })();
    result.map_err(|error| error.to_string())
}

struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
/// An item id list the Shell allocated from the task memory allocator.
pub(super) struct Pidl(*mut Common::ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0 as *const _)) }
    }
}

/// Strongly-typed native background notifications, replacing magic integer codes `1..=21`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeSignal {
    HotkeyPressed,
    StatusMessage(String),
    TrayShow,
    TraySettings,
    TrayQuit,
    TrayRestorePosition,
    SecondaryInstanceSummon,
    FrameClockTick(u64),
    ForegroundChanged,
    TrayTogglePin,
    TrayToggleProtectionBypass,
    DisplayChanged,
    SystemThemeChanged,
    MiddleClickSummon,
    SessionEnding,
}
impl NativeSignal {
    pub fn requires_ticket(&self) -> bool {
        matches!(
            self,
            Self::HotkeyPressed
                | Self::TrayShow
                | Self::TraySettings
                | Self::TrayRestorePosition
                | Self::SecondaryInstanceSummon
                | Self::MiddleClickSummon
        )
    }
}

pub type Notify = Arc<dyn Fn(NativeSignal) + Send + Sync>;

/// What one `WaitForMultipleObjects` return means for the summon waiter. The handles are ordered
/// `[stop, event]`, so only index 0 ends the thread. Everything that is not index 1 — `WAIT_FAILED`
/// included — is retried: a waiter that exits on a transient failure takes second-instance summoning
/// down with it for the rest of the run, and nothing re-arms it.
#[derive(PartialEq, Debug)]
enum Wait {
    Stop,
    Summon,
    Retry,
}
fn classify_wait(result: WAIT_EVENT) -> Wait {
    if result == WAIT_OBJECT_0 {
        Wait::Stop
    } else if result == WAIT_EVENT(WAIT_OBJECT_0.0 + 1) {
        Wait::Summon
    } else {
        Wait::Retry
    }
}

pub struct Instance {
    _mutex: OwnedHandle,
    event: OwnedHandle,
    stop: OwnedHandle,
    waiter: Option<thread::JoinHandle<()>>,
}
impl Instance {
    /// One instance per data directory; no existing instance can be bypassed by a second writer.
    pub fn acquire(data_dir: &Path) -> Result<Option<Self>, String> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        data_dir.to_string_lossy().to_lowercase().hash(&mut hasher);
        let prefix = format!("Local\\Raptim-{:016x}", hasher.finish());
        let mutex_name = wide(&prefix);
        let event_name = wide(&format!("{prefix}-show"));
        unsafe {
            let mutex = OwnedHandle(
                CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr()))
                    .map_err(|e| e.to_string())?,
            );
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            let event = OwnedHandle(
                CreateEventW(None, false, false, PCWSTR(event_name.as_ptr()))
                    .map_err(|e| e.to_string())?,
            );
            if exists {
                SetEvent(event.0).map_err(|e| e.to_string())?;
                return Ok(None);
            }
            Ok(Some(Self {
                _mutex: mutex,
                event,
                stop: OwnedHandle(
                    CreateEventW(None, true, false, None).map_err(|e| e.to_string())?,
                ),
                waiter: None,
            }))
        }
    }
    pub fn listen(&mut self, notify: Notify) {
        if self.waiter.is_some() {
            return;
        }
        let event = self.event.0.0 as usize;
        let stop = self.stop.0.0 as usize;
        self.waiter = thread::Builder::new()
            .name("edge-instance-listener".into())
            .stack_size(128 * 1024)
            .spawn(move || unsafe {
                let handles = [HANDLE(stop as _), HANDLE(event as _)];
                loop {
                    match classify_wait(WaitForMultipleObjects(&handles, false, INFINITE)) {
                        Wait::Stop => break,
                        Wait::Summon => notify(NativeSignal::SecondaryInstanceSummon),
                        // Back off rather than spin: if a call is failing it will keep failing, and a
                        // hot loop here costs more than the summon it is waiting for.
                        Wait::Retry => thread::sleep(std::time::Duration::from_millis(50)),
                    }
                }
            })
            .ok();
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(self.stop.0);
        }
        if let Some(worker) = self.waiter.take() {
            let _ = worker.join();
        }
    }
}

struct ComGuard;
impl ComGuard {
    fn new() -> Result<Self, String> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .map_err(|e| e.to_string())?;
        }
        Ok(Self)
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

/// The window state the Shell should start the target in. Lives here so `model.rs`
/// never has to name a Win32 type.
fn show_cmd(mode: ShowMode) -> SHOW_WINDOW_CMD {
    match mode {
        ShowMode::Normal => SW_SHOWNORMAL,
        ShowMode::Maximized => SW_SHOWMAXIMIZED,
        ShowMode::Minimized => SW_SHOWMINIMIZED,
    }
}

/// When a program entry leaves `working_dir` empty (or points to a non-existent path after
/// expanding `%VAR%` placeholders), fall back to its own parent directory (if it exists) rather
/// than letting `ShellExecuteExW` drop the working directory to `C:\` or inherit Raptim's CWD.
fn effective_working_dir(path: &str, working_dir: &str) -> String {
    let trimmed = working_dir.trim().trim_matches('"').trim();
    if !trimmed.is_empty() {
        let expanded = shell_actions::expand_env_vars(trimmed);
        let candidate = expanded.trim();
        if !candidate.is_empty() && Path::new(candidate).is_dir() {
            return candidate.to_string();
        }
        // Recover legacy DB entries where an unexpanded `%VAR%` working_dir was previously
        // resolved as relative against `data_dir` (e.g. `<data_dir>\%HOMEDRIVE%%HOMEPATH%`).
        if let Some(pos) = trimmed.find("\\%").or_else(|| trimmed.find("/%")) {
            let recovered = shell_actions::expand_env_vars(&trimmed[pos + 1..]);
            let recovered = recovered.trim();
            if !recovered.is_empty() && Path::new(recovered).is_dir() {
                return recovered.to_string();
            }
        }
    }
    Path::new(path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty() && parent.is_dir())
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn sanitized_url_for_shell(raw: &str) -> Result<String, LaunchError> {
    if raw
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '<' | '>' | '\\'))
    {
        return Err(LaunchError::Invalid(
            crate::i18n::t("网址格式无效", "Invalid URL.").into(),
        ));
    }
    let parsed = crate::url_norm::Url::parse(raw)
        .map_err(|_| LaunchError::Invalid(crate::i18n::t("网址格式无效", "Invalid URL.").into()))?;
    if !matches!(parsed.scheme(), "http" | "https") || !parsed.has_host() {
        return Err(LaunchError::Invalid(
            crate::i18n::t(
                "网址仅支持 http:// 或 https://",
                "URL must use http:// or https://.",
            )
            .into(),
        ));
    }
    Ok(parsed.into())
}

/// Run on a worker thread: Shell extensions and unavailable network paths must not block UI.
pub fn launch(target: &Target) -> Result<(), LaunchError> {
    launch_with_cursor_screen(target, cursor(), false, &[])
}

#[link(name = "user32")]
unsafe extern "system" {
    fn LockWorkStation() -> i32;
}

#[link(name = "powrprof")]
unsafe extern "system" {
    fn SetSuspendState(hibernate: u8, force_critical: u8, disable_wake_event: u8) -> u8;
}

fn keyboard_input(vk: u16, key_up: bool) -> INPUT {
    let mut flags = if key_up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    if crate::hotkey::is_extended_vk(u32::from(vk)) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn wait_for_focus_and_keys_release() {
    let my_pid = unsafe { GetCurrentProcessId() };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
    while std::time::Instant::now() < deadline {
        let fg = unsafe { GetForegroundWindow() };
        let mut fg_pid = 0u32;
        if !fg.0.is_null() {
            unsafe {
                GetWindowThreadProcessId(fg, Some(&mut fg_pid));
            }
        }
        if fg.0.is_null() || fg_pid != my_pid {
            break;
        }
        thread::sleep(std::time::Duration::from_millis(10));
    }
    let key_deadline = std::time::Instant::now() + std::time::Duration::from_millis(260);
    let watched = [
        VK_LBUTTON, VK_RBUTTON, VK_RETURN, VK_SPACE, VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN,
        VK_RWIN,
    ];
    while std::time::Instant::now() < key_deadline {
        let any_down = watched
            .iter()
            .any(|vk| unsafe { (GetAsyncKeyState(i32::from(vk.0)) as u16 & 0x8000) != 0 });
        if !any_down {
            break;
        }
        thread::sleep(std::time::Duration::from_millis(10));
    }
    thread::sleep(std::time::Duration::from_millis(25));
}

fn send_shortcut_inputs(shortcut: &crate::hotkey::Shortcut) -> Result<(), LaunchError> {
    let mut mods = Vec::with_capacity(4);
    if shortcut.modifiers & 2 != 0 {
        mods.push(VK_CONTROL.0);
    }
    if shortcut.modifiers & 1 != 0 {
        mods.push(VK_MENU.0);
    }
    if shortcut.modifiers & 4 != 0 {
        mods.push(VK_SHIFT.0);
    }
    if shortcut.modifiers & 8 != 0 {
        mods.push(VK_LWIN.0);
    }
    let mut inputs = Vec::with_capacity(mods.len() * 2 + 2);
    for &m in &mods {
        inputs.push(keyboard_input(m, false));
    }
    inputs.push(keyboard_input(shortcut.key as u16, false));
    inputs.push(keyboard_input(shortcut.key as u16, true));
    for &m in mods.iter().rev() {
        inputs.push(keyboard_input(m, true));
    }
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        Err(LaunchError::Other(
            crate::i18n::t(
                "模拟快捷键被系统阻止（可能受目标窗口权限隔离限制）",
                "Simulated keystroke was blocked by Windows (possibly UIPI).",
            )
            .into(),
        ))
    } else {
        Ok(())
    }
}

fn send_keystroke_target(keys: &str, check_uipi: bool) -> Result<(), LaunchError> {
    let shortcut = crate::hotkey::parse_keystroke(keys).map_err(LaunchError::Invalid)?;
    wait_for_focus_and_keys_release();
    let is_global_shell_or_media =
        (shortcut.modifiers & 8 != 0) || matches!(shortcut.key, 0x5b | 0x2c | 0xad..=0xb3);
    if !is_global_shell_or_media {
        let fg = unsafe { GetForegroundWindow() };
        if !fg.0.is_null() {
            let mut fg_pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(fg, Some(&mut fg_pid));
            }
            let my_pid = unsafe { GetCurrentProcessId() };
            if fg_pid != 0 && fg_pid == my_pid {
                return Err(LaunchError::Other(
                    crate::i18n::t(
                        "当前焦点仍停留在 Raptim 窗口，已取消发送快捷键",
                        "Raptim still has foreground focus; simulated keystroke was cancelled.",
                    )
                    .into(),
                ));
            }
            if check_uipi && fg_pid != 0 && mouse_hook::is_target_elevated_for_uipi(fg_pid) {
                return Err(LaunchError::Other(
                    crate::i18n::t(
                        "目标窗口以管理员身份运行，受 Windows 权限隔离限制无法发送快捷键",
                        "Target window is elevated; Windows UIPI blocks simulated keystrokes.",
                    )
                    .into(),
                ));
            }
        }
    }
    send_shortcut_inputs(&shortcut)
}

fn shell_open(
    file: &str,
    params: &str,
    show: SHOW_WINDOW_CMD,
    monitor: HMONITOR,
) -> Result<(), LaunchError> {
    let file_w = wide(file);
    let params_w = wide(params);
    let mut f_mask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
    if !monitor.is_invalid() {
        f_mask |= SEE_MASK_HMONITOR;
    }
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: f_mask,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file_w.as_ptr()),
        lpParameters: if params.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(params_w.as_ptr())
        },
        nShow: show.0,
        Anonymous: if monitor.is_invalid() {
            Default::default()
        } else {
            SHELLEXECUTEINFOW_0 {
                hMonitor: HANDLE(monitor.0),
            }
        },
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info)
            .map_err(|e| LaunchError::from_os_error(e.code().0 as u32 & 0xffff))?;
    }
    Ok(())
}

fn execute_system_action(
    action: crate::model::SystemAction,
    monitor: HMONITOR,
) -> Result<(), LaunchError> {
    use crate::model::SystemAction;
    match action {
        SystemAction::ShowDesktop => send_keystroke_target("Win+D", false),
        SystemAction::TaskView => send_keystroke_target("Win+Tab", false),
        SystemAction::Screenshot => {
            wait_for_focus_and_keys_release();
            shell_open("ms-screenclip:", "", SW_SHOWNORMAL, monitor)
        }
        SystemAction::ClipboardHistory => send_keystroke_target("Win+V", false),
        SystemAction::EmojiPanel => send_keystroke_target("Win+.", false),
        SystemAction::LockScreen => {
            let ok = unsafe { LockWorkStation() != 0 };
            if ok {
                Ok(())
            } else {
                Err(LaunchError::Other(
                    crate::i18n::t("无法锁定屏幕", "Failed to lock screen.").into(),
                ))
            }
        }
        SystemAction::ScreenOff => {
            wait_for_focus_and_keys_release();
            thread::sleep(std::time::Duration::from_millis(160));
            unsafe {
                let _ = PostMessageW(
                    Some(HWND_BROADCAST),
                    WM_SYSCOMMAND,
                    WPARAM(SC_MONITORPOWER as usize),
                    LPARAM(2),
                );
            }
            Ok(())
        }
        SystemAction::Sleep => {
            let ok = unsafe { SetSuspendState(0, 0, 0) != 0 };
            if ok {
                Ok(())
            } else {
                Err(LaunchError::Other(
                    crate::i18n::t("无法进入睡眠状态", "Failed to enter sleep mode.").into(),
                ))
            }
        }
        SystemAction::Hibernate => {
            let ok = unsafe { SetSuspendState(1, 0, 0) != 0 };
            if ok {
                Ok(())
            } else {
                Err(LaunchError::Other(
                    crate::i18n::t(
                        "无法进入休眠状态（请确认系统已启用休眠）",
                        "Failed to hibernate (ensure hibernation is enabled in Windows).",
                    )
                    .into(),
                ))
            }
        }
        SystemAction::SignOut => shell_open("shutdown.exe", "/l", SW_HIDE, monitor),
        SystemAction::Restart => shell_open("shutdown.exe", "/r /t 0", SW_HIDE, monitor),
        SystemAction::Shutdown => shell_open("shutdown.exe", "/s /t 0", SW_HIDE, monitor),
        SystemAction::VolumeMute => send_shortcut_inputs(&crate::hotkey::Shortcut {
            modifiers: 0,
            key: u32::from(VK_VOLUME_MUTE.0),
            label: String::new(),
        }),
        SystemAction::VolumeUp => send_shortcut_inputs(&crate::hotkey::Shortcut {
            modifiers: 0,
            key: u32::from(VK_VOLUME_UP.0),
            label: String::new(),
        }),
        SystemAction::VolumeDown => send_shortcut_inputs(&crate::hotkey::Shortcut {
            modifiers: 0,
            key: u32::from(VK_VOLUME_DOWN.0),
            label: String::new(),
        }),
        SystemAction::MediaPlayPause => send_shortcut_inputs(&crate::hotkey::Shortcut {
            modifiers: 0,
            key: u32::from(VK_MEDIA_PLAY_PAUSE.0),
            label: String::new(),
        }),
        SystemAction::MediaNext => send_shortcut_inputs(&crate::hotkey::Shortcut {
            modifiers: 0,
            key: u32::from(VK_MEDIA_NEXT_TRACK.0),
            label: String::new(),
        }),
        SystemAction::MediaPrev => send_shortcut_inputs(&crate::hotkey::Shortcut {
            modifiers: 0,
            key: u32::from(VK_MEDIA_PREV_TRACK.0),
            label: String::new(),
        }),
        SystemAction::FileExplorer => shell_open("explorer.exe", "", SW_SHOWNORMAL, monitor),
        SystemAction::RecycleBin => shell_open(
            "explorer.exe",
            "shell:RecycleBinFolder",
            SW_SHOWNORMAL,
            monitor,
        ),
        SystemAction::EmptyRecycleBin => {
            // Standard confirmation + progress dialog (flags = 0); already-empty returns E_UNEXPECTED.
            let hr = unsafe { SHEmptyRecycleBinW(None, None, 0) };
            match hr {
                Ok(()) => Ok(()),
                Err(e) if e.code() == windows::Win32::Foundation::E_UNEXPECTED => Ok(()),
                Err(e) => Err(LaunchError::Other(e.message())),
            }
        }
        SystemAction::TaskManager => shell_open("taskmgr.exe", "", SW_SHOWNORMAL, monitor),
        SystemAction::Calculator => shell_open("calc.exe", "", SW_SHOWNORMAL, monitor),
        SystemAction::Notepad => shell_open("notepad.exe", "", SW_SHOWNORMAL, monitor),
        SystemAction::CommandPrompt => shell_open("cmd.exe", "", SW_SHOWNORMAL, monitor),
        SystemAction::PowerShell => shell_open("powershell.exe", "", SW_SHOWNORMAL, monitor),
        SystemAction::RemoteDesktop => shell_open("mstsc.exe", "", SW_SHOWNORMAL, monitor),
        SystemAction::OnScreenKeyboard => shell_open("osk.exe", "", SW_SHOWNORMAL, monitor),
        SystemAction::Magnifier => shell_open("magnify.exe", "", SW_SHOWNORMAL, monitor),
        SystemAction::WindowsSettings => shell_open("ms-settings:", "", SW_SHOWNORMAL, monitor),
        SystemAction::ControlPanel => shell_open("control.exe", "", SW_SHOWNORMAL, monitor),
        SystemAction::NetworkSettings => {
            shell_open("ms-settings:network", "", SW_SHOWNORMAL, monitor)
        }
        SystemAction::BluetoothSettings => {
            shell_open("ms-settings:bluetooth", "", SW_SHOWNORMAL, monitor)
        }
        SystemAction::SoundSettings => shell_open("ms-settings:sound", "", SW_SHOWNORMAL, monitor),
        SystemAction::DisplaySettings => {
            shell_open("ms-settings:display", "", SW_SHOWNORMAL, monitor)
        }
        SystemAction::PowerSettings => {
            shell_open("ms-settings:powersleep", "", SW_SHOWNORMAL, monitor)
        }
        SystemAction::AppsSettings => {
            shell_open("ms-settings:appsfeatures", "", SW_SHOWNORMAL, monitor)
        }
        SystemAction::StartupApps => {
            shell_open("ms-settings:startupapps", "", SW_SHOWNORMAL, monitor)
        }
        SystemAction::DeviceManager => shell_open("devmgmt.msc", "", SW_SHOWNORMAL, monitor),
        SystemAction::Services => shell_open("services.msc", "", SW_SHOWNORMAL, monitor),
        SystemAction::DiskCleanup => shell_open("cleanmgr.exe", "", SW_SHOWNORMAL, monitor),
        SystemAction::RegistryEditor => shell_open("regedit.exe", "", SW_SHOWNORMAL, monitor),
    }
}

/// Launches `target` with native `SEE_MASK_HMONITOR` pointing to `cursor_point`'s display,
/// and when `relocate` is enabled, monitors briefly for the new top-level window to move it
/// onto that display if the target ignored the shell hint.
pub fn launch_with_cursor_screen(
    target: &Target,
    cursor_point: (i32, i32),
    relocate: bool,
    protected_apps: &[String],
) -> Result<(), LaunchError> {
    target
        .validate()
        .map_err(|e| LaunchError::Invalid(e.to_string()))?;
    let _com = ComGuard::new().map_err(|e| {
        LaunchError::Other(format!(
            "{}{e}",
            crate::i18n::t("COM 初始化失败：", "COM initialization failed: ")
        ))
    })?;
    unsafe {
        let monitor = MonitorFromPoint(
            POINT {
                x: cursor_point.0,
                y: cursor_point.1,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        if let Target::SystemAction { action } = target {
            return execute_system_action(*action, monitor);
        }
        if let Target::Keystroke { keys } = target {
            return send_keystroke_target(keys, true);
        }
        let should_relocate =
            relocate && !monitor.is_invalid() && launch_monitor::can_relocate(target);
        let snapshot_hint = should_relocate.then(|| {
            (
                launch_monitor::snapshot_visible_windows(),
                launch_monitor::LaunchMatchHint::from_target(target),
            )
        });
        if let Target::App { aumid } = target {
            let manager: IApplicationActivationManager =
                CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)
                    .map_err(|e| {
                        LaunchError::Other(format!(
                            "{}{e}",
                            crate::i18n::t(
                                "无法创建应用激活器：",
                                "Failed to create app activator: "
                            )
                        ))
                    })?;
            let app = wide(aumid);
            // ActivateApplication reports catalog problems as facility-bearing HRESULTs whose
            // low word collides with unrelated Win32 codes, so classify it as its own case.
            let pid = manager
                .ActivateApplication(PCWSTR(app.as_ptr()), w!(""), AO_NONE)
                .map_err(|_| LaunchError::AppNotInstalled)?;
            if let Some((snapshot, hint)) = snapshot_hint {
                launch_monitor::spawn_relocate_watcher(
                    monitor,
                    snapshot,
                    (pid != 0).then_some(pid),
                    hint,
                    protected_apps.to_vec(),
                );
            }
            return Ok(());
        }
        let target_string = if let Target::Url { url } = target {
            wide(&sanitized_url_for_shell(url)?)
        } else {
            wide(target.value())
        };
        let (arguments, directory, elevated, shown) = match target {
            Target::Program {
                path,
                arguments,
                working_dir,
                elevated,
                show,
            } => (
                wide(arguments),
                wide(&effective_working_dir(path, working_dir)),
                *elevated,
                show_cmd(*show),
            ),
            Target::Shortcut { show, .. } => (wide(""), wide(""), false, show_cmd(*show)),
            _ => (wide(""), wide(""), false, show_cmd(ShowMode::Normal)),
        };
        let mut f_mask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        if !monitor.is_invalid() {
            f_mask |= SEE_MASK_HMONITOR;
        }
        if should_relocate {
            f_mask |= SEE_MASK_NOCLOSEPROCESS;
        }
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: f_mask,
            lpVerb: if elevated { w!("runas") } else { w!("open") },
            lpFile: PCWSTR(target_string.as_ptr()),
            lpParameters: if arguments.len() > 1 {
                PCWSTR(arguments.as_ptr())
            } else {
                PCWSTR::null()
            },
            lpDirectory: if directory.len() > 1 {
                PCWSTR(directory.as_ptr())
            } else {
                PCWSTR::null()
            },
            nShow: shown.0,
            Anonymous: if monitor.is_invalid() {
                Default::default()
            } else {
                SHELLEXECUTEINFOW_0 {
                    hMonitor: HANDLE(monitor.0),
                }
            },
            ..Default::default()
        };
        ShellExecuteExW(&mut info)
            .map_err(|e| LaunchError::from_os_error(e.code().0 as u32 & 0xffff))?;
        let process = (!info.hProcess.is_invalid()).then(|| OwnedHandle(info.hProcess));
        if let Some((snapshot, hint)) = snapshot_hint {
            let pid = process
                .as_ref()
                .map(|handle| GetProcessId(handle.0))
                .filter(|&pid| pid != 0);
            launch_monitor::spawn_relocate_watcher(
                monitor,
                snapshot,
                pid,
                hint,
                protected_apps.to_vec(),
            );
        }
        Ok(())
    }
}

/// Opaque Win32 `HWND` value (`0` represents a missing or unready handle).
pub type NativeWindow = isize;

#[inline]
pub(super) fn hwnd_from_native(window: NativeWindow) -> Option<HWND> {
    (window != 0).then_some(HWND(window as *mut core::ffi::c_void))
}

fn child_insert_after(parent_topmost: bool, child_topmost: bool) -> HWND {
    match (parent_topmost, child_topmost) {
        (true, _) => HWND_TOPMOST,
        (false, true) => HWND_NOTOPMOST,
        // `HWND_NOTOPMOST` is a no-op when the child is already non-topmost, so
        // `HWND_TOP` is required to raise it above its non-topmost owner.
        (false, false) => HWND_TOP,
    }
}

pub fn set_owner(child: NativeWindow, parent: NativeWindow) {
    let (Some(owner), Some(child_hwnd)) = (hwnd_from_native(parent), hwnd_from_native(child))
    else {
        return;
    };
    unsafe {
        SetWindowLongPtrW(child_hwnd, GWLP_HWNDPARENT, owner.0 as isize);
        let pinned = GetWindowLongPtrW(owner, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
        let child_pinned =
            GetWindowLongPtrW(child_hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
        let _ = SetWindowPos(
            child_hwnd,
            Some(child_insert_after(pinned, child_pinned)),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Attempts direct Win32 foreground activation; returns `false` when the caller should fall
/// back to a toolkit-specific focus path.
pub fn focus(window: NativeWindow) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        // Prefer direct foreground activation when Windows already permits it (e.g.
        // WM_HOTKEY / tray click), avoiding synthetic Alt SendInput fallbacks.
        GetForegroundWindow() == hwnd || SetForegroundWindow(hwnd).as_bool()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsDirty {
    Full,
    Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PendingPaint {
    Partial(RECT),
    Full,
}

thread_local! {
    static OS_DIRTY: RefCell<HashMap<isize, PendingPaint>> = RefCell::new(HashMap::new());
}

fn merge_pending_rect(existing: Option<PendingPaint>, rect: RECT) -> Option<PendingPaint> {
    if rect.right <= rect.left || rect.bottom <= rect.top {
        return existing;
    }
    Some(match existing {
        Some(PendingPaint::Full) => PendingPaint::Full,
        Some(PendingPaint::Partial(prev)) => PendingPaint::Partial(RECT {
            left: prev.left.min(rect.left),
            top: prev.top.min(rect.top),
            right: prev.right.max(rect.right),
            bottom: prev.bottom.max(rect.bottom),
        }),
        None => PendingPaint::Partial(rect),
    })
}

fn record_os_dirty_full(hwnd: HWND) {
    OS_DIRTY.with(|map| {
        map.borrow_mut().insert(hwnd.0 as isize, PendingPaint::Full);
    });
}

fn record_os_dirty_rect(hwnd: HWND, rect: RECT) {
    OS_DIRTY.with(|map| {
        let mut map = map.borrow_mut();
        let current = map.get(&(hwnd.0 as isize)).copied();
        if let Some(next) = merge_pending_rect(current, rect) {
            map.insert(hwnd.0 as isize, next);
        }
    });
}

fn remove_os_dirty(hwnd: HWND) {
    OS_DIRTY.with(|map| {
        map.borrow_mut().remove(&(hwnd.0 as isize));
    });
}

pub fn is_native_visible(window: NativeWindow) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd).as_bool() })
}

pub fn ensure_shown_no_activate(window: NativeWindow) {
    if let Some(hwnd) = hwnd_from_native(window) {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_SHOWNA);
            }
        }
    }
}

pub fn surface_paintable(window: NativeWindow, size: (u32, u32)) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    let visible =
        unsafe { IsWindowVisible(hwnd).as_bool() && prop_value(hwnd, w!("Raptim.Cloaked")) == 0 };
    visible && size.0 > 0 && size.1 > 0
}

pub fn mark_os_dirty_full(window: NativeWindow) {
    if let Some(hwnd) = hwnd_from_native(window) {
        record_os_dirty_full(hwnd);
    }
}

pub fn clear_os_dirty(window: NativeWindow) {
    if let Some(hwnd) = hwnd_from_native(window) {
        remove_os_dirty(hwnd);
    }
}

pub fn take_os_dirty(window: NativeWindow, size: (u32, u32)) -> Option<OsDirty> {
    if !surface_paintable(window, size) {
        return None;
    }
    let hwnd = hwnd_from_native(window)?;
    let pending = OS_DIRTY.with(|map| map.borrow_mut().remove(&(hwnd.0 as isize)))?;
    Some(match pending {
        PendingPaint::Full => OsDirty::Full,
        PendingPaint::Partial(r) => OsDirty::Rect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        },
    })
}

/// Computes the physical screen position that centers a child of `child_size` on `parent`'s
/// monitor, including negative monitor origins.
pub fn centered_child_position(parent: NativeWindow, child_size: (i32, i32)) -> Option<(i32, i32)> {
    let (parent_rect, work) = geometry(parent)?;
    Some(crate::windowing::centered_position(
        parent_rect,
        child_size,
        work,
    ))
}

pub fn os_scale_factor(window: NativeWindow) -> Option<f32> {
    let hwnd = hwnd_from_native(window)?;
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
    (dpi > 0).then(|| dpi as f32 / 96.0)
}

pub fn set_bounds(window: NativeWindow, rect: crate::windowing::Rect) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    let width = rect.width.max(1);
    let height = rect.height.max(1);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            rect.x,
            rect.y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    true
}

pub fn set_size_no_activate(window: NativeWindow, width: i32, height: i32) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    let width = width.max(1);
    let height = height.max(1);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            width,
            height,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    true
}

pub fn restore_position(window: NativeWindow) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    let Some((width, height)) = rect_size(hwnd) else {
        return;
    };
    unsafe {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
        {
            return;
        }
        let rect = info.rcWork;
        let x = rect.left + ((rect.right - rect.left - width as i32) / 2).max(0);
        let y = rect.top + ((rect.bottom - rect.top - height as i32) / 2).max(0);
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn cursor() -> (i32, i32) {
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        (p.x, p.y)
    }
}
pub fn mouse_down() -> bool {
    unsafe {
        let primary = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        GetAsyncKeyState(i32::from(primary.0)) < 0
    }
}
pub fn any_mouse_button_down() -> bool {
    unsafe {
        [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
            .into_iter()
            .any(|vk| (GetAsyncKeyState(i32::from(vk.0)) as u16 & 0x8000) != 0)
    }
}
pub fn has_mouse_capture(window: NativeWindow) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| unsafe { GetCapture() == hwnd })
}
pub fn key_modifiers() -> u32 {
    unsafe {
        let mut flags = 0;
        for (key, bit) in [
            (VK_CONTROL, 2),
            (VK_MENU, 1),
            (VK_SHIFT, 4),
            (VK_LWIN, 8),
            (VK_RWIN, 8),
        ] {
            if GetKeyState(key.0 as i32) < 0 {
                flags |= bit;
            }
        }
        flags
    }
}
pub fn native_ready(window: NativeWindow) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| unsafe { IsWindow(Some(hwnd)).as_bool() })
}
/// Frame bookkeeping, kept in window properties. A property dies with its HWND, so a recreated
/// window invalidates every "already applied" answer by itself and no global cache can go stale.
unsafe fn prop_value(hwnd: HWND, name: PCWSTR) -> usize {
    unsafe { GetPropW(hwnd, name).0 as usize }
}
unsafe fn set_prop_value(hwnd: HWND, name: PCWSTR, value: usize) {
    unsafe {
        let _ = SetPropW(hwnd, name, Some(HANDLE(value as _)));
    }
}
/// Take the window shape back from our own region and hand it to the compositor. Only ever
/// touches a window we actually gave a region to: `SetWindowRgn` rebuilds the frame, so calling it
/// on a window that already has none is what makes corners and shadows jump.
unsafe fn clear_region(hwnd: HWND) {
    unsafe {
        if prop_value(hwnd, w!("Raptim.Region")) != 0 {
            set_prop_value(hwnd, w!("Raptim.Region"), 0);
            let _ = SetWindowRgn(hwnd, None, true);
        }
    }
}

/// Outer size in physical pixels, or None once the native handle is gone.
fn rect_size(hwnd: HWND) -> Option<(u32, u32)> {
    unsafe {
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).ok().map(|_| {
            (
                (rect.right - rect.left) as u32,
                (rect.bottom - rect.top) as u32,
            )
        })
    }
}
pub fn outer_size_of(window: NativeWindow) -> Option<(u32, u32)> {
    hwnd_from_native(window).and_then(rect_size)
}

/// Runs `show` while `WS_EX_NOACTIVATE` is temporarily applied to `window`, then restores
/// the original extended style.
pub fn with_no_activate<T>(window: NativeWindow, show: impl FnOnce() -> T) -> Option<T> {
    let hwnd = hwnd_from_native(window)?;
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize);
        let result = show();
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        Some(result)
    }
}

/// Restore an existing hidden edge window without activating it or revealing
/// its expanded rectangle. Geometry and clipping must be prepared beforehand.
pub fn show_without_activation(window: NativeWindow) {
    let _ = with_no_activate(window, || ensure_shown_no_activate(window));
}
// Suppress the legacy non-client renderer while retaining the sizing style
// DWM requires for a composited outline. Never add WS_CAPTION to a Slint window.
struct LauncherDrag {
    cursor: POINT,
    origin: POINT,
    threshold: i32,
    active: bool,
}
unsafe fn clear_launcher_drag(hwnd: HWND) {
    unsafe {
        let pointer =
            RemovePropW(hwnd, w!("Raptim.Drag")).unwrap_or_default().0 as *mut LauncherDrag;
        if !pointer.is_null() {
            drop(Box::from_raw(pointer));
        }
    }
}
/// Capture pointer movement without entering Windows' SC_MOVE / Aero Snap loop.
/// Waits until movement exceeds `threshold_px` before moving the HWND so clicking the
/// title bar never detaches or nudges a docked window.
pub fn begin_launcher_drag(window: NativeWindow, threshold_px: i32) {
    // show() before the event loop can precede creation of the HWND. Never
    // assume the startup decoration call installed the launcher message path.
    ensure_launcher(window);
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        clear_launcher_drag(hwnd);
        let _ = RemovePropW(hwnd, w!("Raptim.DragMoved"));
        let mut cursor = POINT::default();
        let mut rect = RECT::default();
        if GetCursorPos(&mut cursor).is_err() || GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        let pointer = Box::into_raw(Box::new(LauncherDrag {
            cursor,
            origin: POINT {
                x: rect.left,
                y: rect.top,
            },
            threshold: threshold_px.max(1),
            active: false,
        }));
        if SetPropW(hwnd, w!("Raptim.Drag"), Some(HANDLE(pointer as _))).is_err() {
            drop(Box::from_raw(pointer));
            return;
        }
        // The toolkit usually owns capture already after the left-button press.
        // Reacquiring it can send WM_CAPTURECHANGED with this same HWND.
        if GetCapture() != hwnd {
            SetCapture(hwnd);
        }
    }
}
pub fn is_launcher_drag_active(window: NativeWindow) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        let pointer = GetPropW(hwnd, w!("Raptim.Drag")).0 as *const LauncherDrag;
        !pointer.is_null() && (*pointer).active
    }
}
/// Returns `true` (and resets the flag) if `frame_proc` moved the HWND during the current
/// or just-finished launcher drag, allowing the UI loop to run the active-drag release path
/// even when LMB was released before `DragState::Pending -> Active` ticked.
pub fn take_drag_moved(window: NativeWindow) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        let moved = prop_value(hwnd, w!("Raptim.DragMoved")) != 0;
        if moved {
            let _ = RemovePropW(hwnd, w!("Raptim.DragMoved"));
        }
        moved
    }
}
pub fn reanchor_launcher_drag(window: NativeWindow) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        let pointer = GetPropW(hwnd, w!("Raptim.Drag")).0 as *mut LauncherDrag;
        if !pointer.is_null() {
            let mut cursor = POINT::default();
            let mut rect = RECT::default();
            if GetCursorPos(&mut cursor).is_ok() && GetWindowRect(hwnd, &mut rect).is_ok() {
                (*pointer).cursor = cursor;
                (*pointer).origin = POINT {
                    x: rect.left,
                    y: rect.top,
                };
                (*pointer).active = true;
            }
        }
    }
}
pub fn cancel_launcher_drag(window: NativeWindow) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        if !GetPropW(hwnd, w!("Raptim.Drag")).is_invalid() {
            clear_launcher_drag(hwnd);
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
        }
    }
}
fn resize_mask_for_hwnd(hwnd: HWND) -> u8 {
    unsafe {
        let raw = prop_value(hwnd, w!("Raptim.ResizeMask"));
        if raw == 0 {
            crate::docking::RESIZE_ALL
        } else {
            (raw - 1) as u8
        }
    }
}

fn hwnd_os_scale(hwnd: HWND) -> f32 {
    unsafe {
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd);
        if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 }
    }
}

fn resize_hit_for_hwnd(
    hwnd: HWND,
    point: (i32, i32),
    allowed_mask: u8,
) -> Option<crate::docking::ResizeHit> {
    let mut r = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut r) }.is_err() {
        return None;
    }
    let rect = crate::windowing::Rect {
        x: r.left,
        y: r.top,
        width: r.right - r.left,
        height: r.bottom - r.top,
    };
    if !crate::docking::contains(rect, point) {
        return None;
    }
    if allowed_mask == 0 {
        return Some(crate::docking::ResizeHit::Client);
    }
    let os_scale = hwnd_os_scale(hwnd);
    Some(crate::docking::resize_hit_test(
        rect,
        point,
        crate::docking::resize_border_px(os_scale),
        crate::docking::resize_top_border_px(os_scale),
        crate::docking::resize_corner_px(os_scale),
        allowed_mask,
    ))
}

pub fn set_resize_edges(window: NativeWindow, allowed_mask: u8) {
    if let Some(hwnd) = hwnd_from_native(window) {
        unsafe {
            set_prop_value(hwnd, w!("Raptim.ResizeMask"), usize::from(allowed_mask) + 1);
        }
    }
}

pub fn is_sizing(window: NativeWindow) -> bool {
    hwnd_from_native(window)
        .is_some_and(|hwnd| unsafe { prop_value(hwnd, w!("Raptim.Sizing")) != 0 })
}

pub fn take_sized(window: NativeWindow) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        if prop_value(hwnd, w!("Raptim.Sized")) == 0 {
            return false;
        }
        set_prop_value(hwnd, w!("Raptim.Sized"), 0);
        true
    }
}

pub fn cursor_on_resize_border(window: NativeWindow, cursor: (i32, i32), allowed_mask: u8) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| {
        matches!(
            resize_hit_for_hwnd(hwnd, cursor, allowed_mask),
            Some(hit) if hit != crate::docking::ResizeHit::Client
        )
    })
}

unsafe extern "system" fn frame_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        let launcher = !GetPropW(hwnd, w!("Raptim.Launcher")).is_invalid();
        if launcher {
            match message {
                WM_SYSCOMMAND if matches!(wparam.0 as u32 & 0xfff0, SC_MAXIMIZE | SC_MOVE) => {
                    return LRESULT(0);
                }
                WM_NCLBUTTONDBLCLK if matches!(wparam.0 as u32, HTCAPTION | HTTOP | HTBOTTOM) => {
                    return LRESULT(0);
                }
                WM_MOUSEMOVE => {
                    let pointer = GetPropW(hwnd, w!("Raptim.Drag")).0 as *mut LauncherDrag;
                    if !pointer.is_null() {
                        let drag = &mut *pointer;
                        let mut cursor = POINT::default();
                        if GetCursorPos(&mut cursor).is_ok() {
                            if !drag.active
                                && crate::docking::exceeded_drag_threshold(
                                    (drag.cursor.x, drag.cursor.y),
                                    (cursor.x, cursor.y),
                                    drag.threshold,
                                )
                            {
                                drag.active = true;
                            }
                            if drag.active {
                                let _ = SetWindowPos(
                                    hwnd,
                                    None,
                                    drag.origin.x + cursor.x - drag.cursor.x,
                                    drag.origin.y + cursor.y - drag.cursor.y,
                                    0,
                                    0,
                                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                                );
                                set_prop_value(hwnd, w!("Raptim.DragMoved"), 1);
                            }
                        }
                        return LRESULT(0);
                    }
                }
                WM_LBUTTONUP | WM_MBUTTONUP | WM_CANCELMODE => {
                    if !GetPropW(hwnd, w!("Raptim.Drag")).is_invalid() {
                        clear_launcher_drag(hwnd);
                        let _ = ReleaseCapture();
                        // Winit/Slint must also see the release to reset their
                        // press/capture counters for the next drag or click.
                    }
                }
                WM_CAPTURECHANGED if lparam.0 != hwnd.0 as isize => clear_launcher_drag(hwnd),
                _ => {}
            }
        }
        match message {
            WM_NCCALCSIZE | WM_NCPAINT => LRESULT(0),
            // Forward WM_NCACTIVATE to winit so WindowState::is_active updates (needed for
            // WindowEvent::Focused, Window::has_focus(), and blinking text carets), while
            // passing LPARAM(-1) so DefWindowProcW skips non-client frame repainting.
            WM_NCACTIVATE => DefSubclassProc(hwnd, message, wparam, LPARAM(-1)),
            WM_ERASEBKGND => LRESULT(1),
            WM_ENTERSIZEMOVE => {
                set_prop_value(hwnd, w!("Raptim.Sizing"), 1);
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_EXITSIZEMOVE => {
                set_prop_value(hwnd, w!("Raptim.Sizing"), 0);
                set_prop_value(hwnd, w!("Raptim.Sized"), 1);
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_SIZE
                if prop_value(hwnd, w!("Raptim.Sizing")) != 0
                    && prop_value(hwnd, w!("Raptim.EdgeClip")) == 2 =>
            {
                let res = DefSubclassProc(hwnd, message, wparam, lparam);
                if let Some((_, work)) = geometry(hwnd.0 as NativeWindow) {
                    clip_to_work_area(hwnd, work, 0.0);
                }
                res
            }
            WM_NCHITTEST => {
                if launcher && !GetPropW(hwnd, w!("Raptim.Drag")).is_invalid() {
                    return LRESULT(HTCLIENT as isize);
                }
                let x = (lparam.0 & 0xffff) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
                match resize_hit_for_hwnd(hwnd, (x, y), resize_mask_for_hwnd(hwnd)) {
                    Some(crate::docking::ResizeHit::Client) => LRESULT(HTCLIENT as isize),
                    Some(crate::docking::ResizeHit::Left) => LRESULT(HTLEFT as isize),
                    Some(crate::docking::ResizeHit::Right) => LRESULT(HTRIGHT as isize),
                    Some(crate::docking::ResizeHit::Top) => LRESULT(HTTOP as isize),
                    Some(crate::docking::ResizeHit::Bottom) => LRESULT(HTBOTTOM as isize),
                    Some(crate::docking::ResizeHit::TopLeft) => LRESULT(HTTOPLEFT as isize),
                    Some(crate::docking::ResizeHit::TopRight) => LRESULT(HTTOPRIGHT as isize),
                    Some(crate::docking::ResizeHit::BottomLeft) => LRESULT(HTBOTTOMLEFT as isize),
                    Some(crate::docking::ResizeHit::BottomRight) => LRESULT(HTBOTTOMRIGHT as isize),
                    None => DefSubclassProc(hwnd, message, wparam, lparam),
                }
            }
            WM_SHOWWINDOW => {
                if wparam.0 != 0 {
                    record_os_dirty_full(hwnd);
                }
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_WINDOWPOSCHANGED => {
                if lparam.0 != 0 {
                    let pos = &*(lparam.0 as *const WINDOWPOS);
                    if (pos.flags & (SWP_SHOWWINDOW | SWP_FRAMECHANGED)) != SET_WINDOW_POS_FLAGS(0)
                    {
                        record_os_dirty_full(hwnd);
                    }
                }
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_STYLECHANGED if wparam.0 as i32 == GWL_EXSTYLE.0 && lparam.0 != 0 => {
                let styles = &*(lparam.0 as *const STYLESTRUCT);
                if (styles.styleOld & WS_EX_LAYERED.0) != 0
                    && (styles.styleNew & WS_EX_LAYERED.0) == 0
                {
                    record_os_dirty_full(hwnd);
                }
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_DWMCOMPOSITIONCHANGED | WM_DISPLAYCHANGE | WM_DPICHANGED => {
                if message == WM_DISPLAYCHANGE {
                    invalidate_monitors();
                }
                record_os_dirty_full(hwnd);
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_PAINT => {
                // Capture OS-initiated update regions before winit/DefWindowProc validates them
                // or turns them into RDW_INTERNALPAINT while buffered; Slint's software renderer
                // otherwise skips BitBlt when nothing inside Slint state changed.
                let mut update = RECT::default();
                if GetUpdateRect(hwnd, Some(&mut update), false).as_bool() {
                    record_os_dirty_rect(hwnd, update);
                }
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_STYLECHANGING if lparam.0 != 0 => {
                // winit's set_visible / WindowFlags::apply_diff rewrites GWL_STYLE and
                // GWL_EXSTYLE from its own flag cache (restoring WS_CAPTION and dropping
                // WS_EX_TOOLWINDOW). Filter those writes before Windows applies them so
                // showing or hiding a window never triggers a non-client frame/corner pop.
                let styles = &mut *(lparam.0 as *mut STYLESTRUCT);
                if wparam.0 as i32 == GWL_STYLE.0 {
                    let mut style = (styles.styleNew & !WS_CAPTION.0) | WS_THICKFRAME.0;
                    if launcher {
                        style &= !WS_MAXIMIZEBOX.0;
                    }
                    styles.styleNew = style;
                } else if wparam.0 as i32 == GWL_EXSTYLE.0 {
                    let mut ex = (styles.styleNew & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0;
                    let alpha = prop_value(hwnd, w!("Raptim.Alpha"));
                    if (1..=255).contains(&alpha) {
                        ex |= WS_EX_LAYERED.0;
                    }
                    styles.styleNew = ex;
                }
                LRESULT(0)
            }
            WM_NCDESTROY => {
                remove_os_dirty(hwnd);
                clear_launcher_drag(hwnd);
                let _ = RemovePropW(hwnd, w!("Raptim.Subclassed"));
                for name in [
                    w!("Raptim.Launcher"),
                    w!("Raptim.Buttons"),
                    w!("Raptim.Dark"),
                    w!("Raptim.Frame"),
                    w!("Raptim.Region"),
                    w!("Raptim.EdgeClip"),
                    w!("Raptim.ShadowMuted"),
                    w!("Raptim.Cloaked"),
                    w!("Raptim.Alpha"),
                    w!("Raptim.Sizing"),
                    w!("Raptim.Sized"),
                    w!("Raptim.ResizeMask"),
                    w!("Raptim.DragMoved"),
                ] {
                    let _ = RemovePropW(hwnd, name);
                }
                let _ = RemoveWindowSubclass(hwnd, Some(frame_proc), id);
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            _ => DefSubclassProc(hwnd, message, wparam, lparam),
        }
    }
}
/// Frame decoration. Called from every show, reveal, un-dock and resize path, so nothing here may
/// assume it is the first call: each write below rebuilds DWM's frame, and a rebuild while the
/// window is sliding is the corner-and-shadow pop this used to show. Every one of them is now
/// guarded by the state already applied to this HWND.
pub fn decorate(window: NativeWindow, fallback_size: (u32, u32), os_scale: f32) {
    decorate_inner(window, fallback_size, os_scale, false);
}

fn effective_hwnd_scale(hwnd: HWND, hint: f32) -> f32 {
    if hint.is_finite() && hint > 0.0 {
        hint
    } else {
        hwnd_os_scale(hwnd)
    }
}

/// Records first-time window-button configuration on an HWND; returns `true` only once per HWND.
pub fn claim_buttons_init(window: NativeWindow) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        if prop_value(hwnd, w!("Raptim.Buttons")) == 0 {
            set_prop_value(hwnd, w!("Raptim.Buttons"), 1);
            true
        } else {
            false
        }
    }
}

fn decorate_inner(
    window: NativeWindow,
    fallback_size: (u32, u32),
    os_scale: f32,
    preserve_edge_clip: bool,
) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        // Read before the remove: a work-area clip leaves DONOTROUND and a region behind, and
        // 2 is the only marker that says so. Non-undock refresh paths (`launcher_window`,
        // `refresh_geometry`) preserve an active edge clip instead of tearing down its HRGN.
        let edge_clip = prop_value(hwnd, w!("Raptim.EdgeClip"));
        let keep_edge_clip = preserve_edge_clip && edge_clip != 0;
        let preserve_work_clip = preserve_edge_clip && edge_clip == 2;
        let undoing_clip = !keep_edge_clip && edge_clip == 2;
        if !keep_edge_clip && edge_clip != 0 {
            let _ = RemovePropW(hwnd, w!("Raptim.EdgeClip"));
        }
        enable_custom_frame(hwnd);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let tool = (ex & !(WS_EX_APPWINDOW.0 as isize)) | WS_EX_TOOLWINDOW.0 as isize;
        if ex != tool {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, tool);
        }
        // Only seed Raptim.Dark on first decoration so explicit Light/Dark overrides via
        // `apply_native_dark_mode` are never reverted.
        if prop_value(hwnd, w!("Raptim.Dark")) == 0 {
            let dark = system_dark_mode();
            set_prop_value(hwnd, w!("Raptim.Dark"), dark as usize + 1);
            let immersive = windows::core::BOOL::from(dark);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &immersive as *const _ as _,
                4,
            );
        }
        // 1: the compositor rounds this window. 2: it cannot, so our own region does.
        let frame = prop_value(hwnd, w!("Raptim.Frame"));
        if !preserve_work_clip && (frame == 0 || undoing_clip || frame == 2) {
            let corner = DWMWCP_ROUND;
            let rounded = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const _ as _,
                4,
            )
            .is_ok();
            let policy = DWMNCRP_ENABLED;
            let _ =
                DwmSetWindowAttribute(hwnd, DWMWA_NCRENDERING_POLICY, &policy as *const _ as _, 4);
            set_prop_value(hwnd, w!("Raptim.ShadowMuted"), 0);
            // Disable DWM's show/hide zoom transition so re-summoning maps immediately
            // with DWMWCP_ROUND intact instead of animating a square snapshot and snapping
            // to rounded corners after the transition completes.
            let no_transitions = windows::core::BOOL::from(true);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &no_transitions as *const _ as _,
                4,
            );
            let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
            refresh_border(hwnd);
            if rounded {
                // Let the compositor anti-alias corners. An HRGN here disables DWM
                // rounding and creates visibly jagged edges, especially at high DPI.
                clear_region(hwnd);
                set_prop_value(hwnd, w!("Raptim.Frame"), 1);
            } else {
                let (width, height) = rect_size(hwnd).unwrap_or(fallback_size);
                let diameter = (16. * effective_hwnd_scale(hwnd, os_scale)).round() as i32;
                let region = CreateRoundRectRgn(
                    0,
                    0,
                    width as i32 + 1,
                    height as i32 + 1,
                    diameter,
                    diameter,
                );
                if SetWindowRgn(hwnd, Some(region), true) == 0 {
                    set_prop_value(hwnd, w!("Raptim.Region"), 0);
                    let _ = DeleteObject(region.into());
                } else {
                    set_prop_value(hwnd, w!("Raptim.Region"), 1);
                }
                set_prop_value(hwnd, w!("Raptim.Frame"), 2);
            }
        }
    }
}

pub fn is_skipping_taskbar(window: NativeWindow) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        ex & WS_EX_TOOLWINDOW.0 as isize != 0 && ex & WS_EX_APPWINDOW.0 as isize == 0
    })
}

pub fn skip_taskbar(window: NativeWindow) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let tool = (ex & !(WS_EX_APPWINDOW.0 as isize)) | WS_EX_TOOLWINDOW.0 as isize;
        if ex != tool {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, tool);
        }
    }
}

pub fn ensure_custom_frame(window: NativeWindow) {
    if let Some(hwnd) = hwnd_from_native(window) {
        unsafe {
            enable_custom_frame(hwnd);
        }
    }
}

pub fn mark_launcher_window(window: NativeWindow) {
    if let Some(hwnd) = hwnd_from_native(window) {
        unsafe {
            let _ = SetPropW(hwnd, w!("Raptim.Launcher"), Some(HANDLE(1usize as _)));
        }
    }
}

/// Re-apply the decoration after a resize, a scale-factor change or a theme change
/// while preserving any active docked work-area clip.
pub fn refresh_geometry(window: NativeWindow, fallback_size: (u32, u32), os_scale: f32) {
    decorate_inner(window, fallback_size, os_scale, true);
}
unsafe fn enable_custom_frame(hwnd: HWND) {
    unsafe {
        let property = w!("Raptim.Subclassed");
        if GetPropW(hwnd, property).is_invalid()
            && SetPropW(hwnd, property, Some(HANDLE(1 as _))).is_ok()
            && !SetWindowSubclass(hwnd, Some(frame_proc), 0xD1A5, 0).as_bool()
        {
            let _ = RemovePropW(hwnd, property);
        }
        let old = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let mut style = (old & !(WS_CAPTION.0 as isize)) | WS_THICKFRAME.0 as isize;
        if !GetPropW(hwnd, w!("Raptim.Launcher")).is_invalid() {
            style &= !(WS_MAXIMIZEBOX.0 as isize);
        }
        if old != style {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}
fn refresh_border(hwnd: HWND) {
    unsafe {
        // DWMWA_COLOR_NONE: no accent tint or active/inactive color changes.
        let color = COLORREF(0xfffffffe);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &color as *const _ as _, 4);
    }
}
pub fn monitor_work_and_scale_at(
    point: (i32, i32),
) -> Option<(crate::windowing::Rect, Option<f32>)> {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    unsafe {
        let monitor = MonitorFromPoint(
            POINT {
                x: point.0,
                y: point.1,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        let scale = (GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x > 0)
            .then(|| dpi_x as f32 / 96.0);
        let r = info.rcWork;
        Some((
            crate::windowing::Rect {
                x: r.left,
                y: r.top,
                width: r.right - r.left,
                height: r.bottom - r.top,
            },
            scale,
        ))
    }
}
pub fn work_area_at(point: (i32, i32)) -> Option<crate::windowing::Rect> {
    monitor_work_and_scale_at(point).map(|(work, _)| work)
}
#[derive(Clone, Copy, Debug)]
pub struct CursorScreenPlacement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub min_width: u32,
    pub min_height: u32,
    pub effective_scale: f32,
}

pub fn plan_cursor_screen_placement(
    fallback_os_scale: f32,
    forced_scale: Option<f32>,
    logical_size: (f32, f32),
    min_logical: (f32, f32),
    at_cursor: bool,
) -> Option<CursorScreenPlacement> {
    let point = cursor();
    let (work, monitor_scale) = monitor_work_and_scale_at(point)?;
    let os_scale = monitor_scale.unwrap_or(fallback_os_scale);
    let effective_scale = forced_scale.unwrap_or_else(|| {
        crate::windowing::effective_scale_factor_for_work(
            os_scale,
            crate::windowing::ui_scale_percent(),
            Some(work),
        )
    });
    let (width, height) = crate::windowing::scaled_physical_size(
        logical_size.0.max(min_logical.0),
        logical_size.1.max(min_logical.1),
        effective_scale,
        work,
    );
    let (min_width, min_height) = crate::windowing::scaled_min_physical_size(
        min_logical.0,
        min_logical.1,
        effective_scale,
        Some(work),
    );
    let size = (width as i32, height as i32);
    let (x, y) = if at_cursor {
        crate::windowing::cursor_position(point, size, work)
    } else {
        crate::windowing::centered_position(work, size, work)
    };
    Some(CursorScreenPlacement {
        x,
        y,
        width,
        height,
        min_width,
        min_height,
        effective_scale,
    })
}
thread_local! {
    static MONITOR_CACHE: RefCell<Option<Vec<crate::windowing::Rect>>> = const { RefCell::new(None) };
}
pub fn invalidate_monitors() {
    MONITOR_CACHE.with(|cache| *cache.borrow_mut() = None);
}
unsafe extern "system" fn collect_monitor_rect(
    _: HMONITOR,
    _: HDC,
    rect: *mut RECT,
    data: LPARAM,
) -> windows::core::BOOL {
    if !rect.is_null() {
        let list = unsafe { &mut *(data.0 as *mut Vec<crate::windowing::Rect>) };
        let r = unsafe { *rect };
        list.push(crate::windowing::Rect {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        });
    }
    true.into()
}
pub fn move_clipped(
    window: NativeWindow,
    position: (i32, i32),
    work: crate::windowing::Rect,
    fallback_size: (u32, u32),
    os_scale: f32,
) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    let (width, height) = rect_size(hwnd).unwrap_or(fallback_size);
    let destination = crate::windowing::Rect {
        x: position.0,
        y: position.1,
        width: width as i32,
        height: height as i32,
    };
    // Once a docked slide needs a work-area region, keep that same outline when
    // fully expanded. Swapping an aliased region for DWM on the last frame makes
    // corners and shadows pop. Undocking explicitly calls decorate().
    let edge_clip = unsafe { prop_value(hwnd, w!("Raptim.EdgeClip")) };
    let retained_clip = edge_clip == 2;
    let clip = retained_clip
        || MONITOR_CACHE.with(|cache| {
            let mut cached = cache.borrow_mut();
            let monitors = cached.get_or_insert_with(|| {
                let mut list = Vec::new();
                unsafe {
                    let _ = EnumDisplayMonitors(
                        None,
                        None,
                        Some(collect_monitor_rect),
                        LPARAM(&mut list as *mut Vec<crate::windowing::Rect> as isize),
                    );
                }
                list
            });
            monitors.is_empty()
                || crate::docking::needs_work_clip(destination, work, monitors.iter().copied())
        });
    unsafe {
        // 1: off-desktop slide with compositor corners; 2: explicit work-area HRGN.
        let mut old = RECT::default();
        let moved = GetWindowRect(hwnd, &mut old).is_err() || (old.left, old.top) != position;
        if !clip && edge_clip != 1 {
            set_prop_value(hwnd, w!("Raptim.EdgeClip"), 1);
        }
        if moved {
            // Suppress intermediate paints until the destination region has been applied.
            let _ = SetWindowPos(
                hwnd,
                None,
                position.0,
                position.1,
                0,
                0,
                SWP_NOSIZE
                    | SWP_NOZORDER
                    | SWP_NOACTIVATE
                    | if clip {
                        SWP_NOREDRAW
                    } else {
                        SET_WINDOW_POS_FLAGS(0)
                    },
            );
        }
    }
    if clip {
        clip_to_work_area(hwnd, work, os_scale);
    }
}
/// Complete a docked slide without rebuilding its frame/corners on the last tick.
pub fn finish_edge_motion(window: NativeWindow) {
    if let Some(hwnd) = hwnd_from_native(window) {
        unsafe {
            if prop_value(hwnd, w!("Raptim.EdgeClip")) == 1 {
                let _ = RemovePropW(hwnd, w!("Raptim.EdgeClip"));
            }
        }
    }
}
/// Suppresses DWM shadows at rest on a collapsed docked window (either cloaking a
/// 0-pixel hide or disabling NC rendering when only a thin strip remains visible).
/// Returns `true` when the window was uncloaked and the caller should trigger a full redraw.
pub fn set_collapsed_appearance(
    window: NativeWindow,
    appearance: crate::docking::CollapsedAppearance,
) -> bool {
    use crate::docking::CollapsedAppearance;
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        let want_cloaked = appearance == CollapsedAppearance::Cloaked;
        let mut want_muted = appearance == CollapsedAppearance::StripOnly;
        let is_cloaked = prop_value(hwnd, w!("Raptim.Cloaked")) == 1;
        if want_cloaked && !is_cloaked {
            let cloak = windows::core::BOOL::from(true);
            if DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &cloak as *const _ as _, 4).is_ok() {
                set_prop_value(hwnd, w!("Raptim.Cloaked"), 1);
            } else {
                want_muted = true;
            }
        }

        let is_muted = prop_value(hwnd, w!("Raptim.ShadowMuted")) == 1;
        let edge_clipped = prop_value(hwnd, w!("Raptim.EdgeClip")) == 2;
        let region_fallback = prop_value(hwnd, w!("Raptim.Frame")) == 2;
        if want_muted && !is_muted {
            if !edge_clipped {
                let corner = DWMWCP_DONOTROUND;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &corner as *const _ as _,
                    4,
                );
                let policy = DWMNCRP_DISABLED;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_NCRENDERING_POLICY,
                    &policy as *const _ as _,
                    4,
                );
                set_prop_value(hwnd, w!("Raptim.ShadowMuted"), 1);
            }
        } else if !want_muted && is_muted {
            set_prop_value(hwnd, w!("Raptim.ShadowMuted"), 0);
            if !edge_clipped && !region_fallback {
                let corner = DWMWCP_ROUND;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &corner as *const _ as _,
                    4,
                );
                let policy = DWMNCRP_ENABLED;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_NCRENDERING_POLICY,
                    &policy as *const _ as _,
                    4,
                );
                let border = COLORREF(0xfffffffe);
                let _ =
                    DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const _ as _, 4);
                let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
            }
        }

        if !want_cloaked && prop_value(hwnd, w!("Raptim.Cloaked")) == 1 {
            let cloak = windows::core::BOOL::from(false);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &cloak as *const _ as _, 4);
            set_prop_value(hwnd, w!("Raptim.Cloaked"), 0);
            record_os_dirty_full(hwnd);
            return true;
        }
    }
    false
}
/// Native clip prevents a sliding window leaking onto an adjacent display.
fn clip_to_work_area(hwnd: HWND, work: crate::windowing::Rect, os_scale: f32) {
    unsafe {
        let first = prop_value(hwnd, w!("Raptim.EdgeClip")) != 2;
        set_prop_value(hwnd, w!("Raptim.EdgeClip"), 2);
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        if first {
            let corner = DWMWCP_DONOTROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const _ as _,
                4,
            );
            let border = COLORREF(0xfffffffe);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const _ as _, 4);
            let policy = DWMNCRP_DISABLED;
            let _ =
                DwmSetWindowAttribute(hwnd, DWMWA_NCRENDERING_POLICY, &policy as *const _ as _, 4);
            let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
        }
        let left = r.left.max(work.x);
        let top = r.top.max(work.y);
        let right = r.right.min(work.x + work.width).max(left);
        let bottom = r.bottom.min(work.y + work.height).max(top);
        let region = CreateRectRgn(left - r.left, top - r.top, right - r.left, bottom - r.top);
        if right > left && bottom > top {
            // A slide translates a fixed shape. Scaling its radius by the visible
            // fraction makes corners inflate and snap when DWM takes over again.
            // Use OS scale so the fallback/clip radius matches Windows' 8-DIP DWM rounding.
            let diameter = (16. * effective_hwnd_scale(hwnd, os_scale)).round() as i32;
            let rounded = CreateRoundRectRgn(
                0,
                0,
                r.right - r.left + 1,
                r.bottom - r.top + 1,
                diameter,
                diameter,
            );
            let _ = CombineRgn(Some(region), Some(region), Some(rounded), RGN_AND);
            let _ = DeleteObject(rounded.into());
        }
        if SetWindowRgn(hwnd, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
        } else {
            // This path installs a region outside `decorate`, and `clear_region` only hands the
            // shape back to the compositor if it knows one is installed.
            set_prop_value(hwnd, w!("Raptim.Region"), 1);
        }
    }
}
/// Updates window layered alpha; returns `true` when `WS_EX_LAYERED` was just cleared on a
/// visible window and the caller should invalidate/repaint.
pub fn set_opacity(window: NativeWindow, opacity: f32, visible: bool) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        let alpha = (opacity.clamp(0., 1.) * 255.).round() as u8;
        let want_layered = alpha < 255;
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let has_layered = style & WS_EX_LAYERED.0 as isize != 0;
        if GetPropW(hwnd, w!("Raptim.Alpha")).0 as usize == usize::from(alpha) + 1
            && has_layered == want_layered
        {
            return false;
        }
        let _ = SetPropW(
            hwnd,
            w!("Raptim.Alpha"),
            Some(HANDLE((usize::from(alpha) + 1) as _)),
        );
        if !want_layered {
            if has_layered {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !(WS_EX_LAYERED.0 as isize));
                record_os_dirty_full(hwnd);
                if visible {
                    let _ = RedrawWindow(
                        Some(hwnd),
                        None,
                        None,
                        RDW_ERASE | RDW_INVALIDATE | RDW_FRAME | RDW_ALLCHILDREN,
                    );
                    return true;
                }
            }
        } else {
            if !has_layered {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
            }
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
        }
    }
    false
}
static ANIMATIONS_CACHE: AtomicU8 = AtomicU8::new(0);

pub fn invalidate_animations_cache() {
    ANIMATIONS_CACHE.store(0, Ordering::Relaxed);
}

pub fn animations_enabled() -> bool {
    match ANIMATIONS_CACHE.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let mut enabled = windows::core::BOOL(1);
            unsafe {
                let _ = SystemParametersInfoW(
                    SPI_GETCLIENTAREAANIMATION,
                    0,
                    Some(&mut enabled as *mut _ as _),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                );
            }
            let result = enabled.as_bool();
            ANIMATIONS_CACHE.store(if result { 2 } else { 1 }, Ordering::Relaxed);
            result
        }
    }
}
pub fn reveal_file(path: &Path) -> Result<(), String> {
    let _com = ComGuard::new()?;
    let path = crate::paths::normal_path(path);
    if !path.exists() {
        return Err(format!(
            "{}{}",
            crate::i18n::t("目标已不存在：", "Target no longer exists: "),
            path.display()
        ));
    }
    unsafe {
        let name = wide(&path.to_string_lossy());
        let pidl = ILCreateFromPathW(PCWSTR(name.as_ptr()));
        if pidl.is_null() {
            return Err(crate::i18n::t(
                "无法解析目标所在位置",
                "Failed to resolve target location",
            )
            .into());
        }
        // A fully qualified PIDL handles Unicode, commas, UNC and directories,
        // without Explorer command-line parsing or incorrectly opening the directory itself.
        let result = SHOpenFolderAndSelectItems(pidl, None, 0).map_err(|e| {
            format!(
                "{}{e}",
                crate::i18n::t("无法打开所在位置：", "Failed to open location: ")
            )
        });
        ILFree(Some(pidl));
        result
    }
}
pub fn is_topmost(window: NativeWindow) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| unsafe {
        GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0
    })
}

pub fn topmost(window: NativeWindow, enabled: bool) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if (ex & WS_EX_TOPMOST.0 as isize != 0) == enabled {
            // Already in that band - the common answer on a summon path. Rewriting style words
            // from toolkit state drops `WS_EX_TOOLWINDOW` and gives DWM a reason to redraw the
            // frame under a window that is mid-slide, so the band is set directly here.
            return;
        }
        let _ = SetWindowPos(
            hwnd,
            Some(if enabled {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            }),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        enable_custom_frame(hwnd);
    }
}

pub fn is_launcher_window(window: NativeWindow) -> bool {
    hwnd_from_native(window)
        .is_some_and(|hwnd| unsafe { !GetPropW(hwnd, w!("Raptim.Launcher")).is_invalid() })
}

pub fn launcher_window(window: NativeWindow, fallback_size: (u32, u32), os_scale: f32) {
    if let Some(hwnd) = hwnd_from_native(window) {
        unsafe {
            let _ = SetPropW(hwnd, w!("Raptim.Launcher"), Some(HANDLE(1usize as _)));
        }
    }
    skip_taskbar(window);
    decorate_inner(window, fallback_size, os_scale, true);
}

/// Idempotent: safe on the first native event, and after a recreated HWND.
fn ensure_launcher(window: NativeWindow) {
    if hwnd_from_native(window)
        .is_some_and(|hwnd| unsafe { GetPropW(hwnd, w!("Raptim.Launcher")).is_invalid() })
    {
        launcher_window(window, (0, 0), 0.0);
    }
}

/// `ensure_launcher` for a per-event path. Caches the HWND so a fast property check suffices;
/// a recreated HWND fails the property check and is re-subclassed automatically.
#[derive(Default)]
pub struct LauncherProbe(Option<HWND>);
impl LauncherProbe {
    /// Fast-path check against the cached HWND without resolving handles on every event.
    pub fn is_ready(&self) -> bool {
        self.0
            .is_some_and(|hwnd| unsafe { !GetPropW(hwnd, w!("Raptim.Launcher")).is_invalid() })
    }

    /// Caches `window` for subsequent `is_ready()` checks.
    pub fn track(&mut self, window: NativeWindow) {
        self.0 = hwnd_from_native(window);
    }

    /// Returns `true` when this call initialized a new or recreated launcher HWND.
    pub fn ensure(
        &mut self,
        window: NativeWindow,
        fallback_size: (u32, u32),
        os_scale: f32,
    ) -> bool {
        if self.is_ready() {
            return false;
        }
        let Some(hwnd) = hwnd_from_native(window) else {
            return false;
        };
        self.0 = Some(hwnd);
        unsafe {
            if GetPropW(hwnd, w!("Raptim.Launcher")).is_invalid() {
                launcher_window(window, fallback_size, os_scale);
                return true;
            }
        }
        false
    }
}
/// Reads Windows' app light/dark preference directly from the registry so collapsed
/// or cloaked windows never depend on DWM/winit window-visibility state.
static SYSTEM_DARK_MODE: AtomicU8 = AtomicU8::new(0);

pub fn invalidate_system_dark_mode() {
    SYSTEM_DARK_MODE.store(0, Ordering::Relaxed);
}

fn system_dark_mode() -> bool {
    match SYSTEM_DARK_MODE.load(Ordering::Relaxed) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    use windows::Win32::System::Registry::*;
    let mut value = 1u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    let dark = status == ERROR_SUCCESS && value == 0;
    SYSTEM_DARK_MODE.store(if dark { 2 } else { 1 }, Ordering::Relaxed);
    dark
}

pub fn resolve_dark_mode(theme_mode: u8) -> bool {
    match theme_mode {
        1 => false,
        2 => true,
        _ => system_dark_mode(),
    }
}

fn reg_string_tag(
    subkey: PCWSTR,
    name: PCWSTR,
    flags: windows::Win32::System::Registry::REG_ROUTINE_FLAGS,
) -> Option<String> {
    use windows::Win32::System::Registry::*;
    let mut size = 0u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            name,
            flags,
            None,
            None,
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let mut read = size;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            name,
            flags,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut read),
        )
    };
    if status != ERROR_SUCCESS || read < 2 {
        return None;
    }
    let len = (read as usize / 2).min(buf.len());
    let first = buf[..len].split(|&c| c == 0).next().unwrap_or(&[]);
    let text = String::from_utf16_lossy(first).trim().to_string();
    (!text.is_empty()).then_some(text)
}

pub fn system_locale() -> crate::i18n::Locale {
    use windows::Win32::System::Registry::{RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ};
    let tag = reg_string_tag(
        w!("Control Panel\\Desktop"),
        w!("PreferredUILanguages"),
        RRF_RT_REG_MULTI_SZ,
    )
    .or_else(|| {
        reg_string_tag(
            w!("Control Panel\\International\\UserProfile"),
            w!("Languages"),
            RRF_RT_REG_MULTI_SZ,
        )
    })
    .or_else(|| {
        reg_string_tag(
            w!("Control Panel\\International"),
            w!("LocaleName"),
            RRF_RT_REG_SZ,
        )
    });
    tag.as_deref()
        .map_or(crate::i18n::Locale::EnUs, crate::i18n::parse_locale_tag)
}

/// Updates `DWMWA_USE_IMMERSIVE_DARK_MODE` on `window` when the dark flag changed.
/// Returns `true` if the native HWND attribute was updated.
pub fn apply_native_dark_mode(window: NativeWindow, dark: bool) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        if prop_value(hwnd, w!("Raptim.Dark")) != dark as usize + 1 {
            set_prop_value(hwnd, w!("Raptim.Dark"), dark as usize + 1);
            let immersive = windows::core::BOOL::from(dark);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &immersive as *const _ as _,
                4,
            );
            return true;
        }
    }
    false
}

pub fn geometry(window: NativeWindow) -> Option<(crate::windowing::Rect, crate::windowing::Rect)> {
    geometry_for_dock(window, None)
}

fn monitor_for_rect(rect: crate::windowing::Rect) -> HMONITOR {
    let bounds = RECT {
        left: rect.x,
        top: rect.y,
        right: rect.x.saturating_add(rect.width),
        bottom: rect.y.saturating_add(rect.height),
    };
    unsafe { MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST) }
}

pub fn geometry_for_dock(
    window: NativeWindow,
    expanded: Option<crate::windowing::Rect>,
) -> Option<(crate::windowing::Rect, crate::windowing::Rect)> {
    let hwnd = hwnd_from_native(window)?;
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let monitor = expanded.map_or_else(
            || MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            monitor_for_rect,
        );
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let cv = |r: RECT| crate::windowing::Rect {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        };
        Some((cv(r), cv(info.rcWork)))
    }
}
pub fn app_has_focus() -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}
pub fn window_active(window: NativeWindow) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| unsafe { GetForegroundWindow() == hwnd })
}

#[path = "autostart.rs"]
mod autostart;
#[path = "dialogs.rs"]
pub mod dialogs;
#[path = "discovery.rs"]
mod discovery;
#[path = "drop_target.rs"]
pub mod drop_target;
#[path = "fluent_menu.rs"]
mod fluent_menu;
#[path = "frame_clock.rs"]
mod frame_clock;
#[path = "hotkey_worker.rs"]
mod hotkey_worker;
#[path = "launch_monitor.rs"]
mod launch_monitor;
#[path = "mouse_hook.rs"]
mod mouse_hook;
#[path = "protection.rs"]
mod protection;
#[path = "release_check.rs"]
mod release_check;
#[path = "shell_actions.rs"]
mod shell_actions;
#[path = "tray.rs"]
mod tray;
#[path = "updater.rs"]
mod updater;
#[path = "web_icon.rs"]
mod web_icon;

pub use autostart::{autostart_mismatch, set_autostart};
pub use dialogs::{
    error_message_box, pick_file, pick_file_with_filters, pick_files, pick_folder, save_file,
};
pub use discovery::{
    DiscoveredApp, discover_installed_entries, icon_for, installed_apps, shell_icon,
};
pub use frame_clock::FrameClock;
pub use hotkey_worker::Hotkey;
pub use mouse_hook::{HookConfig, MouseHook};
pub use protection::{ForegroundWatch, ProtectionCache, collect_signals, protection};
pub use release_check::{ReleaseInfo, UpdateStatus, check_github_release, validate_download_url};
pub use shell_actions::{
    create_shortcut_in, desktop_shortcut, resolve_lnk_file, resolve_url_file, shell_context_menu,
};
pub use tray::Tray;
pub use updater::{
    RelaunchArgs, Sha256, StagedUpdate, UpdateError, UpdateStage, apply_staged_update_and_relaunch,
    check_in_place_target, finish_in_place_update_handoff, is_safe_old_exe_name, parse_sha256sums,
    relaunch_current_exe, sha256_file, stage_in_place_update, sweep_leftover_update_files,
    write_pre_update_backup,
};

pub fn show_menu(
    window: NativeWindow,
    items: &[crate::menus::MenuItem],
    scale: f32,
    os_scale: f32,
    dark: bool,
) -> Option<u32> {
    fluent_menu::show(window, items, scale, os_scale, dark)
}

fn monitor_info_from_handle(monitor: HMONITOR) -> Option<(crate::windowing::Rect, f32, String)> {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    unsafe {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(monitor, (&raw mut info).cast()).as_bool() {
            return None;
        }
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        let scale = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x > 0
        {
            dpi_x as f32 / 96.0
        } else {
            1.0
        };
        let r = info.monitorInfo.rcWork;
        let len = info.szDevice.iter().take_while(|&&c| c != 0).count();
        let name = String::from_utf16_lossy(&info.szDevice[..len]);
        Some((
            crate::windowing::Rect {
                x: r.left,
                y: r.top,
                width: r.right - r.left,
                height: r.bottom - r.top,
            },
            scale,
            name,
        ))
    }
}

pub fn monitor_info_for_rect(
    rect: crate::windowing::Rect,
) -> Option<(crate::windowing::Rect, f32, String)> {
    monitor_info_from_handle(monitor_for_rect(rect))
}

unsafe extern "system" fn find_monitor_by_name(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> windows::core::BOOL {
    let ctx =
        unsafe { &mut *(data.0 as *mut (&str, Option<(crate::windowing::Rect, f32, String)>)) };
    if let Some(info) = monitor_info_from_handle(monitor)
        && info.2 == ctx.0
    {
        ctx.1 = Some(info);
        return false.into();
    }
    true.into()
}

pub fn monitor_info_for_name(name: &str) -> Option<(crate::windowing::Rect, f32, String)> {
    if name.is_empty() {
        return None;
    }
    let mut ctx: (&str, Option<(crate::windowing::Rect, f32, String)>) = (name, None);
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(find_monitor_by_name),
            LPARAM((&raw mut ctx) as isize),
        );
    }
    ctx.1
}

pub fn monitor_name(rect: crate::windowing::Rect) -> String {
    monitor_info_for_rect(rect)
        .map(|(_, _, name)| name)
        .unwrap_or_default()
}

#[derive(Clone, Debug)]
pub struct RestorePlan {
    pub target_rect: crate::windowing::Rect,
    pub work: crate::windowing::Rect,
    pub os_scale: f32,
    pub effective_scale: f32,
    pub min_width: u32,
    pub min_height: u32,
    pub monitor: String,
}

pub fn plan_restore_saved(
    state: &crate::session::WindowState,
    forced_scale: Option<f32>,
) -> Option<RestorePlan> {
    if !state.valid_geometry() {
        return None;
    }
    let (work, os_scale, resolved_monitor) =
        monitor_info_for_name(&state.monitor).or_else(|| {
            let probe = crate::windowing::Rect {
                x: state.x,
                y: state.y,
                width: 1,
                height: 1,
            };
            monitor_info_for_rect(probe)
        })?;
    let target_scale = crate::windowing::effective_scale_factor_for_work(
        os_scale,
        crate::windowing::ui_scale_percent(),
        Some(work),
    );
    let effective_scale = forced_scale.unwrap_or(target_scale);
    let (width_u, height_u) =
        crate::windowing::scaled_physical_size(state.width, state.height, effective_scale, work);
    let (min_width, min_height) =
        crate::windowing::scaled_min_physical_size(320.0, 360.0, effective_scale, Some(work));
    let width = width_u as i32;
    let height = height_u as i32;
    let mut x = state.x.clamp(work.x, work.x + (work.width - width).max(0));
    let mut y = state
        .y
        .clamp(work.y, work.y + (work.height - height).max(0));
    if let Some(edge) = state.edge.and_then(crate::docking::Edge::from_id) {
        let aligned = crate::docking::align_to_edge(
            edge,
            crate::windowing::Rect {
                x,
                y,
                width,
                height,
            },
            work,
        );
        (x, y) = (aligned.x, aligned.y);
    }
    Some(RestorePlan {
        target_rect: crate::windowing::Rect {
            x,
            y,
            width,
            height,
        },
        work,
        os_scale,
        effective_scale,
        min_width,
        min_height,
        monitor: resolved_monitor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use discovery::app_option;
    use protection::fullscreen_rect;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn working_dir_fallback_and_fullscreen_rect_matching() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("tool.exe");
        let custom = dir.path().join("custom");
        std::fs::write(&exe, b"").unwrap();
        std::fs::create_dir(&custom).unwrap();
        assert_eq!(
            effective_working_dir(&exe.to_string_lossy(), ""),
            dir.path().to_string_lossy()
        );
        assert_eq!(
            effective_working_dir(
                &exe.to_string_lossy(),
                &format!("  {}  ", custom.to_string_lossy()),
            ),
            custom.to_string_lossy()
        );
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        assert_eq!(
            effective_working_dir(&exe.to_string_lossy(), "%SystemRoot%").to_lowercase(),
            sys_root.to_lowercase()
        );
        assert_eq!(
            effective_working_dir(
                &exe.to_string_lossy(),
                &format!(r"{}\%SystemRoot%", dir.path().display()),
            )
            .to_lowercase(),
            sys_root.to_lowercase()
        );
        assert_eq!(
            effective_working_dir(
                &exe.to_string_lossy(),
                &format!(r"{}\%RAPTIM_MISSING_DIR_VAR%", dir.path().display()),
            ),
            dir.path().to_string_lossy()
        );

        let screen = rect(0, 0, 2560, 1440);
        assert!(fullscreen_rect(rect(0, 0, 2560, 1440), screen, 8));
        assert!(fullscreen_rect(rect(-4, 3, 2564, 1436), screen, 8));
        assert!(!fullscreen_rect(rect(0, 40, 2560, 1440), screen, 24));
        assert!(!fullscreen_rect(rect(0, 0, 1280, 720), screen, 8));
    }

    #[test]
    fn sanitizes_urls_before_shell_execute() {
        assert_eq!(
            sanitized_url_for_shell("https://example.com/a?b=1").unwrap(),
            "https://example.com/a?b=1"
        );
        assert!(sanitized_url_for_shell("https://example.com/a b").is_err());
        assert!(sanitized_url_for_shell("https://example.com/\"q\"").is_err());
        assert!(sanitized_url_for_shell("https://example.com/a\\b").is_err());
        assert!(sanitized_url_for_shell("https://example.com/\n").is_err());
        assert!(sanitized_url_for_shell("file:///C:/Windows/cmd.exe").is_err());
    }

    #[test]
    fn app_option_and_wait_classification() {
        assert_eq!(
            app_option("计算器", r"shell:AppsFolder\Package_1.0_x64!App"),
            Some(("Package_1.0_x64!App".into(), "计算器".into()))
        );
        assert_eq!(
            app_option("缺少入口", r"shell:AppsFolder\Package_1.0_x64"),
            None
        );
        assert_eq!(app_option("桌面", r"C:\Users\Public\Desktop"), None);

        assert_eq!(classify_wait(WAIT_OBJECT_0), Wait::Stop);
        assert_eq!(classify_wait(WAIT_EVENT(WAIT_OBJECT_0.0 + 1)), Wait::Summon);
        assert_eq!(classify_wait(WAIT_EVENT(u32::MAX)), Wait::Retry);
    }

    #[test]
    fn merges_os_dirty_rects_without_losing_full_paint() {
        assert_eq!(merge_pending_rect(None, rect(10, 10, 10, 30)), None);
        assert_eq!(
            merge_pending_rect(None, rect(10, 20, 40, 60)),
            Some(PendingPaint::Partial(rect(10, 20, 40, 60)))
        );
        assert_eq!(
            merge_pending_rect(
                Some(PendingPaint::Partial(rect(10, 20, 40, 60))),
                rect(25, 5, 80, 50)
            ),
            Some(PendingPaint::Partial(rect(10, 5, 80, 60)))
        );
        assert_eq!(
            merge_pending_rect(Some(PendingPaint::Full), rect(10, 20, 40, 60)),
            Some(PendingPaint::Full)
        );
    }

    #[test]
    fn resolves_child_z_order_from_parent_and_child_topmost_bits() {
        assert_eq!(child_insert_after(true, false), HWND_TOPMOST);
        assert_eq!(child_insert_after(true, true), HWND_TOPMOST);
        assert_eq!(child_insert_after(false, true), HWND_NOTOPMOST);
        assert_eq!(child_insert_after(false, false), HWND_TOP);
    }

    #[test]
    fn take_drag_moved_tracks_and_clears_hwnd_property() {
        assert!(!take_drag_moved(0));
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .expect("create message-only test window");
            let native: NativeWindow = hwnd.0 as isize;
            assert!(!take_drag_moved(native));
            set_prop_value(hwnd, w!("Raptim.DragMoved"), 1);
            assert!(take_drag_moved(native));
            assert!(!take_drag_moved(native));
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn take_sized_tracks_and_clears_hwnd_property() {
        assert!(!take_sized(0));
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .expect("create message-only test window");
            let native: NativeWindow = hwnd.0 as isize;
            assert!(!take_sized(native));
            set_prop_value(hwnd, w!("Raptim.Sized"), 1);
            assert!(take_sized(native));
            assert!(!take_sized(native));
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn frame_proc_forwards_wm_ncactivate_with_minus_one_lparam() {
        use std::cell::RefCell;
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;

        thread_local! {
            static RECORDED: RefCell<Vec<(usize, isize)>> = const { RefCell::new(Vec::new()) };
        }

        unsafe extern "system" fn base_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            if msg == WM_NCACTIVATE {
                RECORDED.with(|log| log.borrow_mut().push((wparam.0, lparam.0)));
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }

        let class_name = w!("Raptim.FrameProcNcActivateTest");
        RECORDED.with(|log| log.borrow_mut().clear());
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None).expect("module handle").into();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(base_proc),
                hInstance: instance,
                lpszClassName: class_name,
                ..Default::default()
            };
            let atom = RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            );
            let (res_active, res_inactive, recorded) = match hwnd {
                Ok(hwnd) => {
                    assert!(
                        SetWindowSubclass(hwnd, Some(frame_proc), 0xD1A5, 0).as_bool(),
                        "subclass test window"
                    );
                    let r1 = SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(1)), Some(LPARAM(0)));
                    let r0 = SendMessageW(hwnd, WM_NCACTIVATE, Some(WPARAM(0)), Some(LPARAM(0)));
                    let log = RECORDED.with(|l| l.borrow().clone());
                    let _ = DestroyWindow(hwnd);
                    (r1, r0, log)
                }
                Err(err) => {
                    if atom != 0 {
                        let _ = UnregisterClassW(class_name, Some(instance));
                    }
                    panic!("create test window: {err}");
                }
            };
            if atom != 0 {
                let _ = UnregisterClassW(class_name, Some(instance));
            }
            assert_eq!(res_active, LRESULT(1));
            assert_eq!(res_inactive, LRESULT(1));
            assert_eq!(recorded, vec![(1, -1), (0, -1)]);
        }
    }
}
