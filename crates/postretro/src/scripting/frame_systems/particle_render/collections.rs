// Sprite collection registration, per-collection instance buffers and the
// unregistered-id warning.
// See: context/lib/rendering_pipeline.md §7.4

use postretro_foundation::ParticleBlend;

use super::ParticleRenderCollector;
use crate::render::SpriteCollectionDraw;

pub(super) struct CollectionBuffer {
    pub(super) name: String,
    /// The main view's additive sprites this frame, projectile bodies among them.
    pub(super) bytes: Vec<u8>,
    /// The main view's cutout sprites this frame.
    pub(super) cutout_bytes: Vec<u8>,
    /// The planar mirror's sprites this frame, collected over the mirror's
    /// cells and cull frustum (`rendering_pipeline.md` §7.3a).
    pub(super) mirror_bytes: Vec<u8>,
    pub(super) registered: bool,
}

impl CollectionBuffer {
    /// Empty the frame's sprites, keeping their storage.
    pub(super) fn clear(&mut self) {
        self.bytes.clear();
        self.cutout_bytes.clear();
        self.mirror_bytes.clear();
    }
}

impl ParticleRenderCollector {
    /// Return an index stable for the loaded level. Registration and renderer
    /// upload happen together at level load, before producers resolve blocks.
    pub(crate) fn register_sprite(&mut self, collection: &str) -> usize {
        if let Some(&index) = self.sprite_to_collection.get(collection) {
            return index;
        }
        // Reuse a prior level's byte buffer when the same collection returns.
        let index = self
            .buffers
            .iter()
            .position(|buffer| buffer.name == collection)
            .unwrap_or_else(|| {
                self.buffers.push(CollectionBuffer {
                    name: collection.to_owned(),
                    bytes: Vec::new(),
                    cutout_bytes: Vec::new(),
                    mirror_bytes: Vec::new(),
                    registered: false,
                });
                self.buffers.len() - 1
            });
        self.buffers[index].registered = true;
        self.sprite_to_collection
            .insert(collection.to_owned(), index);
        self.default_collection.get_or_insert(index);
        index
    }

    /// Whether `collection` is registered for the loaded level.
    pub(crate) fn is_registered(&self, collection: &str) -> bool {
        self.sprite_to_collection.contains_key(collection)
    }

    /// Make a registered collection the one an unregistered id falls back to,
    /// in place of the first registered.
    pub(crate) fn set_default_collection(&mut self, collection: &str) {
        if let Some(&index) = self.sprite_to_collection.get(collection) {
            self.default_collection = Some(index);
        }
    }

    /// Resolve once when minting a parameter block, outside the particle hot loop.
    /// Projectile bodies also use this path because they retain string components.
    pub(crate) fn resolve_collection(&mut self, collection: &str) -> Option<usize> {
        if let Some(&index) = self.sprite_to_collection.get(collection) {
            return Some(index);
        }
        let fallback = self.default_collection?;
        if !self.warned_unregistered.contains(collection) {
            self.warned_unregistered.insert(collection.to_owned());
            log::warn!(
                "[ParticleRender] collection id '{collection}' was not registered at level load; \
                 falling back to default collection '{}'. \
                 Add it to the level-load definition sweep.",
                self.buffers[fallback].name,
            );
        }
        Some(fallback)
    }

    /// Forget level registrations and warnings while retaining high-water scratch.
    pub(crate) fn reset_for_level(&mut self) {
        self.sprite_to_collection.clear();
        self.default_collection = None;
        self.warned_unregistered.clear();
        self.cells.main.clear();
        self.cells.mirror.clear();
        for buffer in &mut self.buffers {
            buffer.clear();
            buffer.registered = false;
        }
    }

    /// The registered collection at `index`, for a draw that buckets by the
    /// indices [`Self::resolve_collection`] hands out (the billboard ghosts).
    pub(crate) fn registered_collection_name(&self, index: usize) -> Option<&str> {
        self.buffers
            .get(index)
            .filter(|buffer| buffer.registered)
            .map(|buffer| buffer.name.as_str())
    }

    /// The main view's sprites, as the renderer takes them.
    pub(crate) fn sprite_draws(&self) -> impl Iterator<Item = SpriteCollectionDraw<'_>> + '_ {
        self.buffers
            .iter()
            .filter(|buffer| buffer.registered)
            .flat_map(|buffer| {
                [
                    (ParticleBlend::Cutout, buffer.cutout_bytes.as_slice()),
                    (ParticleBlend::Additive, buffer.bytes.as_slice()),
                ]
                .map(|(blend, instances)| SpriteCollectionDraw {
                    collection: &buffer.name,
                    blend,
                    instances,
                })
            })
            .filter(|draw| !draw.instances.is_empty())
    }

    /// The main view's additive sprites per collection.
    #[cfg(test)]
    pub(crate) fn iter_collections(&self) -> impl Iterator<Item = (&str, &[u8])> + '_ {
        self.buffers
            .iter()
            .filter(|buffer| buffer.registered && !buffer.bytes.is_empty())
            .map(|buffer| (buffer.name.as_str(), buffer.bytes.as_slice()))
    }

    /// The planar mirror's sprites per collection, as
    /// [`Self::iter_collections`] hands the main view's.
    pub(crate) fn iter_mirror_collections(&self) -> impl Iterator<Item = (&str, &[u8])> + '_ {
        self.buffers
            .iter()
            .filter(|buffer| buffer.registered && !buffer.mirror_bytes.is_empty())
            .map(|buffer| (buffer.name.as_str(), buffer.mirror_bytes.as_slice()))
    }
}
