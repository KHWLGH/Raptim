//! Tests of transitions: both directions start fast and settle slowly, and a reversal carries on
//! from where the value is shown.

use super::Transition;

/// Values shown at each step of `dt` seconds towards `target`, `motion` 0.2 seconds.
fn run(t: &mut Transition, target: f32, steps: usize) -> Vec<f32> {
    (0..steps).map(|_| t.step(target, 0.02, 0.2)).collect()
}

/// How far each step moved.
fn moves(values: &[f32], start: f32) -> Vec<f32> {
    let mut last = start;
    values
        .iter()
        .map(|&v| std::mem::replace(&mut last, v) - v)
        .map(f32::abs)
        .collect()
}

#[test]
fn both_directions_start_fast_and_settle() {
    for (from, to) in [(0.0, 1.0), (1.0, 0.0)] {
        let mut t = Transition::at(from);
        let shown = run(&mut t, to, 10);
        let steps = moves(&shown, from);
        assert!(
            steps.windows(2).all(|w| w[0] >= w[1]),
            "{from} to {to}: {steps:?}"
        );
        assert_eq!(*shown.last().unwrap(), to);
    }
}

#[test]
fn a_reversal_carries_on_from_where_the_value_is() {
    let mut t = Transition::at(0.0);
    let halfway = *run(&mut t, 1.0, 3).last().unwrap();
    let back = run(&mut t, 0.0, 1)[0];
    // No jump: the first step back starts from what was shown.
    assert!(
        back < halfway && halfway - back < 0.2,
        "{halfway} then {back}"
    );
    // A shorter way back takes less time.
    let rest = run(&mut t, 0.0, 10);
    assert_eq!(
        rest.iter().position(|&v| v == 0.0).map(|i| i < 9),
        Some(true),
        "{rest:?}"
    );
}

#[test]
fn without_motion_the_target_is_shown_at_once() {
    let mut t = Transition::at(0.0);
    assert_eq!(t.step(1.0, 0.016, 0.0), 1.0);
    assert_eq!(t.step(0.0, 0.016, 0.0), 0.0);
}

#[test]
fn passive_ime_anchors_without_focus_or_swallowing_keys() {
    use crate::{App, Context, Key, Offscreen, Rect, Theme, Ui};

    struct PassiveApp {
        anchor: Rect,
        saw_space: bool,
        saw_down: bool,
        saw_enter: bool,
        with_button: bool,
        with_input: bool,
        buf: String,
    }
    impl App for PassiveApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.saw_space |= ui.key_pressed(Key::Space);
            self.saw_down |= ui.key_pressed(Key::Down);
            self.saw_enter |= ui.key_pressed(Key::Enter);
            if self.with_button {
                let btn = ui.button("More").response();
                if ui.ctx.focus.is_none() {
                    ui.focus(&btn);
                }
            }
            if self.with_input {
                let _ = ui.text_input(&mut self.buf).autofocus().w(120).response();
            }
            ui.enable_passive_ime(self.anchor);
        }
    }

    let anchor = Rect::new(16.0, 8.0, 20.0, 24.0);
    let mut renderer = Offscreen::new(320.0, 240.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = PassiveApp {
        anchor,
        saw_space: false,
        saw_down: false,
        saw_enter: false,
        with_button: false,
        with_input: false,
        buf: String::new(),
    };
    ctx.input.keys.extend([Key::Space, Key::Down, Key::Enter]);
    let out = ctx.frame(&mut renderer, &mut app);
    assert!(out.ime);
    assert_eq!(out.ime_area, Some(anchor));
    assert_eq!(ctx.focus, None);
    assert!(app.saw_space && app.saw_down && app.saw_enter);

    // Focusing a non-text button still allows passive window-level IME.
    app.with_button = true;
    ctx.frame(&mut renderer, &mut app);
    let out = ctx.frame(&mut renderer, &mut app);
    assert!(out.ime);
    assert!(ctx.focus.is_some());
    assert_eq!(out.ime_area, Some(anchor));

    // Must not override a focused text input's own IME target.
    app.with_button = false;
    app.with_input = true;
    ctx.frame(&mut renderer, &mut app);
    let out = ctx.frame(&mut renderer, &mut app);
    assert!(out.ime);
    assert!(ctx.focus.is_some());
    assert_ne!(out.ime_area, Some(anchor));
}
