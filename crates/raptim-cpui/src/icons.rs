//! `cpui::Bitmap` cache adapter over `raptim_core::icons::Cache`.
//!
//! `cpui::Bitmap` tracks image identity by an internal monotonic key, so keeping one `Bitmap`
//! per `(entry_id, edge, fingerprint)` lets CPUI's dirty-rect damage tracker skip unchanged
//! icons across frames with zero per-frame pixel copies.

use cpui::{Bitmap, IconName};
use raptim_core::{
    icons::{Cache as CoreCache, DecodedRgba, IconKey, STORE_MAX, decode_rgba},
    model::{SystemAction, Target},
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock},
};

const APP_LOGO_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/app_logo.png"));
const MAX_SYSTEM_BITMAP_CACHE: usize = 256;

/// Returns the cached 64x64 Raptim logo `Bitmap` decoded once from `OUT_DIR/app_logo.png`.
pub fn app_logo_bitmap() -> Option<Bitmap> {
    static LOGO: OnceLock<Option<Bitmap>> = OnceLock::new();
    LOGO.get_or_init(|| display_bitmap(APP_LOGO_PNG)).clone()
}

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
/// `cpui::Bitmap` handles keyed by `(entry_id, edge)`, plus rasterized vector bitmaps for
/// built-in [`SystemAction`] fallbacks keyed by `(action, edge)`.
pub struct IconStore {
    core: CoreCache,
    bitmaps: HashMap<(i64, u32), (u64, Bitmap)>,
    preview_bitmaps: HashMap<i64, Bitmap>,
    system_bitmaps: RefCell<HashMap<(usize, u32), Bitmap>>,
}

impl IconStore {
    pub fn new(notify: impl Fn() + Send + 'static) -> Self {
        Self {
            core: CoreCache::new(notify),
            bitmaps: HashMap::new(),
            preview_bitmaps: HashMap::new(),
            system_bitmaps: RefCell::new(HashMap::new()),
        }
    }

    /// Inserts a pre-decoded `Bitmap` directly for headless offscreen previews (bypasses async
    /// disk/worker decoding and serves any requested physical icon edge).
    pub fn insert_preview_bitmap(&mut self, id: i64, bitmap: Bitmap) {
        self.preview_bitmaps.insert(id, bitmap);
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
            let image = self.core.get_image_for(id, edge);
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
        self.bitmaps
            .get(&(id, edge))
            .map(|(_, bmp)| bmp.clone())
            .or_else(|| self.preview_bitmaps.get(&id).cloned())
    }

    /// Returns the exact cached bitmap for `preferred_edge`, or the closest cached size for `id`
    /// (preferring the smallest bitmap >= `preferred_edge` to stay sharp when downscaled).
    pub fn get_bitmap_best(&self, id: i64, preferred_edge: u32) -> Option<Bitmap> {
        if let Some(bmp) = self.get_bitmap(id, preferred_edge) {
            return Some(bmp);
        }
        let target = preferred_edge.clamp(16, STORE_MAX);
        self.bitmaps
            .iter()
            .filter(|&(&(entry_id, _), _)| entry_id == id)
            .min_by_key(|&(&(_, edge), _)| (edge < target, edge.abs_diff(target)))
            .map(|(_, (_, bmp))| bmp.clone())
    }

    /// Returns a memoized rasterized `cpui::Bitmap` for a built-in [`SystemAction`] vector icon.
    pub fn system_action_bitmap(&mut self, action: SystemAction, edge: u32) -> Bitmap {
        self.get_system_action_bitmap(action, edge)
    }

    /// Shared-reference memoized lookup for [`SystemAction`] vector bitmaps used during view render.
    pub fn get_system_action_bitmap(&self, action: SystemAction, edge: u32) -> Bitmap {
        let edge = edge.clamp(16, STORE_MAX);
        let key = (action as usize, edge);
        let mut cache = self.system_bitmaps.borrow_mut();
        if let Some(bitmap) = cache.get(&key) {
            return bitmap.clone();
        }
        if cache.len() >= MAX_SYSTEM_BITMAP_CACHE {
            cache.clear();
        }
        let (w, h, rgba) = raptim_icons_vec::rasterize_rgba(action, edge);
        let bitmap = Bitmap::from_rgba(w, h, Arc::<[u8]>::from(rgba))
            .expect("clamped system action icon rgba");
        cache.insert(key, bitmap.clone());
        bitmap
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

    #[test]
    fn system_action_bitmap_memoizes_all_actions() {
        let mut store = IconStore::new(|| {});
        for &action in SystemAction::ALL {
            let first = store.system_action_bitmap(action, 36);
            let second = store.get_system_action_bitmap(action, 36);
            assert_eq!(first.size(), (36, 36));
            assert_eq!(first, second);
        }
        // Clamps below minimum edge cleanly.
        let clamped = store.system_action_bitmap(SystemAction::LockScreen, 0);
        assert_eq!(clamped.size(), (16, 16));
    }
}
