// Sprite collection registration, per-collection instance buffers and the
// warning for a sprite the level never loaded.
// See: context/lib/rendering_pipeline.md §7.4

use postretro_foundation::ParticleBlend;
use postretro_level_format::sprite_collection::canonical_sprite_name;

use super::ParticleRenderCollector;
use super::sheet::SpriteArt;
use crate::render::SpriteCollectionDraw;

#[derive(Clone)]
pub(super) struct CollectionBuffer {
    pub(super) name: String,
    pub(super) art: SpriteArt,
    /// The main view's additive sprites this frame, projectile bodies among them.
    pub(super) bytes: Vec<u8>,
    /// The main view's cutout sprites this frame.
    pub(super) cutout_bytes: Vec<u8>,
    /// The planar mirror's additive sprites this frame, collected over the
    /// mirror's cells and cull frustum (`rendering_pipeline.md` §7.3a).
    pub(super) mirror_bytes: Vec<u8>,
    /// The planar mirror's cutout sprites this frame.
    pub(super) mirror_cutout_bytes: Vec<u8>,
    pub(super) registered: bool,
}

impl CollectionBuffer {
    /// Empty the frame's sprites, keeping their storage.
    pub(super) fn clear(&mut self) {
        self.bytes.clear();
        self.cutout_bytes.clear();
        self.mirror_bytes.clear();
        self.mirror_cutout_bytes.clear();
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
                    art: SpriteArt::default(),
                    bytes: Vec::new(),
                    cutout_bytes: Vec::new(),
                    mirror_bytes: Vec::new(),
                    mirror_cutout_bytes: Vec::new(),
                    registered: false,
                });
                self.buffers.len() - 1
            });
        self.buffers[index].registered = true;
        self.sprite_to_collection
            .insert(collection.to_owned(), index);
        index
    }

    /// The index of `collection`, where the loaded level registered it.
    pub(crate) fn find_collection(&self, collection: &str) -> Option<usize> {
        self.sprite_to_collection.get(collection).copied()
    }

    /// Note that install found nothing to draw for `collection`, and logged it.
    pub(crate) fn note_missing(&mut self, collection: &str) {
        self.reported_missing.insert(collection.to_owned());
    }

    /// Whether install has settled `collection` for the loaded level, with art
    /// or without.
    pub(crate) fn is_settled(&self, collection: &str) -> bool {
        self.find_collection(collection).is_some() || self.reported_missing.contains(collection)
    }

    /// The collection particles of `sprite`, as an author spells it, draw from.
    /// Resolve once when minting a parameter block, outside the particle hot
    /// loop.
    pub(crate) fn resolve_sprite(&mut self, sprite: &str) -> Option<usize> {
        // Most names are spelled as they are registered, which allocates nothing.
        self.find_collection(sprite)
            .or_else(|| self.resolve_collection(&canonical_sprite_name(sprite)))
    }

    /// [`Self::resolve_sprite`] for an exact id, which a projectile's body holds.
    /// `None`, which draws nothing, for one the level never loaded: each warns
    /// once a level.
    pub(crate) fn resolve_collection(&mut self, collection: &str) -> Option<usize> {
        let found = self.find_collection(collection);
        if found.is_none() && !self.reported_missing.contains(collection) {
            self.reported_missing.insert(collection.to_owned());
            log::warn!(
                "[ParticleRender] sprite '{collection}' was not loaded with this level; it draws \
                 nothing until the next level install"
            );
        }
        found
    }

    /// Forget level registrations and warnings while retaining high-water scratch.
    pub(crate) fn reset_for_level(&mut self) {
        self.sprite_to_collection.clear();
        self.reported_missing.clear();
        self.cells.main.clear();
        self.cells.mirror.clear();
        for buffer in &mut self.buffers {
            buffer.clear();
            buffer.art = SpriteArt::default();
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
        self.draws(|buffer| [&buffer.cutout_bytes, &buffer.bytes])
    }

    /// The planar mirror's sprites, as the renderer takes them.
    pub(crate) fn mirror_sprite_draws(
        &self,
    ) -> impl Iterator<Item = SpriteCollectionDraw<'_>> + '_ {
        self.draws(|buffer| [&buffer.mirror_cutout_bytes, &buffer.mirror_bytes])
    }

    /// One view's draws, given its cutout and additive sprites of a collection.
    fn draws(
        &self,
        view: fn(&CollectionBuffer) -> [&[u8]; 2],
    ) -> impl Iterator<Item = SpriteCollectionDraw<'_>> + '_ {
        self.buffers
            .iter()
            .filter(|buffer| buffer.registered)
            .flat_map(move |buffer| {
                let [cutout, additive] = view(buffer);
                [
                    (ParticleBlend::Cutout, cutout),
                    (ParticleBlend::Additive, additive),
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
}
