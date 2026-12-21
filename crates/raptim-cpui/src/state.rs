//! Core application state, `EventSink`, zero-idle `Scheduler`, `UiCommand`, and modular
//! per-window view state structs designed for parallel Wave 3 feature work.

use crate::icons::IconStore;
#[allow(unused_imports)]
pub use crate::views::{
    editor_view::EditorState,
    import_view::ImportState,
    main_view::MainViewState,
    settings_view::SettingsState,
    tools_view::{BrokenItem, ToolsState},
};
use cpui::{AppControl, Waker};
use raptim_core::{
    docking::{DockAnchor, Edge, EdgeHold, FocusHide, Motion},
    icons::IconKey,
    importing::{ExternalDrop, ScannedFolder},
    launch::Failure,
    model::{Collection, Entry, Settings},
    platform::{self, DiscoveredApp, NativeSignal, ProtectionCache, UpdateStatus},
    policy::{DisplayPolicy, ShowSource},
    search::SearchIndex,
    session::{
        Browsing, DragState, GridNav, MainWindowPhase, NoticeQueue, SearchScope, WindowState,
    },
    storage::{InitialState, PreparedRestore, Store},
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
pub const EDITOR_MIN_LOGICAL: (f32, f32) = (420.0, 440.0);
pub const EDITOR_DEFAULT_LOGICAL: (f32, f32) = (480.0, 560.0);
pub const IMPORT_MIN_LOGICAL: (f32, f32) = SETTINGS_MIN_LOGICAL;
pub const IMPORT_DEFAULT_LOGICAL: (f32, f32) = SETTINGS_DEFAULT_LOGICAL;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum DialogKind {
    EditorTarget,
    ProtectedApp,
    BackupDatabase,
    RestoreBackup,
    AddFiles,
    EditorIcon,
    EditorPeIcon,
    RelocateTarget,
    EditorWorkingDir,
    LinkFolder,
}

/// Typed commands emitted by views during `App::ui` and executed in `App::update` with full
/// `&mut AppControl<'_>` access (safe for window visibility changes and modal Win32 menus).
#[derive(Clone)]
#[allow(dead_code)]
pub enum UiCommand {
    SelectGroup(i64),
    SelectCategory(i64),
    LaunchEntry {
        id: i64,
        elevated: bool,
        confirmed: bool,
    },
    ToggleSearch,
    CloseSearch,
    SetSearchScope(SearchScope),
    ClearRecent,
    TogglePin,
    StartTitleDrag,
    RequestHideMain,
    OpenNativeMenu {
        kind: i32,
        id: i64,
    },
    OpenEditor(i64),
    CloseEditor,
    SaveEditor,
    OpenSettings(Option<i32>),
    CloseSettings,
    OpenImport,
    CloseImport,
    SaveSettings(Box<Settings>),
    StepUiScale(i32),
    SetViewMode(i32),
    ToggleWaterfallFold(i64),
    StartAddFiles(i64),
    OpenDiscover,
    OpenBroken,
    OpenConversion(bool),
    RemoveEntry(i64),
    ConfirmDeleteEntry(i64, String),
    CancelDeleteEntry,
    ConfirmDestructiveAction,
    CancelDestructiveAction,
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
    RequestQuit,
    DismissStatus,
    NavigateGrid(GridNav),
    StepGroup(i32),
    StepCategory(i32),
    ItemAction {
        id: i64,
        action: i32,
    },
    CollectionAction {
        id: i64,
        action: i32,
        target: i64,
    },
    LinkedFolderAction {
        category_id: i64,
        action: i32,
    },
    CommitInlineName,
    CancelInlineName,
    CloseToolsOverlay,
    CollapseOrHideOnEscape,
}

#[allow(dead_code)]
pub enum AppEvent {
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
    ExternalDropHover(i32, i32),
    ExternalDropLeave,
    ExternalDrop(ExternalDrop),
    EditorDrop(Vec<PathBuf>),
    BatchIconsReady {
        epoch: u64,
        icons: Vec<(i64, String, Vec<u8>)>,
        /// Number of wanted entries processed in this batch (including entries that yielded no
        /// icon), used to drive the background-task progress ring.
        processed: usize,
    },
    RefreshIconReady {
        epoch: u64,
        id: i64,
        key: String,
        old_rev: u64,
        new_icon: Vec<u8>,
    },
    FilesReady(Result<Vec<Entry>, String>),
    FileSelected {
        kind: DialogKind,
        value: String,
    },
    FilesPicked(Vec<PathBuf>),
    RestorePrepared {
        generation: u64,
        result: Result<Box<PreparedRestore>, String>,
    },
    BackupFinished(Result<(), String>),
    ImportParsed {
        generation: u64,
        source_id: String,
        path: PathBuf,
        result: Result<raptim_core::data_import::ImportedData, String>,
    },
    ImportApplied {
        task_id: u64,
        result: Result<ImportApplyPayload, String>,
    },
    ImportResult {
        message: String,
        is_error: bool,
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
    UpdateCheckReady {
        generation: u64,
        status: UpdateStatus,
    },
    /// View-owned async completion callback delivered on the UI thread inside `App::update`.
    Callback(Box<dyn FnOnce(&mut CpuiApp) + Send>),
}

/// Coalesced thread-safe event sender paired with CPUI's `Waker`.
///
/// Events pushed before `attach_waker` remain queued in the FIFO `mpsc` channel and trigger a wake
/// as soon as `App::update` attaches the live event-loop waker.
#[derive(Clone)]
pub struct EventSink {
    tx: mpsc::Sender<AppEvent>,
    waker: Arc<Mutex<Option<Waker>>>,
    wake_pending: Arc<AtomicBool>,
}

impl EventSink {
    pub fn new(tx: mpsc::Sender<AppEvent>) -> Self {
        Self {
            tx,
            waker: Arc::new(Mutex::new(None)),
            wake_pending: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn attach_waker(&self, waker: Waker) {
        let mut slot = self.waker.lock().unwrap();
        *slot = Some(waker.clone());
        drop(slot);
        if self.wake_pending.load(Ordering::SeqCst) {
            waker.wake();
        }
    }

    pub fn send(&self, event: AppEvent) {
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

    pub fn mark_flushed(&self) {
        self.wake_pending.store(false, Ordering::SeqCst);
        std::sync::atomic::fence(Ordering::SeqCst);
    }

    pub fn mark_scheduled(&self) {
        self.wake_pending.store(true, Ordering::SeqCst);
    }

    /// Unconditionally wakes the CPUI event loop (even when called from inside `App::update`),
    /// ensuring deferred control tasks and newly opened child HWNDs run on the very next turn.
    pub fn wake_now(&self) {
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

/// Timers that reached or passed their deadline during a single [`Scheduler::take_due`] poll.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DueTimers {
    pub eval: bool,
    pub interaction: bool,
    pub poll: bool,
}

/// Zero-thread deadline wheel driven natively by CPUI's `AppControl::wake_at` event-loop timer.
///
/// Tracks the 500ms background poll, 8/16/32ms interaction tick, and 120ms protection evaluation
/// debounce without spawning any helper thread. When all slots are disarmed, `next_deadline()`
/// returns `None` so the event loop parks indefinitely with zero CPU wakeups.
#[derive(Default)]
pub struct Scheduler {
    poll: Option<RepeatingSlot>,
    interaction: Option<RepeatingSlot>,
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
            (Some(cur), Some(want)) => cur.interval == want,
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            return;
        }
        self.interaction = interval.map(|d| RepeatingSlot {
            interval: d,
            next_due: now + d,
        });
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
        [
            self.poll.map(|s| s.next_due),
            self.interaction.map(|s| s.next_due),
            self.eval_debounce,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Fires every slot due at or before `now`, rescheduling repeating slots relative to `now`
    /// and disarming the one-shot evaluation debounce.
    pub fn take_due(&mut self, now: Instant) -> DueTimers {
        let mut due = DueTimers::default();
        if let Some(slot) = &mut self.poll
            && now >= slot.next_due
        {
            due.poll = true;
            slot.next_due = now + slot.interval;
        }
        if let Some(slot) = &mut self.interaction
            && now >= slot.next_due
        {
            due.interaction = true;
            slot.next_due = now + slot.interval;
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
pub type DeferredControl = Box<dyn FnOnce(&mut CpuiApp, &mut AppControl<'_>)>;

/// Root CPUI application object implementing `cpui::App`.
#[allow(dead_code)]
pub struct CpuiApp {
    pub bootstrapped: bool,
    pub main_opened: bool,
    pub quitting: bool,
    pub events: EventSink,
    pub events_rx: mpsc::Receiver<AppEvent>,
    pub scheduler: Option<Scheduler>,
    pub store: Store,
    pub data_dir: PathBuf,
    pub initial: Option<InitialState>,
    pub data_epoch: u64,

    // Domain library
    pub collections: Vec<Collection>,
    pub entries: Vec<Entry>,
    pub settings: Settings,
    pub group: i64,
    pub collection: i64,
    pub recent: Vec<i64>,
    pub browsing: Browsing,
    pub search_index: SearchIndex,
    pub search_dirty: bool,
    pub search_results: Vec<i64>,

    // Icon cache
    pub icon_store: IconStore,
    pub icon_index: HashMap<i64, IconKey>,
    pub has_icon: HashSet<i64>,
    pub icon_revs: HashMap<i64, u64>,
    pub icon_rev_counter: u64,
    pub visible_icons: HashSet<(i64, u32)>,
    pub collection_names: HashMap<i64, String>,

    // Native shell & background workers
    pub policy: DisplayPolicy,
    pub protection_cache: ProtectionCache,
    pub native_epoch: Arc<AtomicU64>,
    pub native_notify: Option<platform::Notify>,
    pub startup_error: Arc<Mutex<Option<String>>>,
    pub hotkey: Option<platform::Hotkey>,
    pub mouse_hook: Option<platform::MouseHook>,
    pub _foreground: Option<platform::ForegroundWatch>,
    pub frame_clock: Option<platform::FrameClock>,
    pub tray: Option<platform::Tray>,
    pub _instance: Option<platform::Instance>,
    pub external_drop: Option<platform::drop_target::Registration>,
    pub editor_drop: Option<platform::drop_target::Registration>,
    pub last_evaluated: Instant,
    pub notices: NoticeQueue,

    // Window / docking / scaling lifecycle
    pub silent_startup: bool,
    pub position_restored: bool,
    pub main_hwnd_initialized: bool,
    pub settings_hwnd_initialized: bool,
    pub editor_hwnd_initialized: bool,
    pub import_hwnd_initialized: bool,
    pub settings_open_pending: bool,
    pub editor_open_pending: bool,
    pub import_open_pending: bool,
    pub saved_window: WindowState,
    pub window_candidate: Option<(WindowState, Instant)>,
    pub main_base_logical: Option<(f32, f32)>,
    pub settings_base_logical: (f32, f32),
    pub editor_base_logical: (f32, f32),
    pub import_base_logical: (f32, f32),
    pub main_effective_scale: f32,
    pub main_target_zoom: f32,
    pub settings_target_zoom: f32,
    pub import_target_zoom: f32,
    pub theme_sync_dirty: bool,
    pub locale_sync_dirty: bool,
    pub phase: MainWindowPhase,
    pub drag: DragState,
    pub was_sizing: bool,
    pub resize_grace_until: Option<Instant>,
    pub dock_overhang: Option<(Edge, i32)>,
    pub restore_dock_after_launch: Option<DockAnchor>,
    pub collapsed_far: bool,
    pub dock_had_focus: bool,
    pub edge_progress: f32,
    pub edge_motion: Option<Motion>,
    pub focus_hide: FocusHide,
    pub edge_hold: EdgeHold,
    pub edge_since: Instant,

    // Dialog / import / linked-folder async state
    pub file_dialog_kind: Option<DialogKind>,
    pub custom_file_dialog_open: bool,
    pub pending_file_dialog: bool,
    pub dialog_collection: i64,
    pub pending_files: Vec<(PathBuf, i64)>,
    pub last_drop: Instant,
    pub importing: bool,
    pub pending_import: Option<PreparedRestore>,
    pub restore_generation: u64,
    pub linked_sync_inflight: HashSet<i64>,
    pub linked_sync_last: HashMap<i64, Instant>,
    pub linked_sync_gen: HashMap<i64, u64>,
    pub linked_sync_seq: u64,

    // Deferred UI-thread callbacks requiring `&mut AppControl<'_>` (drained in `App::update`).
    pub deferred_control: Vec<DeferredControl>,
    /// Events queued strictly for the NEXT `App::update` turn (after `Runner::apply` completes).
    pub next_turn_events: Vec<AppEvent>,
    /// Actions queued while lazily opening `WINDOW_MAIN`, drained once its HWND exists.
    pub pending_main_ready: Vec<DeferredControl>,

    // Modular per-window view states (Wave 3 parallel ownership)
    pub main_view: MainViewState,
    pub editor_state: EditorState,
    pub settings_state: SettingsState,
    pub tools_state: ToolsState,
    pub import_state: ImportState,
    /// One-shot CPUI toast declared by MainWindow on the next frame, then cleared.
    pub pending_toast: Option<ToastNotice>,
    /// Background icon extraction progress shown as a circular ring in the main titlebar.
    pub icon_task_total: usize,
    pub icon_task_done: usize,
    /// Monotonic id of the latest background import apply task (stale completions are ignored).
    pub import_task_seq: u64,
}

/// Background import apply result handed back to the UI thread: a ready-to-swap library snapshot
/// plus the metadata needed to build the result toast.
pub struct ImportApplyPayload {
    pub snapshot: raptim_core::data_import::ImportSnapshot,
    pub source_id: String,
    pub path: PathBuf,
    pub group_count: usize,
    pub warnings: usize,
}

/// A queued CPUI toast (`ui.toast`) shown by MainWindow after a background action completes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastNotice {
    pub title: String,
    pub description: String,
    pub is_error: bool,
}

impl ToastNotice {
    pub fn success(title: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: description.into(),
            is_error: false,
        }
    }

    pub fn error(title: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: description.into(),
            is_error: true,
        }
    }
}

impl CpuiApp {
    pub fn file_dialog_open(&self) -> bool {
        self.file_dialog_kind.is_some() || self.custom_file_dialog_open
    }

    /// Enqueues a closure to execute on the next `App::update` turn with full `&mut AppControl<'_>`
    /// access and schedules an immediate event-loop wakeup.
    #[allow(dead_code)]
    pub fn defer_control(&mut self, f: impl FnOnce(&mut CpuiApp, &mut AppControl<'_>) + 'static) {
        self.deferred_control.push(Box::new(f));
        self.events.wake_now();
    }

    /// Runs a blocking native file/folder dialog on a background thread while dropping main and
    /// child topmost state and keeping auto-hide guarded, then delivers the result on the UI
    /// thread via `AppEvent::Callback` and restores topmost/protection state.
    ///
    /// Gates through `DisplayPolicy::allows(ShowSource::Settings, ...)` BEFORE setting
    /// `custom_file_dialog_open = true` so fullscreen/strict protection can never be bypassed.
    /// Returns `false` without spawning when another native file dialog is already open or queued.
    #[allow(dead_code)]
    pub fn run_file_dialog<T, F, C>(&mut self, pick: F, on_done: C) -> bool
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
        C: FnOnce(&mut CpuiApp, T) + Send + 'static,
    {
        if self.file_dialog_open() || self.pending_file_dialog {
            return false;
        }
        self.pending_file_dialog = true;
        self.defer_control(move |app, ctrl| {
            app.pending_file_dialog = false;
            if app.file_dialog_open() || !app.allowed(ShowSource::Settings, ctrl) {
                return;
            }
            app.custom_file_dialog_open = true;
            app.user_summon_edge(ctrl);
            app.apply_main_topmost(false, ctrl);
            let sink = app.events.clone();
            std::thread::spawn(move || {
                struct PanicReset(Option<EventSink>);
                impl Drop for PanicReset {
                    fn drop(&mut self) {
                        if let Some(sink) = self.0.take() {
                            sink.send(AppEvent::Callback(Box::new(|app| {
                                app.custom_file_dialog_open = false;
                                app.focus_hide.reset();
                                app.edge_since = Instant::now();
                                app.defer_control(|app, ctrl| {
                                    app.restore_topmost_after_dialog(ctrl);
                                    app.evaluate(ctrl);
                                    app.schedule_interaction(ctrl);
                                    app.sync_poll_timer(ctrl);
                                });
                            })));
                        }
                    }
                }
                let mut guard = PanicReset(Some(sink.clone()));
                let result = pick();
                guard.0 = None;
                sink.send(AppEvent::Callback(Box::new(move |app| {
                    app.custom_file_dialog_open = false;
                    app.focus_hide.reset();
                    app.edge_since = Instant::now();
                    on_done(app, result);
                    app.defer_control(|app, ctrl| {
                        app.restore_topmost_after_dialog(ctrl);
                        app.evaluate(ctrl);
                        app.schedule_interaction(ctrl);
                        app.sync_poll_timer(ctrl);
                    });
                })));
            });
        });
        true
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

    pub fn grid_icon_logical_px(&self) -> u32 {
        if self.settings.list_view {
            if self.settings.compact_list { 18 } else { 24 }
        } else if self.settings.tile_view {
            24
        } else {
            match self.settings.icon_size {
                0 => 26,
                1 => 34,
                _ => 44,
            }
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
    }
}
