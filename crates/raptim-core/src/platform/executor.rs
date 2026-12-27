//! Target launcher (`ShellExecuteExW`, AUMID `IApplicationActivationManager`, 42 system actions,
//! UIPI-checked `SendInput` keystrokes, URL/working-dir sanitization) and Explorer file reveal.

use super::{ComGuard, OwnedHandle, cursor, launch_monitor, mouse_hook, shell_actions, wide};
use crate::{
    launch::LaunchError,
    model::{ShowMode, Target},
};
use std::{borrow::Cow, path::Path, thread};
use windows::{
    Win32::{
        Foundation::{HANDLE, LPARAM, POINT, WPARAM},
        Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromPoint},
        System::{
            Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance},
            Threading::{GetCurrentProcessId, GetProcessId},
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
                KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL,
                VK_LBUTTON, VK_LWIN, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
                VK_MENU, VK_RBUTTON, VK_RETURN, VK_RWIN, VK_SHIFT, VK_SPACE, VK_VOLUME_DOWN,
                VK_VOLUME_MUTE, VK_VOLUME_UP,
            },
            Shell::{
                AO_NONE, ApplicationActivationManager, IApplicationActivationManager,
                ILCreateFromPathW, ILFree, SEE_MASK_FLAG_NO_UI, SEE_MASK_HMONITOR,
                SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHELLEXECUTEINFOW_0,
                SHEmptyRecycleBinW, SHOpenFolderAndSelectItems, ShellExecuteExW,
            },
            WindowsAndMessaging::{
                GetForegroundWindow, GetWindowThreadProcessId, HWND_BROADCAST, PostMessageW,
                SC_MONITORPOWER, SHOW_WINDOW_CMD, SW_HIDE, SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED,
                SW_SHOWNORMAL, WM_SYSCOMMAND,
            },
        },
    },
    core::{PCWSTR, w},
};

#[link(name = "user32")]
unsafe extern "system" {
    fn LockWorkStation() -> i32;
}

#[link(name = "powrprof")]
unsafe extern "system" {
    fn SetSuspendState(hibernate: u8, force_critical: u8, disable_wake_event: u8) -> u8;
}

/// The window state the Shell should start the target in. Lives here so `model.rs`
/// never has to name a Win32 type.
pub(super) fn show_cmd(mode: ShowMode) -> SHOW_WINDOW_CMD {
    match mode {
        ShowMode::Normal => SW_SHOWNORMAL,
        ShowMode::Maximized => SW_SHOWMAXIMIZED,
        ShowMode::Minimized => SW_SHOWMINIMIZED,
    }
}

/// When a program entry leaves `working_dir` empty (or points to a non-existent path after
/// expanding `%VAR%` placeholders), fall back to its own parent directory (if it exists) rather
/// than letting `ShellExecuteExW` drop the working directory to `C:\` or inherit Raptim's CWD.
pub(super) fn effective_working_dir(path: &str, working_dir: &str) -> String {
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

/// Shell execution and Internet Shortcut export must pass the same value to Windows.
pub(super) fn sanitized_url_for_shell(raw: &str) -> Result<Cow<'_, str>, LaunchError> {
    let invalid = || LaunchError::Invalid(crate::i18n::t("链接格式无效", "Invalid link.").into());
    if raw.len() > 32760 || crate::model::has_unsafe_url_char(raw) {
        return Err(invalid());
    }
    if crate::url_norm::app_scheme(raw).is_some() {
        return Ok(Cow::Borrowed(raw));
    }
    crate::url_norm::parse_web_url(raw)
        .map(|url| Cow::Owned(url.into()))
        .ok_or_else(invalid)
}

pub(super) fn shell_launch_error(target: &Target, code: u32) -> LaunchError {
    if matches!(code, 2 | 3 | 1155)
        && let Target::Url { url } = target
        && let Some((scheme, _)) = url.split_once(':')
    {
        return LaunchError::Other(if crate::i18n::is_en() {
            format!("Install an app for {scheme}: links or select one in Windows Default apps.")
        } else {
            format!("请安装可打开 {scheme}: 链接的应用，或在 Windows 默认应用中设置关联")
        });
    }
    LaunchError::from_os_error(code)
}

/// Run on a worker thread: Shell extensions and unavailable network paths must not block UI.
pub fn launch(target: &Target) -> Result<(), LaunchError> {
    launch_with_cursor_screen(target, cursor(), false, &[])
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
            .map_err(|e| shell_launch_error(target, e.code().0 as u32 & 0xffff))?;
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
