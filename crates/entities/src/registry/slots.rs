//! Entity slots: allocating or reserving one, putting an entity in it, and
//! taking it back.
//! See: context/lib/entity_model.md §3

use super::{
    ComponentKind, ComponentValue, DeferredEffectComponent, EmergenceOffset, EntityId,
    EntityRegistry, EntityStateComponent, Inventory, RegistryError, Transform,
};

/// Internal per-slot metadata. `generation` matches the generation a live
/// `EntityId` must present; `retired` flags a slot permanently removed from
/// circulation after a generation wrap (see [`EntityRegistry::despawn`]).
///
/// A `reserved` slot belongs to a [`ReservedSlot`] and holds no entity: it is
/// not `live`, so no id resolves to it and no query visits it, and it is on no
/// free list, so nothing else spawns there.
#[derive(Clone, Debug)]
pub(super) struct Slot {
    pub(super) generation: u16,
    pub(super) live: bool,
    pub(super) retired: bool,
    pub(super) reserved: bool,
}

/// A slot taken out of circulation for one entity to come
/// ([`EntityRegistry::reserve_slot`]). It names no live entity until
/// [`EntityRegistry::spawn_reserved`] takes it by value, so it fills once. One
/// dropped unfilled stays reserved until [`EntityRegistry::free_slots_in_order`].
#[derive(Debug, PartialEq, Eq)]
pub struct ReservedSlot {
    index: u16,
    generation: u16,
}

impl ReservedSlot {
    /// The id the entity that fills it takes. Dead until then.
    pub fn entity(&self) -> EntityId {
        EntityId::new(self.index, self.generation)
    }
}

/// Component columns one [`EntityRegistry::make_room_step`] moves to storage of
/// the size asked for, and empty slots it adds once every column has it.
const COLUMNS_PER_STEP: usize = 4;
const SLOTS_PER_STEP: usize = 32;

impl EntityRegistry {
    /// Returns `None` when all 65,536 entity slots are exhausted (free list
    /// empty and slot vector at `u16::MAX`). Callers that must not panic
    /// (e.g. script primitives crossing the FFI boundary) should prefer this
    /// over [`EntityRegistry::spawn`]. Tags are attached at slot-mark time;
    /// pass `&[]` to spawn untagged.
    ///
    /// KVPs from a source `MapEntity` must be written separately via
    /// `set_map_kvps` after spawn — `try_spawn` does not accept them.
    pub fn try_spawn(&mut self, transform: Transform, tags: &[String]) -> Option<EntityId> {
        if self.is_full() {
            return None;
        }
        let id = self.spawn(transform);
        self.tag_fresh(id, tags);
        Some(id)
    }

    pub fn spawn(&mut self, transform: Transform) -> EntityId {
        let index = self.allocate_slot();
        self.occupy(index, transform)
    }

    /// Hold the slot the next spawn would take for an entity that comes later.
    /// Slots reserved in map order give a level's placements the slot order, and
    /// so the query order, of spawning in map order, whatever order they fill
    /// in. `None` when every slot is taken, as [`Self::try_spawn`].
    pub fn reserve_slot(&mut self) -> Option<ReservedSlot> {
        if self.is_full() {
            return None;
        }
        let index = self.allocate_slot();
        let slot = &mut self.slots[index as usize];
        slot.reserved = true;
        Some(ReservedSlot {
            index,
            generation: slot.generation,
        })
    }

    /// Spawn into a reserved slot. As [`Self::try_spawn`] otherwise.
    ///
    /// # Panics
    ///
    /// When the slot went back to the free ones: its placement would land in
    /// another's place, or in another level.
    pub fn spawn_reserved(
        &mut self,
        reserved: ReservedSlot,
        transform: Transform,
        tags: &[String],
    ) -> EntityId {
        let ReservedSlot { index, generation } = reserved;
        let slot = &mut self.slots[index as usize];
        assert!(
            slot.reserved && slot.generation == generation,
            "entity slot {index} is no longer reserved: it went back to the free slots"
        );
        slot.reserved = false;
        let id = self.occupy(index, transform);
        self.tag_fresh(id, tags);
        id
    }

    /// Take back every slot reserved and never filled, and hand out the free ones
    /// lowest first from here: the next spawns then stand in slot order, so in
    /// query order, whatever came and went before them.
    ///
    /// A slot given back moves its generation on, so a [`ReservedSlot`] that
    /// outlives this cannot fill it.
    pub fn free_slots_in_order(&mut self) {
        for index in 0..self.slots.len() {
            if std::mem::take(&mut self.slots[index].reserved) {
                self.recycle(index as u16);
            }
        }
        // `allocate_slot` pops from the end.
        self.free_list.sort_unstable_by(|a, b| b.cmp(a));
    }

    /// Grow toward `slots` slots by one bounded step, so a level's entities
    /// spawn into storage that is already there. Returns whether it holds that
    /// many, or as many as it ever can.
    ///
    /// The new slots go out after every slot freed before them, lowest first:
    /// each spawn takes the slot it would have taken without them.
    pub fn make_room_step(&mut self, slots: usize) -> bool {
        let target = slots.min(self.slot_limit());
        let missing = target.saturating_sub(self.slots.len());
        if missing == 0 {
            return true;
        }
        let mut moved = 0;
        for column in &mut self.components {
            if column.capacity() >= target {
                continue;
            }
            if moved == COLUMNS_PER_STEP {
                return false;
            }
            column.reserve(missing);
            moved += 1;
        }
        if moved > 0 {
            return false;
        }
        let first = self.slots.len();
        let added = missing.min(SLOTS_PER_STEP);
        for _ in 0..added {
            self.push_slot();
        }
        // `allocate_slot` pops from the end.
        self.free_list
            .splice(0..0, (first..first + added).rev().map(|index| index as u16));
        added == missing
    }

    /// Slots it holds, live or not. It never holds fewer later.
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    fn slot_limit(&self) -> usize {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(limit) = self.test_capacity_limit {
            return limit;
        }
        u16::MAX as usize
    }

    /// Whether every entity slot is taken, so that nothing more can spawn.
    pub fn is_full(&self) -> bool {
        self.free_list.is_empty() && self.slots.len() >= self.slot_limit()
    }

    /// The slot the next entity takes: the last one freed, else a new one.
    fn allocate_slot(&mut self) -> u16 {
        if let Some(index) = self.free_list.pop() {
            return index;
        }
        self.push_slot()
    }

    /// Add one empty slot, on no list.
    fn push_slot(&mut self) -> u16 {
        let index = u16::try_from(self.slots.len())
            .expect("entity index exceeds u16::MAX; raise index bit width");
        self.slots.push(Slot {
            generation: 0,
            live: false,
            retired: false,
            reserved: false,
        });
        for column in &mut self.components {
            column.push(None);
        }
        self.previous_transforms.push(None);
        self.projectile_presentation_ages.push(None);
        self.undrawn.push(false);
        self.emergence_offsets.push(EmergenceOffset::ZERO);
        self.tags.push(vec![]);
        self.volume_index.get_mut().add_slot();
        index
    }

    /// Make the allocated slot `index` a live entity.
    fn occupy(&mut self, index: u16, transform: Transform) -> EntityId {
        let slot = &mut self.slots[index as usize];
        debug_assert!(!slot.live, "spawn allocated a live slot");
        debug_assert!(!slot.retired, "spawn allocated a retired slot");
        debug_assert!(!slot.reserved, "spawn allocated a reserved slot");
        slot.live = true;

        let id = EntityId::new(index, slot.generation);
        self.components[ComponentKind::Transform as usize][index as usize] =
            Some(ComponentValue::Transform(transform));
        self.components[ComponentKind::EntityState as usize][index as usize] =
            Some(ComponentValue::EntityState(EntityStateComponent::default()));
        self.components[ComponentKind::DeferredEffect as usize][index as usize] = Some(
            ComponentValue::DeferredEffect(DeferredEffectComponent::default()),
        );
        // Seed previous == current at construction so an entity spawned
        // mid-tick (after the tick's snapshot pass already ran) never pops:
        // its first interpolated transform blends from its own spawn pose.
        self.previous_transforms[index as usize] = Some(transform);
        self.emergence_offsets[index as usize] = EmergenceOffset::ZERO;
        self.volume_index.get_mut().mark(index as usize);
        self.note_spawn_in_hold(id);
        id
    }

    fn tag_fresh(&mut self, id: EntityId, tags: &[String]) {
        if !tags.is_empty() {
            // `set_tags` only fails on a stale id — the id was just returned.
            let _ = self.set_tags(id, tags.to_vec());
        }
    }

    /// Put an emptied slot back in circulation under its next generation.
    fn recycle(&mut self, index: u16) {
        let slot = &mut self.slots[index as usize];
        // Generation-wrap retirement: reusing the slot after wrap would let a
        // stale `EntityId` compare equal to a freshly allocated one. Retiring
        // the slot is a tiny long-tail memory cost for a sound uniqueness
        // invariant.
        if slot.generation == u16::MAX {
            slot.retired = true;
            // NOT pushed back onto the free list — permanent retirement.
        } else {
            slot.generation += 1;
            self.free_list.push(index);
        }
    }

    pub fn despawn(&mut self, id: EntityId) -> Result<(), RegistryError> {
        self.validate(id)?;
        // Retire before following ownership so malformed self/cyclic membership
        // terminates, without recursion or retaining stale initial-loadout ids.
        let mut pending = Vec::new();
        self.retire_with_inventory(id, &mut pending)?;
        while let Some(child) = pending.pop() {
            if self.exists(child) {
                self.retire_with_inventory(child, &mut pending)?;
            }
        }
        Ok(())
    }

    fn retire_with_inventory(
        &mut self,
        id: EntityId,
        pending: &mut Vec<EntityId>,
    ) -> Result<(), RegistryError> {
        self.validate(id)?;
        if let Ok(inventory) = self.get_component::<Inventory>(id) {
            for (_, child) in inventory.carried() {
                if self
                    .inventory_owner(child)
                    .is_some_and(|(holder, _)| holder == id)
                {
                    pending.push(child);
                }
            }
        }
        self.clear_inventory_ownership(id);
        self.inventory_owners.remove(&id);
        let index = id.index() as usize;
        let had_light = self.components[ComponentKind::Light as usize]
            .get(index)
            .is_some_and(Option::is_some);
        let slot = self
            .slots
            .get_mut(index)
            .ok_or(RegistryError::EntityNotFound(id))?;

        if slot.retired || !slot.live || slot.generation != id.generation() {
            return Err(RegistryError::GenerationMismatch(id));
        }

        for column in &mut self.components {
            column[index] = None;
        }
        self.volume_index.get_mut().mark(index);
        self.statuses.clear_entity(index, id);
        self.npc_lifecycle.remove(id);
        self.npc_equipment.remove(id);
        self.impacts.forget_body(id);
        if had_light {
            self.light_membership_generation = self.light_membership_generation.wrapping_add(1);
        }
        self.previous_transforms[index] = None;
        self.presentation_corrections
            .retain(|entry| entry.entity != id);
        self.projectile_presentation_ages[index] = None;
        if std::mem::take(&mut self.undrawn[index]) {
            self.drawn_generation = self.drawn_generation.wrapping_add(1);
        }
        self.emergence_offsets[index] = EmergenceOffset::ZERO;
        self.tags[index].clear();
        self.kvp_table.remove(&id);
        self.bodies_inside.forget_volume(id);
        self.map_groups.forget(id);
        // Seat ownership is a property of a live pawn. Clearing it here is also
        // what keeps `clear_for_level_unload` — which despawns every live
        // entity — from leaving an entry behind for a recycled slot index.
        self.pawn_seats.remove(&id);
        self.health_pending_settle.remove(&id);
        if self.local_player_pawn == Some(id) {
            self.local_player_pawn = None;
        }
        slot.live = false;
        self.forget_in_hold(id);
        self.recycle(id.index());
        Ok(())
    }
}

#[cfg(test)]
mod tests;
