// Canonical NPC switch projection driven through sim's shared machine.
// See: context/lib/entity_model.md §2, §7c.
use super::*;
use postretro_entities::components::weapon_speed::switch_speed;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{NpcEquipmentSwitchPhase, NpcWeaponOperation, NpcWieldSource};

impl ActorWeapons {
    /// What an NPC's switch from `origin` at `switch_speed` latches at its press.
    fn switch_durations(
        &self,
        origin: &str,
        target: Option<&str>,
        switch_speed: f32,
    ) -> crate::sim::EquipDurations {
        let weapon = |name: &str| self.weapons.get(name).map(|weapon| &weapon.component);
        crate::sim::EquipDurations::at_speed(weapon(origin), target.and_then(weapon), switch_speed)
    }

    pub(super) fn ready(&self, registry: &EntityRegistry, id: EntityId, name: &str) -> bool {
        registry.npc_equipment(id).is_none_or(|equipment| {
            equipment.carries(name)
                && (self.builtins.contains(name)
                    || (!equipment.switching()
                        && equipment.items().wielded_weapon.as_deref() == Some(name)))
        })
    }
}
impl AiWeaponControllers {
    pub(crate) fn release_switch_turns(
        &self,
        registry: &mut EntityRegistry,
        programs: &BrainPrograms,
    ) {
        for &id in &self.live_order {
            if !registry
                .npc_equipment(id)
                .is_some_and(|equipment| equipment.switching())
            {
                continue;
            }
            let Some(program) = programs.get(id) else {
                continue;
            };
            if let Ok(postretro_entities::ComponentValue::Brain(brain)) =
                registry.get_component_value_mut(id, ComponentKind::Brain)
            {
                let graph = &brain.graph;
                brain.attack_turns.retain_held(|turn| {
                    crate::attack_turns::attack_name(graph, turn.attack)
                        .is_some_and(|name| program.attack_available(name))
                });
            }
        }
    }

    pub(super) fn replay_operations(&mut self, registry: &mut EntityRegistry, id: EntityId) {
        let mut operations = registry.take_npc_weapon_operations(id);
        if let Some(actor) = self.actors.get_mut(&id) {
            for operation in operations.drain(..) {
                match operation {
                    NpcWeaponOperation::BeginLower { origin } => {
                        // The record's target is the latest press's, so a
                        // re-target relatches its raise while the lower below
                        // keeps its running timer.
                        let target = registry
                            .npc_equipment(id)
                            .and_then(|equipment| equipment.switch_target());
                        let speed = switch_speed(registry, id);
                        let durations = actor.switch_durations(&origin, target, speed);
                        registry.latch_npc_equipment_switch(id, speed, durations.raise_ms);
                        if let Some(weapon) = actor.weapons.get_mut(&origin) {
                            crate::sim::begin_wieldable_lower(
                                &mut weapon.component,
                                durations.lower_ms,
                            );
                            weapon.attack_name = None;
                        }
                        if actor.active.as_ref() == Some(&origin) {
                            actor.active = None;
                        }
                    }
                    NpcWeaponOperation::CancelSwitch => {
                        for weapon in actor.weapons.values_mut() {
                            crate::sim::cancel_wieldable_switch(&mut weapon.component);
                        }
                    }
                }
            }
        }
        registry.restore_npc_weapon_operations(id, operations);
    }

    fn swap_hand(&mut self, registry: &mut EntityRegistry, id: EntityId) {
        let Some(actor) = self.actors.get_mut(&id) else {
            return;
        };
        if let Some(weapon) = actor
            .hand
            .as_ref()
            .and_then(|name| actor.weapons.get_mut(name))
        {
            crate::sim::finish_wieldable_lower(&mut weapon.component);
        }
        let Some((target, raise_ms)) = registry.finish_npc_equipment_lower(id) else {
            return;
        };
        if let Some(weapon) = actor.weapons.get_mut(&target) {
            crate::sim::begin_wieldable_raise(&mut weapon.component, raise_ms);
        }
        actor.hand = Some(target);
    }

    pub(super) fn advance_switch(
        &mut self,
        registry: &mut EntityRegistry,
        id: EntityId,
        dt_ms: f32,
        event: bool,
    ) {
        let Some(switch) = registry
            .npc_equipment(id)
            .and_then(|equipment| equipment.switch())
        else {
            return;
        };
        let phase = switch.phase;
        let timer_only = switch.source.is_none();
        let Some(actor) = self.actors.get_mut(&id) else {
            return;
        };
        let weapon = actor
            .hand
            .as_ref()
            .and_then(|name| actor.weapons.get_mut(name));
        let outgoing_missing = weapon.is_none();
        let expired = weapon.is_none_or(|weapon| {
            crate::sim::advance_wieldable_switch(&mut weapon.component, dt_ms.max(0.0) / 1000.0)
        });
        match phase {
            NpcEquipmentSwitchPhase::Lowering
                if outgoing_missing || event || (expired && timer_only) =>
            {
                self.swap_hand(registry, id)
            }
            NpcEquipmentSwitchPhase::Raising
                if actor
                    .hand
                    .as_ref()
                    .and_then(|name| actor.weapons.get(name))
                    .is_none_or(|weapon| weapon.component.state != WieldableState::Raising) =>
            {
                registry.finish_npc_equipment_raise(id)
            }
            _ => {}
        }
    }

    /// Resolve an owned clip event, or timer fallback after that entry left.
    pub(crate) fn settle_switch(
        &mut self,
        registry: &mut EntityRegistry,
        id: EntityId,
        fallback: bool,
        event: bool,
    ) {
        if fallback {
            registry.clear_npc_wield_source(id);
        }
        if registry
            .npc_equipment(id)
            .and_then(|equipment| equipment.switch())
            .is_some_and(|switch| switch.phase == NpcEquipmentSwitchPhase::Lowering)
        {
            self.advance_switch(registry, id, 0.0, event);
        }
    }

    pub(crate) fn request_graph_switch(
        &mut self,
        registry: &mut EntityRegistry,
        id: EntityId,
        name: &str,
        source: NpcWieldSource,
        dt_ms: f32,
    ) -> bool {
        let Some(actor) = self.actors.get(&id) else {
            return false;
        };
        let Some(equipment) = registry.npc_equipment(id) else {
            return false;
        };
        if equipment.script_applied_tick() == Some(registry.host_tick())
            || !equipment.carries(name)
            || actor.builtins.contains(name)
            || !self.descriptors.contains_key(name)
        {
            return false;
        }
        let Some(hand) = equipment.items().wielded_weapon.as_deref() else {
            return false;
        };
        if crate::sim::wieldable_switch_request(hand, equipment.switch_target(), Some(name))
            .is_none()
        {
            return false;
        }
        let already_lowering = actor
            .weapons
            .get(hand)
            .is_some_and(|weapon| weapon.component.state == WieldableState::Lowering);
        if !registry.begin_npc_equipment_switch(id, name, Some(source)) {
            return false;
        }
        self.replay_operations(registry, id);
        if !already_lowering {
            self.advance_switch(registry, id, dt_ms, false);
        }
        true
    }
}
