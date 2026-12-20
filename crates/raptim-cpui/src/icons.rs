//! `cpui::Bitmap` cache adapter over `raptim_core::icons::Cache`.
//!
//! `cpui::Bitmap` tracks image identity by an internal monotonic key, so keeping one `Bitmap`
//! per `(entry_id, edge, fingerprint)` lets CPUI's dirty-rect damage tracker skip unchanged
//! icons across frames with zero per-frame pixel copies.

use cpui::{Bitmap, Color, IconName};
use raptim_core::{
    icons::{Cache as CoreCache, DecodedRgba, IconKey, STORE_MAX, decode_rgba},
    model::{SystemAction, Target},
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// Converts an RGBA buffer from `raptim-core` into a `cpui::Bitmap` without copying pixels.
pub fn decoded_to_bitmap(decoded: &DecodedRgba) -> Option<Bitmap> {
    if decoded.is_empty() {
        return None;
    }
    Bitmap::from_rgba(decoded.width, decoded.height, Arc::clone(&decoded.rgba))
}

/// Decodes raw PNG/ICO/JPEG icon bytes into a `cpui::Bitmap` for one-off previews (e.g. editor).
pub fn display_bitmap(bytes: &[u8]) -> Option<Bitmap> {
    decode_rgba(bytes).and_then(|decoded| decoded_to_bitmap(&decoded))
}

/// Wraps `raptim_core::icons::Cache` (`(id, edge)` 16 MiB LRU worker pool) and memoizes stable
/// `cpui::Bitmap` handles keyed by `(entry_id, edge)`.
pub struct IconStore {
    core: CoreCache,
    bitmaps: HashMap<(i64, u32), (u64, Bitmap)>,
}

impl IconStore {
    pub fn new(notify: impl Fn() + Send + 'static) -> Self {
        Self {
            core: CoreCache::new(notify),
            bitmaps: HashMap::new(),
        }
    }

    pub fn available_slots(&self) -> usize {
        self.core.available_slots()
    }

    pub fn touch_or_pending_for(&mut self, id: i64, fingerprint: u64, edge: u32) -> bool {
        let edge = edge.clamp(16, STORE_MAX);
        if self.core.touch_or_pending_for(id, fingerprint, edge) {
            return true;
        }
        self.bitmaps.remove(&(id, edge));
        false
    }

    pub fn request_owned_for(&mut self, id: i64, fingerprint: u64, edge: u32, bytes: Vec<u8>) {
        self.core.request_owned_for(id, fingerprint, edge, bytes);
    }

    /// Drains newly decoded RGBA icons from the worker pool and refreshes memoized `Bitmap`s.
    pub fn drain_pairs(
        &mut self,
        keys: &HashMap<i64, IconKey>,
        visible: &HashSet<(i64, u32)>,
    ) -> Vec<(i64, u32)> {
        let changed = self.core.drain_pairs(keys, visible);
        for &(id, edge) in &changed {
            let edge = edge.clamp(16, STORE_MAX);
            let fingerprint = keys.get(&id).map_or(0, |k| k.fingerprint);
            let (image, _) = self.core.get_for(id, edge);
            if let Some(bitmap) = decoded_to_bitmap(&image) {
                self.bitmaps.insert((id, edge), (fingerprint, bitmap));
            } else {
                self.bitmaps.remove(&(id, edge));
            }
        }
        // Keep memoized Bitmap map in sync with `CoreCache`'s 16 MiB LRU evictions.
        self.bitmaps
            .retain(|&(id, edge), _| self.core.contains_pair(id, edge));
        changed
    }

    /// Returns a cheap cloned `cpui::Bitmap` handle (shared `Arc<[u8]>` + stable key).
    pub fn get_bitmap(&self, id: i64, edge: u32) -> Option<Bitmap> {
        let edge = edge.clamp(16, STORE_MAX);
        self.bitmaps.get(&(id, edge)).map(|(_, bmp)| bmp.clone())
    }

    pub fn remove_all(&mut self, id: &i64) {
        self.core.remove_all(id);
        self.bitmaps.retain(|&(entry_id, _), _| entry_id != *id);
    }

    pub fn retain(&mut self, ids: &HashSet<i64>) {
        self.core.retain(ids);
        self.bitmaps.retain(|(id, _), _| ids.contains(id));
    }

    pub fn retain_pairs(&mut self, keep: &HashSet<(i64, u32)>) {
        self.core.retain_pairs(keep);
        self.bitmaps.retain(|pair, _| keep.contains(pair));
    }
}

/// Built-in vector fallback icon when an entry has no cached bitmap yet (or is a virtual action).
pub fn fallback_icon(target: &Target) -> IconName {
    match target {
        Target::Program { .. } => IconName::Terminal,
        Target::File { .. } => IconName::File,
        Target::Folder { .. } => IconName::Folder,
        Target::Url { .. } => IconName::Globe,
        Target::Shortcut { .. } => IconName::ExternalLink,
        Target::App { .. } => IconName::Sparkle,
        Target::SystemAction { .. } => IconName::Settings,
        Target::Keystroke { .. } => IconName::Keyboard,
    }
}

/// Accent badge color for `SystemAction` entries (placeholder until `raptim-icons-vec` is wired).
pub fn system_action_color(action: SystemAction) -> Color {
    match action {
        SystemAction::Restart | SystemAction::Shutdown | SystemAction::EmptyRecycleBin => {
            Color::hex(0xc42b1c)
        }
        SystemAction::LockScreen
        | SystemAction::Sleep
        | SystemAction::Hibernate
        | SystemAction::SignOut
        | SystemAction::ScreenOff => Color::hex(0xd97706),
        SystemAction::VolumeMute
        | SystemAction::VolumeUp
        | SystemAction::VolumeDown
        | SystemAction::MediaPlayPause
        | SystemAction::MediaNext
        | SystemAction::MediaPrev => Color::hex(0x0ea5e9),
        SystemAction::FileExplorer
        | SystemAction::RecycleBin
        | SystemAction::DiskCleanup
        | SystemAction::TaskManager => Color::hex(0x16a34a),
        _ => Color::hex(0x0067c0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raptim_core::icons::fingerprint;
    use std::time::Duration;

    fn sample_png() -> Vec<u8> {
        let ico =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/icons/raptim.ico");
        raptim_core::icons::from_file(&ico).expect("encode raptim.ico as png")
    }

    #[test]
    fn icon_store_decodes_async_and_memoizes_bitmap_handles() {
        let png = sample_png();
        assert!(display_bitmap(&png).is_some());
        let fp = fingerprint(&png);
        let (tx, rx) = std::sync::mpsc::channel();
        let mut store = IconStore::new(move || {
            let _ = tx.send(());
        });
        let keys = HashMap::from([(
            7,
            IconKey {
                fingerprint: fp,
                index: 0,
            },
        )]);
        let visible = HashSet::from([(7, 32)]);

        store.request_owned_for(7, fp, 32, png);
        rx.recv_timeout(Duration::from_secs(3))
            .expect("worker decode wakeup");
        let changed = store.drain_pairs(&keys, &visible);
        assert_eq!(changed, vec![(7, 32)]);

        let first = store.get_bitmap(7, 32).expect("cached bitmap");
        let second = store.get_bitmap(7, 32).expect("memoized bitmap");
        assert_eq!(first.size(), second.size());
        assert_eq!(first, second);

        store.remove_all(&7);
        assert!(store.get_bitmap(7, 32).is_none());
    }
}
