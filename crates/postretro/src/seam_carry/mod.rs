//! What the local player keeps past a swap besides what their seat carries: the
//! weapons as they were at work, a mod's numbers on them, the statuses running on
//! them, their movement's timers, and the view of it all. Each entity is another in
//! the next level, so every record of one is handed to the entity that stands in
//! for it.
//! See: context/lib/entity_model.md §7e (What a swap keeps)

mod animation;
mod body;
mod roster;
mod view;
pub(crate) mod voices;

use std::collections::{BTreeSet, HashMap};
use std::hash::Hash;

use glam::Vec3;
use postretro_entities::components::ammo_reserve::AmmoReserve;
use postretro_entities::components::inventory::{Inventory, START_SLOT_CAPACITY};
use postretro_entities::components::statuses::CarriedStatuses;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{Component, EntityId, EntityRegistry, EntityStateComponent};

use body::CarriedBody;

/// Who stands in for whom past a seam: the local pawn and its weapons.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Heirs(Vec<(EntityId, EntityId)>);

impl Heirs {
    #[cfg(test)]
    pub(crate) fn new(pairs: impl IntoIterator<Item = (EntityId, EntityId)>) -> Self {
        Self(pairs.into_iter().collect())
    }

    /// Who stands in for `left`, an entity of the level left behind.
    pub(crate) fn of(&self, left: EntityId) -> Option<EntityId> {
        let pair = self.0.iter().find(|(from, _)| *from == left);
        pair.map(|(_, heir)| *heir)
    }

    /// [`Self::of`] for a record that may name nobody.
    pub(crate) fn passed(&self, left: Option<EntityId>) -> Option<EntityId> {
        self.of(left?)
    }

    /// Each entity left behind, with its heir.
    pub(crate) fn pairs(&self) -> impl Iterator<Item = (EntityId, EntityId)> + '_ {
        self.0.iter().copied()
    }

    /// `records` of what the heirs stand in for, under the heirs. The rest go.
    pub(crate) fn keyed<K: Eq + Hash, V>(
        &self,
        records: HashMap<(EntityId, K), V>,
    ) -> HashMap<(EntityId, K), V> {
        let records = records.into_iter();
        records
            .filter_map(|((left, key), record)| Some(((self.of(left)?, key), record)))
            .collect()
    }
}

/// A weapon as it was in the level left.
#[derive(Debug, Clone)]
struct CarriedWeapon {
    entity: EntityId,
    start_slot: usize,
    weapon: WeaponComponent,
}

/// What the unload of a swap puts by for the commit that follows it on the same
/// frame. Empty for any other crossing.
#[derive(Debug, Clone, Default)]
pub(crate) struct SwapCarry {
    /// The local player was dead or down: they stand up anew, with nothing here.
    player_down: bool,
    pawn: Option<EntityId>,
    inventory: Option<Inventory>,
    weapons: Vec<CarriedWeapon>,
    /// How long each of the pawn's resources has waited to refill.
    resources: Option<AmmoReserve>,
    /// A mod's numbers on the pawn and on each of its weapons.
    numbers: Vec<(EntityId, EntityStateComponent)>,
    statuses: Option<CarriedStatuses>,
    body: Option<CarriedBody>,
    /// How far the eye went over its last tick, as the next level's axes lie.
    pub(crate) eye_travel: Vec3,
    /// The names of the UI trees the level left registered.
    pub(crate) level_trees: BTreeSet<String>,
}

impl SwapCarry {
    /// The local pawn's weapons, whatever each is doing, the switch between them,
    /// and the waits of the resources they spend.
    fn take_weapons(&mut self, registry: &EntityRegistry) {
        self.pawn = registry.local_player_pawn();
        self.inventory = self
            .pawn
            .and_then(|pawn| registry.get_component::<Inventory>(pawn).ok().cloned());
        self.resources = self
            .pawn
            .and_then(|pawn| registry.get_component::<AmmoReserve>(pawn).ok().cloned());
        self.weapons = self.pawn.map_or_else(Vec::new, |pawn| {
            weapons_of(registry, pawn)
                .filter_map(|(start_slot, entity)| {
                    let weapon = registry.get_component::<WeaponComponent>(entity).ok()?;
                    Some(CarriedWeapon {
                        entity,
                        start_slot,
                        weapon: weapon.clone(),
                    })
                })
                .collect()
        });
    }

    fn take_numbers(&mut self, registry: &EntityRegistry) {
        let pawn = registry.local_player_pawn();
        let weapons = pawn.map(|pawn| weapons_of(registry, pawn).map(|(_, weapon)| weapon));
        let holders = pawn.into_iter().chain(weapons.into_iter().flatten());
        self.numbers = holders
            .filter_map(|holder| {
                let numbers = registry.get_component::<EntityStateComponent>(holder);
                Some((holder, numbers.ok()?.clone()))
            })
            .collect();
    }

    fn take_statuses(&mut self, registry: &EntityRegistry) {
        let pawn = registry.local_player_pawn();
        self.statuses = pawn.map(|pawn| registry.statuses_of(pawn));
    }

    /// Who stands in for whom in the next level. Its pawn's weapons are those the
    /// seat's record spawned: one at the same place under the same name stands in
    /// for the one carried.
    fn heirs(&self, registry: &EntityRegistry) -> Heirs {
        let (Some(left), Some(heir)) = (self.pawn, registry.local_player_pawn()) else {
            return Heirs::default();
        };
        let weapons = weapons_of(registry, heir).filter_map(|(start_slot, entity)| {
            let fresh = registry.get_component::<WeaponComponent>(entity).ok()?;
            let carried = self.weapons.iter().find(|carried| {
                carried.start_slot == start_slot
                    && carried.weapon.descriptor_identity == fresh.descriptor_identity
            });
            Some((carried?.entity, entity))
        });
        Heirs(std::iter::once((left, heir)).chain(weapons).collect())
    }

    /// Give the next level's local pawn and its weapons the numbers a mod wrote on
    /// those they stand in for.
    fn hand_over_numbers(&self, registry: &mut EntityRegistry) {
        let heirs = self.heirs(registry);
        for (left, numbers) in &self.numbers {
            let heir = heirs.of(*left);
            if let Some(Ok(own)) = heir.map(|heir| registry.entity_state_mut(heir)) {
                own.inherit(numbers);
            }
        }
    }

    /// Give the local pawn of the next level what the one before it had, and say
    /// who stands in for whom.
    fn hand_over(&mut self, registry: &mut EntityRegistry) -> Heirs {
        let heirs = self.heirs(registry);
        let Some(heir) = heirs.passed(self.pawn) else {
            return heirs;
        };
        let inventory = registry.get_component::<Inventory>(heir).ok().cloned();
        let mut lowering_on = false;
        if let (Some(left), Some(mut arrived)) = (&self.inventory, inventory) {
            lowering_on = arrived.go_on_switching(left, |weapon| heirs.of(weapon));
            give(registry, heir, arrived);
        }
        let resources = registry.get_component::<AmmoReserve>(heir).ok().cloned();
        if let (Some(left), Some(mut arrived)) = (&self.resources, resources) {
            arrived.go_on_refilling(left);
            give(registry, heir, arrived);
        }
        for carried in &self.weapons {
            let Some(entity) = heirs.of(carried.entity) else {
                continue;
            };
            if let Ok(fresh) = registry.get_component::<WeaponComponent>(entity) {
                let weapon = carried.weapon.carried_by(heir, fresh, lowering_on);
                give(registry, entity, weapon);
            }
        }
        if let Some(statuses) = &self.statuses {
            registry.inherit_statuses(heir, statuses);
        }
        heirs
    }
}

/// Give `heir` what the entity it stands in for carried.
fn give<T: Component>(registry: &mut EntityRegistry, heir: EntityId, carried: T) {
    if let Err(error) = registry.set_component(heir, carried) {
        log::warn!("[Loader] a player loses something they carried through a seam: {error}");
    }
}

/// Each weapon `pawn` carries, by its start slot.
fn weapons_of(
    registry: &EntityRegistry,
    pawn: EntityId,
) -> impl Iterator<Item = (usize, EntityId)> + '_ {
    let inventory = registry.get_component::<Inventory>(pawn).ok();
    inventory.into_iter().flat_map(|inventory| {
        (0..START_SLOT_CAPACITY)
            .filter_map(|slot| Some((slot, inventory.weapon_by_start_slot(slot)?)))
    })
}

impl crate::App {
    /// What the unload under way puts by for the level that swaps in.
    fn swap_carry(&mut self) -> Option<&mut SwapCarry> {
        self.seam_crossing
            .as_mut()
            .map(|crossing| &mut crossing.swap)
    }

    /// Before the local pawn goes: its weapons, whatever each is doing.
    pub(crate) fn put_weapons_by(&mut self) {
        self.put_by(SwapCarry::take_weapons);
    }

    /// Before the local pawn goes: a mod's numbers on it and on its weapons.
    pub(crate) fn put_numbers_by(&mut self) {
        self.put_by(SwapCarry::take_numbers);
    }

    /// Before the local pawn goes: what afflicts it.
    pub(crate) fn put_statuses_by(&mut self) {
        self.put_by(SwapCarry::take_statuses);
    }

    fn put_by(&mut self, take: fn(&mut SwapCarry, &EntityRegistry)) {
        if let (Some(crossing), Some(session)) =
            (self.seam_crossing.as_mut(), self.session.as_ref())
        {
            take(
                &mut crossing.swap,
                &session.scripting.script_ctx.registry.borrow(),
            );
        }
    }

    /// Before the level's UI trees go: their names, for the level that swaps in
    /// to be held against.
    pub(crate) fn put_level_tree_names_by(&mut self) {
        if let (Some(crossing), Some(session)) =
            (self.seam_crossing.as_mut(), self.session.as_ref())
        {
            let names = session
                .modal_stack
                .tree_names(postretro_ui::modal_stack::ScopeTier::Level);
            crossing.swap.level_trees = names.map(str::to_owned).collect();
        }
    }

    /// The first player of a level that swaps in has spawned, and nothing has read
    /// its numbers since: they are the ones it left with.
    pub(crate) fn hand_over_numbers(&mut self) {
        if let (Some(crossing), Some(session)) =
            (self.seam_crossing.as_ref(), self.session.as_ref())
        {
            let registry = &session.scripting.script_ctx.registry;
            crossing.swap.hand_over_numbers(&mut registry.borrow_mut());
        }
    }

    /// The first player of a level that swaps in holds its weapons: they go on as
    /// the ones left behind were, and so does its view of them.
    pub(crate) fn hand_over_swap_carry(&mut self) -> SwapCarry {
        let mut carry = self.swap_carry().map(std::mem::take).unwrap_or_default();
        if let Some(session) = self.session.as_ref() {
            let registry = &session.scripting.script_ctx.registry;
            let heirs = carry.hand_over(&mut registry.borrow_mut());
            self.pass_view_to(&heirs);
            self.publish_arrived_roster();
        }
        carry
    }
}

#[cfg(test)]
pub(crate) mod tests;
