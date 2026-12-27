// The weapons that declare a glow, by name, and the small ids their instances
// are keyed by.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use std::collections::HashMap;
use std::sync::Arc;

use postretro_entities::DataRegistry;
use postretro_foundation::{UnchargedGlow, WeaponGlowDescriptor};

use super::shots::HandFirers;

/// A weapon or socket name, unique and stable within a level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct NameId(pub(super) u32);

/// Names seen this level. A name seen before costs a lookup, no allocation.
#[derive(Clone, Debug, Default)]
pub(super) struct Names(HashMap<String, NameId>);

impl Names {
    pub(super) fn id(&mut self, name: &str) -> NameId {
        if let Some(&id) = self.0.get(name) {
            return id;
        }
        let id = NameId(self.0.len() as u32);
        self.0.insert(name.to_owned(), id);
        id
    }
}

/// Every weapon's `glow`, from this machine's own descriptors. Read by name
/// rather than off a component: a mount and a remote weapon have no component
/// here.
#[derive(Clone, Debug, Default)]
pub(super) struct WeaponGlows {
    pub(super) names: Names,
    glows: HashMap<String, (NameId, Arc<WeaponGlowDescriptor>)>,
    any_overheated: bool,
    pub(super) hand_firers: HandFirers,
    /// The descriptor snapshot all but `names` was read from.
    generation: Option<u64>,
}

impl WeaponGlows {
    /// Reread the glows when the descriptor snapshot changed, so a reloaded
    /// `weapon.glow` shows on the next frame. An instance keeps its id, and so
    /// its history, across a reload.
    pub(super) fn sync(&mut self, content: &DataRegistry) {
        let generation = content.entity_types_generation();
        if self.generation == Some(generation) {
            return;
        }
        self.generation = Some(generation);
        self.glows.clear();
        for descriptor in &content.entities {
            let (Some(name), Some(glow)) = (
                descriptor.canonical_name.as_ref(),
                descriptor
                    .weapon
                    .as_ref()
                    .and_then(|weapon| weapon.glow.as_ref()),
            ) else {
                continue;
            };
            let id = self.names.id(name);
            self.glows
                .entry(name.clone())
                .or_insert_with(|| (id, Arc::new(glow.clone())));
        }
        self.any_overheated = self.glows.values().any(|(_, glow)| plays_overheated(glow));
        self.hand_firers = HandFirers::of(content);
    }

    pub(super) fn get(&self, weapon: &str) -> Option<(NameId, Arc<WeaponGlowDescriptor>)> {
        self.glows
            .get(weapon)
            .map(|(id, glow)| (*id, Arc::clone(glow)))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.glows.is_empty()
    }

    /// Whether any weapon's glow follows its overheat latch.
    pub(super) fn any_overheated(&self) -> bool {
        self.any_overheated
    }
}

/// Whether `glow`, or the one its charge builds on, has a glow of its own for an
/// overheated weapon.
pub(super) fn plays_overheated(glow: &WeaponGlowDescriptor) -> bool {
    matches!(
        glow.uncharged,
        UnchargedGlow::ByHeat {
            overheated: Some(_),
            ..
        }
    )
}
