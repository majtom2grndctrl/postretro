//! Where the map put each enemy a player can pick up, and which entity it is
//! now: a save records a place as empty only while somebody holds its enemy.
//! See: context/lib/items.md §6

use glam::Vec3;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{
    ComponentKind, ComponentValue, DescriptorProvenance, EntityId, EntityRegistry,
};

#[derive(Debug)]
struct PlacedEnemy {
    name: String,
    /// Where the map put it.
    at: Vec3,
    /// `None` from a level start that found it in somebody's hands, until that
    /// player is here with it.
    entity: Option<EntityId>,
}

#[derive(Debug, Default)]
pub struct PlacedEnemies(Vec<PlacedEnemy>);

impl PlacedEnemies {
    /// The map put `entity`, a `name`, at `at`. Any but an enemy a player can
    /// pick up is passed over.
    pub fn stands(&mut self, registry: &EntityRegistry, name: &str, at: Vec3, entity: EntityId) {
        let has = |kind| registry.has_component_kind(entity, kind) == Ok(true);
        if has(ComponentKind::Brain) && has(ComponentKind::Touchable) {
            self.push(name, at, Some(entity));
        }
    }

    /// The map would put a `name` at `at`, and the run remembers somebody
    /// holding it.
    pub fn is_held(&mut self, name: &str, at: Vec3) {
        self.push(name, at, None);
    }

    fn push(&mut self, name: &str, at: Vec3, entity: Option<EntityId>) {
        self.0.push(PlacedEnemy {
            name: name.to_owned(),
            at,
            entity,
        });
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// Know again each enemy that came back in a player's hands, before they can
    /// put it down. It came with what they carried, as one taken here did not.
    pub(super) fn meet_held(&mut self, registry: &EntityRegistry) {
        if self.0.iter().all(|enemy| enemy.entity.is_some()) {
            return;
        }
        for item in held(registry) {
            let Ok(provenance) = registry.get_component::<DescriptorProvenance>(item) else {
                continue;
            };
            if provenance.spawn_path != DescriptorSpawnPath::DefaultWeapon
                || self.0.iter().any(|enemy| enemy.entity == Some(item))
            {
                continue;
            }
            let known = self
                .0
                .iter_mut()
                .find(|enemy| enemy.entity.is_none() && enemy.name == provenance.canonical_name);
            if let Some(enemy) = known {
                enemy.entity = Some(item);
            }
        }
    }

    /// The name and place of each enemy that somebody holds.
    pub(crate) fn in_hand<'a>(
        &'a self,
        registry: &EntityRegistry,
    ) -> impl Iterator<Item = (&'a str, Vec3)> {
        let held: Vec<EntityId> = if self.0.is_empty() {
            Vec::new()
        } else {
            held(registry).collect()
        };
        self.0
            .iter()
            .filter(move |enemy| enemy.entity.is_none_or(|entity| held.contains(&entity)))
            .map(|enemy| (enemy.name.as_str(), enemy.at))
    }
}

fn held(registry: &EntityRegistry) -> impl Iterator<Item = EntityId> {
    registry
        .iter_with_kind(ComponentKind::Inventory)
        .filter_map(|(_, value)| match value {
            ComponentValue::Inventory(inventory) => Some(inventory),
            _ => None,
        })
        .flat_map(|inventory| inventory.carried().map(|(_, item)| item))
}
