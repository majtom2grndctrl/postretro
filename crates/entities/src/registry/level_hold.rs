//! Which entities may act while a level is not whole yet.
//! See: context/lib/entity_model.md §3 (Hold)

use std::collections::HashSet;

use super::{ComponentKind, EntityId, EntityRegistry, Inventory};

/// The entities that go on while the level around them holds still.
///
/// The set names those, not the held ones: whatever nobody spoke for stands
/// still, and nothing of the level acts early because a spawn went unmarked.
#[derive(Debug, Default, Clone)]
pub(super) struct LevelHold {
    carried: HashSet<EntityId>,
    /// What spawns now comes of the players: only they act in a held tick.
    players_spawn: bool,
}

impl LevelHold {
    #[inline]
    pub(super) fn holds(&self, id: EntityId) -> bool {
        !self.carried.contains(&id)
    }
}

impl EntityRegistry {
    /// Hold the level: every entity but the players, what they own and what
    /// they spawn stands still until [`Self::release_level_hold`] or the level's
    /// unload. A held entity takes no damage, status, push, death or pickup, and
    /// no step of the tick runs it.
    pub fn hold_level(&mut self) {
        self.level_hold = Some(LevelHold::default());
        let mut pawns: Vec<EntityId> = self
            .iter_with_kind(ComponentKind::PlayerMovement)
            .map(|(id, _)| id)
            .collect();
        pawns.extend(self.pawn_seats.keys());
        pawns.extend(self.local_player_pawn());
        for pawn in pawns {
            self.carry(pawn);
        }
    }

    /// Let the level go: all of it acts from the next tick on.
    pub fn release_level_hold(&mut self) {
        self.level_hold = None;
    }

    pub fn is_level_held(&self) -> bool {
        self.level_hold.is_some()
    }

    /// Whether `id` stands still because its level is held. False for every
    /// entity of a level that is whole.
    #[inline]
    pub fn is_held(&self, id: EntityId) -> bool {
        self.level_hold.as_ref().is_some_and(|hold| hold.holds(id))
    }

    /// Mark whether what spawns from here belongs to the players. Set around a
    /// host tick, in which nothing of a held level acts. Without a hold it does
    /// nothing.
    pub fn set_players_spawn(&mut self, players_spawn: bool) {
        if let Some(hold) = &mut self.level_hold {
            hold.players_spawn = players_spawn;
        }
    }

    /// `id` is a player, or a player's: it goes on through a hold, and so does
    /// all it owns.
    pub(super) fn carry(&mut self, id: EntityId) {
        if self.level_hold.is_none() {
            return;
        }
        let owned: Vec<EntityId> = self
            .get_component::<Inventory>(id)
            .map(|inventory| inventory.wieldables.iter().flatten().copied().collect())
            .unwrap_or_default();
        if let Some(hold) = &mut self.level_hold {
            hold.carried.insert(id);
            hold.carried.extend(owned);
        }
    }

    pub(super) fn note_spawn_in_hold(&mut self, id: EntityId) {
        if let Some(hold) = &mut self.level_hold
            && hold.players_spawn
        {
            hold.carried.insert(id);
        }
    }

    /// `items` are `holder`'s now. A player's stay theirs once put down.
    pub(super) fn note_owned_in_hold(&mut self, holder: EntityId, inventory: &Inventory) {
        if let Some(hold) = &mut self.level_hold
            && hold.carried.contains(&holder)
        {
            hold.carried
                .extend(inventory.wieldables.iter().flatten().copied());
        }
    }

    pub(super) fn forget_in_hold(&mut self, id: EntityId) {
        if let Some(hold) = &mut self.level_hold {
            hold.carried.remove(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::health::{
        DamageContext, DamageProducer, HealthComponent, apply_damage_with_context,
        set_health_absolute,
    };
    use crate::data_descriptors::HealthDescriptor;
    use crate::registry::Transform;
    use postretro_foundation::{DamagePayload, Seat};

    fn with_health(registry: &mut EntityRegistry) -> EntityId {
        let id = registry.spawn(Transform::default());
        let health = HealthComponent::from_descriptor(&HealthDescriptor {
            max: 100.0,
            ..HealthDescriptor::default()
        });
        registry.set_component(id, health).unwrap();
        id
    }

    fn owning(item: EntityId) -> Inventory {
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(item);
        inventory
    }

    #[test]
    fn a_hold_takes_all_but_the_players_and_what_they_own() {
        let mut registry = EntityRegistry::new();
        let placed = registry.spawn(Transform::default());
        let pawn = registry.spawn(Transform::default());
        let guest = registry.spawn(Transform::default());
        let gun = registry.spawn(Transform::default());
        registry.set_component(pawn, owning(gun)).unwrap();
        registry.mark_local_player_pawn(pawn).unwrap();
        registry.bind_pawn_seat(guest, Seat(1));
        assert!(
            !registry.is_held(placed),
            "nothing is held in a whole level"
        );

        registry.hold_level();
        assert!(registry.is_held(placed));
        for carried in [pawn, guest, gun] {
            assert!(!registry.is_held(carried));
        }

        registry.release_level_hold();
        assert!(!registry.is_held(placed));
    }

    /// A level's own spawns run between ticks; a player's shot, its flash and
    /// what those spawn run in one.
    #[test]
    fn what_spawns_in_a_held_tick_is_the_players_and_nothing_else_is() {
        let mut registry = EntityRegistry::new();
        registry.hold_level();
        let placed = registry.spawn(Transform::default());
        registry.set_players_spawn(true);
        let shot = registry.spawn(Transform::default());
        registry.set_players_spawn(false);
        let later = registry.spawn(Transform::default());

        assert!(registry.is_held(placed));
        assert!(!registry.is_held(shot));
        assert!(registry.is_held(later));

        // A slot a shot gave back is the level's again.
        registry.despawn(shot).unwrap();
        let recycled = registry.spawn(Transform::default());
        assert_eq!(recycled.index(), shot.index());
        assert!(registry.is_held(recycled));
    }

    #[test]
    fn a_player_who_joins_a_hold_goes_on_with_what_they_carry_and_put_down() {
        let mut registry = EntityRegistry::new();
        registry.hold_level();
        let pawn = registry.spawn(Transform::default());
        let gun = registry.spawn(Transform::default());
        registry.set_component(pawn, owning(gun)).unwrap();
        assert!(registry.is_held(gun));
        registry.bind_pawn_seat(pawn, Seat(2));
        assert!(!registry.is_held(pawn));
        assert!(!registry.is_held(gun));

        let picked = registry.spawn(Transform::default());
        registry.set_component(pawn, owning(picked)).unwrap();
        assert!(!registry.is_held(picked));
        assert!(
            !registry.is_held(gun),
            "a weapon put down stays the player's"
        );
    }

    #[test]
    fn a_level_unload_ends_the_hold() {
        let mut registry = EntityRegistry::new();
        registry.hold_level();
        registry.clear_for_level_unload();
        assert!(!registry.is_level_held());
    }

    #[test]
    fn a_held_entity_takes_no_damage_and_no_health() {
        let mut registry = EntityRegistry::new();
        let placed = with_health(&mut registry);
        let hit = DamagePayload {
            amount: 500.0,
            impulse: glam::Vec3::ZERO,
            damage_type: None,
        };
        let context = || DamageContext::new("test.hold", DamageProducer::InTick);
        registry.hold_level();
        assert!(!apply_damage_with_context(
            &mut registry,
            placed,
            &hit,
            context()
        ));
        set_health_absolute(&mut registry, placed, 1.0);
        let health = registry.get_component::<HealthComponent>(placed).unwrap();
        assert_eq!(health.current, 100.0);
        assert!(health.contributor_ledger.entries().is_empty());

        registry.release_level_hold();
        assert!(apply_damage_with_context(
            &mut registry,
            placed,
            &hit,
            context()
        ));
        let health = registry.get_component::<HealthComponent>(placed).unwrap();
        assert_eq!(health.current, 0.0);
    }
}
