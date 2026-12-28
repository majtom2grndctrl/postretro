// One level set's sprite collections: the collection-id draw bindings and the
// uploaded asset arrays beneath them, and their re-tag when a set carries them.
// See: context/lib/rendering_pipeline.md §7.4 · §12 (Memory Accounting)

use std::collections::{HashMap, HashSet};

use super::{PrmSlots, SpriteAssetCache, SpriteAssetResources, SpriteCollectionLoad};
use crate::render::GpuBuffer;

/// One collection-id-specific draw binding. The bind group and uniform remain
/// distinct even when the texture arrays it references are shared by asset.
pub(crate) struct SpriteSheet {
    /// Sprite sheet texture bind group (group 1 of the billboard pipeline).
    pub(super) bind_group: wgpu::BindGroup,
    /// The `SpriteDrawParams` uniform `bind_group` binds, held so its ledger
    /// row lives as long as the group.
    pub(super) params: GpuBuffer,
    /// Slots parsed from the baked sidecar. Decode fallback sheets are
    /// diffuse-only, matching their runtime PNG upload.
    #[allow(dead_code)]
    pub(super) slot_mask: PrmSlots,
}

/// One level set's sprite collections: the collection-id draw bindings and
/// the uploaded asset arrays beneath them. Dropped with the set, so releasing
/// a level frees its sheets and creates nothing.
pub(crate) struct SmokeLevelCollections {
    /// Loaded sprite-frame arrays keyed by collection id. Populated at level load.
    pub(super) sheets: HashMap<String, SpriteSheet>,
    /// Uploaded texture arrays keyed by asset reference. Multiple collection
    /// ids may bind the same asset views while retaining distinct group-1 draw
    /// bindings and `SpriteDrawParams` uniforms.
    pub(super) sprite_assets: SpriteAssetCache<SpriteAssetResources>,
    /// Collections with nothing to draw, so none is looked for twice.
    pub(super) missing: HashSet<String>,
}

impl Default for SmokeLevelCollections {
    fn default() -> Self {
        Self {
            sheets: HashMap::new(),
            sprite_assets: SpriteAssetCache::new(),
            missing: HashSet::new(),
        }
    }
}

impl SmokeLevelCollections {
    /// Every registered collection id, sorted (tests and the set summary).
    #[cfg(any(test, feature = "test-seams"))]
    pub(crate) fn collection_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.sheets.keys().cloned().collect();
        ids.sort();
        ids
    }

    /// A collection found nowhere once and registered since is loaded.
    pub(in crate::render) fn load_of(&self, collection: &str) -> SpriteCollectionLoad {
        let asset = self.sprite_assets.collection_assets.get(collection);
        match asset.and_then(|asset| self.sprite_assets.resource(asset)) {
            Some(resource) => SpriteCollectionLoad::Loaded(resource.art()),
            None if self.missing.contains(collection) => SpriteCollectionLoad::Missing,
            None => SpriteCollectionLoad::Untried,
        }
    }

    /// Whether any collection is registered. The renderer skips the sprite
    /// passes where none is.
    pub fn has_any_sheet(&self) -> bool {
        !self.sheets.is_empty()
    }

    /// Collection `collection`'s group-1 bind group (frame array, sampler and
    /// draw params), if it registered this level.
    pub(in crate::render) fn sheet_bind_group(&self, collection: &str) -> Option<&wgpu::BindGroup> {
        self.sheets.get(collection).map(|sheet| &sheet.bind_group)
    }

    /// Move every collection of `other` in, keeping one this set already
    /// registered.
    pub(in crate::render) fn absorb(&mut self, other: &mut SmokeLevelCollections) {
        let other = std::mem::take(other);
        for (asset, resource) in other.sprite_assets.assets {
            self.sprite_assets.assets.entry(asset).or_insert(resource);
        }
        for (collection, asset) in other.sprite_assets.collection_assets {
            self.sprite_assets
                .collection_assets
                .entry(collection)
                .or_insert(asset);
        }
        for (collection, sheet) in other.sheets {
            self.sheets.entry(collection).or_insert(sheet);
        }
        self.missing.extend(other.missing);
    }

    /// Re-tag every uploaded sprite array and draw-params uniform to
    /// `lifetime`, the set now holding it: collections carried from the set
    /// this one replaces read under this set from here, and leave with it.
    pub(in crate::render) fn retag_set_rows(&self, lifetime: postretro_memory::Lifetime) {
        for sheet in self.sheets.values() {
            sheet.params.set_lifetime(lifetime);
        }
        for asset in self.sprite_assets.assets.values() {
            asset.diffuse_texture.set_lifetime(lifetime);
            for texture in [&asset.specular_texture, &asset.normal_texture]
                .into_iter()
                .flatten()
            {
                texture.set_lifetime(lifetime);
            }
        }
    }
}
