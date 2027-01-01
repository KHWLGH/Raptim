//! Core application state, `EventSink`, zero-idle `Scheduler`, `UiCommand`, and modular
//! per-window view state structs designed for parallel Wave 3 feature work.

use crate::icons::IconStore;
pub use crate::views::{
    editor_view::EditorState,
    main_view::MainViewState,
    settings_view::SettingsState,
    tools_view::{BrokenItem, ToolsState},
};
use cpui::{AppControl, Waker};
use raptim_core::{
    diagnostics,
    docking::{DockAnchor, Edge, EdgeHold, FocusHide, Motion},
    icons::IconKey,
    importing::{ExternalDrop, ScannedFolder},
    launch::Failure,
    model::{Collection, EffectiveView, Entry, LayoutMode, Settings},
    platform::{self, DiscoveredApp, NativeSignal, ProtectionCache},
    policy::{DisplayPolicy, ShowSource},
    search::SearchIndex,
    session::{Browsing, DragState, MainWindowPhase, NoticeQueue, SearchScope, WindowState},
    storage::{InitialState, PreparedRestore, Store},
    windowing::ScaleMode,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub const MAIN_MIN_LOGICAL: (f32, f32) = (320.0, 360.0);
pub const MAIN_DEFAULT_LOGICAL: (f32, f32) = (396.0, 540.0);
pub const SETTINGS_MIN_LOGICAL: (f32, f32) = (420.0, 380.0);
pub const SETTINGS_DEFAULT_LOGICAL: (f32, f32) = (472.0, 492.0);
pub const EDITOR_MIN_LOGICAL: (f32, f32) = (420.0, 380.0);
pub const EDITOR_DEFAULT_LOGICAL: (f32, f32) = (472.0, 492.0);

/// Per-window lifecycle, logical size memory, and scale curve for a secondary child window
/// (`SettingsWindow` or `EditorWindow`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChildWindowSlot {
    pub hwnd_initialized: bool,
    pub open_pending: bool,
    pub base_logical: (f32, f32),
    pub min_logical: (f32, f32),
    pub target_zoom: f32,
    pub scale_mode: ScaleMode,
    pub reconcile_base: bool,
}

impl ChildWindowSlot {
    pub const fn settings(initial_zoom: f32) -> Self {
        Self {
            hwnd_initialized: false,
            open_pending: false,
            base_logical: SETTINGS_DEFAULT_LOGICAL,
            min_logical: SETTINGS_MIN_LOGICAL,
            target_zoom: initial_zoom,
            scale_mode: ScaleMode::Damped,
            reconcile_base: true,
        }
    }

    pub const fn editor(initial_zoom: f32) -> Self {
        Self {
            hwnd_initialized: false,
            open_pending: false,
            base_logical: EDITOR_DEFAULT_LOGICAL,
            min_logical: EDITOR_MIN_LOGICAL,
            target_zoom: initial_zoom,
            scale_mode: ScaleMode::Full,
            reconcile_base: false,
        }
    }

    pub fn mark_closed(&mut self) {
        self.open_pending = false;
        self.hwnd_initialized = false;
    }
}

/// Spawns a named background worker thread using the standard OS thread stack (safe for Win32
/// Shell extensions, WIC, and WinHTTP) and logs any thread creation error via `diagnostics`.
pub(crate) fn spawn_bg(name: &str, f: impl FnOnce() + Send + 'static) -> bool {
    match std::thread::Builder::new().name(name.into()).spawn(f) {
        Ok(_) => true,
        Err(err) => {
            diagnostics::error("thread-spawn", &format!("{name}: {err}"));
            false
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewChange {
    IconSize(u8),
    Layout(LayoutMode),
    ToggleIconLabels,
    ToggleSingleLineIconLabels,
    ToggleWaterfall,
    SetWaterfallFoldAll { collapsed: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntryAction {
    RevealInExplorer,
    CopyTarget,
    RunAsAdmin,
    ShellContextMenu,
    CreateDesktopShortcut,
    RefreshIcon,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinkedFolderOp {
    Sync,
    OpenInExplorer,
    Unlink,
}

/// Typed commands emitted by views during `App::ui` and executed in `App::update` with full
/// `&mut AppControl<'_>` access (safe for window visibility changes and modal Win32 menus).
#[derive(Clone)]
pub(crate) enum UiCommand {
    SelectGroup(i64),
    SelectCategory(i64),
    LaunchEntry {
        id: i64,
        elevated: bool,
        confirmed: bool,
    },
    SetSearchScope(SearchScope),
    ClearRecent,
    TogglePin,
    StartTitleDrag,
    StartBlankDrag,
    RequestHideMain,
    OpenEditor(i64),
    CloseEditor,
    OpenSettings(Option<i32>),
    CloseSettings,
    StepUiScale(i32),
    ViewChange(ViewChange),
    OpenDiscover,
    OpenBroken,
    OpenConversion(bool),
    OpenImport,
    ConfirmDestructiveAction,
    MoveEntry {
        id: i64,
        direction: i32,
    },
    MoveEntryTo {
        id: i64,
        destination: i64,
    },
    CopyEntryTo {
        id: i64,
        destination: i64,
    },
    SortCurrentScope,
    RestoreMainPosition,
    OpenDataDir,
    StepGroup(i32),
    StepCategory(i32),
    EntryAction {
        id: i64,
        action: EntryAction,
    },
    MoveCategoryToGroup {
        category_id: i64,
        group_id: i64,
    },
    ReorderCollection {
        id: i64,
        direction: i32,
    },
    LinkedFolder {
        category_id: i64,
        op: LinkedFolderOp,
    },
    CancelInlineName,
    CollapseOrHideOnEscape,
}

pub(crate) enum AppEvent {
    StartupShow,
    FinishStartup,
    PostShowSync {
        focus_main: bool,
    },
    PostHideMain,
    HideToTray,
    UiCommand(UiCommand),
    Native(NativeSignal, u64),
    PollTick,
    InteractionTick,
    EvaluateProtection,
    WindowInteraction,
    WindowMoved,
    ScaleChanged,
    DockMonitorSync,
    IconsDecoded,
    ExternalDropHover {
        x: i32,
        y: i32,
        files: bool,
    },
    ExternalDropLeave,
    ExternalDrop(ExternalDrop),
    EditorDrop(ExternalDrop),
    BatchIconsReady {
        epoch: u64,
        icons: Vec<(i64, String, Vec<u8>)>,
    },
    RefreshIconReady {
        epoch: u64,
        id: i64,
        key: String,
        old_rev: u64,
        new_icon: Vec<u8>,
    },
    FilesReady(Result<Vec<Entry>, String>),
    RestorePrepared {
        generation: u64,
        result: Result<Box<PreparedRestore>, String>,
    },
    ImportParsed {
        generation: u64,
        source_id: String,
        path: PathBuf,
        result: Result<raptim_core::data_import::ImportedData, String>,
    },
    ImportApplied {
        task_id: u64,
        epoch: u64,
        result: Result<Box<ImportApplyPayload>, String>,
    },
    LaunchFinished(i64, Option<Failure>),
    LinkedFolderScanned {
        epoch: u64,
        generation: u64,
        collection_id: i64,
        path: String,
        manual: bool,
        result: Result<ScannedFolder, String>,
    },
    DiscoveredAppsReady {
        generation: u64,
        collection_id: i64,
        apps: Vec<DiscoveredApp>,
    },
    /// View-owned async completion callback delivered on the UI thread inside `App::update`.
    Callback(Box<dyn FnOnce(&mut CpuiApp) + Send>),
}

/// Coalesced thread-safe event sender paired with CPUI's `Waker`.
///
/// Events pushed before `attach_waker` remain queued in the FIFO `mpsc` channel and trigger a wake
/// as soon as `App::update` attaches the live event-loop waker.
#[derive(Clone)]
pub(crate) struct EventSink {
    tx: mpsc::Sender<AppEvent>,
    waker: Arc<Mutex<Option<Waker>>>,
    wake_pending: Arc<AtomicBool>,
}

impl EventSink {
    pub(crate) fn new(tx: mpsc::Sender<AppEvent>) -> Self {
        Self {
            tx,
            waker: Arc::new(Mutex::new(None)),
            wake_pending: Arc::new(AtomicBool::new(false)),
        }
    }

    pub(crate) fn attach_waker(&self, waker: Waker) {
        let mut slot = self.waker.lock().unwrap();
        *slot = Some(waker.clone());
        drop(slot);
        if self.wake_pending.load(Ordering::SeqCst) {
            waker.wake();
        }
    }

    pub(crate) fn send(&self, event: AppEvent) {
        if self.tx.send(event).is_ok() {
            std::sync::atomic::fence(Ordering::SeqCst);
            if should_schedule_wake(&self.wake_pending) {
                let waker = self.waker.lock().unwrap().clone();
                if let Some(waker) = waker {
                    waker.wake();
                }
            }
        }
    }

    /// Runs `work` on a named background thread and delivers `on_done` on the UI thread via
    /// [`AppEvent::Callback`].
    pub(crate) fn spawn_callback<T, W, C>(&self, name: &str, work: W, on_done: C) -> bool
    where
        T: Send + 'static,
        W: FnOnce() -> T + Send + 'static,
        C: FnOnce(&mut CpuiApp, T) + Send + 'static,
    {
        let sink = self.clone();
        spawn_bg(name, move || {
            let output = work();
            sink.send(AppEvent::Callback(Box::new(move |app| {
                on_done(app, output);
            })));
        })
    }

    pub(crate) fn mark_flushed(&self) {
        self.wake_pending.store(false, Ordering::SeqCst);
        std::sync::atomic::fence(Ordering::SeqCst);
    }

    pub(crate) fn mark_scheduled(&self) {
        self.wake_pending.store(true, Ordering::SeqCst);
    }

    /// Unconditionally wakes the CPUI event loop (even when called from inside `App::update`),
    /// ensuring deferred control tasks and newly opened child HWNDs run on the very next turn.
    pub(crate) fn wake_now(&self) {
        self.wake_pending.store(true, Ordering::SeqCst);
        let waker = self.waker.lock().unwrap().clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

pub(crate) fn should_schedule_wake(pending: &AtomicBool) -> bool {
    !pending.swap(true, Ordering::SeqCst)
}

#[derive(Clone, Copy, Debug)]
struct RepeatingSlot {
    interval: Duration,
    next_due: Instant,
}

#[derive(Clone, Copy, Debug)]
enum InteractionSlot {
    Repeating(RepeatingSlot),
    OneShot(Instant),
}

/// Timers that reached or passed their deadline during a single [`Scheduler::take_due`] poll.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DueTimers {
    pub eval: bool,
    pub interaction: bool,
    pub poll: bool,
}

/// Zero-thread deadline wheel driven natively by CPUI's `AppControl::wake_at` event-loop timer.
///
/// Tracks the 500ms background poll, 8/16/250ms repeating or one-shot interaction tick, and
/// 120ms protection evaluation debounce without spawning any helper thread. When all slots are
/// disarmed, `next_deadline()` returns `None` so the event loop parks indefinitely with zero CPU
/// wakeups.
#[derive(Default)]
pub(crate) struct Scheduler {
    poll: Option<RepeatingSlot>,
    interaction: Option<InteractionSlot>,
    eval_debounce: Option<Instant>,
}

impl Scheduler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_poll(&mut self, interval: Option<Duration>) {
        self.set_poll_at(interval, Instant::now());
    }

    pub fn set_poll_at(&mut self, interval: Option<Duration>, now: Instant) {
        let unchanged = match (self.poll, interval) {
            (Some(cur), Some(want)) => cur.interval == want,
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            return;
        }
        self.poll = interval.map(|d| RepeatingSlot {
            interval: d,
            next_due: now + d,
        });
    }

    pub fn set_interaction(&mut self, interval: Option<Duration>) {
        self.set_interaction_at(interval, Instant::now());
    }

    pub fn set_interaction_at(&mut self, interval: Option<Duration>, now: Instant) {
        let unchanged = match (self.interaction, interval) {
            (Some(InteractionSlot::Repeating(cur)), Some(want)) => cur.interval == want,
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            return;
        }
        self.interaction = interval.map(|d| {
            InteractionSlot::Repeating(RepeatingSlot {
                interval: d,
                next_due: now + d,
            })
        });
    }

    pub fn set_interaction_once(&mut self, deadline: Instant) {
        if matches!(self.interaction, Some(InteractionSlot::OneShot(cur)) if cur == deadline) {
            return;
        }
        self.interaction = Some(InteractionSlot::OneShot(deadline));
    }

    pub fn arm_eval_debounce(&mut self, delay: Duration) {
        self.arm_eval_debounce_at(delay, Instant::now());
    }

    pub fn arm_eval_debounce_at(&mut self, delay: Duration, now: Instant) {
        if self.eval_debounce.is_some() {
            return;
        }
        self.eval_debounce = Some(now + delay);
    }

    pub fn cancel_eval_debounce(&mut self) {
        self.eval_debounce = None;
    }

    /// Returns the earliest armed deadline across all slots, or `None` when completely idle.
    pub fn next_deadline(&self) -> Option<Instant> {
        let interaction_due = self.interaction.map(|slot| match slot {
            InteractionSlot::Repeating(s) => s.next_due,
            InteractionSlot::OneShot(at) => at,
        });
        [
            self.poll.map(|s| s.next_due),
            interaction_due,
            self.eval_debounce,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Fires every slot due at or before `now`, rescheduling repeating slots relative to `now`
    /// and disarming one-shot deadlines.
    pub fn take_due(&mut self, now: Instant) -> DueTimers {
        let mut due = DueTimers::default();
        if let Some(slot) = &mut self.poll
            && now >= slot.next_due
        {
            due.poll = true;
            slot.next_due = now + slot.interval;
        }
        match &mut self.interaction {
            Some(InteractionSlot::Repeating(slot)) if now >= slot.next_due => {
                due.interaction = true;
                slot.next_due = now + slot.interval;
            }
            Some(InteractionSlot::OneShot(at)) if now >= *at => {
                due.interaction = true;
                self.interaction = None;
            }
            _ => {}
        }
        if let Some(at) = self.eval_debounce
            && now >= at
        {
            due.eval = true;
            self.eval_debounce = None;
        }
        due
    }

    /// Returns `true` when every timer slot is disarmed.
    #[cfg(test)]
    pub fn is_parked(&self) -> bool {
        self.next_deadline().is_none()
    }
}

/// Deferred UI-thread task invoked inside `App::update` with full `&mut AppControl<'_>` access.
pub(crate) type DeferredControl = Box<dyn FnOnce(&mut CpuiApp, &mut AppControl<'_>)>;
type FileDialogApply = Box<dyn FnOnce(&mut CpuiApp) + Send>;
type FileDialogRun = Box<dyn FnOnce() -> FileDialogApply + Send>;

/// Root CPUI application object implementing `cpui::App`.
pub struct CpuiApp {
    pub(crate) bootstrapped: bool,
    pub(crate) main_opened: bool,
    pub(crate) quitting: bool,
    pub(crate) events: EventSink,
    pub(crate) events_rx: mpsc::Receiver<AppEvent>,
    pub(crate) scheduler: Option<Scheduler>,
    pub(crate) store: Store,
    pub data_dir: PathBuf,
    pub(crate) initial: Option<InitialState>,
    pub(crate) data_epoch: u64,
    pub(crate) data_epoch_atomic: Arc<AtomicU64>,

    // Domain library
    pub collections: Vec<Collection>,
    pub entries: Vec<Entry>,
    pub settings: Settings,
    pub group: i64,
    pub collection: i64,
    pub(crate) recent: Vec<i64>,
    pub browsing: Browsing,
    pub(crate) search_index: SearchIndex,
    pub(crate) search_dirty: bool,
    pub search_results: Vec<i64>,

    // Icon cache
    pub icon_store: IconStore,
    pub(crate) icon_index: HashMap<i64, IconKey>,
    pub(crate) category_entries: HashMap<i64, Vec<i64>>,
    pub(crate) has_icon: HashSet<i64>,
    pub(crate) icon_revs: HashMap<i64, u64>,
    pub(crate) icon_rev_counter: u64,
    pub(crate) visible_icons: HashSet<(i64, u32)>,
    pub(crate) collection_names: HashMap<i64, String>,

    // Native shell & background workers
    #[cfg(test)]
    pub(crate) test_desktop: Option<crate::test_harness::TestDesktop>,
    pub(crate) policy: DisplayPolicy,
    pub(crate) protection_cache: ProtectionCache,
    pub(crate) native_epoch: Arc<AtomicU64>,
    pub(crate) native_notify: Option<platform::Notify>,
    pub(crate) startup_error: Arc<Mutex<Option<String>>>,
    pub(crate) hotkey: Option<platform::Hotkey>,
    pub(crate) mouse_hook: Option<platform::MouseHook>,
    pub(crate) _foreground: Option<platform::ForegroundWatch>,
    pub(crate) frame_clock: Option<platform::FrameClock>,
    pub(crate) edge_watcher: Option<platform::EdgeWatcher>,
    pub(crate) tray: Option<platform::Tray>,
    pub(crate) _instance: Option<platform::Instance>,
    pub(crate) external_drop: Option<platform::drop_target::Registration>,
    pub(crate) editor_drop: Option<platform::drop_target::Registration>,
    pub(crate) last_evaluated: Instant,
    pub(crate) notices: NoticeQueue,

    // Window / docking / scaling lifecycle
    pub(crate) silent_startup: bool,
    pub(crate) position_restored: bool,
    pub(crate) main_hwnd_initialized: bool,
    pub(crate) settings_window: ChildWindowSlot,
    pub(crate) editor_window: ChildWindowSlot,
    pub(crate) saved_window: WindowState,
    pub(crate) window_candidate: Option<(WindowState, Instant)>,
    pub(crate) main_base_logical: Option<(f32, f32)>,
    pub(crate) main_effective_scale: f32,
    pub(crate) main_target_zoom: f32,
    pub(crate) theme_sync_dirty: bool,
    pub(crate) locale_sync_dirty: bool,
    /// Set whenever an `App::update` turn mutates UI-visible state; cleared by
    /// [`CpuiApp::take_redraw_needed`] so no-op background ticks skip CPUI frame repaints.
    pub(crate) redraw_needed: bool,
    /// Last `(hwnd, dark)` synchronized via `platform::apply_native_dark_mode` per window slot
    /// (`[main, settings, editor]`) so steady frames do not repeat DWM attribute syscalls.
    pub(crate) applied_dark_mode: [Option<(isize, bool)>; 3],
    /// Occlusion last reported to CPUI for `WINDOW_MAIN` (strip-less Cloaked dock), and the
    /// change still waiting for an `App::update` turn with `&mut AppControl` to deliver it.
    pub(crate) main_occluded_applied: bool,
    pub(crate) pending_main_occluded: Option<bool>,
    pub(crate) phase: MainWindowPhase,
    pub(crate) drag: DragState,
    pub(crate) was_sizing: bool,
    pub(crate) resize_grace_until: Option<Instant>,
    pub(crate) dock_overhang: Option<(Edge, i32)>,
    pub(crate) restore_dock_after_launch: Option<DockAnchor>,
    pub(crate) summon_return_anchor: Option<DockAnchor>,
    pub(crate) dock_had_focus: bool,
    pub(crate) edge_progress: f32,
    pub(crate) edge_motion: Option<Motion>,
    /// Explicit dismissals must not bounce back until the pointer leaves the dock footprint.
    pub(crate) edge_dismiss_wait_for_exit: bool,
    pub(crate) pending_edge_reveal: bool,
    pub(crate) pending_edge_reveal_animated: bool,
    pub(crate) pending_main_paint_now: bool,
    pub(crate) edge_watch_gen: u64,
    pub(crate) focus_hide: FocusHide,
    pub(crate) edge_hold: EdgeHold,
    pub(crate) edge_since: Instant,
    /// Timestamp when the pointer first left the expanded docked window (starts the collapse
    /// countdown cleanly without requiring 16 ms polling while the pointer rests inside).
    pub(crate) edge_leave_since: Option<Instant>,

    // Dialog / import / linked-folder async state
    pub(crate) file_dialog_active: bool,
    pub(crate) pending_file_dialog: bool,
    pub(crate) pending_files: Vec<(PathBuf, i64)>,
    pub(crate) last_drop: Instant,
    pub(crate) importing: bool,
    pub(crate) pending_import: Option<PreparedRestore>,
    pub(crate) pending_update: Arc<Mutex<Option<platform::StagedUpdate>>>,
    pub(crate) updated_from_version: Option<String>,
    pub(crate) restore_generation: u64,
    pub(crate) import_task_seq: u64,
    pub(crate) import_apply_inflight: bool,
    pub(crate) library_mutation_seq: u64,
    pub(crate) import_apply_start_seq: u64,
    pub(crate) linked_sync_inflight: HashSet<i64>,
    pub(crate) linked_sync_last: HashMap<i64, Instant>,
    pub(crate) linked_sync_gen: HashMap<i64, u64>,
    pub(crate) linked_sync_seq: u64,

    // Deferred UI-thread callbacks requiring `&mut AppControl<'_>` (drained in `App::update`).
    pub(crate) deferred_control: Vec<DeferredControl>,
    /// Events queued strictly for the NEXT `App::update` turn (after `Runner::apply` completes).
    pub(crate) next_turn_events: Vec<AppEvent>,
    /// Actions queued while lazily opening `WINDOW_MAIN`, drained once its HWND exists.
    pub(crate) pending_main_ready: Vec<DeferredControl>,

    // Modular per-window view states (Wave 3 parallel ownership)
    pub main_view: MainViewState,
    pub editor_state: EditorState,
    pub settings_state: SettingsState,
    pub tools_state: ToolsState,
}

/// Snapshot payload returned by a background external-launcher import transaction.
pub(crate) struct ImportApplyPayload {
    pub snapshot: raptim_core::data_import::ImportSnapshot,
    pub source_id: String,
    pub path: PathBuf,
    pub group_count: usize,
    pub warnings: usize,
}

impl CpuiApp {
    pub(crate) fn native_key_modifiers(&self) -> u32 {
        #[cfg(test)]
        if self.test_desktop.is_some() {
            return 0;
        }
        platform::key_modifiers()
    }

    pub fn file_dialog_open(&self) -> bool {
        self.file_dialog_active
    }

    pub fn is_data_import_busy(&self) -> bool {
        self.tools_state.import_busy_source.is_some() || self.import_apply_inflight
    }

    pub(crate) fn any_child_pending(&self) -> bool {
        self.settings_window.open_pending || self.editor_window.open_pending
    }

    pub(crate) fn any_child_open_or_pending(&self) -> bool {
        self.settings_state.open || self.editor_state.open || self.any_child_pending()
    }

    /// Clears transient non-batch marquee/`Ctrl` multi-selection while leaving explicit
    /// `batch_mode` selections untouched.
    pub(crate) fn clear_non_batch_selection(&mut self) {
        if !self.main_view.batch_mode {
            self.browsing.clear_selection();
        }
    }

    pub fn bump_data_epoch(&mut self) {
        self.data_epoch = self.data_epoch.wrapping_add(1);
        self.data_epoch_atomic
            .store(self.data_epoch, Ordering::Release);
    }

    /// Runs `work` on a named background worker and delivers `on_done` on the UI thread.
    pub(crate) fn spawn_callback<T, W, C>(&self, name: &str, work: W, on_done: C) -> bool
    where
        T: Send + 'static,
        W: FnOnce() -> T + Send + 'static,
        C: FnOnce(&mut CpuiApp, T) + Send + 'static,
    {
        self.events.spawn_callback(name, work, on_done)
    }

    /// Enqueues a closure to execute on the next `App::update` turn with full `&mut AppControl<'_>`
    /// access and schedules an immediate event-loop wakeup.
    pub fn defer_control(&mut self, f: impl FnOnce(&mut CpuiApp, &mut AppControl<'_>) + 'static) {
        self.deferred_control.push(Box::new(f));
        self.events.wake_now();
    }

    /// Marks that UI-visible state changed during this update turn and requires a CPUI frame.
    #[inline]
    pub(crate) fn mark_redraw(&mut self) {
        self.redraw_needed = true;
    }

    /// Consumes and returns whether the last `App::update` turn requires a CPUI redraw.
    pub(crate) fn take_redraw_needed(&mut self) -> bool {
        std::mem::replace(&mut self.redraw_needed, false)
    }

    /// Returns `true` and records `(hwnd, dark)` when the window's native dark titlebar attribute
    /// needs to be synchronized (first bind for this HWND or polarity change).
    pub(crate) fn should_sync_native_dark_mode(
        &mut self,
        slot: Option<usize>,
        hwnd: isize,
        dark: bool,
    ) -> bool {
        let Some(idx) = slot.filter(|&i| i < self.applied_dark_mode.len()) else {
            return true;
        };
        if self.applied_dark_mode[idx] == Some((hwnd, dark)) {
            return false;
        }
        self.applied_dark_mode[idx] = Some((hwnd, dark));
        true
    }

    /// Runs a blocking native file/folder dialog on a background thread while dropping main and
    /// child topmost state and keeping auto-hide guarded, then delivers the result on the UI
    /// thread via `AppEvent::Callback` and restores topmost/protection state.
    ///
    /// Gates through `DisplayPolicy::allows(ShowSource::Settings, ...)` BEFORE setting
    /// `file_dialog_active = true` so fullscreen/strict protection can never be bypassed.
    /// Returns `false` without spawning when another native file dialog is already open or queued.
    pub fn run_file_dialog<T, F, C>(&mut self, pick: F, on_done: C) -> bool
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
        C: FnOnce(&mut CpuiApp, T) + Send + 'static,
    {
        self.run_file_dialog_erased(Box::new(move || {
            let result = pick();
            Box::new(move |app: &mut CpuiApp| on_done(app, result))
        }))
    }

    #[inline(never)]
    fn run_file_dialog_erased(&mut self, run: FileDialogRun) -> bool {
        if self.file_dialog_open() || self.pending_file_dialog {
            return false;
        }
        self.pending_file_dialog = true;
        self.defer_control(move |app, ctrl| {
            app.pending_file_dialog = false;
            if app.file_dialog_open() || !app.allowed(ShowSource::Settings, ctrl) {
                return;
            }
            app.file_dialog_active = true;
            app.user_summon_edge(ctrl);
            app.apply_main_topmost(false, ctrl);
            let sink = app.events.clone();
            if !spawn_bg("raptim-file-dialog", move || {
                struct PanicReset(Option<EventSink>);
                impl Drop for PanicReset {
                    fn drop(&mut self) {
                        if let Some(sink) = self.0.take() {
                            sink.send(AppEvent::Callback(Box::new(|app| {
                                app.finish_file_dialog(None);
                            })));
                        }
                    }
                }
                let mut guard = PanicReset(Some(sink.clone()));
                let apply = run();
                guard.0 = None;
                sink.send(AppEvent::Callback(Box::new(move |app| {
                    app.finish_file_dialog(Some(apply));
                })));
            }) {
                app.file_dialog_active = false;
                app.restore_topmost_after_dialog(ctrl);
            }
        });
        true
    }

    #[inline(never)]
    fn finish_file_dialog(&mut self, apply: Option<FileDialogApply>) {
        self.file_dialog_active = false;
        self.focus_hide.reset();
        self.edge_since = Instant::now();
        if let Some(apply) = apply {
            apply(self);
        }
        self.defer_control(|app, ctrl| {
            app.restore_topmost_after_dialog(ctrl);
            app.evaluate(ctrl);
            app.schedule_interaction(ctrl);
            app.sync_poll_timer(ctrl);
        });
    }

    pub fn is_dark(&self) -> bool {
        platform::resolve_dark_mode(self.settings.theme_mode)
    }

    pub fn collection_name(&self, id: i64) -> &str {
        self.collection_names
            .get(&id)
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn category_for(&self, id: i64) -> i64 {
        self.collections
            .iter()
            .find(|c| c.id == id)
            .filter(|c| c.parent_id.is_some())
            .map(|c| c.id)
            .or_else(|| {
                self.collections
                    .iter()
                    .find(|c| c.parent_id == Some(id))
                    .map(|c| c.id)
            })
            .unwrap_or(self.collection)
    }

    pub fn current_scope(&self) -> HashSet<i64> {
        if self.settings.hide_category_rail {
            self.collections
                .iter()
                .filter(|c| c.parent_id == Some(self.group))
                .map(|c| c.id)
                .collect()
        } else {
            std::iter::once(self.collection).collect()
        }
    }

    /// Collection whose view mode applies to the current main area: the active category in
    /// sidebar mode, or the active group in waterfall (hidden sidebar) mode.
    pub fn active_view_collection(&self) -> i64 {
        if self.settings.hide_category_rail {
            self.group
        } else {
            self.collection
        }
    }

    pub fn effective_view(&self) -> EffectiveView {
        self.settings.view_for(self.active_view_collection())
    }

    pub fn grid_icon_logical_px(&self) -> u32 {
        let view = self.effective_view();
        match view.layout_mode() {
            LayoutMode::CompactList => 18,
            LayoutMode::RegularList | LayoutMode::Tile => 24,
            LayoutMode::IconGrid => match view.icon_size {
                0 => 26,
                1 => 34,
                _ => 44,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_sink_coalesces_wakes_and_preserves_fifo_order() {
        let (tx, rx) = mpsc::channel();
        let sink = EventSink::new(tx);
        let wakes = Arc::new(AtomicU64::new(0));
        let wakes_ref = Arc::clone(&wakes);
        sink.attach_waker(Waker::new(move || {
            wakes_ref.fetch_add(1, Ordering::SeqCst);
        }));

        sink.send(AppEvent::PollTick);
        sink.send(AppEvent::InteractionTick);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);

        assert!(matches!(rx.try_recv(), Ok(AppEvent::PollTick)));
        assert!(matches!(rx.try_recv(), Ok(AppEvent::InteractionTick)));
        sink.mark_flushed();

        sink.send(AppEvent::EvaluateProtection);
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
        assert!(matches!(rx.try_recv(), Ok(AppEvent::EvaluateProtection)));
    }

    #[test]
    fn event_sink_wakes_when_waker_attaches_after_early_send() {
        let (tx, rx) = mpsc::channel();
        let sink = EventSink::new(tx);
        sink.send(AppEvent::StartupShow);

        let woken = Arc::new(AtomicBool::new(false));
        let woken_ref = Arc::clone(&woken);
        sink.attach_waker(Waker::new(move || {
            woken_ref.store(true, Ordering::SeqCst);
        }));
        assert!(woken.load(Ordering::SeqCst));
        assert!(matches!(rx.try_recv(), Ok(AppEvent::StartupShow)));
    }

    #[test]
    fn event_sink_wake_now_wakes_even_while_pending() {
        let (tx, _rx) = mpsc::channel();
        let sink = EventSink::new(tx);
        let wakes = Arc::new(AtomicU64::new(0));
        let wakes_ref = Arc::clone(&wakes);
        sink.attach_waker(Waker::new(move || {
            wakes_ref.fetch_add(1, Ordering::SeqCst);
        }));

        sink.send(AppEvent::PollTick);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        // Coalesced send does not wake again, but `wake_now` always forces a wake.
        sink.send(AppEvent::InteractionTick);
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        sink.wake_now();
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn spawn_callback_runs_named_worker_and_queues_ui_callback() {
        let (tx, rx) = mpsc::channel();
        let sink = EventSink::new(tx);
        let (wake_tx, wake_rx) = mpsc::channel();
        sink.attach_waker(Waker::new(move || {
            let _ = wake_tx.send(());
        }));

        assert!(sink.spawn_callback(
            "raptim-test-worker",
            || {
                let name = std::thread::current()
                    .name()
                    .unwrap_or_default()
                    .to_string();
                (name, 42i32)
            },
            |app, (thread_name, val)| {
                app.main_view.status = format!("{thread_name}:{val}");
            },
        ));

        wake_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("waker should fire after background send");
        let event = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("background callback should arrive");
        let AppEvent::Callback(cb) = event else {
            panic!("expected AppEvent::Callback");
        };
        let mut app = CpuiApp::new_headless_for_preview(PathBuf::from(r"C:\Temp"), false, true)
            .expect("headless app");
        cb(&mut app);
        assert_eq!(app.main_view.status, "raptim-test-worker:42");
    }

    #[test]
    fn scheduler_computes_earliest_deadlines_and_fires_slots_deterministically() {
        let t0 = Instant::now();
        let mut scheduler = Scheduler::new();
        assert!(scheduler.is_parked());
        assert_eq!(scheduler.next_deadline(), None);

        // One-shot evaluation debounce arms once and does not extend if re-armed while pending.
        scheduler.arm_eval_debounce_at(Duration::from_millis(120), t0);
        assert!(!scheduler.is_parked());
        assert_eq!(
            scheduler.next_deadline(),
            Some(t0 + Duration::from_millis(120))
        );
        scheduler.arm_eval_debounce_at(Duration::from_millis(500), t0 + Duration::from_millis(50));
        assert_eq!(
            scheduler.next_deadline(),
            Some(t0 + Duration::from_millis(120))
        );

        // Arming poll + faster interaction picks the earliest deadline across all slots.
        scheduler.set_poll_at(Some(Duration::from_millis(500)), t0);
        scheduler.set_interaction_at(Some(Duration::from_millis(16)), t0);
        assert_eq!(
            scheduler.next_deadline(),
            Some(t0 + Duration::from_millis(16))
        );

        // Re-setting the same interval preserves the existing deadline without pushing it back.
        scheduler.set_interaction_at(
            Some(Duration::from_millis(16)),
            t0 + Duration::from_millis(10),
        );
        assert_eq!(
            scheduler.next_deadline(),
            Some(t0 + Duration::from_millis(16))
        );

        // Nothing fires before the earliest deadline.
        assert_eq!(
            scheduler.take_due(t0 + Duration::from_millis(15)),
            DueTimers::default()
        );

        // At +16ms only interaction fires and reschedules to +32ms.
        let due16 = scheduler.take_due(t0 + Duration::from_millis(16));
        assert_eq!(
            due16,
            DueTimers {
                eval: false,
                interaction: true,
                poll: false,
            }
        );
        assert_eq!(
            scheduler.next_deadline(),
            Some(t0 + Duration::from_millis(32))
        );

        // At +120ms both interaction and one-shot eval fire; eval disarms automatically.
        let due120 = scheduler.take_due(t0 + Duration::from_millis(120));
        assert_eq!(
            due120,
            DueTimers {
                eval: true,
                interaction: true,
                poll: false,
            }
        );

        // Disarming repeating slots leaves the scheduler completely parked (0 wakeups).
        scheduler.set_interaction_at(None, t0 + Duration::from_millis(120));
        assert_eq!(
            scheduler.next_deadline(),
            Some(t0 + Duration::from_millis(500))
        );
        let due500 = scheduler.take_due(t0 + Duration::from_millis(500));
        assert_eq!(
            due500,
            DueTimers {
                eval: false,
                interaction: false,
                poll: true,
            }
        );
        scheduler.set_poll_at(None, t0 + Duration::from_millis(500));
        assert!(scheduler.is_parked());
        assert_eq!(scheduler.next_deadline(), None);

        // One-shot interaction deadline fires once and returns to parked automatically.
        let one_shot = t0 + Duration::from_millis(750);
        scheduler.set_interaction_once(one_shot);
        assert_eq!(scheduler.next_deadline(), Some(one_shot));
        assert_eq!(
            scheduler.take_due(t0 + Duration::from_millis(749)),
            DueTimers::default()
        );
        assert_eq!(
            scheduler.take_due(one_shot),
            DueTimers {
                eval: false,
                interaction: true,
                poll: false,
            }
        );
        assert!(scheduler.is_parked());
    }
}
