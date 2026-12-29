//! `cpui::Bitmap` cache adapter over `raptim_core::icons::Cache`.
//!
//! `cpui::Bitmap` tracks image identity by an internal monotonic key, so keeping one `Bitmap`
//! per `(entry_id, edge, fingerprint)` lets CPUI's dirty-rect damage tracker skip unchanged
//! icons across frames with zero per-frame pixel copies.

use cpui::{Bitmap, IconName};
use raptim_core::{
    icons::{Cache as CoreCache, DecodedRgba, IconKey, STORE_MAX, decode_rgba},
    model::{
        CollectionIcon, MAX_COLLECTION_ICONS, SystemAction, Target, collection_icon_preset,
        decode_collection_icon_png,
    },
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock},
};

const MAX_SYSTEM_BITMAP_CACHE: usize = 256;

#[cfg(windows)]
mod rsrc_logo {
    use core::ffi::c_void;

    const fn make_int_resource(id: u16) -> *const u16 {
        core::ptr::without_provenance(id as usize)
    }

    const RT_ICON: *const u16 = make_int_resource(3);
    const RT_GROUP_ICON: *const u16 = make_int_resource(14);
    const APP_ICON_GROUP_ID: *const u16 = make_int_resource(1);
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn FindResourceW(
            module: *mut c_void,
            name: *const u16,
            rsrc_type: *const u16,
        ) -> *mut c_void;
        fn LoadResource(module: *mut c_void, res_info: *mut c_void) -> *mut c_void;
        fn LockResource(res_data: *mut c_void) -> *const u8;
        fn SizeofResource(module: *mut c_void, res_info: *mut c_void) -> u32;
    }

    unsafe fn load_resource_bytes(
        name: *const u16,
        rsrc_type: *const u16,
    ) -> Option<&'static [u8]> {
        unsafe {
            let hrsrc = FindResourceW(core::ptr::null_mut(), name, rsrc_type);
            if hrsrc.is_null() {
                return None;
            }
            let size = SizeofResource(core::ptr::null_mut(), hrsrc) as usize;
            if size == 0 {
                return None;
            }
            let hglob = LoadResource(core::ptr::null_mut(), hrsrc);
            if hglob.is_null() {
                return None;
            }
            let ptr = LockResource(hglob);
            if ptr.is_null() {
                return None;
            }
            Some(core::slice::from_raw_parts(ptr, size))
        }
    }

    /// Parses a Win32 `GRPICONDIR` (`6 + 14 * n` bytes) and returns the `nId` of the first
    /// `RT_ICON` entry matching `edge x edge`.
    pub(super) fn find_group_icon_id(group: &[u8], edge: u16) -> Option<u16> {
        if group.len() < 6 {
            return None;
        }
        let count = u16::from_le_bytes([group[4], group[5]]) as usize;
        for i in 0..count {
            let off = 6 + i * 14;
            if off + 14 > group.len() {
                break;
            }
            let w = if group[off] == 0 {
                256
            } else {
                group[off] as u16
            };
            let h = if group[off + 1] == 0 {
                256
            } else {
                group[off + 1] as u16
            };
            if w == edge && h == edge {
                return Some(u16::from_le_bytes([group[off + 12], group[off + 13]]));
            }
        }
        None
    }

    /// Reads the 64x64 PNG frame directly from this executable's `.rsrc` `RT_GROUP_ICON` (#1)
    /// and `RT_ICON` entries (zero extra `.rdata` copy). Returns `None` in binaries that do not
    /// link `raptim.rc` (such as `cargo test` harnesses and `examples/ui_preview`).
    pub(super) fn load_64px_png_from_rsrc() -> Option<&'static [u8]> {
        let group = unsafe { load_resource_bytes(APP_ICON_GROUP_ID, RT_GROUP_ICON) }?;
        let icon_id = find_group_icon_id(group, 64)?;
        let bytes = unsafe { load_resource_bytes(make_int_resource(icon_id), RT_ICON) }?;
        bytes.starts_with(PNG_SIG).then_some(bytes)
    }
}

fn extract_ico_64px_png(data: &[u8]) -> Option<&[u8]> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if data.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    for i in 0..count {
        let entry = 6 + i * 16;
        if entry + 16 > data.len() {
            break;
        }
        let w = if data[entry] == 0 {
            256
        } else {
            data[entry] as usize
        };
        let h = if data[entry + 1] == 0 {
            256
        } else {
            data[entry + 1] as usize
        };
        let size = u32::from_le_bytes([
            data[entry + 8],
            data[entry + 9],
            data[entry + 10],
            data[entry + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            data[entry + 12],
            data[entry + 13],
            data[entry + 14],
            data[entry + 15],
        ]) as usize;
        if w == 64
            && h == 64
            && offset
                .checked_add(size)
                .is_some_and(|end| end <= data.len())
        {
            let slice = &data[offset..offset + size];
            if slice.starts_with(PNG_SIG) {
                return Some(slice);
            }
        }
    }
    None
}

fn load_fallback_logo_bitmap() -> Option<Bitmap> {
    let mut roots = Vec::with_capacity(2);
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        roots.push(dir.to_path_buf());
    }
    for root in roots {
        for ancestor in root.ancestors().take(6) {
            let candidate = ancestor.join("ui/icons/raptim.ico");
            if let Ok(data) = std::fs::read(&candidate) {
                let bytes = extract_ico_64px_png(&data).unwrap_or(&data);
                if let Some(bmp) = display_bitmap(bytes) {
                    return Some(bmp);
                }
            }
        }
    }
    None
}

/// Returns the cached 64x64 Raptim logo `Bitmap`, reading directly from this process's `.rsrc`
/// `RT_GROUP_ICON`/`RT_ICON` on Windows (avoiding a duplicate `.rdata` copy) and falling back to
/// `ui/icons/raptim.ico` on disk for test harnesses and `examples/ui_preview`.
pub fn app_logo_bitmap() -> Option<Bitmap> {
    static LOGO: OnceLock<Option<Bitmap>> = OnceLock::new();
    LOGO.get_or_init(|| {
        #[cfg(windows)]
        if let Some(png) = rsrc_logo::load_64px_png_from_rsrc()
            && let Some(bmp) = display_bitmap(png)
        {
            return Some(bmp);
        }
        load_fallback_logo_bitmap()
    })
    .clone()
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
    custom_collection_bitmaps: RefCell<HashMap<(u64, u32), Bitmap>>,
}

impl IconStore {
    pub fn new(notify: impl Fn() + Send + 'static) -> Self {
        Self {
            core: CoreCache::new(notify),
            bitmaps: HashMap::new(),
            preview_bitmaps: HashMap::new(),
            system_bitmaps: RefCell::new(HashMap::new()),
            custom_collection_bitmaps: RefCell::new(HashMap::new()),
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

    /// Returns a memoized `cpui::Bitmap` for a group/category [`CollectionIcon`] preset or
    /// custom PNG with zero per-frame base64 or PNG decoding.
    pub fn get_collection_icon_bitmap(&self, icon: &CollectionIcon, edge: u32) -> Option<Bitmap> {
        let edge = edge.clamp(16, STORE_MAX);
        match icon {
            CollectionIcon::Preset { id } => {
                collection_icon_preset(id).map(|action| self.get_system_action_bitmap(action, edge))
            }
            CollectionIcon::CustomPng { png_base64 } => {
                let key = (raptim_core::icons::fingerprint(png_base64.as_bytes()), edge);
                if let Some(bmp) = self.custom_collection_bitmaps.borrow().get(&key) {
                    return Some(bmp.clone());
                }
                let bytes = decode_collection_icon_png(png_base64).ok()?;
                let bitmap = display_bitmap(&bytes)?;
                let mut cache = self.custom_collection_bitmaps.borrow_mut();
                if cache.len() >= MAX_COLLECTION_ICONS {
                    cache.clear();
                }
                cache.insert(key, bitmap.clone());
                Some(bitmap)
            }
        }
    }

    /// Drops cached rasterized [`SystemAction`] bitmaps when the launcher hides or collapses
    /// to a docked edge; they re-rasterize on demand from `raptim-icons-vec` in microseconds.
    pub fn clear_system_bitmaps(&self) {
        self.system_bitmaps.borrow_mut().clear();
        self.custom_collection_bitmaps.borrow_mut().clear();
    }

    #[cfg(test)]
    pub(crate) fn system_bitmap_count(&self) -> usize {
        self.system_bitmaps.borrow().len()
    }

    #[cfg(test)]
    pub(crate) fn custom_collection_bitmap_count(&self) -> usize {
        self.custom_collection_bitmaps.borrow().len()
    }
}

/// Built-in vector fallback icon when an entry has no cached bitmap yet (or is a virtual action).
pub fn fallback_icon(target: &Target) -> IconName {
    // Saved targets are validated. Avoid parsing or lowercasing them on every grid frame.
    let protocol = match target {
        Target::Url { url } if !target.is_web_url() => {
            url.split_once(':').map(|(scheme, _)| scheme)
        }
        _ => None,
    };
    kind_fallback_icon(target.kind_index(), protocol)
}

/// The editor can show the same fallback before its draft is a valid target.
pub(crate) fn kind_fallback_icon(kind: i32, app_protocol: Option<&str>) -> IconName {
    match kind {
        0 => IconName::Terminal,
        1 => IconName::File,
        2 => IconName::Folder,
        3 => match app_protocol {
            Some(scheme) if scheme.eq_ignore_ascii_case("ms-settings") => IconName::Settings,
            Some(_) => IconName::ExternalLink,
            None => IconName::Globe,
        },
        4 => IconName::ExternalLink,
        5 => IconName::Sparkle,
        6 => IconName::Settings,
        _ => IconName::Keyboard,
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
        assert!(store.system_bitmap_count() > 0);
        store.clear_system_bitmaps();
        assert_eq!(store.system_bitmap_count(), 0);
        // Re-rasterizes transparently after clearing.
        let restored = store.get_system_action_bitmap(SystemAction::LockScreen, 36);
        assert_eq!(restored.size(), (36, 36));
        assert_eq!(store.system_bitmap_count(), 1);
    }

    #[test]
    fn collection_icon_bitmap_memoizes_presets_and_custom_pngs() {
        let ico =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/icons/raptim.ico");
        let small_png =
            raptim_core::icons::from_file_sized(&ico, raptim_core::model::MAX_COLLECTION_ICON_EDGE)
                .expect("resize raptim.ico to <= 32px png");
        assert!(small_png.len() <= raptim_core::model::MAX_COLLECTION_ICON_PNG_BYTES);

        let store = IconStore::new(|| {});
        let preset = CollectionIcon::Preset {
            id: "terminal".into(),
        };
        let p1 = store.get_collection_icon_bitmap(&preset, 16).unwrap();
        let p2 = store.get_collection_icon_bitmap(&preset, 16).unwrap();
        assert_eq!(p1, p2);
        assert_eq!(p1.size(), (16, 16));

        let custom = CollectionIcon::CustomPng {
            png_base64: raptim_core::model::encode_collection_icon_png(&small_png),
        };
        let c1 = store.get_collection_icon_bitmap(&custom, 16).unwrap();
        let c2 = store.get_collection_icon_bitmap(&custom, 16).unwrap();
        assert_eq!(c1, c2);
        assert!(c1.size().0 <= 32 && c1.size().1 <= 32);
        assert_eq!(store.custom_collection_bitmap_count(), 1);

        let bad_preset = CollectionIcon::Preset {
            id: "unknown".into(),
        };
        assert!(store.get_collection_icon_bitmap(&bad_preset, 16).is_none());

        store.clear_system_bitmaps();
        assert_eq!(store.custom_collection_bitmap_count(), 0);
    }

    #[test]
    fn app_logo_bitmap_loads_64px_fallback_and_parses_group_icon_dir() {
        let bmp = app_logo_bitmap().expect("64x64 fallback logo from ui/icons/raptim.ico");
        assert_eq!(bmp.size(), (64, 64));

        #[cfg(windows)]
        {
            // Synthetic GRPICONDIR with 256x256 (id=1) and 64x64 (id=3).
            let mut dir = Vec::new();
            dir.extend_from_slice(&0u16.to_le_bytes()); // reserved
            dir.extend_from_slice(&1u16.to_le_bytes()); // type = icon
            dir.extend_from_slice(&2u16.to_le_bytes()); // count = 2
            // Entry 0: 256x256 -> w=0, h=0, ..., nId=1
            dir.extend_from_slice(&[0, 0, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0, 1, 0]);
            // Entry 1: 64x64 -> w=64, h=64, ..., nId=3
            dir.extend_from_slice(&[64, 64, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0, 3, 0]);
            assert_eq!(rsrc_logo::find_group_icon_id(&dir, 64), Some(3));
            assert_eq!(rsrc_logo::find_group_icon_id(&dir, 256), Some(1));
            assert_eq!(rsrc_logo::find_group_icon_id(&dir, 32), None);
        }
    }
}
