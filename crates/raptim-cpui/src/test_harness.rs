//! Unified headless offscreen test harness for `raptim-cpui`.
//!
//! Combines `cpui::Offscreen`, Raptim's real Fluent themes/font stack, a deterministic simulated
//! frame clock, pointer/wheel/keyboard/IME input helpers, `cpui::doctest::update_with` event-loop
//! pumping, and AccessKit semantic queries/actions/layout invariants — all backed by an in-memory
//! SQLite `Store` with zero real Win32 windows, hooks, tray icons, or network traffic.

use crate::shell::{WINDOW_MAIN, window_editor, window_settings};
use crate::state::{AppEvent, CpuiApp};
use crate::theme;
use crate::views::{editor_view, main_view, settings_view};
use cpui::{
    App, Context, FrameOutput, Key, Offscreen, Shortcut, Ui, Waker, Window,
    accesskit::{Action, ActionData, ActionRequest, Node, NodeId, Role, TreeId, TreeUpdate},
    doctest::{UpdateReport, update_with},
};
use raptim_core::model::{Entry, Target};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

pub(crate) const DEFAULT_TEST_DATA_DIR: &str = r"D:\Tools\Raptim";
const FRAME_STEP: Duration = Duration::from_millis(16);

/// Per-app inputs and captured Shell requests. Parallel tests never share desktop state.
#[derive(Default)]
pub(crate) struct TestDesktop {
    pub signals: raptim_core::policy::Signals,
    pub monitor: Option<raptim_core::platform::MonitorInfo>,
    pub launches: Vec<i64>,
    pub last_target: Option<Target>,
}

struct OwnedView {
    app: CpuiApp,
    draw: fn(&mut CpuiApp, &mut Ui<'_>),
}

impl App for OwnedView {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        (self.draw)(&mut self.app, ui);
    }
}

/// Runs `ctx.frame` against `app` by temporarily moving `app` into a `'static` `OwnedView` wrapper
/// (required because `cpui::App: 'static`), restoring `app` even if a test frame panics.
fn frame_app_with(
    ctx: &mut Context,
    surface: &mut Offscreen,
    app_slot: &mut Option<CpuiApp>,
    draw: fn(&mut CpuiApp, &mut Ui<'_>),
) -> FrameOutput {
    let app = app_slot.take().expect("app present in harness");
    let mut adapter = OwnedView { app, draw };
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ctx.frame(surface, &mut adapter)
    }));
    *app_slot = Some(adapter.app);
    match res {
        Ok(out) => out,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

fn new_counting_waker() -> (Waker, Arc<AtomicUsize>) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_ref = Arc::clone(&wakes);
    let waker = Waker::new(move || {
        wakes_ref.fetch_add(1, Ordering::SeqCst);
    });
    (waker, wakes)
}

fn apply_update_report(
    open_windows: &mut Vec<Window>,
    hidden_windows: &mut Vec<Window>,
    report: &UpdateReport,
) {
    for &w in &report.opened {
        if !open_windows.contains(&w) {
            open_windows.push(w);
        }
        if !hidden_windows.contains(&w) {
            hidden_windows.push(w);
        }
    }
    for &w in report.shown.iter().chain(&report.shown_unfocused) {
        hidden_windows.retain(|&h| h != w);
    }
    for &w in &report.hidden {
        if open_windows.contains(&w) && !hidden_windows.contains(&w) {
            hidden_windows.push(w);
        }
    }
    for &w in &report.closed {
        open_windows.retain(|&o| o != w);
        hidden_windows.retain(|&h| h != w);
    }
}

fn is_interactive_role(role: Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::Switch
            | Role::CheckBox
            | Role::RadioButton
            | Role::Tab
            | Role::TextInput
            | Role::ComboBox
            | Role::Slider
            | Role::SpinButton
    )
}

fn make_context(dark: bool, en: bool, motion: bool) -> Context {
    let (light, dark_theme) = theme::themes_for_animations(motion);
    let mut ctx = Context::new(if dark { dark_theme } else { light });
    ctx.set_themes(light, dark_theme);
    ctx.set_locale(if en {
        cpui::Locale::en()
    } else {
        cpui::Locale::zh_cn()
    });
    ctx
}

fn make_surface(width: f32, height: f32, scale: f32, en: bool) -> Offscreen {
    let fonts = theme::font_set(en);
    Offscreen::with_fonts(width, height, scale, &fonts).expect("offscreen surface with fonts")
}

/// Creates a headless [`CpuiApp`] backed by `:memory:` SQLite with default categories ensured.
pub(crate) fn new_headless_app(dark: bool, en: bool) -> CpuiApp {
    let mut app = CpuiApp::new_headless_for_preview(PathBuf::from(DEFAULT_TEST_DATA_DIR), dark, en)
        .expect("headless app");
    app.main_opened = true;
    app.store.ensure_categories().expect("ensure categories");
    app.refresh().expect("refresh headless app");
    app
}

/// Creates a headless [`CpuiApp`] paired with a counting CPUI [`Waker`].
pub(crate) fn new_headless_app_with_waker(
    dark: bool,
    en: bool,
) -> (CpuiApp, Waker, Arc<AtomicUsize>) {
    let app = CpuiApp::new_headless_for_preview(PathBuf::from(DEFAULT_TEST_DATA_DIR), dark, en)
        .expect("headless app");
    let (waker, wakes) = new_counting_waker();
    app.events.attach_waker(waker.clone());
    (app, waker, wakes)
}

/// Returns `(first_group_id, first_subcategory_id)` from `app.collections`.
pub(crate) fn first_group_and_category(app: &CpuiApp) -> (i64, i64) {
    let group_id = app
        .collections
        .iter()
        .find(|c| c.parent_id.is_none())
        .expect("at least one group")
        .id;
    let cat_id = app
        .collections
        .iter()
        .find(|c| c.parent_id == Some(group_id))
        .expect("at least one subcategory")
        .id;
    (group_id, cat_id)
}

/// Builds a lightweight URL [`Entry`] suitable for in-memory SQLite tests (no local disk probe).
pub(crate) fn make_url_entry(collection_id: i64, name: &str, url: &str, position: i64) -> Entry {
    Entry {
        id: 0,
        collection_id,
        name: name.into(),
        aliases: String::new(),
        notes: String::new(),
        target: Target::Url { url: url.into() },
        position,
        icon: Vec::new(),
    }
}

/// Inserts `count` URL entries into `collection_id`, refreshes `app`, and returns their IDs.
pub(crate) fn seed_url_entries(
    app: &mut CpuiApp,
    collection_id: i64,
    count: usize,
    prefix: &str,
) -> Vec<i64> {
    let slug: String = prefix
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let mut ids = Vec::with_capacity(count);
    for i in 0..count {
        let id = app
            .store
            .save_entry(&make_url_entry(
                collection_id,
                &format!("{prefix} {i}"),
                &format!("https://example.com/{slug}/{i}"),
                i as i64,
            ))
            .expect("seed url entry");
        ids.push(id);
    }
    app.refresh().expect("refresh after seeding entries");
    ids
}

/// Finds a node in an AccessKit [`TreeUpdate`] matching an optional role and either Chinese or
/// English label text (safe under any active global `raptim_core::i18n` locale).
pub(crate) fn find_a11y_bilingual(
    tree: &TreeUpdate,
    role: Option<Role>,
    zh: &str,
    en: &str,
) -> Option<(NodeId, Node)> {
    tree.nodes
        .iter()
        .find(|(_, node)| {
            role.is_none_or(|r| node.role() == r)
                && node
                    .label()
                    .is_some_and(|label| label.contains(zh) || label.contains(en))
        })
        .map(|(id, node)| (*id, node.clone()))
}

/// Verifies structural AccessKit and viewport geometry invariants without asserting fragile pixel
/// colors, screenshots, or hardcoded coordinates.
pub(crate) fn assert_tree_invariants(tree: &TreeUpdate, viewport_w: f32, viewport_h: f32) {
    let mut seen = HashSet::with_capacity(tree.nodes.len());
    for (id, _) in &tree.nodes {
        assert!(seen.insert(*id), "duplicate AccessKit NodeId: {id:?}");
    }
    assert!(
        seen.contains(&tree.focus),
        "AccessKit focus node {:?} missing from tree",
        tree.focus
    );

    let mut visible_interactive = 0usize;
    let vp_w = f64::from(viewport_w);
    let vp_h = f64::from(viewport_h);
    let max_w = vp_w * 4.0;
    for (id, node) in &tree.nodes {
        if !is_interactive_role(node.role()) {
            continue;
        }
        let bounds = node.bounds().unwrap_or_else(|| {
            panic!("interactive node {id:?} ({:?}) missing bounds", node.role())
        });
        let w = bounds.x1 - bounds.x0;
        let h = bounds.y1 - bounds.y0;
        assert!(
            bounds.x0.is_finite()
                && bounds.y0.is_finite()
                && bounds.x1.is_finite()
                && bounds.y1.is_finite(),
            "interactive node {id:?} ({:?}, label={:?}) has non-finite bounds: {bounds:?}",
            node.role(),
            node.label()
        );
        assert!(
            w > 0.0 && h > 0.0,
            "interactive node {id:?} ({:?}, label={:?}) has degenerate bounds: {bounds:?}",
            node.role(),
            node.label()
        );
        assert!(
            w <= max_w,
            "interactive node {id:?} ({:?}, label={:?}) width {w:.1} exceeds {max_w:.1}: {bounds:?}",
            node.role(),
            node.label()
        );
        if bounds.x1 > 0.0 && bounds.x0 < vp_w && bounds.y1 > 0.0 && bounds.y0 < vp_h {
            visible_interactive += 1;
        }
    }
    assert!(
        visible_interactive > 0,
        "expected at least one interactive node intersecting viewport ({viewport_w}x{viewport_h})"
    );
}

/// Single-view headless test harness with synthetic input, simulated clock, `on_update` pumping,
/// and AccessKit semantic queries/actions.
pub(crate) struct ViewHarness {
    app_slot: Option<CpuiApp>,
    pub ctx: Context,
    pub surface: Offscreen,
    pub clock: Instant,
    pub open_windows: Vec<Window>,
    pub hidden_windows: Vec<Window>,
    waker: Waker,
    wakes: Arc<AtomicUsize>,
    draw: fn(&mut CpuiApp, &mut Ui<'_>),
    en: bool,
}

impl std::ops::Deref for ViewHarness {
    type Target = CpuiApp;
    fn deref(&self) -> &Self::Target {
        self.app_slot.as_ref().expect("app present")
    }
}

impl std::ops::DerefMut for ViewHarness {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.app_slot.as_mut().expect("app present")
    }
}

impl ViewHarness {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        app: CpuiApp,
        width: f32,
        height: f32,
        scale: f32,
        dark: bool,
        en: bool,
        motion: bool,
        draw: fn(&mut CpuiApp, &mut Ui<'_>),
    ) -> Self {
        let (waker, wakes) = new_counting_waker();
        app.events.attach_waker(waker.clone());
        Self {
            app_slot: Some(app),
            ctx: make_context(dark, en, motion),
            surface: make_surface(width, height, scale, en),
            clock: Instant::now(),
            open_windows: vec![WINDOW_MAIN],
            hidden_windows: Vec::new(),
            waker,
            wakes,
            draw,
            en,
        }
    }

    pub(crate) fn main(app: CpuiApp, width: f32, height: f32) -> Self {
        Self::new(
            app,
            width,
            height,
            1.0,
            false,
            false,
            true,
            main_view::render,
        )
    }

    pub(crate) fn editor(app: CpuiApp, width: f32, height: f32) -> Self {
        let mut h = Self::new(
            app,
            width,
            height,
            1.0,
            false,
            false,
            true,
            editor_view::render,
        );
        h.open_windows.push(window_editor());
        h
    }

    pub(crate) fn settings(app: CpuiApp, width: f32, height: f32) -> Self {
        let mut h = Self::new(
            app,
            width,
            height,
            1.0,
            false,
            false,
            true,
            settings_view::render,
        );
        h.open_windows.push(window_settings());
        h
    }

    /// Advances the virtual clock by one 16 ms frame step and renders one frame.
    pub(crate) fn frame(&mut self) -> FrameOutput {
        self.clock += FRAME_STEP;
        self.ctx.input.time = Some(self.clock);
        frame_app_with(
            &mut self.ctx,
            &mut self.surface,
            &mut self.app_slot,
            self.draw,
        )
    }

    /// Renders `count` consecutive frames.
    pub(crate) fn frames(&mut self, count: usize) -> FrameOutput {
        assert!(count > 0, "frames(count) requires count >= 1");
        let mut out = self.frame();
        for _ in 1..count {
            out = self.frame();
        }
        out
    }

    pub(crate) fn advance_clock(&mut self, delta: Duration) {
        self.clock += delta;
    }

    /// Steps frames until `output.repaint` becomes `false`, returning the frames consumed.
    pub(crate) fn settle(&mut self, max_frames: usize) -> Result<usize, Box<FrameOutput>> {
        let mut last = self.frame();
        if !last.repaint {
            return Ok(1);
        }
        for step in 2..=max_frames {
            last = self.frame();
            if !last.repaint {
                return Ok(step);
            }
        }
        Err(Box::new(last))
    }

    /// Replaces the offscreen surface (preserving `Context` state, just like a window resize).
    pub(crate) fn resize(&mut self, width: f32, height: f32, scale: f32) {
        self.surface = make_surface(width, height, scale, self.en);
    }

    /// Runs one `App::update` turn and applies window open/show/hide/close requests to the
    /// simulated window sets.
    pub(crate) fn pump_update(&mut self) -> UpdateReport {
        let app = self.app_slot.as_mut().expect("app present");
        let report = update_with(
            &self.open_windows,
            &self.hidden_windows,
            &self.waker,
            |ctrl| {
                app.on_update(ctrl);
            },
        );
        apply_update_report(&mut self.open_windows, &mut self.hidden_windows, &report);
        report
    }

    /// Repeatedly pumps `on_update` until wakes and deferred queues drain or `max_turns` elapses.
    pub(crate) fn pump_updates(&mut self, max_turns: usize) -> Vec<UpdateReport> {
        let mut reports = Vec::new();
        for _ in 0..max_turns {
            self.wakes.store(0, Ordering::SeqCst);
            let report = self.pump_update();
            let opened_any = !report.opened.is_empty();
            reports.push(report);
            let app = self.app_slot.as_ref().expect("app present");
            if !opened_any
                && self.wakes.load(Ordering::SeqCst) == 0
                && !app.settings_window.open_pending
                && !app.editor_window.open_pending
                && app.deferred_control.is_empty()
                && app.next_turn_events.is_empty()
            {
                break;
            }
        }
        reports
    }

    pub(crate) fn drain_events(&mut self) -> Vec<AppEvent> {
        let mut events = Vec::new();
        let app = self.app_slot.as_mut().expect("app present");
        while let Ok(ev) = app.events_rx.try_recv() {
            events.push(ev);
        }
        events
    }

    /// Let real file workers finish without sleeping or racing the event queue.
    pub(crate) fn pump_until(&mut self, done: impl Fn(&CpuiApp) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        self.pump_update();
        while !done(self) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let event = self
                .events_rx
                .recv_timeout(remaining)
                .expect("worker event");
            self.next_turn_events.push(event);
            self.pump_update();
        }
    }

    /// Synthesizes hover → press → release at `(x, y)` in logical pixels.
    pub(crate) fn click_at(&mut self, x: f32, y: f32) {
        self.ctx.input.pointer = Some((x, y));
        self.frame();
        self.ctx.input.pressed = true;
        self.ctx.input.down = true;
        self.frame();
        self.ctx.input.pressed = false;
        self.ctx.input.down = false;
        self.ctx.input.released = true;
        self.frame();
        self.ctx.input.released = false;
        self.ctx.input.pointer = None;
    }

    /// Synthesizes a primary-button drag from `from` to `to` across `move_frames` steps.
    pub(crate) fn drag(&mut self, from: (f32, f32), to: (f32, f32), move_frames: usize) {
        self.ctx.input.pointer = Some(from);
        self.frame();
        self.ctx.input.pressed = true;
        self.ctx.input.down = true;
        self.frame();
        self.ctx.input.pressed = false;
        let steps = move_frames.max(1);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let x = from.0 + (to.0 - from.0) * t;
            let y = from.1 + (to.1 - from.1) * t;
            self.ctx.input.pointer = Some((x, y));
            self.frame();
        }
        self.ctx.input.down = false;
        self.ctx.input.released = true;
        self.frame();
        self.ctx.input.released = false;
        self.ctx.input.pointer = None;
    }

    /// Synthesizes a smooth pixel wheel event at `(x, y)`.
    pub(crate) fn wheel_at(&mut self, x: f32, y: f32, delta_y: f32) -> FrameOutput {
        self.ctx.input.scroll_notches = false;
        self.ctx.input.pointer = Some((x, y));
        self.ctx.input.scroll = delta_y;
        let out = self.frame();
        self.ctx.input.scroll = 0.0;
        self.ctx.input.pointer = None;
        out
    }

    pub(crate) fn press_key(&mut self, key: Key) -> FrameOutput {
        self.ctx.input.keys.push(key);
        let out = self.frame();
        self.ctx.input.keys.clear();
        out
    }

    pub(crate) fn press_shortcut(&mut self, shortcut: Shortcut) {
        self.ctx.input.command = shortcut.mods.ctrl;
        self.ctx.input.shift = shortcut.mods.shift;
        self.ctx.input.push_shortcut(shortcut);
        self.frame();
        self.ctx.input.command = false;
        self.ctx.input.shift = false;
    }

    pub(crate) fn type_text(&mut self, text: &str) -> FrameOutput {
        self.ctx.input.text = text.into();
        let out = self.frame();
        self.ctx.input.text.clear();
        out
    }

    pub(crate) fn ime_preedit(&mut self, preedit: &str) -> FrameOutput {
        self.ctx.input.preedit = preedit.into();
        self.frame()
    }

    pub(crate) fn ime_commit(&mut self, text: &str, also_enter: bool) -> FrameOutput {
        self.ctx.input.preedit.clear();
        self.ctx.input.text = text.into();
        self.ctx.input.ime_committed = true;
        if also_enter {
            self.ctx.input.keys.push(Key::Enter);
        }
        let out = self.frame();
        self.ctx.input.text.clear();
        self.ctx.input.ime_committed = false;
        self.ctx.input.keys.clear();
        out
    }

    pub(crate) fn a11y_nodes_by_role(&self, role: Role) -> Vec<(NodeId, Node)> {
        self.ctx
            .accessibility()
            .nodes
            .into_iter()
            .filter(|(_, node)| node.role() == role)
            .collect()
    }

    pub(crate) fn a11y_find_bilingual(
        &self,
        role: Option<Role>,
        zh: &str,
        en: &str,
    ) -> Option<(NodeId, Node)> {
        find_a11y_bilingual(&self.ctx.accessibility(), role, zh, en)
    }

    pub(crate) fn a11y_click(&mut self, id: NodeId) -> bool {
        let accepted = self.ctx.accessibility_action(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: None,
        });
        if accepted {
            self.frames(2);
        }
        accepted
    }

    pub(crate) fn a11y_click_bilingual(&mut self, role: Option<Role>, zh: &str, en: &str) -> bool {
        let Some((id, _)) = self.a11y_find_bilingual(role, zh, en) else {
            return false;
        };
        self.a11y_click(id)
    }

    pub(crate) fn a11y_set_value(&mut self, id: NodeId, value: &str) -> bool {
        let accepted = self.ctx.accessibility_action(ActionRequest {
            action: Action::SetValue,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: Some(ActionData::Value(value.into())),
        });
        if accepted {
            self.frames(2);
        }
        accepted
    }

    pub(crate) fn assert_a11y_and_layout_invariants(&self, viewport_w: f32, viewport_h: f32) {
        assert_tree_invariants(&self.ctx.accessibility(), viewport_w, viewport_h);
    }
}

/// Cross-window headless test harness pairing `WINDOW_MAIN`, `window_settings()`, and
/// `window_editor()` offscreen surfaces with a shared `on_update` event loop.
pub(crate) struct MultiWindowHarness {
    app_slot: Option<CpuiApp>,
    pub main_ctx: Context,
    pub main_surface: Offscreen,
    pub settings_ctx: Context,
    pub settings_surface: Offscreen,
    pub editor_ctx: Context,
    pub editor_surface: Offscreen,
    pub clock: Instant,
    pub open_windows: Vec<Window>,
    pub hidden_windows: Vec<Window>,
    waker: Waker,
    wakes: Arc<AtomicUsize>,
}

impl std::ops::Deref for MultiWindowHarness {
    type Target = CpuiApp;
    fn deref(&self) -> &Self::Target {
        self.app_slot.as_ref().expect("app present")
    }
}

impl std::ops::DerefMut for MultiWindowHarness {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.app_slot.as_mut().expect("app present")
    }
}

impl MultiWindowHarness {
    pub(crate) fn new(app: CpuiApp) -> Self {
        let (waker, wakes) = new_counting_waker();
        let mut app = app;
        app.bootstrapped = true;
        app.silent_startup = false;
        app.events.attach_waker(waker.clone());
        Self {
            app_slot: Some(app),
            main_ctx: make_context(false, false, true),
            main_surface: make_surface(396.0, 540.0, 1.0, false),
            settings_ctx: make_context(false, false, true),
            settings_surface: make_surface(472.0, 492.0, 1.0, false),
            editor_ctx: make_context(false, false, true),
            editor_surface: make_surface(472.0, 492.0, 1.0, false),
            clock: Instant::now(),
            open_windows: Vec::new(),
            hidden_windows: Vec::new(),
            waker,
            wakes,
        }
    }

    pub(crate) fn is_visible(&self, window: Window) -> bool {
        self.open_windows.contains(&window) && !self.hidden_windows.contains(&window)
    }

    pub(crate) fn frame_main(&mut self) -> FrameOutput {
        self.clock += FRAME_STEP;
        self.main_ctx.input.time = Some(self.clock);
        frame_app_with(
            &mut self.main_ctx,
            &mut self.main_surface,
            &mut self.app_slot,
            main_view::render,
        )
    }

    pub(crate) fn frame_settings(&mut self) -> FrameOutput {
        self.clock += FRAME_STEP;
        self.settings_ctx.input.time = Some(self.clock);
        frame_app_with(
            &mut self.settings_ctx,
            &mut self.settings_surface,
            &mut self.app_slot,
            settings_view::render,
        )
    }

    pub(crate) fn frame_editor(&mut self) -> FrameOutput {
        self.clock += FRAME_STEP;
        self.editor_ctx.input.time = Some(self.clock);
        frame_app_with(
            &mut self.editor_ctx,
            &mut self.editor_surface,
            &mut self.app_slot,
            editor_view::render,
        )
    }

    pub(crate) fn pump_updates(&mut self, max_turns: usize) -> Vec<UpdateReport> {
        let mut reports = Vec::new();
        for _ in 0..max_turns {
            self.wakes.store(0, Ordering::SeqCst);
            let report = update_with(
                &self.open_windows,
                &self.hidden_windows,
                &self.waker,
                |ctrl| {
                    self.app_slot.as_mut().expect("app present").on_update(ctrl);
                },
            );
            let had_pending_open = {
                let app = self.app_slot.as_ref().expect("app present");
                app.settings_window.open_pending || app.editor_window.open_pending
            };
            let opened_any = !report.opened.is_empty();
            apply_update_report(&mut self.open_windows, &mut self.hidden_windows, &report);
            reports.push(report);
            let app = self.app_slot.as_ref().expect("app present");
            if !opened_any
                && !had_pending_open
                && self.wakes.load(Ordering::SeqCst) == 0
                && app.deferred_control.is_empty()
                && app.next_turn_events.is_empty()
            {
                break;
            }
        }
        reports
    }

    pub(crate) fn a11y_tree_for(&self, window: Window) -> TreeUpdate {
        if window == window_settings() {
            self.settings_ctx.accessibility()
        } else if window == window_editor() {
            self.editor_ctx.accessibility()
        } else {
            self.main_ctx.accessibility()
        }
    }

    pub(crate) fn a11y_click_bilingual_in(
        &mut self,
        window: Window,
        role: Option<Role>,
        zh: &str,
        en: &str,
    ) -> bool {
        let tree = self.a11y_tree_for(window);
        let Some((id, _)) = find_a11y_bilingual(&tree, role, zh, en) else {
            return false;
        };
        let req = ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: None,
        };
        if window == window_settings() {
            let ok = self.settings_ctx.accessibility_action(req);
            if ok {
                self.frame_settings();
                self.frame_settings();
            }
            ok
        } else if window == window_editor() {
            let ok = self.editor_ctx.accessibility_action(req);
            if ok {
                self.frame_editor();
                self.frame_editor();
            }
            ok
        } else {
            let ok = self.main_ctx.accessibility_action(req);
            if ok {
                self.frame_main();
                self.frame_main();
            }
            ok
        }
    }
}
