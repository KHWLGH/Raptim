//! Pans and pinches of a precision touchpad, through Direct Manipulation: it follows the fingers
//! and carries a pan on after they lift, where the system otherwise stands in a mouse wheel, with
//! Control for a pinch.
//!
//! A window hands a touchpad's contacts to a viewport of its own, which reports how far its
//! content moved or grew. It is asked for that once a frame while a gesture runs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND as ComWindow, RECT};
use windows::Win32::Graphics::DirectManipulation::{
    DIRECTMANIPULATION_CONFIGURATION_INTERACTION, DIRECTMANIPULATION_CONFIGURATION_RAILS_X,
    DIRECTMANIPULATION_CONFIGURATION_RAILS_Y, DIRECTMANIPULATION_CONFIGURATION_SCALING,
    DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_INERTIA,
    DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_X, DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_Y,
    DIRECTMANIPULATION_INERTIA, DIRECTMANIPULATION_READY, DIRECTMANIPULATION_RUNNING,
    DIRECTMANIPULATION_STATUS, DIRECTMANIPULATION_VIEWPORT_OPTIONS_MANUALUPDATE,
    DirectManipulationManager, IDirectManipulationContent, IDirectManipulationManager,
    IDirectManipulationUpdateManager, IDirectManipulationViewport,
    IDirectManipulationViewportEventHandler, IDirectManipulationViewportEventHandler_Impl,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::core::{Ref, implement};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{RDW_INTERNALPAINT, RedrawWindow};
use windows_sys::Win32::UI::Input::Pointer::GetPointerType;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{DM_POINTERHITTEST, PT_TOUCHPAD, WM_NCDESTROY};
use winit::window::Window;

use super::hwnd;
use crate::platform::TouchpadMotion;

/// Tells this subclass of a window from others.
const SUBCLASS: usize = 0x6370_7574;
/// The side of the viewport, which only the movement within matters of.
const SIDE: i32 = 1000;
/// A change of scale smaller than this waits for more, as resting fingers jitter.
const STEADY: f32 = 0.002;
/// A touch that has started no movement after this long comes to nothing.
const PATIENCE: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Default, PartialEq)]
enum Gesture {
    #[default]
    None,
    Pan,
    /// A pan may become a pinch, not the other way: the scaled content also moves.
    Pinch,
}

/// Turns where the viewport's content is, report by report, into pans and pinches.
pub(crate) struct Tracker {
    /// The scale and offset the last movement counted up to.
    from: (f32, f32, f32),
    gesture: Gesture,
    /// Movement not taken yet.
    motion: TouchpadMotion,
    /// The content is not where it started.
    away: bool,
}

impl Default for Tracker {
    fn default() -> Tracker {
        Tracker {
            from: (1.0, 0.0, 0.0),
            gesture: Gesture::None,
            motion: TouchpadMotion::default(),
            away: false,
        }
    }
}

impl Tracker {
    /// The content is scaled by `scale` and moved to `x`, `y`.
    pub(crate) fn content(&mut self, scale: f32, x: f32, y: f32) {
        self.away = (scale - 1.0).abs() >= STEADY || x.abs() >= 0.5 || y.abs() >= 0.5;
        let (from, was_x, was_y) = self.from;
        if (scale / from - 1.0).abs() >= STEADY {
            self.gesture = Gesture::Pinch;
            self.motion.zoom *= scale / from;
            self.from = (scale, x, y);
        } else if self.gesture != Gesture::Pinch && (x, y) != (was_x, was_y) {
            self.motion.began |= self.gesture == Gesture::None;
            self.gesture = Gesture::Pan;
            let (dx, dy) = self.motion.pan;
            self.motion.pan = (dx + x - was_x, dy + y - was_y);
            // The scale stays to compare with, so that a slow pinch adds up.
            self.from = (from, x, y);
        }
    }

    /// A gesture begins.
    pub(crate) fn begin(&mut self) {
        self.gesture = Gesture::None;
    }

    /// The gesture ended. Returns whether the content has to go back to where it started, which
    /// the next one counts from.
    pub(crate) fn end(&mut self) -> bool {
        self.gesture = Gesture::None;
        self.from = (1.0, 0.0, 0.0);
        std::mem::take(&mut self.away)
    }

    pub(crate) fn take(&mut self) -> Option<TouchpadMotion> {
        let motion = std::mem::take(&mut self.motion);
        (motion != TouchpadMotion::default()).then_some(motion)
    }
}

struct State {
    window: HWND,
    tracker: RefCell<Tracker>,
    /// The viewport is asked for its movement each frame.
    running: Cell<bool>,
    /// When fingers last came down.
    touched: Cell<Instant>,
    /// Direct Manipulation COM objects, created lazily on the first `PT_TOUCHPAD` hit test.
    active: RefCell<Option<Active>>,
    /// Set once Direct Manipulation initialization fails so we do not retry on every hit test.
    failed: Cell<bool>,
}

/// Active Direct Manipulation COM resources for one window, dropped before `DestroyWindow`.
struct Active {
    window: HWND,
    manager: IDirectManipulationManager,
    updates: IDirectManipulationUpdateManager,
    viewport: IDirectManipulationViewport,
    handler: u32,
    // Must stay LAST so `ComGuard::drop` runs `CoUninitialize` only after all COM fields drop.
    _com: ComGuard,
}

impl Drop for Active {
    fn drop(&mut self) {
        // SAFETY: undoes what `Active::new` set up while the HWND is still live on the STA thread.
        unsafe {
            let _ = self.viewport.Stop();
            let _ = self.viewport.RemoveEventHandler(self.handler);
            let _ = self.viewport.Abandon();
            let _ = self.manager.Deactivate(ComWindow(self.window));
        }
    }
}

impl State {
    /// Asks for a frame.
    fn wake(&self) {
        // SAFETY: a live window of this thread; only its next paint is requested.
        unsafe {
            RedrawWindow(
                self.window,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_INTERNALPAINT,
            )
        };
    }

    /// Lazily initializes Direct Manipulation for this window on the first touchpad contact.
    fn ensure_active(self: &Rc<Self>) -> Option<IDirectManipulationViewport> {
        if let Some(active) = self.active.borrow().as_ref() {
            return Some(active.viewport.clone());
        }
        if self.failed.get() {
            return None;
        }
        let com = ComWindow(self.window);
        // SAFETY: COM on the thread of the window, and Direct Manipulation of that window alone.
        // `com_guard` is declared first so any `?` early return drops COM interfaces before it.
        let created = unsafe {
            // Already initialized for dropped files; asked again for a window without them.
            let com_guard = ComGuard(CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok());
            let manager: IDirectManipulationManager =
                CoCreateInstance(&DirectManipulationManager, None, CLSCTX_INPROC_SERVER).ok()?;
            let updates: IDirectManipulationUpdateManager = manager.GetUpdateManager().ok()?;
            let viewport: IDirectManipulationViewport = manager.CreateViewport(None, com).ok()?;
            viewport
                .ActivateConfiguration(
                    DIRECTMANIPULATION_CONFIGURATION_INTERACTION
                        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_X
                        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_Y
                        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_INERTIA
                        | DIRECTMANIPULATION_CONFIGURATION_RAILS_X
                        | DIRECTMANIPULATION_CONFIGURATION_RAILS_Y
                        | DIRECTMANIPULATION_CONFIGURATION_SCALING,
                )
                .ok()?;
            viewport
                .SetViewportOptions(DIRECTMANIPULATION_VIEWPORT_OPTIONS_MANUALUPDATE)
                .ok()?;
            let handler: IDirectManipulationViewportEventHandler = Handler(Rc::clone(self)).into();
            let handler = viewport.AddEventHandler(Some(com), &handler).ok()?;
            let rect = RECT {
                left: 0,
                top: 0,
                right: SIDE,
                bottom: SIDE,
            };
            viewport.SetViewportRect(&rect).ok()?;
            manager.Activate(com).ok()?;
            viewport.Enable().ok()?;
            Some(Active {
                window: self.window,
                manager,
                updates,
                viewport,
                handler,
                _com: com_guard,
            })
        };
        match created {
            Some(active) => {
                let viewport = active.viewport.clone();
                *self.active.borrow_mut() = Some(active);
                Some(viewport)
            }
            None => {
                self.failed.set(true);
                None
            }
        }
    }
}

#[implement(IDirectManipulationViewportEventHandler)]
struct Handler(Rc<State>);

impl IDirectManipulationViewportEventHandler_Impl for Handler_Impl {
    fn OnViewportStatusChanged(
        &self,
        viewport: Ref<'_, IDirectManipulationViewport>,
        current: DIRECTMANIPULATION_STATUS,
        _: DIRECTMANIPULATION_STATUS,
    ) -> windows::core::Result<()> {
        let state = &self.0;
        if current == DIRECTMANIPULATION_RUNNING {
            // Another gesture, also for fingers back on the pad while a pan carries on.
            state.tracker.borrow_mut().begin();
            state.running.set(true);
            state.wake();
        } else if current == DIRECTMANIPULATION_READY {
            // Reports arrive between frames: one more takes the last of them.
            state.wake();
            let away = state.tracker.borrow_mut().end();
            if !away {
                state.running.set(false);
            } else if let Some(viewport) = viewport.as_ref() {
                // SAFETY: the viewport this call is for.
                unsafe { viewport.ZoomToRect(0.0, 0.0, SIDE as f32, SIDE as f32, false)? };
            }
        }
        Ok(())
    }

    fn OnViewportUpdated(
        &self,
        _: Ref<'_, IDirectManipulationViewport>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnContentUpdated(
        &self,
        _: Ref<'_, IDirectManipulationViewport>,
        content: Ref<'_, IDirectManipulationContent>,
    ) -> windows::core::Result<()> {
        let Some(content) = content.as_ref() else {
            return Ok(());
        };
        let mut matrix = [0.0f32; 6];
        // SAFETY: the content this call is for, and room for its 3 × 2 transform.
        unsafe { content.GetContentTransform(&mut matrix)? };
        let [scale, .., x, y] = matrix;
        if scale > 0.0 {
            self.0.tracker.borrow_mut().content(scale, x, y);
        }
        Ok(())
    }
}

/// What the subclass of the window keeps.
struct Hook {
    state: Rc<State>,
}

/// Balances a successful `CoInitializeEx` on drop, after all COM interface fields drop.
struct ComGuard(bool);

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: matches a successful `CoInitializeEx` on this same thread, after every COM
            // interface pointer owned by `Touchpad` (and its subclass `Hook`) has been released.
            unsafe { CoUninitialize() };
        }
    }
}

/// The touchpad of a window.
///
/// Installs only a lightweight Win32 subclass at window creation; COM and Direct Manipulation
/// objects are initialized lazily on the first `DM_POINTERHITTEST` from a precision touchpad.
pub(crate) struct Touchpad {
    state: Rc<State>,
    hook: *mut Hook,
}

impl Touchpad {
    /// `None` where the window has no Win32 handle or subclassing fails.
    pub(crate) fn attach(window: &Window) -> Option<Touchpad> {
        let window = hwnd(window)?;
        let state = Rc::new(State {
            window,
            tracker: RefCell::default(),
            running: Cell::new(false),
            touched: Cell::new(Instant::now()),
            active: RefCell::new(None),
            failed: Cell::new(false),
        });
        let hook = Box::into_raw(Box::new(Hook {
            state: Rc::clone(&state),
        }));
        // SAFETY: a live window of this thread; the subclass owns `hook` until either `Drop`
        // (before `DestroyWindow`) or `WM_NCDESTROY` removes the subclass and frees it once.
        unsafe {
            if SetWindowSubclass(window, Some(subclass), SUBCLASS, hook as usize) == 0 {
                drop(Box::from_raw(hook));
                return None;
            }
        }
        Some(Touchpad { state, hook })
    }

    /// Whether a gesture runs, which takes a frame at a time to follow.
    pub(crate) fn running(&self) -> bool {
        self.state.running.get()
    }

    /// What the fingers did up to now.
    pub(crate) fn take(&self) -> Option<TouchpadMotion> {
        let state = &self.state;
        if state.running.get() {
            let handles = state
                .active
                .borrow()
                .as_ref()
                .map(|active| (active.updates.clone(), active.viewport.clone()));
            if let Some((updates, viewport)) = handles {
                // SAFETY: calls on this thread's viewport; what moved reaches the handler as the
                // thread reads its messages.
                let status = unsafe {
                    let _ = updates.Update(None);
                    viewport.GetStatus()
                };
                let moving = matches!(
                    status,
                    Ok(DIRECTMANIPULATION_RUNNING | DIRECTMANIPULATION_INERTIA)
                );
                // A touch that comes to nothing changes no status: stop asking.
                if !moving && state.touched.get().elapsed() > PATIENCE {
                    state.running.set(false);
                }
            } else {
                state.running.set(false);
            }
        }
        state.tracker.borrow_mut().take()
    }
}

impl Drop for Touchpad {
    fn drop(&mut self) {
        // SAFETY: undoes what `attach` set up. Removing the subclass first releases `Hook`'s
        // `Rc<State>` before dropping any lazily initialized COM objects while the HWND is alive.
        // If `WM_NCDESTROY` already removed the subclass and freed `hook`, `RemoveWindowSubclass`
        // returns 0 so it is never double-freed.
        unsafe {
            if !self.hook.is_null() {
                if RemoveWindowSubclass(self.state.window, Some(subclass), SUBCLASS) != 0 {
                    drop(Box::from_raw(self.hook));
                }
                self.hook = std::ptr::null_mut();
            }
        }
        drop(self.state.active.borrow_mut().take());
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    match message {
        // Two fingers came down on a touchpad: lazily attach Direct Manipulation and hand off.
        DM_POINTERHITTEST => {
            // SAFETY: the data is the `Hook` the subclass was set with, alive until it is removed.
            let hook = unsafe { &*(data as *const Hook) };
            let pointer = (wparam & 0xffff) as u32;
            let mut kind = 0;
            // SAFETY: the pointer this message is for.
            let known = unsafe { GetPointerType(pointer, &mut kind) } != 0;
            if known
                && kind == PT_TOUCHPAD
                && let Some(viewport) = hook.state.ensure_active()
            {
                // SAFETY: the viewport of this window, and the pointer this message is for.
                if unsafe { viewport.SetContact(pointer) }.is_ok() {
                    hook.state.touched.set(Instant::now());
                    hook.state.running.set(true);
                    hook.state.wake();
                }
            }
        }
        WM_NCDESTROY => {
            // SAFETY: removes this subclass from `hwnd`, releases any active COM interfaces,
            // then frees `Hook`, which nothing uses after this message.
            unsafe {
                RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS);
                let hook = Box::from_raw(data as *mut Hook);
                drop(hook.state.active.borrow_mut().take());
            }
        }
        _ => {}
    }
    // SAFETY: passes the message on down the subclass chain of `hwnd`.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
