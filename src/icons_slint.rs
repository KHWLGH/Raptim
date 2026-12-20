//! Thin Slint `Image` adapter over `raptim_core::icons`.

pub use raptim_core::icons::{
    DecodedRgba, IconKey, PeIconPreview, RgbaBuffer, STORE_MAX, crop_centered_shell_core,
    decode_best_ico, decode_bucket, decode_rgba, downscale_for_display, encode, extract_pe_icon,
    extract_pe_icon_encoded, fingerprint, from_file, has_translucent_shell_frame,
    is_pe_icon_container, legacy_shell_frame_core_side, list_pe_icon_previews,
    resolve_pe_mun_fallback, system, target_physical_edge, trim_jumbo_corner_padding,
};

use raptim_core::model::{SystemAction, Target};
use std::{
    cell::OnceCell,
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub fn to_slint_image(rgba: &DecodedRgba) -> slint::Image {
    if rgba.is_empty() {
        return slint::Image::default();
    }
    slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
        &rgba.rgba,
        rgba.width,
        rgba.height,
    ))
}

pub fn display(bytes: &[u8]) -> slint::Image {
    decode_rgba(bytes)
        .as_ref()
        .map(to_slint_image)
        .unwrap_or_default()
}

pub fn system_action_icon(action: SystemAction) -> slint::Image {
    thread_local! {
        static ICONS: [OnceCell<slint::Image>; SystemAction::ALL.len()] = const {
            [const { OnceCell::new() }; SystemAction::ALL.len()]
        };
    }
    ICONS.with(|icons| {
        icons[action.index()]
            .get_or_init(|| {
                slint::Image::load_from_svg_data(system::artwork(action)).unwrap_or_default()
            })
            .clone()
    })
}

pub fn target_icon(target: &Target, custom: slint::Image) -> slint::Image {
    match target {
        Target::SystemAction { action } if custom.size().width == 0 => system_action_icon(*action),
        _ => custom,
    }
}

pub struct Cache {
    inner: raptim_core::icons::Cache,
    images: HashMap<(i64, u32), (slint::Image, slint::Image)>,
}

impl Cache {
    pub fn new(notify: impl Fn() + Send + 'static) -> Self {
        Self {
            inner: raptim_core::icons::Cache::new(notify),
            images: HashMap::new(),
        }
    }

    pub fn set_target_edge(&mut self, edge: u32) -> bool {
        if self.inner.set_target_edge(edge) {
            self.images.clear();
            true
        } else {
            false
        }
    }

    pub fn touch_or_pending_for(&mut self, id: i64, key: u64, edge: u32) -> bool {
        self.inner.touch_or_pending_for(id, key, edge)
    }

    pub fn request(&mut self, id: i64, key: u64, bytes: &[u8]) {
        self.inner.request(id, key, bytes);
    }

    pub fn request_owned(&mut self, id: i64, key: u64, bytes: Vec<u8>) {
        self.inner.request_owned(id, key, bytes);
    }

    pub fn available_slots(&self) -> usize {
        self.inner.available_slots()
    }

    pub fn request_owned_for(&mut self, id: i64, key: u64, edge: u32, bytes: Vec<u8>) {
        self.inner.request_owned_for(id, key, edge, bytes);
    }

    pub fn get_for(&self, id: i64, edge: u32) -> (slint::Image, slint::Image) {
        let edge = edge.clamp(16, STORE_MAX);
        self.images.get(&(id, edge)).cloned().unwrap_or_default()
    }

    pub fn get(&self, id: i64) -> (slint::Image, slint::Image) {
        self.get_for(id, self.inner.target_edge())
    }

    pub fn remove_all(&mut self, id: &i64) {
        self.inner.remove_all(id);
        self.images.retain(|&(entry_id, _), _| entry_id != *id);
    }

    pub fn retain_pairs(&mut self, keep: &HashSet<(i64, u32)>) {
        self.inner.retain_pairs(keep);
        self.images.retain(|pair, _| keep.contains(pair));
    }

    pub fn retain(&mut self, ids: &HashSet<i64>) {
        self.inner.retain(ids);
        self.images.retain(|(id, _), _| ids.contains(id));
    }

    pub fn drain_pairs(
        &mut self,
        keys: &HashMap<i64, IconKey>,
        visible: &HashSet<(i64, u32)>,
    ) -> Vec<(i64, u32)> {
        let changed = self.inner.drain_pairs(keys, visible);
        for &(id, edge) in &changed {
            let (img, ghost) = self.inner.get_for(id, edge);
            let slint_img = to_slint_image(&img);
            let slint_ghost = if Arc::ptr_eq(&img.rgba, &ghost.rgba) {
                slint_img.clone()
            } else {
                to_slint_image(&ghost)
            };
            self.images.insert((id, edge), (slint_img, slint_ghost));
        }
        self.images
            .retain(|&(id, edge), _| self.inner.contains_pair(id, edge));
        changed
    }

    pub fn drain(&mut self, keys: &HashMap<i64, IconKey>, visible: &HashSet<i64>) -> Vec<i64> {
        let visible_pairs: HashSet<(i64, u32)> = visible
            .iter()
            .map(|&id| (id, self.inner.target_edge()))
            .collect();
        self.drain_pairs(keys, &visible_pairs)
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_action_has_distinct_decodable_artwork() {
        let mut seen = std::collections::HashSet::new();
        for &action in SystemAction::ALL {
            assert!(seen.insert(system::artwork(action)), "{action:?}");
            assert!(system_action_icon(action).size().width > 0, "{action:?}");
        }
    }

    #[test]
    fn custom_icon_overrides_the_current_action_until_reset() {
        let target = Target::SystemAction {
            action: SystemAction::Calculator,
        };
        let custom = system_action_icon(SystemAction::Notepad);
        assert_eq!(target_icon(&target, custom.clone()), custom);
        assert_eq!(
            target_icon(&target, slint::Image::default()),
            system_action_icon(SystemAction::Calculator)
        );
    }
}
