//! Runs doc examples offscreen for two frames.

use winit::raw_window_handle::HandleError;

use crate::app::{AppControl, Requests, ShowRequest};
use crate::{App, Context, Offscreen, Theme, Ui, Waker, Window};

/// Summary of window control requests queued during a [`update_with`] call.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct UpdateReport {
    pub opened: Vec<Window>,
    pub closed: Vec<Window>,
    pub shown: Vec<Window>,
    pub shown_unfocused: Vec<Window>,
    pub hidden: Vec<Window>,
    pub focused: Vec<Window>,
    pub quit: bool,
}

struct Closure<F>(F);

impl<F: FnMut(&mut Ui<'_>) + 'static> App for Closure<F> {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        (self.0)(ui);
    }
}

/// Runs the interface declared by the closure `ui`.
pub fn show(ui: impl FnMut(&mut Ui<'_>) + 'static) {
    run(Closure(ui));
}

/// Runs `f` as [`App::update`] with explicit open/hidden window sets and a caller-provided
/// [`Waker`], returning the queued window requests for inspection in headless unit tests.
pub fn update_with(
    windows: &[Window],
    hidden: &[Window],
    waker: &Waker,
    f: impl FnOnce(&mut AppControl<'_>),
) -> UpdateReport {
    let mut requests = Requests::default();
    f(&mut AppControl::new(
        windows,
        hidden,
        &|_| false,
        &|_| Err(HandleError::Unavailable),
        waker,
        false,
        &mut requests,
    ));
    let mut report = UpdateReport {
        opened: requests.open.into_iter().map(|(w, _)| w).collect(),
        closed: requests.close,
        focused: requests.focus.into_iter().map(|(w, _)| w).collect(),
        quit: requests.quit,
        ..Default::default()
    };
    for (window, req) in requests.show {
        match req {
            ShowRequest::Show => report.shown.push(window),
            ShowRequest::ShowUnfocused => report.shown_unfocused.push(window),
            ShowRequest::Hide => report.hidden.push(window),
        }
    }
    report
}

/// Runs `f` as [`App::update`] with the main window open.
pub fn update(f: impl FnOnce(&mut AppControl<'_>)) {
    let waker = Waker::new(|| {});
    let _ = update_with(&[Window::MAIN], &[], &waker, f);
}

/// Runs `app`'s [`App::update`], then two frames of its interface; the frames are skipped when no
/// font can be found.
pub fn run(mut app: impl App) {
    update(|control| app.update(control));
    let Ok(mut target) = Offscreen::new(400.0, 300.0, 1.0) else {
        return;
    };
    let mut ctx = Context::new(Theme::light());
    for _ in 0..2 {
        ctx.frame(&mut target, &mut app);
    }
}
