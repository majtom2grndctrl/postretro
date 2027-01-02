//! Which players' bodies are inside each trigger volume and level seam.
//! See: context/lib/scripting.md §5 (Occupancy)

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use super::{EntityId, EntityRegistry};

/// The one record of it. The trigger stage settles every volume before any
/// fires, and whoever asks reads it from here. It follows the body: whether a
/// volume is armed, or its player alive, plays no part.
#[derive(Debug, Clone, Default)]
pub(super) struct BodiesInside {
    by_volume: BTreeMap<EntityId, BTreeSet<EntityId>>,
}

impl BodiesInside {
    pub(super) fn forget_volume(&mut self, volume: EntityId) {
        self.by_volume.remove(&volume);
    }
}

impl EntityRegistry {
    /// Make `pawns` exactly the bodies inside `volume`.
    pub fn settle_bodies_inside(
        &mut self,
        volume: EntityId,
        pawns: impl IntoIterator<Item = EntityId>,
    ) {
        let inside: BTreeSet<EntityId> = pawns.into_iter().collect();
        if inside.is_empty() {
            self.bodies_inside.forget_volume(volume);
        } else {
            self.bodies_inside.by_volume.insert(volume, inside);
        }
    }

    /// Nobody is inside anything: the level's volumes go, or hold still.
    pub fn forget_bodies_inside(&mut self) {
        self.bodies_inside.by_volume.clear();
    }

    /// Every volume with a body inside, in volume order, with those bodies.
    pub fn bodies_inside(&self) -> impl Iterator<Item = (EntityId, &BTreeSet<EntityId>)> {
        let by_volume = self.bodies_inside.by_volume.iter();
        by_volume.map(|(&volume, pawns)| (volume, pawns))
    }

    pub fn is_body_inside(&self, pawn: EntityId, volume: EntityId) -> bool {
        let inside = self.bodies_inside.by_volume.get(&volume);
        inside.is_some_and(|pawns| pawns.contains(&pawn))
    }

    pub fn count_bodies_inside(&self, volume: EntityId) -> usize {
        let inside = self.bodies_inside.by_volume.get(&volume);
        inside.map_or(0, BTreeSet::len)
    }

    /// Whether `pawn` is inside a volume tagged `tag`. One that is gone is
    /// inside nothing.
    pub fn is_body_inside_tag(&self, pawn: EntityId, tag: &str) -> bool {
        self.exists(pawn)
            && self.bodies_inside().any(|(volume, pawns)| {
                pawns.contains(&pawn)
                    && self
                        .get_tags(volume)
                        .is_ok_and(|tags| tags.iter().any(|carried| carried == tag))
            })
    }
}

/// Bound `occupancy.<tag>.inside` reads for an IR scope's `byPlayer`,
/// snapshotted per fire.
#[derive(Debug, Default)]
pub struct InsideReads {
    tags: RefCell<Vec<String>>,
    values: RefCell<Vec<Option<bool>>>,
}

impl InsideReads {
    pub fn bind(&self, tag: &str) -> usize {
        let mut tags = self.tags.borrow_mut();
        if let Some(index) = tags.iter().position(|bound| bound == tag) {
            return index;
        }
        tags.push(tag.to_string());
        self.values.borrow_mut().push(None);
        tags.len() - 1
    }

    /// Read every bound tag for `pawn` as it stands now.
    pub fn seed(&self, registry: &EntityRegistry, pawn: Option<EntityId>) {
        let pawn = pawn.filter(|&pawn| registry.exists(pawn));
        let tags = self.tags.borrow();
        for (value, tag) in self.values.borrow_mut().iter_mut().zip(tags.iter()) {
            *value = pawn.map(|pawn| registry.is_body_inside_tag(pawn, tag));
        }
    }

    /// `None` when the last seed named no live pawn.
    pub fn get(&self, index: usize) -> Option<bool> {
        self.values.borrow().get(index).copied().flatten()
    }

    /// The tag read at `index`.
    pub fn tag(&self, index: usize) -> Option<String> {
        self.tags.borrow().get(index).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Transform;

    fn volume(registry: &mut EntityRegistry, tags: &[&str]) -> EntityId {
        let tags: Vec<String> = tags.iter().map(|tag| tag.to_string()).collect();
        let id = registry.spawn(Transform::default());
        registry.set_tags(id, tags).unwrap();
        id
    }

    #[test]
    fn a_body_is_inside_a_tag_while_it_is_inside_any_volume_that_carries_it() {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let other = registry.spawn(Transform::default());
        let counter = volume(&mut registry, &["shop", "warm"]);
        let hall = volume(&mut registry, &["shop"]);
        registry.settle_bodies_inside(counter, [pawn, other]);
        registry.settle_bodies_inside(hall, [pawn]);

        assert!(registry.is_body_inside_tag(pawn, "shop"));
        assert!(registry.is_body_inside_tag(other, "warm"));
        assert!(!registry.is_body_inside_tag(pawn, "counter"));

        registry.settle_bodies_inside(counter, [other]);
        assert!(registry.is_body_inside_tag(pawn, "shop"), "the hall has it");
        assert!(!registry.is_body_inside_tag(pawn, "warm"));
        registry.despawn(hall).unwrap();
        assert!(!registry.is_body_inside_tag(pawn, "shop"), "it is gone");
        assert!(registry.is_body_inside(other, counter));
        registry.settle_bodies_inside(counter, [pawn, other]);
        registry.despawn(pawn).unwrap();
        assert!(
            !registry.is_body_inside_tag(pawn, "shop"),
            "its body is gone"
        );

        registry.forget_bodies_inside();
        assert!(!registry.is_body_inside_tag(other, "shop"));
    }
}
