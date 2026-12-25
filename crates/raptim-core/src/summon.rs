//! Pure summon trigger definitions, double-click state machine, mouse hook config,
//! and UIA/MSAA blank-area classification predicates (zero Win32 dependencies).

use crate::policy::ShowSource;

/// Logical source that requests summoning (or toggling) the main launcher window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SummonTrigger {
    Hotkey,
    MiddleClick,
    DesktopDoubleClick,
    TaskbarDoubleClick,
    EdgeHover,
    Tray,
    SecondaryInstance,
}

impl SummonTrigger {
    /// Returns `true` when re-triggering while active can collapse/hide the launcher.
    pub const fn is_toggleable(self) -> bool {
        matches!(
            self,
            Self::Hotkey | Self::MiddleClick | Self::DesktopDoubleClick | Self::TaskbarDoubleClick
        )
    }

    /// Returns `true` when the trigger honors the user's summon position (Center / At Cursor).
    pub const fn applies_summon_position(self) -> bool {
        matches!(
            self,
            Self::Hotkey | Self::MiddleClick | Self::DesktopDoubleClick | Self::TaskbarDoubleClick
        )
    }

    /// Returns `true` when toggling off while search is open should dismiss search and hide.
    pub const fn dismisses_search_on_toggle(self) -> bool {
        matches!(self, Self::Hotkey)
    }

    /// Maps this trigger onto the stable `ShowSource` enum recorded in protection logs.
    pub const fn show_source(self) -> ShowSource {
        match self {
            Self::Hotkey => ShowSource::Hotkey,
            Self::MiddleClick => ShowSource::MiddleClick,
            Self::DesktopDoubleClick => ShowSource::DesktopDoubleClick,
            Self::TaskbarDoubleClick => ShowSource::TaskbarDoubleClick,
            Self::EdgeHover => ShowSource::EdgeHover,
            Self::Tray => ShowSource::Tray,
            Self::SecondaryInstance => ShowSource::SecondaryInstance,
        }
    }
}

/// Shell blank region watched by the passive left double-click summon detector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoubleClickZone {
    Desktop,
    Taskbar,
}

impl DoubleClickZone {
    pub const fn trigger(self) -> SummonTrigger {
        match self {
            Self::Desktop => SummonTrigger::DesktopDoubleClick,
            Self::Taskbar => SummonTrigger::TaskbarDoubleClick,
        }
    }
}

/// System double-click timing and spatial tolerances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoubleClickMetrics {
    pub max_interval_ms: u32,
    pub max_dx: i32,
    pub max_dy: i32,
}

impl Default for DoubleClickMetrics {
    fn default() -> Self {
        Self {
            max_interval_ms: 500,
            max_dx: 4,
            max_dy: 4,
        }
    }
}

/// Unified configuration driving the lazily-spawned low-level mouse hook worker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseHookConfig {
    pub middle_click: bool,
    pub middle_long_press: bool,
    pub middle_desktop_taskbar_only: bool,
    pub double_click_desktop: bool,
    pub double_click_taskbar: bool,
}

impl MouseHookConfig {
    pub const fn any_enabled(self) -> bool {
        self.middle_click || self.double_click_desktop || self.double_click_taskbar
    }

    pub const fn double_click_enabled(self) -> bool {
        self.double_click_desktop || self.double_click_taskbar
    }

    pub const fn zone_enabled(self, zone: DoubleClickZone) -> bool {
        match zone {
            DoubleClickZone::Desktop => self.double_click_desktop,
            DoubleClickZone::Taskbar => self.double_click_taskbar,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingDown {
    x: i32,
    y: i32,
    down_time: u32,
    zone: DoubleClickZone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CompletedClick {
    x: i32,
    y: i32,
    down_time: u32,
    up_time: u32,
    zone: DoubleClickZone,
}

/// Passive pure state machine recognizing clean left double-clicks on blank shell zones.
///
/// Emits on the second clean `left_up` so double-click drags never misfire and releasing
/// button 2 cannot click an item inside a launcher summoned at the cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DoubleClickMachine {
    pending_down: Option<PendingDown>,
    first: Option<CompletedClick>,
}

impl DoubleClickMachine {
    pub const fn new() -> Self {
        Self {
            pending_down: None,
            first: None,
        }
    }

    pub fn reset(&mut self) {
        self.pending_down = None;
        self.first = None;
    }

    pub fn is_tracking_move(&self) -> bool {
        self.pending_down.is_some()
    }

    pub fn on_left_down(
        &mut self,
        x: i32,
        y: i32,
        time_ms: u32,
        zone: Option<DoubleClickZone>,
        modifiers_down: bool,
        metrics: DoubleClickMetrics,
    ) {
        let Some(zone) = zone.filter(|_| !modifiers_down) else {
            self.reset();
            return;
        };
        if let Some(prev) = self.first {
            let max_dx = metrics.max_dx.max(0) as u32;
            let max_dy = metrics.max_dy.max(0) as u32;
            let expired = time_ms.wrapping_sub(prev.down_time) > metrics.max_interval_ms;
            let far = x.abs_diff(prev.x) > max_dx || y.abs_diff(prev.y) > max_dy;
            if prev.zone != zone || expired || far {
                self.first = None;
            }
        }
        self.pending_down = Some(PendingDown {
            x,
            y,
            down_time: time_ms,
            zone,
        });
    }

    pub fn on_move(&mut self, x: i32, y: i32, metrics: DoubleClickMetrics) {
        let Some(down) = self.pending_down else {
            return;
        };
        let max_dx = metrics.max_dx.max(6) as u32;
        let max_dy = metrics.max_dy.max(6) as u32;
        if x.abs_diff(down.x) > max_dx || y.abs_diff(down.y) > max_dy {
            self.reset();
        }
    }

    pub fn on_cancel(&mut self) {
        self.reset();
    }

    pub fn on_left_up(
        &mut self,
        x: i32,
        y: i32,
        time_ms: u32,
        zone: Option<DoubleClickZone>,
        modifiers_down: bool,
        metrics: DoubleClickMetrics,
    ) -> Option<DoubleClickZone> {
        let down = self.pending_down.take()?;
        let drag_dx = metrics.max_dx.max(6) as u32;
        let drag_dy = metrics.max_dy.max(6) as u32;
        let held_too_long = time_ms.wrapping_sub(down.down_time) > metrics.max_interval_ms;
        let moved_far = x.abs_diff(down.x) > drag_dx || y.abs_diff(down.y) > drag_dy;
        if modifiers_down || zone != Some(down.zone) || held_too_long || moved_far {
            self.first = None;
            return None;
        }
        if let Some(prev) = self.first.take() {
            let max_dx = metrics.max_dx.max(0) as u32;
            let max_dy = metrics.max_dy.max(0) as u32;
            let within_time =
                down.down_time.wrapping_sub(prev.down_time) <= metrics.max_interval_ms;
            let within_space = x.abs_diff(prev.x) <= max_dx && y.abs_diff(prev.y) <= max_dy;
            if prev.zone == down.zone && within_time && within_space {
                return Some(down.zone);
            }
        }
        self.first = Some(CompletedClick {
            x,
            y,
            down_time: down.down_time,
            up_time: time_ms,
            zone: down.zone,
        });
        None
    }
}

/// Returns `true` when a UIA element under the cursor represents blank desktop background
/// rather than a desktop icon (`ListItem`) or interactive control.
pub fn is_desktop_blank_control(control_type: i32, class_name: &str) -> bool {
    const UIA_LIST: i32 = 50008;
    const UIA_WINDOW: i32 = 50032;
    const UIA_PANE: i32 = 50033;
    if !matches!(control_type, UIA_LIST | UIA_PANE | UIA_WINDOW) {
        return false;
    }
    class_name.is_empty()
        || matches!(
            class_name,
            "SysListView32" | "SHELLDLL_DefView" | "Progman" | "WorkerW"
        )
}

/// Returns `true` when a UIA element on the Windows 10/11 taskbar represents blank background
/// rather than an app button, start/search/widgets/task-view button, clock, or tray icon.
pub fn is_taskbar_blank_control(control_type: i32, class_name: &str, automation_id: &str) -> bool {
    // Reject all known interactive control types explicitly.
    const UIA_BUTTON: i32 = 50000;
    const UIA_CHECKBOX: i32 = 50002;
    const UIA_COMBOBOX: i32 = 50003;
    const UIA_EDIT: i32 = 50004;
    const UIA_HYPERLINK: i32 = 50005;
    const UIA_IMAGE: i32 = 50006;
    const UIA_LIST_ITEM: i32 = 50007;
    const UIA_MENU: i32 = 50009;
    const UIA_MENU_BAR: i32 = 50010;
    const UIA_MENU_ITEM: i32 = 50011;
    const UIA_TAB_ITEM: i32 = 50019;
    const UIA_TEXT: i32 = 50020;
    const UIA_TOOLBAR: i32 = 50021;
    const UIA_GROUP: i32 = 50026;
    const UIA_SPLIT_BUTTON: i32 = 50031;
    const UIA_WINDOW: i32 = 50032;
    const UIA_PANE: i32 = 50033;

    if matches!(
        control_type,
        UIA_BUTTON
            | UIA_CHECKBOX
            | UIA_COMBOBOX
            | UIA_EDIT
            | UIA_HYPERLINK
            | UIA_IMAGE
            | UIA_LIST_ITEM
            | UIA_MENU
            | UIA_MENU_BAR
            | UIA_MENU_ITEM
            | UIA_TAB_ITEM
            | UIA_TEXT
            | UIA_SPLIT_BUTTON
    ) {
        return false;
    }

    if !matches!(
        control_type,
        UIA_PANE | UIA_TOOLBAR | UIA_WINDOW | UIA_GROUP
    ) {
        return false;
    }

    let id_lower = automation_id.to_ascii_lowercase();
    let cls_lower = class_name.to_ascii_lowercase();
    const REJECT_SUBSTRINGS: &[&str] = &[
        "startbutton",
        "searchbutton",
        "taskview",
        "widgetsbutton",
        "tasklistbutton",
        "systemtrayicon",
        "clockbutton",
        "notifyicon",
        "showdesktop",
        "actioncenter",
        "chevron",
        "traybutton",
    ];
    if REJECT_SUBSTRINGS
        .iter()
        .any(|needle| id_lower.contains(needle) || cls_lower.contains(needle))
    {
        return false;
    }

    class_name.is_empty()
        || matches!(
            class_name,
            "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Composition.DesktopWindowContentBridge"
                | "MSTaskSwWClass"
                | "MSTaskListWClass"
                | "ReBarWindow32"
                | "TaskbarFrame"
                | "Windows.UI.Input.InputSite.WindowClass"
                | "TrayNotifyWnd"
                | "Taskbar.TaskbarFrameAutomationPeer"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    const METRICS: DoubleClickMetrics = DoubleClickMetrics {
        max_interval_ms: 500,
        max_dx: 4,
        max_dy: 4,
    };

    #[test]
    fn summon_trigger_semantics_match_contract() {
        assert!(SummonTrigger::Hotkey.is_toggleable());
        assert!(SummonTrigger::DesktopDoubleClick.is_toggleable());
        assert!(SummonTrigger::TaskbarDoubleClick.is_toggleable());
        assert!(!SummonTrigger::EdgeHover.is_toggleable());
        assert!(!SummonTrigger::Tray.is_toggleable());

        assert!(SummonTrigger::DesktopDoubleClick.applies_summon_position());
        assert!(SummonTrigger::TaskbarDoubleClick.applies_summon_position());
        assert!(!SummonTrigger::SecondaryInstance.applies_summon_position());

        assert!(SummonTrigger::Hotkey.dismisses_search_on_toggle());
        assert!(!SummonTrigger::DesktopDoubleClick.dismisses_search_on_toggle());
        assert_eq!(
            SummonTrigger::DesktopDoubleClick.show_source(),
            ShowSource::DesktopDoubleClick
        );
        assert_eq!(
            SummonTrigger::TaskbarDoubleClick.show_source(),
            ShowSource::TaskbarDoubleClick
        );
    }

    #[test]
    fn mouse_hook_config_enables_only_when_needed() {
        let off = MouseHookConfig::default();
        assert!(!off.any_enabled());
        assert!(!off.double_click_enabled());

        let desktop_only = MouseHookConfig {
            double_click_desktop: true,
            ..MouseHookConfig::default()
        };
        assert!(desktop_only.any_enabled());
        assert!(desktop_only.double_click_enabled());
        assert!(desktop_only.zone_enabled(DoubleClickZone::Desktop));
        assert!(!desktop_only.zone_enabled(DoubleClickZone::Taskbar));
    }

    #[test]
    fn double_click_machine_detects_clean_pair_and_resets_after_trigger() {
        let mut m = DoubleClickMachine::new();
        m.on_left_down(
            100,
            100,
            1000,
            Some(DoubleClickZone::Desktop),
            false,
            METRICS,
        );
        assert_eq!(
            m.on_left_up(
                102,
                101,
                1060,
                Some(DoubleClickZone::Desktop),
                false,
                METRICS
            ),
            None
        );
        m.on_left_down(
            103,
            102,
            1300,
            Some(DoubleClickZone::Desktop),
            false,
            METRICS,
        );
        assert_eq!(
            m.on_left_up(
                103,
                102,
                1360,
                Some(DoubleClickZone::Desktop),
                false,
                METRICS
            ),
            Some(DoubleClickZone::Desktop)
        );
        // Immediate third click starts a fresh sequence and does not double-fire.
        m.on_left_down(
            103,
            102,
            1450,
            Some(DoubleClickZone::Desktop),
            false,
            METRICS,
        );
        assert_eq!(
            m.on_left_up(
                103,
                102,
                1500,
                Some(DoubleClickZone::Desktop),
                false,
                METRICS
            ),
            None
        );
    }

    #[test]
    fn double_click_machine_rejects_timeout_distance_drag_modifier_cross_zone_and_cancel() {
        let mut m = DoubleClickMachine::new();

        // Timeout
        m.on_left_down(10, 10, 1000, Some(DoubleClickZone::Taskbar), false, METRICS);
        m.on_left_up(10, 10, 1050, Some(DoubleClickZone::Taskbar), false, METRICS);
        m.on_left_down(10, 10, 1501, Some(DoubleClickZone::Taskbar), false, METRICS);
        assert_eq!(
            m.on_left_up(10, 10, 1550, Some(DoubleClickZone::Taskbar), false, METRICS),
            None
        );

        // Distance exceeded
        m.reset();
        m.on_left_down(10, 10, 2000, Some(DoubleClickZone::Desktop), false, METRICS);
        m.on_left_up(10, 10, 2040, Some(DoubleClickZone::Desktop), false, METRICS);
        m.on_left_down(15, 10, 2200, Some(DoubleClickZone::Desktop), false, METRICS);
        assert_eq!(
            m.on_left_up(15, 10, 2240, Some(DoubleClickZone::Desktop), false, METRICS),
            None
        );

        // Drag cancel on move
        m.reset();
        m.on_left_down(10, 10, 3000, Some(DoubleClickZone::Desktop), false, METRICS);
        m.on_move(20, 10, METRICS);
        assert!(!m.is_tracking_move());
        assert_eq!(
            m.on_left_up(20, 10, 3040, Some(DoubleClickZone::Desktop), false, METRICS),
            None
        );

        // Modifier held
        m.reset();
        m.on_left_down(10, 10, 4000, Some(DoubleClickZone::Desktop), false, METRICS);
        m.on_left_up(10, 10, 4040, Some(DoubleClickZone::Desktop), false, METRICS);
        m.on_left_down(10, 10, 4200, Some(DoubleClickZone::Desktop), true, METRICS);
        assert_eq!(
            m.on_left_up(10, 10, 4240, Some(DoubleClickZone::Desktop), true, METRICS),
            None
        );

        // Cross-zone
        m.reset();
        m.on_left_down(10, 10, 5000, Some(DoubleClickZone::Desktop), false, METRICS);
        m.on_left_up(10, 10, 5040, Some(DoubleClickZone::Desktop), false, METRICS);
        m.on_left_down(10, 10, 5200, Some(DoubleClickZone::Taskbar), false, METRICS);
        assert_eq!(
            m.on_left_up(10, 10, 5240, Some(DoubleClickZone::Taskbar), false, METRICS),
            None
        );

        // Right/middle/wheel cancel
        m.reset();
        m.on_left_down(10, 10, 6000, Some(DoubleClickZone::Desktop), false, METRICS);
        m.on_left_up(10, 10, 6040, Some(DoubleClickZone::Desktop), false, METRICS);
        m.on_cancel();
        m.on_left_down(10, 10, 6200, Some(DoubleClickZone::Desktop), false, METRICS);
        assert_eq!(
            m.on_left_up(10, 10, 6240, Some(DoubleClickZone::Desktop), false, METRICS),
            None
        );

        // Wraparound timestamp works cleanly
        m.reset();
        let t0 = u32::MAX - 50;
        m.on_left_down(10, 10, t0, Some(DoubleClickZone::Desktop), false, METRICS);
        m.on_left_up(
            10,
            10,
            t0.wrapping_add(30),
            Some(DoubleClickZone::Desktop),
            false,
            METRICS,
        );
        m.on_left_down(
            10,
            10,
            t0.wrapping_add(200),
            Some(DoubleClickZone::Desktop),
            false,
            METRICS,
        );
        assert_eq!(
            m.on_left_up(
                10,
                10,
                t0.wrapping_add(240),
                Some(DoubleClickZone::Desktop),
                false,
                METRICS
            ),
            Some(DoubleClickZone::Desktop)
        );
    }

    #[test]
    fn desktop_blank_control_predicate_accepts_list_and_rejects_icons() {
        assert!(is_desktop_blank_control(50008, "SysListView32"));
        assert!(is_desktop_blank_control(50033, "SHELLDLL_DefView"));
        assert!(is_desktop_blank_control(50032, "Progman"));
        assert!(is_desktop_blank_control(50033, "WorkerW"));
        assert!(is_desktop_blank_control(50033, ""));
        assert!(!is_desktop_blank_control(50007, "SysListView32"));
        assert!(!is_desktop_blank_control(50000, "SysListView32"));
        assert!(!is_desktop_blank_control(50033, "Chrome_WidgetWin_1"));
    }

    #[test]
    fn taskbar_blank_control_predicate_accepts_containers_and_rejects_buttons() {
        assert!(is_taskbar_blank_control(50032, "Shell_TrayWnd", ""));
        assert!(is_taskbar_blank_control(
            50033,
            "Windows.UI.Composition.DesktopWindowContentBridge",
            "TaskbarFrame"
        ));
        assert!(is_taskbar_blank_control(50021, "MSTaskListWClass", ""));
        assert!(is_taskbar_blank_control(50033, "", ""));
        assert!(!is_taskbar_blank_control(
            50000,
            "Shell_TrayWnd",
            "StartButton"
        ));
        assert!(!is_taskbar_blank_control(
            50033,
            "TaskbarFrame",
            "SystemTrayIcon"
        ));
        assert!(!is_taskbar_blank_control(50020, "", "ClockButton"));
        assert!(!is_taskbar_blank_control(50031, "", "WidgetsButton"));
        assert!(!is_taskbar_blank_control(50033, "Chrome_WidgetWin_1", ""));
    }
}
