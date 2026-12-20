pub use raptim_core::{
    commands, diagnostics, docking, gestures, hotkey, i18n, importing, launch, menus, model, paths,
    policy, session, storage,
};

pub mod search {
    pub use raptim_core::search::{SearchIndex, highlight_parts, match_hint};

    pub fn highlight(text: &str, query: &str) -> crate::SearchHighlight {
        if let Some((before, hit, after)) = raptim_core::search::highlight_parts(text, query) {
            crate::SearchHighlight {
                before: before.into(),
                hit: hit.into(),
                after: after.into(),
            }
        } else {
            Default::default()
        }
    }
}

#[path = "icons_slint.rs"]
pub mod icons;

#[path = "platform_slint.rs"]
pub mod platform;

pub mod windowing;

slint::include_modules!();
