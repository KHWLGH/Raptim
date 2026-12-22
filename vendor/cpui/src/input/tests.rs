use super::*;

#[test]
fn text_after_a_key_waits_for_a_later_pass() {
    let mut input = Input::default();
    input.text.push('x');
    input.push_key(Key::Backspace);
    input.text.push('y');
    input.hold_later();
    assert_eq!(
        (input.text.as_str(), input.keys.as_slice()),
        ("x", &[Key::Backspace][..])
    );
    input.end_frame();
    input.release_held();
    assert_eq!((input.text.as_str(), input.keys.as_slice()), ("y", &[][..]));
}

#[test]
fn keys_after_tab_wait_and_keep_their_place() {
    let mut input = Input::default();
    input.keys.push(Key::Left);
    input.push_key(Key::Tab);
    input.push_key(Key::Backspace);
    input.text.push('z');
    input.hold_later();
    assert_eq!(input.keys, [Key::Left, Key::Tab]);
    input.end_frame();
    input.release_held();
    // Backspace still comes before `z`, so `z` waits once more.
    input.hold_later();
    assert_eq!(
        (input.text.as_str(), input.keys.as_slice()),
        ("", &[Key::Backspace][..])
    );
    input.end_frame();
    input.release_held();
    assert_eq!(input.text, "z");
}

#[test]
fn a_typed_space_stays_with_its_text() {
    let mut input = Input::default();
    input.text.push('a');
    input.push_key(Key::Space);
    input.text.push_str(" b");
    input.hold_later();
    assert_eq!(input.text, "a b");
    assert_eq!(input.keys, [Key::Space]);
}

#[test]
fn text_after_a_space_still_follows_the_key_before_it() {
    let mut input = Input::default();
    input.push_key(Key::Backspace);
    input.push_key(Key::Space);
    input.text.push_str(" x");
    input.hold_later();
    assert_eq!(
        (input.text.as_str(), input.keys.as_slice()),
        ("", &[Key::Backspace][..])
    );
}

#[test]
fn insert_and_delete_copy_paste_and_cut_outside_apple_platforms() {
    let with = |key, ctrl, shift| Shortcut {
        mods: Mods {
            ctrl,
            shift,
            ..Mods::default()
        },
        key: KeyCode::Named(key),
    };
    let (copy, paste, cut) = (
        with(Key::Insert, true, false),
        with(Key::Insert, false, true),
        with(Key::Delete, false, true),
    );
    let expected = match apple() {
        true => (Some(Key::Insert), false, Some(Key::Delete)),
        false => (Some(Key::Copy), true, Some(Key::Cut)),
    };
    assert_eq!((copy.editing(), paste.pastes(), cut.editing()), expected);
}

#[test]
fn clear_text_rebases_held_keys_and_clears_held_focus_text() {
    let mut input = Input::default();
    input.text.push('a');
    input.push_key(Key::Left);
    input.text.push('b');
    input.push_key(Key::Tab);
    input.push_key(Key::Enter);
    input.hold_later();
    assert!(!input.held_keys.is_empty());

    input.clear_text();
    input.end_frame();
    assert!(input.release_held());
    // Must not panic slicing &self.text[at..] after clear_text().
    input.hold_later();
    input.end_frame();
    if input.release_held() {
        input.hold_later();
    }

    let mut focus_input = Input::default();
    focus_input.text.push_str("abc");
    assert!(focus_input.hold_for_focus(KeySet::default()));
    assert!(focus_input.has_held_focus());
    focus_input.clear_text();
    assert!(!focus_input.has_held_focus());
    assert!(focus_input.held_focus.text.is_empty());
}

#[test]
fn ctrl_alt_letters_do_not_hijack_editing_or_paste() {
    for ch in ['a', 'c', 'v', 'x', 'z', 'y'] {
        let sc = Shortcut::command(ch).alt();
        assert_eq!(sc.editing(), None, "ctrl+alt+{ch} should not edit");
        assert!(!sc.pastes(), "ctrl+alt+{ch} should not paste");
    }
    for ch in ['a', 'c', 'v', 'x', 'y'] {
        let sc = Shortcut::command(ch).shift();
        assert_eq!(sc.editing(), None, "ctrl+shift+{ch} should not edit");
        assert!(!sc.pastes(), "ctrl+shift+{ch} should not paste");
    }
    assert_eq!(Shortcut::command('z').shift().editing(), Some(Key::Redo));
    assert_eq!(Shortcut::command('z').editing(), Some(Key::Undo));
    assert!(Shortcut::command('v').pastes());
}
