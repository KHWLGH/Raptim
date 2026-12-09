//! Cursor-screen window relocation helper for newly launched external targets.
use super::*;
use crate::windowing::Rect;
use std::{
    collections::HashSet,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

static LAUNCH_WATCH_GEN: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct LaunchMatchHint {
    pub(super) expected_exe: Option<String>,
    pub(super) is_folder: bool,
    pub(super) is_uwp: bool,
}

impl LaunchMatchHint {
    pub(super) fn from_target(target: &Target) -> Self {
        match target {
            Target::Program { path, .. } => Self {
                expected_exe: exe_name_from_path(path),
                is_folder: false,
                is_uwp: false,
            },
            Target::Folder { .. } => Self {
                expected_exe: None,
                is_folder: true,
                is_uwp: false,
            },
            Target::App { .. } => Self {
                expected_exe: None,
                is_folder: false,
                is_uwp: true,
            },
            Target::Shortcut { path, .. } => {
                match shell_actions::resolve_lnk_file(Path::new(path)) {
                    Some(Target::Program { path, .. }) => Self {
                        expected_exe: exe_name_from_path(&path),
                        is_folder: false,
                        is_uwp: false,
                    },
                    Some(Target::Folder { .. }) => Self {
                        expected_exe: None,
                        is_folder: true,
                        is_uwp: false,
                    },
                    Some(Target::App { .. }) => Self {
                        expected_exe: None,
                        is_folder: false,
                        is_uwp: true,
                    },
                    _ => Self::default(),
                }
            }
            Target::File { .. } | Target::Url { .. } => Self::default(),
        }
    }
}

fn exe_name_from_path(path: &str) -> Option<String> {
    let trimmed = path.trim().trim_matches('"');
    let name = trimmed.rsplit(['\\', '/']).next()?.trim();
    if name.is_empty() {
        return None;
    }
    let lower = name.to_lowercase();
    lower.ends_with(".exe").then_some(lower)
}

pub(super) fn can_relocate(target: &Target) -> bool {
    if matches!(
        target,
        Target::Program {
            show: ShowMode::Minimized,
            ..
        } | Target::Program { elevated: true, .. }
            | Target::Shortcut {
                show: ShowMode::Minimized,
                ..
            }
    ) {
        return false;
    }
    unsafe { GetSystemMetrics(SM_CMONITORS) > 1 }
}

fn is_ignored_window_class(class: &str) -> bool {
    matches!(
        class,
        "WorkerW"
            | "Progman"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "XamlExplorerHostIslandWindow"
            | "MultitaskingViewFrame"
            | "TaskSwitcherWnd"
            | "Windows.UI.Core.CoreWindow"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "Shell_InputSwitchTopLevelWindow"
    )
}

fn is_standard_app_window_style(style: u32, ex_style: u32, has_owner: bool) -> bool {
    (style & WS_CHILD.0) == 0
        && !has_owner
        && (ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)) == 0
        && (style & (WS_CAPTION.0 | WS_THICKFRAME.0)) != 0
}

fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Maps a window's bounds onto `target_work`, preserving proportional placement
/// and scaling size across differing monitor DPIs while clamping inside `target_work`.
fn compute_relocated_rect(
    window_rect: Rect,
    source_work: Rect,
    source_scale: f32,
    target_work: Rect,
    target_scale: f32,
) -> Rect {
    let src_s = sanitize_scale(source_scale);
    let dst_s = sanitize_scale(target_scale);
    let ratio = (dst_s / src_s).clamp(0.5, 2.0);
    let max_w = target_work.width.max(1);
    let max_h = target_work.height.max(1);
    let new_w = ((window_rect.width.max(1) as f32) * ratio)
        .round()
        .clamp(1.0, max_w as f32) as i32;
    let new_h = ((window_rect.height.max(1) as f32) * ratio)
        .round()
        .clamp(1.0, max_h as f32) as i32;

    let src_slack_x = source_work.width - window_rect.width.max(1);
    let rel_x = if src_slack_x > 0 {
        ((window_rect.x - source_work.x) as f32 / src_slack_x as f32).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let src_slack_y = source_work.height - window_rect.height.max(1);
    let rel_y = if src_slack_y > 0 {
        ((window_rect.y - source_work.y) as f32 / src_slack_y as f32).clamp(0.0, 1.0)
    } else {
        0.5
    };

    let dst_slack_x = (max_w - new_w).max(0);
    let dst_slack_y = (max_h - new_h).max(0);
    let new_x = target_work.x + (dst_slack_x as f32 * rel_x).round() as i32;
    let new_y = target_work.y + (dst_slack_y as f32 * rel_y).round() as i32;
    Rect {
        x: new_x,
        y: new_y,
        width: new_w,
        height: new_h,
    }
}

fn rect_from_win32(r: RECT) -> Rect {
    Rect {
        x: r.left,
        y: r.top,
        width: r.right - r.left,
        height: r.bottom - r.top,
    }
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as _,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
    }
}

unsafe extern "system" fn collect_visible_cb(hwnd: HWND, lparam: LPARAM) -> windows_core::BOOL {
    let set = unsafe { &mut *(lparam.0 as *mut HashSet<isize>) };
    if unsafe { IsWindowVisible(hwnd).as_bool() } && !is_cloaked(hwnd) {
        set.insert(hwnd.0 as isize);
    }
    true.into()
}

pub(super) fn snapshot_visible_windows() -> HashSet<isize> {
    let mut set = HashSet::new();
    unsafe {
        let _ = EnumWindows(
            Some(collect_visible_cb),
            LPARAM(&mut set as *mut HashSet<isize> as isize),
        );
    }
    set
}

fn monitor_info(monitor: HMONITOR) -> Option<(Rect, Rect, f32)> {
    unsafe {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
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
        Some((
            rect_from_win32(info.rcMonitor),
            rect_from_win32(info.rcWork),
            scale,
        ))
    }
}

unsafe extern "system" fn child_pid_cb(hwnd: HWND, lparam: LPARAM) -> windows_core::BOOL {
    let state = unsafe { &mut *(lparam.0 as *mut (u32, bool)) };
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == state.0 {
        state.1 = true;
        false.into()
    } else {
        true.into()
    }
}

fn window_has_child_pid(hwnd: HWND, target_pid: u32) -> bool {
    let mut state = (target_pid, false);
    unsafe {
        let _ = EnumChildWindows(
            Some(hwnd),
            Some(child_pid_cb),
            LPARAM(&mut state as *mut (u32, bool) as isize),
        );
    }
    state.1
}

fn is_window_fullscreen(hwnd: HWND, maximized: bool) -> bool {
    if maximized {
        return false;
    }
    unsafe {
        let mut bounds = RECT::default();
        let mut tolerance = 8;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut bounds as *mut _ as _,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_err()
        {
            if GetWindowRect(hwnd, &mut bounds).is_err() {
                return false;
            }
            tolerance = 24;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }
        protection::fullscreen_rect(bounds, info.rcMonitor, tolerance)
    }
}

struct CandidateWindow {
    hwnd: HWND,
    pid: u32,
    class_name: String,
    image_path: Option<String>,
}

fn window_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..len])
}

fn candidate_eligible(
    hwnd: HWND,
    existing: &HashSet<isize>,
    own_pid: u32,
    protected_apps: &[String],
) -> Option<(u32, String, Option<String>)> {
    if existing.contains(&(hwnd.0 as isize)) {
        return None;
    }
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || is_cloaked(hwnd) {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == own_pid {
            return None;
        }
        let has_owner = GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.0.is_null());
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if !is_standard_app_window_style(style, ex_style, has_owner) {
            return None;
        }
        let class_name = window_class_name(hwnd);
        if is_ignored_window_class(&class_name) {
            return None;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
        if rect.right - rect.left < 120 || rect.bottom - rect.top < 80 {
            return None;
        }
        let maximized = IsZoomed(hwnd).as_bool();
        if is_window_fullscreen(hwnd, maximized) {
            return None;
        }
        let image_path = protection::query_image_path(pid);
        if let Some(path) = image_path.as_deref()
            && protected_apps
                .iter()
                .any(|rule| protection::rule_matches_path(rule, path))
        {
            return None;
        }
        Some((pid, class_name, image_path))
    }
}

struct EnumCandidateState<'a> {
    existing: &'a HashSet<isize>,
    own_pid: u32,
    protected_apps: &'a [String],
    out: Vec<CandidateWindow>,
}

unsafe extern "system" fn collect_candidates_cb(hwnd: HWND, lparam: LPARAM) -> windows_core::BOOL {
    let state = unsafe { &mut *(lparam.0 as *mut EnumCandidateState<'_>) };
    if let Some((pid, class_name, image_path)) =
        candidate_eligible(hwnd, state.existing, state.own_pid, state.protected_apps)
    {
        state.out.push(CandidateWindow {
            hwnd,
            pid,
            class_name,
            image_path,
        });
    }
    true.into()
}

fn enumerate_candidates(
    existing: &HashSet<isize>,
    own_pid: u32,
    protected_apps: &[String],
) -> Vec<CandidateWindow> {
    let mut state = EnumCandidateState {
        existing,
        own_pid,
        protected_apps,
        out: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(
            Some(collect_candidates_cb),
            LPARAM(&mut state as *mut EnumCandidateState<'_> as isize),
        );
    }
    state.out
}

fn clamp_hwnd_to_work(hwnd: HWND, work: Rect) {
    let mut live = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut live) }.is_err() {
        return;
    }
    let live_rect = rect_from_win32(live);
    let max_w = work.width.max(1);
    let max_h = work.height.max(1);
    let w = live_rect.width.clamp(1, max_w);
    let h = live_rect.height.clamp(1, max_h);
    let x = live_rect.x.clamp(work.x, work.x + (max_w - w).max(0));
    let y = live_rect.y.clamp(work.y, work.y + (max_h - h).max(0));
    if (x, y, w, h) != (live_rect.x, live_rect.y, live_rect.width, live_rect.height) {
        let _ = unsafe { SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
    }
}

fn relocate_hwnd(
    hwnd: HWND,
    target_monitor: HMONITOR,
    target_work: Rect,
    target_scale: f32,
) -> bool {
    unsafe {
        let source_monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if source_monitor == target_monitor {
            return true;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return false;
        }
        let (_, src_work, src_scale) =
            monitor_info(source_monitor).unwrap_or((target_work, target_work, target_scale));
        let dst = compute_relocated_rect(
            rect_from_win32(rect),
            src_work,
            src_scale,
            target_work,
            target_scale,
        );
        let maximized = IsZoomed(hwnd).as_bool();
        if maximized {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        if SetWindowPos(
            hwnd,
            None,
            dst.x,
            dst.y,
            dst.width,
            dst.height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .is_err()
        {
            return false;
        }
        if (src_scale - target_scale).abs() > 0.01 {
            clamp_hwnd_to_work(hwnd, target_work);
        }
        if maximized {
            let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
        }
        true
    }
}

pub(super) fn spawn_relocate_watcher(
    target_monitor: HMONITOR,
    existing: HashSet<isize>,
    launched_pid: Option<u32>,
    hint: LaunchMatchHint,
    protected_apps: Vec<String>,
) {
    let Some((_, target_work, target_scale)) = monitor_info(target_monitor) else {
        return;
    };
    let my_gen = LAUNCH_WATCH_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let target_monitor_raw = target_monitor.0 as isize;
    let _ = thread::Builder::new()
        .name("edge-launch-relocate".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            let target_monitor = HMONITOR(target_monitor_raw as *mut _);
            let own_pid = unsafe { GetCurrentProcessId() };
            let start = Instant::now();
            let timeout = Duration::from_millis(3500);
            let generic_hint = launched_pid.is_none()
                && hint.expected_exe.is_none()
                && !hint.is_folder
                && !hint.is_uwp;

            let matched = loop {
                if LAUNCH_WATCH_GEN.load(Ordering::SeqCst) != my_gen || start.elapsed() >= timeout {
                    return;
                }
                if let Ok(QUNS_RUNNING_D3D_FULL_SCREEN) = unsafe { SHQueryUserNotificationState() }
                {
                    return;
                }

                let candidates = enumerate_candidates(&existing, own_pid, &protected_apps);
                let exact = candidates
                    .iter()
                    .find(|c| launched_pid.is_some_and(|p| c.pid == p))
                    .or_else(|| {
                        if hint.is_uwp
                            && let Some(pid) = launched_pid
                        {
                            candidates.iter().find(|c| {
                                c.class_name == "ApplicationFrameWindow"
                                    && window_has_child_pid(c.hwnd, pid)
                            })
                        } else {
                            None
                        }
                    })
                    .or_else(|| {
                        hint.is_folder
                            .then(|| candidates.iter().find(|c| c.class_name == "CabinetWClass"))
                            .flatten()
                    })
                    .or_else(|| {
                        let expected = hint.expected_exe.as_deref()?;
                        candidates.iter().find(|c| {
                            c.image_path
                                .as_deref()
                                .and_then(exe_name_from_path)
                                .as_deref()
                                == Some(expected)
                        })
                    });

                if let Some(candidate) = exact {
                    break candidate.hwnd;
                }

                if generic_hint || start.elapsed() >= Duration::from_millis(120) {
                    let fg = unsafe { GetForegroundWindow() };
                    if !fg.0.is_null()
                        && let Some(candidate) = candidates.iter().find(|c| c.hwnd == fg)
                    {
                        break candidate.hwnd;
                    }
                }

                thread::sleep(Duration::from_millis(40));
            };

            if unsafe { MonitorFromWindow(matched, MONITOR_DEFAULTTONEAREST) } == target_monitor {
                return;
            }
            if !relocate_hwnd(matched, target_monitor, target_work, target_scale) {
                return;
            }

            // Re-check once after 180 ms in case the target app applied saved window bounds
            // immediately after mapping.
            for _ in 0..4 {
                if LAUNCH_WATCH_GEN.load(Ordering::SeqCst) != my_gen || any_mouse_button_down() {
                    return;
                }
                thread::sleep(Duration::from_millis(45));
            }
            if LAUNCH_WATCH_GEN.load(Ordering::SeqCst) != my_gen || any_mouse_button_down() {
                return;
            }
            unsafe {
                if IsWindow(Some(matched)).as_bool()
                    && IsWindowVisible(matched).as_bool()
                    && !IsIconic(matched).as_bool()
                    && !is_cloaked(matched)
                    && !is_window_fullscreen(matched, IsZoomed(matched).as_bool())
                    && MonitorFromWindow(matched, MONITOR_DEFAULTTONEAREST) != target_monitor
                {
                    let _ = relocate_hwnd(matched, target_monitor, target_work, target_scale);
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_relocated_rect_across_dpi_and_negative_origins() {
        let src_work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let dst_work = Rect {
            x: -2560,
            y: 0,
            width: 2560,
            height: 1400,
        };

        // Centered window on 1920x1040@100% -> scaled cleanly on 2560x1400@150%.
        let win = Rect {
            x: 560,
            y: 220,
            width: 800,
            height: 600,
        };
        let moved = compute_relocated_rect(win, src_work, 1.0, dst_work, 1.5);
        assert_eq!(
            moved,
            Rect {
                x: -1880,
                y: 250,
                width: 1200,
                height: 900,
            }
        );

        // Top-left window stays pinned to negative secondary monitor top-left.
        let top_left = Rect {
            x: 0,
            y: 0,
            width: 600,
            height: 400,
        };
        assert_eq!(
            compute_relocated_rect(top_left, src_work, 1.0, dst_work, 1.0),
            Rect {
                x: -2560,
                y: 0,
                width: 600,
                height: 400,
            }
        );

        // Window on 2560x1400@150% (-2460, 50 = 100px / 50px inside dst_work) -> scaled cleanly to 1920x1040@100%.
        let big = Rect {
            x: -2460,
            y: 50,
            width: 2400,
            height: 1300,
        };
        let clamped = compute_relocated_rect(big, dst_work, 1.5, src_work, 1.0);
        assert_eq!(
            clamped,
            Rect {
                x: 200,
                y: 87,
                width: 1600,
                height: 867,
            }
        );

        let huge = Rect {
            x: 0,
            y: 0,
            width: 4000,
            height: 2500,
        };
        assert_eq!(
            compute_relocated_rect(huge, src_work, 1.0, src_work, 1.0),
            src_work
        );
    }

    #[test]
    fn filters_window_classes_and_styles_conservatively() {
        assert!(is_ignored_window_class("WorkerW"));
        assert!(is_ignored_window_class("Shell_TrayWnd"));
        assert!(is_ignored_window_class("Windows.UI.Core.CoreWindow"));
        assert!(!is_ignored_window_class("Chrome_WidgetWin_1"));
        assert!(!is_ignored_window_class("CabinetWClass"));

        assert!(is_standard_app_window_style(
            WS_CAPTION.0 | WS_THICKFRAME.0,
            0,
            false
        ));
        assert!(is_standard_app_window_style(WS_THICKFRAME.0, 0, false));
        assert!(!is_standard_app_window_style(
            WS_CHILD.0 | WS_CAPTION.0,
            0,
            false
        ));
        assert!(!is_standard_app_window_style(WS_CAPTION.0, 0, true));
        assert!(!is_standard_app_window_style(
            WS_CAPTION.0,
            WS_EX_TOOLWINDOW.0,
            false
        ));
        assert!(!is_standard_app_window_style(
            WS_CAPTION.0,
            WS_EX_NOACTIVATE.0,
            false
        ));
        // Borderless splash/fullscreen windows without caption or sizing frame are ignored.
        assert!(!is_standard_app_window_style(WS_POPUP.0, 0, false));
    }

    #[test]
    fn extracts_exe_names_and_target_match_hints() {
        assert_eq!(
            exe_name_from_path(r#"  "C:\Program Files\App\Code.EXE" "#).as_deref(),
            Some("code.exe")
        );
        assert_eq!(
            exe_name_from_path("./Tools/笔记工具.exe").as_deref(),
            Some("笔记工具.exe")
        );
        assert_eq!(exe_name_from_path(r"C:\Docs\readme.txt"), None);

        assert_eq!(
            LaunchMatchHint::from_target(&Target::Program {
                path: r"C:\Windows\System32\notepad.exe".into(),
                arguments: String::new(),
                working_dir: String::new(),
                elevated: false,
                show: ShowMode::Normal,
            }),
            LaunchMatchHint {
                expected_exe: Some("notepad.exe".into()),
                is_folder: false,
                is_uwp: false,
            }
        );
        assert_eq!(
            LaunchMatchHint::from_target(&Target::Folder {
                path: r"C:\Windows".into(),
            }),
            LaunchMatchHint {
                expected_exe: None,
                is_folder: true,
                is_uwp: false,
            }
        );
        assert_eq!(
            LaunchMatchHint::from_target(&Target::App {
                aumid: "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".into(),
            }),
            LaunchMatchHint {
                expected_exe: None,
                is_folder: false,
                is_uwp: true,
            }
        );
        assert_eq!(
            LaunchMatchHint::from_target(&Target::Url {
                url: "https://example.com".into(),
            }),
            LaunchMatchHint::default()
        );
        assert_eq!(
            LaunchMatchHint::from_target(&Target::File {
                path: r"C:\Docs\note.md".into(),
            }),
            LaunchMatchHint::default()
        );
    }
}
