//! All UI display requests are admitted here, including delayed/native callbacks.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protection {
    Normal,
    Fullscreen,
    Strict,
}

/// `SHQueryUserNotificationState`, as an auxiliary signal only. `Unavailable` covers a failed
/// query, which must not disable the rules that come from geometry or an application match.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Notification {
    #[default]
    Unavailable,
    /// Set by media players and presentations too, and can outlive them.
    Busy,
    RunningD3dFullScreen,
    PresentationMode,
    Other,
}

/// Raw observations for one evaluation, including foreground evidence and session flags.
#[derive(Clone, Copy, Debug, Default)]
pub struct Signals {
    pub strict_rule: bool,
    pub fullscreen_geometry: bool,
    pub maximized_window: bool,
    /// True when the foreground HWND is unambiguously a desktop/shell surface, cloaked/NonRude
    /// window, or non-fullscreen windowed app, suppressing stale `QUNS_RUNNING_D3D_FULL_SCREEN`.
    pub windowed_foreground: bool,
    pub notification: Notification,
    pub auxiliary_open: bool,
    pub bypass: bool,
}
impl Signals {
    /// `QUNS_BUSY` is set by media players and presentations as well as games and can outlive
    /// them, so on its own it only justifies a longer wait before releasing protection.
    pub fn hold_release(&self) -> bool {
        self.notification == Notification::Busy
    }
}

/// Combined verdict, first matching row wins. There is deliberately no row where a
/// notification value produces `Normal`: being allowed to notify is not being allowed to take
/// the foreground.
pub fn decide(signals: Signals) -> Protection {
    if signals.bypass {
        Protection::Normal
    } else if signals.strict_rule {
        Protection::Strict
    } else if signals.auxiliary_open {
        Protection::Normal
    } else if signals.fullscreen_geometry
        || signals.notification == Notification::PresentationMode
        || (signals.notification == Notification::RunningD3dFullScreen
            && !signals.maximized_window
            && !signals.windowed_foreground)
    {
        Protection::Fullscreen
    } else {
        Protection::Normal
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AutoHideGuard {
    pub editor: bool,
    pub settings: bool,
    pub name: bool,
    pub file_dialog: bool,
    pub pinned: bool,
    pub modal: bool,
    pub search_open: bool,
    pub batch_mode: bool,
    pub drop_hover: bool,
    pub dragging_or_sizing: bool,
    pub popup: bool,
}
impl AutoHideGuard {
    /// Auxiliary windows or inline/file prompts that keep ordinary fullscreen protection from hiding
    /// the app while the user is actively configuring it.
    pub fn auxiliary_open(self) -> bool {
        self.editor || self.settings || self.name || self.file_dialog
    }

    /// Blocks automatic pointer-leave collapse of a docked window.
    pub fn blocks_edge_auto_collapse(self) -> bool {
        self.auxiliary_open()
            || self.pinned
            || self.modal
            || self.search_open
            || self.batch_mode
            || self.drop_hover
            || self.dragging_or_sizing
            || self.popup
    }

    /// Blocks hiding or collapsing when the app loses focus.
    /// Keeps batch selection and external file drag-hover alive (Explorer owns foreground during
    /// OLE drag-and-drop), while allowing an open search box to dismiss and hide on focus loss.
    pub fn blocks_focus_loss_hide(self) -> bool {
        self.auxiliary_open()
            || self.pinned
            || self.modal
            || self.batch_mode
            || self.drop_hover
            || self.dragging_or_sizing
            || self.popup
    }

    /// Blocks hiding or collapsing immediately after launching an entry.
    /// Explicitly excludes `search_open`, `batch_mode`, and stale `drop_hover` so launching from
    /// search/recent items always honors `hide_after_launch`.
    pub fn blocks_launch_hide(self) -> bool {
        self.editor || self.settings || self.file_dialog || self.pinned
    }

    pub fn paused(self) -> bool {
        self.blocks_edge_auto_collapse()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShowSource {
    Startup,
    Hotkey,
    Tray,
    SecondaryInstance,
    Editor,
    Settings,
    Restore,
    /// Appended so the integer the metrics log records stays comparable across releases.
    NativeMenu,
    EdgeHover,
    MiddleClick,
    DesktopDoubleClick,
    TaskbarDoubleClick,
}

pub struct DisplayPolicy {
    protection: Protection,
    release_since: Option<(Protection, Instant)>,
    generation: u64,
    bypass: bool,
}
impl Default for DisplayPolicy {
    fn default() -> Self {
        Self {
            protection: Protection::Normal,
            release_since: None,
            generation: 0,
            bypass: false,
        }
    }
}
impl DisplayPolicy {
    pub fn update(&mut self, signal: Protection, now: Instant, hold: bool) -> bool {
        let previous = self.protection;
        let strengthening = signal == Protection::Strict
            || (signal == Protection::Fullscreen && self.protection == Protection::Normal);
        if signal == self.protection
            || strengthening
            || (self.bypass && signal == Protection::Normal)
        {
            self.release_since = None;
            self.protection = signal;
        } else {
            let wait = if hold { 3000 } else { 900 };
            let (candidate, since) = self.release_since.get_or_insert((signal, now));
            if *candidate != signal {
                *candidate = signal;
                *since = now;
            }
            if now.saturating_duration_since(*since) >= Duration::from_millis(wait) {
                self.protection = signal;
                self.release_since = None;
            }
        }
        if previous != self.protection {
            self.generation += 1;
        }
        previous != self.protection
    }
    pub fn protection(&self) -> Protection {
        self.protection
    }
    pub fn ticket(&self) -> u64 {
        self.generation
    }
    pub fn allows(&self, _source: ShowSource, ticket: u64) -> bool {
        self.protection == Protection::Normal && ticket == self.generation
    }
    pub fn hotkey_enabled(&self) -> bool {
        self.protection != Protection::Strict
    }
    /// Manual override for one run only: evaluation keeps running, the verdict is pinned to
    /// `Normal`. Never persisted, so a launcher cannot be left invisible over a game by accident.
    pub fn set_bypass(&mut self, bypass: bool) -> bool {
        if self.bypass == bypass {
            return false;
        }
        self.bypass = bypass;
        self.release_since = None;
        self.generation += 1;
        true
    }
    pub fn bypass(&self) -> bool {
        self.bypass
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decide_prioritizes_bypass_strict_and_fullscreen() {
        assert_eq!(
            decide(Signals {
                strict_rule: true,
                fullscreen_geometry: true,
                notification: Notification::RunningD3dFullScreen,
                bypass: true,
                ..Default::default()
            }),
            Protection::Normal
        );
        assert_eq!(
            decide(Signals {
                strict_rule: true,
                auxiliary_open: true,
                ..Default::default()
            }),
            Protection::Strict
        );
        assert_eq!(
            decide(Signals {
                fullscreen_geometry: true,
                auxiliary_open: true,
                ..Default::default()
            }),
            Protection::Normal
        );
        assert_eq!(
            decide(Signals {
                fullscreen_geometry: true,
                ..Default::default()
            }),
            Protection::Fullscreen
        );
    }

    #[test]
    fn changing_release_target_restarts_debounce() {
        let mut p = DisplayPolicy::default();
        let now = Instant::now();
        p.update(Protection::Strict, now, false);
        p.update(Protection::Fullscreen, now, false);
        assert!(!p.update(Protection::Normal, now + Duration::from_millis(900), false));
        assert!(p.update(Protection::Normal, now + Duration::from_millis(1800), false));
    }

    #[test]
    fn display_policy_debounces_release_and_blocks_sources() {
        let mut p = DisplayPolicy::default();
        let old = p.ticket();
        let now = Instant::now();
        p.update(Protection::Strict, now, false);
        assert!(!p.hotkey_enabled());
        assert!(!p.allows(ShowSource::Hotkey, p.ticket()));

        p.update(Protection::Normal, now, false);
        assert_eq!(p.protection(), Protection::Strict);
        p.update(Protection::Normal, now + Duration::from_secs(2), false);
        assert_eq!(p.protection(), Protection::Normal);
        assert!(!p.allows(ShowSource::Hotkey, old));
        assert!(p.allows(ShowSource::Hotkey, p.ticket()));

        p.update(Protection::Strict, now + Duration::from_secs(3), false);
        assert!(p.set_bypass(true));
        assert!(p.update(Protection::Normal, now + Duration::from_secs(3), true));
        assert_eq!(p.protection(), Protection::Normal);
    }

    #[test]
    fn maximized_foreground_allows_edge_hover_after_d3d_hint_release() {
        let mut signals = Signals {
            notification: Notification::RunningD3dFullScreen,
            ..Default::default()
        };
        let mut policy = DisplayPolicy::default();
        let now = Instant::now();
        policy.update(decide(signals), now, false);
        assert!(!policy.allows(ShowSource::EdgeHover, policy.ticket()));

        signals.maximized_window = true;
        let windowed = decide(signals);
        let protected_ticket = policy.ticket();
        assert_eq!(windowed, Protection::Normal);
        policy.update(windowed, now, false);
        assert!(!policy.allows(ShowSource::EdgeHover, policy.ticket()));
        policy.update(windowed, now + Duration::from_millis(900), false);
        assert!(!policy.allows(ShowSource::EdgeHover, protected_ticket));
        assert!(policy.allows(ShowSource::EdgeHover, policy.ticket()));
        assert!(policy.allows(ShowSource::MiddleClick, policy.ticket()));
        assert_eq!(ShowSource::MiddleClick as u8, 9);
        assert_eq!(ShowSource::DesktopDoubleClick as u8, 10);
        assert_eq!(ShowSource::TaskbarDoubleClick as u8, 11);

        signals.notification = Notification::PresentationMode;
        assert_eq!(decide(signals), Protection::Fullscreen);
        signals.strict_rule = true;
        assert_eq!(decide(signals), Protection::Strict);

        // Stale D3D notification must not block an unambiguously windowed foreground app,
        // while fullscreen geometry or unclassified foreground still triggers protection.
        let stale_d3d_windowed = Signals {
            notification: Notification::RunningD3dFullScreen,
            windowed_foreground: true,
            ..Default::default()
        };
        assert_eq!(decide(stale_d3d_windowed), Protection::Normal);
        assert_eq!(
            decide(Signals {
                fullscreen_geometry: true,
                windowed_foreground: true,
                ..Default::default()
            }),
            Protection::Fullscreen
        );
        assert_eq!(
            decide(Signals {
                notification: Notification::RunningD3dFullScreen,
                ..Default::default()
            }),
            Protection::Fullscreen
        );
    }

    #[test]
    fn auto_hide_guard_separates_edge_focus_and_launch_rules() {
        let search_only = AutoHideGuard {
            search_open: true,
            ..Default::default()
        };
        assert!(search_only.blocks_edge_auto_collapse());
        assert!(!search_only.blocks_focus_loss_hide());
        assert!(!search_only.blocks_launch_hide());

        let stale_drop = AutoHideGuard {
            drop_hover: true,
            ..Default::default()
        };
        assert!(stale_drop.blocks_edge_auto_collapse());
        assert!(stale_drop.blocks_focus_loss_hide());
        assert!(!stale_drop.blocks_launch_hide());

        let batch = AutoHideGuard {
            batch_mode: true,
            ..Default::default()
        };
        assert!(batch.blocks_edge_auto_collapse());
        assert!(batch.blocks_focus_loss_hide());
        assert!(!batch.blocks_launch_hide());

        for blocking in [
            AutoHideGuard {
                pinned: true,
                ..Default::default()
            },
            AutoHideGuard {
                editor: true,
                ..Default::default()
            },
            AutoHideGuard {
                settings: true,
                ..Default::default()
            },
            AutoHideGuard {
                file_dialog: true,
                ..Default::default()
            },
        ] {
            assert!(blocking.blocks_edge_auto_collapse());
            assert!(blocking.blocks_focus_loss_hide());
            assert!(blocking.blocks_launch_hide());
        }
    }
}
