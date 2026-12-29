//! Windows native platform layer hub, shared RAII Win32 wrappers (`OwnedHandle`, `Pidl`,
//! `ComGuard`), submodule declarations, and re-exports.

#[allow(unused_imports)]
use crate::{
    launch::LaunchError,
    model::{Settings, ShowMode, Target},
    policy::{Notification, Protection, Signals, decide},
};
#[allow(unused_imports)]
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
#[allow(unused_imports)]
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

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub(super) struct OwnedHandle(pub(super) HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// An item id list the Shell allocated from the task memory allocator.
pub(super) struct Pidl(pub(super) *mut Common::ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0 as *const _)) }
    }
}

pub(super) struct ComGuard;
impl ComGuard {
    pub(super) fn new() -> Result<Self, String> {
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

/// Opaque Win32 `HWND` value (`0` represents a missing or unready handle).
pub type NativeWindow = isize;

#[inline]
pub(super) fn hwnd_from_native(window: NativeWindow) -> Option<HWND> {
    (window != 0).then_some(HWND(window as *mut core::ffi::c_void))
}

fn quote_win_arg(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in text.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            out.push(ch);
            backslashes = 0;
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

#[path = "autostart.rs"]
mod autostart;
#[path = "clipboard.rs"]
mod clipboard;
#[path = "dialogs.rs"]
pub mod dialogs;
#[path = "discovery.rs"]
mod discovery;
#[path = "drop_target.rs"]
pub mod drop_target;
#[path = "edge_watcher.rs"]
mod edge_watcher;
#[path = "executor.rs"]
mod executor;
#[path = "fluent_menu.rs"]
mod fluent_menu;
#[path = "frame_clock.rs"]
mod frame_clock;
#[path = "hotkey_worker.rs"]
mod hotkey_worker;
#[path = "instance.rs"]
mod instance;
#[path = "launch_monitor.rs"]
mod launch_monitor;
#[path = "monitors.rs"]
mod monitors;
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
#[path = "window_frame.rs"]
mod window_frame;

pub use crate::summon::{MouseHookConfig, SummonTrigger};
pub use autostart::{autostart_mismatch, set_autostart};
pub use clipboard::set_clipboard_text;
pub use dialogs::{
    error_message_box, pick_file, pick_file_with_filters, pick_files, pick_folder, save_file,
};
pub(crate) use discovery::load_shortcut;
pub use discovery::{
    DiscoveredApp, discover_installed_entries, icon_for, installed_apps, shell_icon,
};
pub use edge_watcher::{EdgeWatchConfig, EdgeWatcher};
use executor::show_cmd;
pub use executor::{launch, launch_with_cursor_screen, reveal_file};
pub use frame_clock::FrameClock;
pub use hotkey_worker::Hotkey;
pub use instance::{Instance, NativeSignal, Notify};
pub use monitors::{
    CursorScreenPlacement, MonitorInfo, RestorePlan, all_monitor_rects, animations_enabled,
    any_mouse_button_down, app_has_focus, centered_child_position, cursor, geometry,
    geometry_for_dock, has_mouse_capture, invalidate_animations_cache, invalidate_monitors,
    invalidate_system_dark_mode, invalidate_system_locale_cache, key_modifiers,
    monitor_info_for_name, monitor_info_for_rect, monitor_name, monitor_work_and_scale_at,
    mouse_down, needs_work_area_clip, os_scale_factor, plan_cursor_screen_placement,
    plan_restore_saved, resolve_dark_mode, system_locale, window_active,
};
pub use mouse_hook::MouseHook;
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
pub use window_frame::{
    apply_native_dark_mode, begin_launcher_drag, cancel_launcher_drag, cursor_on_resize_border,
    decorate, ensure_custom_frame, ensure_shown_no_activate, finish_edge_motion, focus,
    is_launcher_drag_active, is_native_visible, is_sizing, is_topmost, launcher_window,
    move_clipped, native_ready, outer_size_of, reanchor_launcher_drag, refresh_frame_region,
    restore_position, set_bounds, set_collapsed_appearance, set_opacity, set_owner,
    set_resize_edges, set_size_no_activate, show_without_activation, skip_taskbar, take_drag_moved,
    take_sized, topmost, with_no_activate,
};

pub fn show_menu(
    window: NativeWindow,
    items: &[crate::menus::MenuItem],
    scale: f32,
    os_scale: f32,
    dark: bool,
) -> Option<u32> {
    show_menu_at(window, items, scale, os_scale, dark, None)
}

pub use fluent_menu::show as show_menu_at;

#[cfg(test)]
mod tests {
    use super::*;
    use discovery::app_option;
    use executor::{effective_working_dir, sanitized_url_for_shell};
    use instance::{Wait, classify_wait};
    use protection::fullscreen_rect;
    use window_frame::{
        FRAME_SUBCLASS_ID, child_insert_after, ensure_frame_state, frame_proc, frame_state_ref,
    };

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
    fn missing_protocol_handler_reports_only_the_scheme_and_never_offers_relocation() {
        let target = Target::Url {
            url: "steam://run/730?token=private".into(),
        };
        for code in [2, 3, 1155] {
            let error = executor::shell_launch_error(&target, code);
            assert!(!error.relocatable());
            assert!(error.message().contains("steam"));
            assert!(!error.message().contains("private"));
        }
        assert_eq!(
            executor::shell_launch_error(&target, 5),
            LaunchError::Denied
        );
        let file = Target::File {
            path: r"C:\test.txt".into(),
        };
        assert_eq!(
            executor::shell_launch_error(&file, 1155),
            LaunchError::NoAssociation
        );
    }

    #[test]
    fn sanitizes_urls_before_shell_execute() {
        for link in [
            "STEAM://run/730//+Map%20Test/",
            "vscode://file/C:/Work/App.rs:42",
            "custom://Open/A/../B//?id=ABC%2Fxyz#Part",
            "ms-settings:display",
            "mailto:me@example.com?subject=Hello%20World",
        ] {
            assert_eq!(sanitized_url_for_shell(link).unwrap(), link);
        }
        for link in [
            "steam://run/7 30",
            "steam://run/1\r\nIconFile=test",
            "data://html",
            "C://tool.exe",
        ] {
            assert!(sanitized_url_for_shell(link).is_err());
        }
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
    fn resolves_child_z_order_from_parent_and_child_topmost_bits() {
        assert_eq!(child_insert_after(true, false), HWND_TOPMOST);
        assert_eq!(child_insert_after(true, true), HWND_TOPMOST);
        assert_eq!(child_insert_after(false, true), HWND_NOTOPMOST);
        assert_eq!(child_insert_after(false, false), HWND_TOP);
    }

    #[test]
    fn frame_state_tracks_drag_moved_and_sized_and_cleans_up_on_destroy() {
        assert!(!take_drag_moved(0));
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
            assert!(frame_state_ref(hwnd).is_none());
            assert!(!take_drag_moved(native));
            assert!(!take_sized(native));

            set_resize_edges(native, 0b0101);
            let state = ensure_frame_state(hwnd).expect("allocate FrameState");
            state.drag_moved = true;
            state.sized = true;

            assert!(take_drag_moved(native));
            assert!(!take_drag_moved(native));
            assert!(take_sized(native));
            assert!(!take_sized(native));

            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn ui_flow_docking_and_topmost_keep_owner_and_child_hidden_and_inactive() {
        use crate::{docking::CollapsedAppearance, windowing::Rect};

        struct HiddenWindow(HWND);
        impl Drop for HiddenWindow {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }

        // Exercise real HWNDs without WS_VISIBLE, activation or desktop input.
        let size = (396, 540);
        let create_hidden = || {
            HiddenWindow(unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    PCWSTR::null(),
                    WS_POPUP,
                    0,
                    0,
                    size.0 as i32,
                    size.1 as i32,
                    None,
                    None,
                    None,
                    None,
                )
                .expect("create hidden launcher test window")
            })
        };
        let owner = create_hidden();
        let child = create_hidden();
        let (hwnd, child_hwnd) = (owner.0, child.0);
        let native = hwnd.0 as NativeWindow;
        let child_native = child_hwnd.0 as NativeWindow;
        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        launcher_window(native, size, 1.0);
        // Simulate a host rewriting its cached extended styles after decoration.
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let rewritten = (ex & !WS_EX_TOOLWINDOW.0) | WS_EX_APPWINDOW.0;
            assert_ne!(SetWindowLongPtrW(hwnd, GWL_EXSTYLE, rewritten as isize), 0);
        }
        for (pinned, x, appearance) in [
            (true, 0, CollapsedAppearance::Normal),
            (false, 1 - size.0 as i32, CollapsedAppearance::StripOnly),
        ] {
            topmost(native, pinned);
            assert_eq!(is_topmost(native), pinned, "launcher before setting owner");
            topmost(child_native, pinned);
            set_owner(child_native, native);
            move_clipped(native, (x, work.y), work, size, 1.0);
            finish_edge_motion(native);
            set_collapsed_appearance(native, appearance);
            assert_eq!(
                unsafe { GetWindowLongPtrW(child_hwnd, GWLP_HWNDPARENT) },
                native
            );
            for handle in [hwnd, child_hwnd] {
                let window = handle.0 as NativeWindow;
                let ex = unsafe { GetWindowLongPtrW(handle, GWL_EXSTYLE) } as u32;
                assert_ne!(ex & WS_EX_TOOLWINDOW.0, 0);
                assert_ne!(ex & WS_EX_NOACTIVATE.0, 0);
                assert_eq!(ex & WS_EX_APPWINDOW.0, 0);
                assert_eq!(
                    is_topmost(window),
                    pinned,
                    "owner={} ex={ex:x}",
                    handle == hwnd
                );
                assert!(!is_native_visible(window));
                assert_ne!(unsafe { GetForegroundWindow() }, handle);
            }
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
                        SetWindowSubclass(hwnd, Some(frame_proc), FRAME_SUBCLASS_ID, 0).as_bool(),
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
