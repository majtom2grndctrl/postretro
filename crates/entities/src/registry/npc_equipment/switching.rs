// Canonical switch projection and ordered private-weapon side effects.
// Countdown authority remains the shared WeaponComponent machine in sim/AI.
// See: context/lib/entity_model.md §2, §7c.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcEquipmentSwitchPhase {
    Lowering,
    Raising,
}

/// Ownership is invalidated by an entry at or above this depth, including a
/// leave/re-entry into the same path. The event is captured at accepted entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcWieldSource {
    pub depth: usize,
    pub event: String,
    pub explicit: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NpcEquipmentSwitch {
    pub phase: NpcEquipmentSwitchPhase,
    /// Like Inventory, the target clears at the hand swap, not raise end.
    pub target: Option<String>,
    /// The raise owed to `target`, latched when the AI replays the press and
    /// taken with it at the hand swap. `None` before that replay.
    pub raise_ms: Option<u32>,
    /// The switch speed the running lower was composed at, latched at its press.
    /// A re-target keeps it with the lower. `None` before the AI's replay.
    pub lower_speed: Option<f32>,
    pub source: Option<NpcWieldSource>,
}

/// Replay every accepted lower/cancel before advancing any timer. Final-only
/// reconciliation loses the outgoing cancellation in wield → equip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NpcWeaponOperation {
    BeginLower { origin: String },
    CancelSwitch,
}

impl NpcCarriedEquipment {
    pub fn switch(&self) -> Option<&NpcEquipmentSwitch> {
        self.switch.as_ref()
    }
    pub fn switching(&self) -> bool {
        self.switch.is_some()
    }
    pub fn switch_target(&self) -> Option<&str> {
        self.switch
            .as_ref()
            .and_then(|switch| switch.target.as_deref())
    }
    pub fn script_applied_tick(&self) -> Option<u64> {
        self.script_applied_tick
    }
    pub fn life_revision(&self) -> u64 {
        self.life_revision
    }
    pub fn weapon_incarnation(&self, name: &str) -> Option<u64> {
        self.incarnations.get(name).copied()
    }
}

impl EntityRegistry {
    /// Caller admits the request through sim's shared identity policy after
    /// resolving carried/non-built-in weapon identity. This only projects it;
    /// `false` means no entry or an empty hand, so no switch started.
    pub fn begin_npc_equipment_switch(
        &mut self,
        id: EntityId,
        target: &str,
        source: Option<NpcWieldSource>,
    ) -> bool {
        let Some(equipment) = self.npc_equipment.entries.get_mut(&id) else {
            return false;
        };
        let Some(origin) = equipment.items.wielded_weapon.clone() else {
            return false;
        };
        equipment
            .operations
            .push(NpcWeaponOperation::BeginLower { origin });
        // A press mid-lower keeps that lower; one mid-raise begins its own.
        let lower_speed = equipment
            .switch
            .as_ref()
            .filter(|switch| switch.phase == NpcEquipmentSwitchPhase::Lowering)
            .and_then(|switch| switch.lower_speed);
        equipment.switch = Some(NpcEquipmentSwitch {
            phase: NpcEquipmentSwitchPhase::Lowering,
            target: Some(target.to_owned()),
            raise_ms: None,
            lower_speed,
            source,
        });
        equipment.revision = equipment.revision.wrapping_add(1);
        true
    }

    /// Latch what a press at `speed` owes: the raise of the lowering switch's
    /// current target, and the speed of the lower itself unless it was already
    /// running. The AI holds the private weapons, so it composes the raise as it
    /// replays the press.
    pub fn latch_npc_equipment_switch(&mut self, id: EntityId, speed: f32, raise_ms: u32) {
        if let Some(switch) = self
            .npc_equipment
            .entries
            .get_mut(&id)
            .and_then(|equipment| equipment.switch.as_mut())
            .filter(|switch| switch.phase == NpcEquipmentSwitchPhase::Lowering)
        {
            switch.raise_ms = Some(raise_ms);
            switch.lower_speed.get_or_insert(speed);
        }
    }

    /// Stamp the host tick a script step reached this NPC. The step wins that
    /// tick over its graph even when it changed nothing, so no revision bump.
    pub fn mark_npc_equipment_script_step(&mut self, id: EntityId) {
        let tick = self.host_tick();
        if let Some(equipment) = self.npc_equipment.entries.get_mut(&id) {
            equipment.script_applied_tick = Some(tick);
        }
    }

    /// Equip, reload, a settled death or a removed incoming descriptor cancels.
    /// The queued cancel keeps the ordered lower's cancellation side effect,
    /// even if the final hand and carried names equal the initial.
    pub fn cancel_npc_equipment_switch(&mut self, id: EntityId) {
        if let Some(equipment) = self.npc_equipment.entries.get_mut(&id) {
            equipment.operations.push(NpcWeaponOperation::CancelSwitch);
            if equipment.switch.take().is_some() {
                equipment.revision = equipment.revision.wrapping_add(1);
            }
        }
    }

    /// The owning `wield` entry left before its clip event, so the lower ends
    /// on its timer.
    pub fn clear_npc_wield_source(&mut self, id: EntityId) {
        if let Some(switch) = self
            .npc_equipment
            .entries
            .get_mut(&id)
            .and_then(|equipment| equipment.switch.as_mut())
        {
            switch.source = None;
        }
    }

    /// The lower's named ending: change the hand and mark the raise now. The
    /// caller begins the private raise, for the latched milliseconds returned
    /// beside the new hand, without advancing it on this tick.
    pub fn finish_npc_equipment_lower(&mut self, id: EntityId) -> Option<(String, u32)> {
        let equipment = self.npc_equipment.entries.get_mut(&id)?;
        let switch = equipment.switch.as_mut()?;
        if switch.phase != NpcEquipmentSwitchPhase::Lowering {
            return None;
        }
        let target = switch.target.take()?;
        let raise_ms = switch.raise_ms.take().unwrap_or_default();
        equipment.items.wielded_weapon = Some(target.clone());
        switch.phase = NpcEquipmentSwitchPhase::Raising;
        switch.source = None;
        equipment.revision = equipment.revision.wrapping_add(1);
        self.mark_npc_equipment_mount_change(id);
        Some((target, raise_ms))
    }

    pub fn finish_npc_equipment_raise(&mut self, id: EntityId) {
        if let Some(equipment) = self.npc_equipment.entries.get_mut(&id)
            && equipment
                .switch
                .as_ref()
                .is_some_and(|switch| switch.phase == NpcEquipmentSwitchPhase::Raising)
        {
            equipment.switch = None;
            equipment.revision = equipment.revision.wrapping_add(1);
        }
    }

    /// A settled corpse raised between AI calls must still discard its old
    /// resources: the AI retires the actor only on its next pass.
    pub fn reset_npc_equipment_weapons(&mut self, id: EntityId) {
        if let Some(equipment) = self.npc_equipment.entries.get_mut(&id) {
            equipment.life_revision = equipment.life_revision.wrapping_add(1);
            equipment.revision = equipment.revision.wrapping_add(1);
            equipment.switch = None;
            equipment.wield_pace = None;
            equipment.operations.clear();
        }
    }

    pub fn take_npc_weapon_operations(&mut self, id: EntityId) -> Vec<NpcWeaponOperation> {
        self.npc_equipment
            .entries
            .get_mut(&id)
            .map_or_else(Vec::new, |equipment| {
                std::mem::take(&mut equipment.operations)
            })
    }
    pub fn restore_npc_weapon_operations(
        &mut self,
        id: EntityId,
        mut operations: Vec<NpcWeaponOperation>,
    ) {
        debug_assert!(operations.is_empty());
        if let Some(equipment) = self.npc_equipment.entries.get_mut(&id) {
            operations.append(&mut equipment.operations);
            equipment.operations = operations;
        }
    }
    pub(super) fn mark_npc_equipment_mount_change(&mut self, id: EntityId) {
        if !self.npc_equipment.mount_changes.contains(&id) {
            self.npc_equipment.mount_changes.push(id);
        }
    }
    pub fn take_npc_equipment_mount_changes(&mut self) -> Vec<EntityId> {
        std::mem::take(&mut self.npc_equipment.mount_changes)
    }
    pub fn restore_npc_equipment_mount_changes(&mut self, mut changes: Vec<EntityId>) {
        debug_assert!(changes.is_empty());
        changes.append(&mut self.npc_equipment.mount_changes);
        self.npc_equipment.mount_changes = changes;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Transform;
    fn actor() -> (EntityRegistry, EntityId) {
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry
            .install_npc_equipment(
                id,
                NpcEquipmentItems {
                    carried_weapons: vec!["rifle".into(), "pistol".into(), "plasma".into()],
                    wielded_weapon: Some("rifle".into()),
                    ..Default::default()
                },
                NpcEquipmentSpawn {
                    draw_seed: 1,
                    key: None,
                    spawner: None,
                },
            )
            .unwrap();
        (registry, id)
    }
    #[test]
    fn npc_equipment_switch_projects_lower_and_raise_without_a_second_countdown() {
        let (mut registry, id) = actor();
        assert!(registry.begin_npc_equipment_switch(
            id,
            "pistol",
            Some(NpcWieldSource {
                depth: 1,
                event: "drawn".into(),
                explicit: true
            })
        ));
        let equipment = registry.npc_equipment(id).unwrap();
        assert_eq!(equipment.items().wielded_weapon.as_deref(), Some("rifle"));
        assert_eq!(equipment.switch_target(), Some("pistol"));
        assert!(equipment.switching());
        registry.latch_npc_equipment_switch(id, 1.0, 120);
        assert_eq!(
            registry.finish_npc_equipment_lower(id),
            Some(("pistol".into(), 120))
        );
        let equipment = registry.npc_equipment(id).unwrap();
        assert_eq!(equipment.items().wielded_weapon.as_deref(), Some("pistol"));
        assert_eq!(equipment.switch_target(), None);
        assert!(equipment.switching());
        assert!(equipment.switch().unwrap().source.is_none());
        assert_eq!(equipment.switch().unwrap().raise_ms, None);
        registry.finish_npc_equipment_raise(id);
        assert!(!registry.npc_equipment(id).unwrap().switching());
        let mut changes = registry.take_npc_equipment_mount_changes();
        assert_eq!(changes, [id]);
        changes.clear();
        let capacity = changes.capacity();
        registry.restore_npc_equipment_mount_changes(changes);
        assert!(registry.take_npc_equipment_mount_changes().capacity() >= capacity);
    }
    #[test]
    fn npc_equipment_switch_retains_ordered_lower_cancel_and_retarget_side_effects() {
        let (mut registry, id) = actor();
        registry.begin_npc_equipment_switch(id, "pistol", None);
        registry.cancel_npc_equipment_switch(id);
        registry.begin_npc_equipment_switch(id, "plasma", None);
        let mut operations = registry.take_npc_weapon_operations(id);
        assert_eq!(
            operations,
            [
                NpcWeaponOperation::BeginLower {
                    origin: "rifle".into()
                },
                NpcWeaponOperation::CancelSwitch,
                NpcWeaponOperation::BeginLower {
                    origin: "rifle".into()
                }
            ]
        );
        let capacity = operations.capacity();
        operations.clear();
        registry.restore_npc_weapon_operations(id, operations);
        assert!(registry.take_npc_weapon_operations(id).capacity() >= capacity);
        registry.mark_npc_equipment_script_step(id);
        assert_eq!(
            registry.npc_equipment(id).unwrap().script_applied_tick(),
            Some(registry.host_tick())
        );
    }
    #[test]
    fn npc_equipment_switch_latched_raise_belongs_to_one_lowering_record() {
        let (mut registry, id) = actor();
        registry.latch_npc_equipment_switch(id, 1.0, 1);
        assert!(registry.npc_equipment(id).unwrap().switch().is_none());

        registry.begin_npc_equipment_switch(id, "pistol", None);
        registry.latch_npc_equipment_switch(id, 1.0, 120);
        registry.begin_npc_equipment_switch(id, "plasma", None);
        let latched = |registry: &EntityRegistry| {
            registry
                .npc_equipment(id)
                .unwrap()
                .switch()
                .unwrap()
                .raise_ms
        };
        assert_eq!(latched(&registry), None, "a re-target owes its own raise");
        registry.latch_npc_equipment_switch(id, 1.0, 40);
        assert_eq!(
            registry.finish_npc_equipment_lower(id),
            Some(("plasma".into(), 40))
        );
        registry.latch_npc_equipment_switch(id, 1.0, 9);
        assert_eq!(latched(&registry), None, "a running raise latches nothing");
    }
    #[test]
    fn npc_equipment_switch_lower_speed_outlives_a_retarget_and_paces_its_wield() {
        let (mut registry, id) = actor();
        let speed = |registry: &EntityRegistry| {
            let switch = registry.npc_equipment(id).unwrap().switch().unwrap();
            switch.lower_speed
        };
        registry.begin_npc_equipment_switch(id, "pistol", None);
        registry.begin_npc_wield_pace(id, 0, "draw");
        assert!(registry.npc_equipment(id).unwrap().wield_pace().is_none());
        registry.latch_npc_equipment_switch(id, 2.0, 120);
        registry.begin_npc_equipment_switch(id, "plasma", None);
        registry.latch_npc_equipment_switch(id, 0.5, 40);
        assert_eq!(speed(&registry), Some(2.0), "the running lower's own");

        registry.begin_npc_wield_pace(id, 0, "draw");
        registry.finish_npc_equipment_lower(id);
        registry.finish_npc_equipment_raise(id);
        let pace = registry.npc_equipment(id).unwrap().wield_pace().unwrap();
        for (state, scale) in [("draw", 2.0), ("draw_right", 2.0), ("drawn", 1.0)] {
            assert_eq!(pace.rate_scale(state), scale, "{state}");
        }

        registry.begin_npc_equipment_switch(id, "rifle", None);
        registry.latch_npc_equipment_switch(id, 4.0, 40);
        registry.finish_npc_equipment_lower(id);
        registry.begin_npc_equipment_switch(id, "pistol", None);
        registry.latch_npc_equipment_switch(id, 0.5, 40);
        assert_eq!(speed(&registry), Some(0.5), "a press mid-raise lowers anew");

        registry.reset_npc_equipment_weapons(id);
        assert!(registry.npc_equipment(id).unwrap().wield_pace().is_none());
    }
    #[test]
    fn npc_equipment_switch_remove_readd_changes_only_that_weapon_incarnation() {
        let (mut registry, id) = actor();
        let original = registry.npc_equipment(id).unwrap().items().clone();
        let rifle = registry
            .npc_equipment(id)
            .unwrap()
            .weapon_incarnation("rifle");
        let pistol = registry
            .npc_equipment(id)
            .unwrap()
            .weapon_incarnation("pistol");
        let mut removed = original.clone();
        removed.carried_weapons.remove(0);
        removed.wielded_weapon = Some("pistol".into());
        registry.replace_npc_equipment_items(id, removed);
        registry.replace_npc_equipment_items(id, original);
        assert_ne!(
            registry
                .npc_equipment(id)
                .unwrap()
                .weapon_incarnation("rifle"),
            rifle
        );
        assert_eq!(
            registry
                .npc_equipment(id)
                .unwrap()
                .weapon_incarnation("pistol"),
            pistol
        );
        assert_eq!(registry.take_npc_equipment_mount_changes(), [id]);
    }
    #[test]
    fn npc_equipment_switch_reset_keeps_items_but_discards_pending_lower_and_marks_fresh_life() {
        let (mut registry, id) = actor();
        registry.begin_npc_equipment_switch(id, "pistol", None);
        registry.reset_npc_equipment_weapons(id);
        let equipment = registry.npc_equipment(id).unwrap();
        assert_eq!(equipment.life_revision(), 1);
        assert!(!equipment.switching());
        assert_eq!(equipment.items().wielded_weapon.as_deref(), Some("rifle"));
        assert!(registry.take_npc_weapon_operations(id).is_empty());
        assert!(registry.take_npc_equipment_mount_changes().is_empty());
    }
}
