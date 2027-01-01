//! Host NPC life-state storage and level-scoped lifecycle worklists.
//! See: context/lib/entity_model.md §7c.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use super::{ComponentKind, EntityId, EntityRegistry};
use crate::{
    LifeStatesDescriptor, NpcBody, NpcLifeStateProfile,
    components::{
        brain::note_brain_recovered,
        deferred_effect::DeferredEffectComponent,
        health::{HealthComponent, is_depleted, is_quiescent},
    },
    provenance::DescriptorProvenance,
};

#[derive(Clone)]
struct DeclaredNpcLifeState {
    ids: Arc<BTreeMap<String, u8>>,
    profiles: Arc<BTreeMap<String, NpcLifeStateProfile>>,
    current: u8,
    profile: NpcLifeStateProfile,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NpcLifeStateEntry {
    pub state: String,
    pub tags: Vec<String>,
}

#[derive(Clone, Default)]
pub(super) struct NpcLifecycle {
    declared: HashMap<EntityId, DeclaredNpcLifeState>,
    default_states: Option<LifeStatesDescriptor>,
    exempt: HashSet<EntityId>,
    client_rays_pass: HashSet<EntityId>,
    entries: Vec<NpcLifeStateEntry>,
    dead_order: HashMap<EntityId, u64>,
    next_order: u64,
    corpses: Vec<EntityId>,
    refused_revive: HashSet<String>,
    undeclared_death: HashSet<String>,
    map_budget: Option<u32>,
    mod_budget: Option<u32>,
    warned_budget: bool,
}

impl NpcLifecycle {
    pub(super) fn remove(&mut self, entity: EntityId) {
        self.declared.remove(&entity);
        self.exempt.remove(&entity);
        self.client_rays_pass.remove(&entity);
        self.dead_order.remove(&entity);
        self.corpses.retain(|&id| id != entity);
    }

    pub(super) fn clear_level(&mut self) {
        *self = Self {
            mod_budget: self.mod_budget,
            default_states: self.default_states.take(),
            refused_revive: std::mem::take(&mut self.refused_revive),
            undeclared_death: std::mem::take(&mut self.undeclared_death),
            ..Self::default()
        };
    }
}

impl EntityRegistry {
    pub fn is_npc(&self, id: EntityId) -> bool {
        self.has_component_kind(id, ComponentKind::Brain)
            .unwrap_or(false)
            && !self
                .has_component_kind(id, ComponentKind::PlayerMovement)
                .unwrap_or(false)
    }

    pub fn npc_life_state_id(&self, id: EntityId) -> Option<u8> {
        self.npc_lifecycle
            .declared
            .get(&id)
            .map(|life| life.current)
    }

    pub fn npc_body(&self, id: EntityId) -> NpcBody {
        self.npc_lifecycle
            .declared
            .get(&id)
            .map_or(NpcBody::Living, |life| life.profile.body)
    }

    pub fn npc_is_body(&self, id: EntityId) -> bool {
        self.npc_body(id) != NpcBody::Living
            || (self.is_npc(id)
                && self
                    .get_component::<HealthComponent>(id)
                    .is_ok_and(is_depleted))
    }

    pub fn npc_is_dead(&self, id: EntityId) -> bool {
        match self.npc_lifecycle.declared.get(&id) {
            Some(life) => life.profile.body == NpcBody::Corpse,
            None => {
                self.is_npc(id)
                    && self
                        .get_component::<HealthComponent>(id)
                        .is_ok_and(is_depleted)
            }
        }
    }

    /// A health-bearing NPC settles only after the death sweep accepts its
    /// death. Zero health awaiting policy and down states do not settle.
    /// An explicit corpse without Health has no sweep latch to wait for.
    pub fn npc_death_has_settled(&self, id: EntityId) -> bool {
        if !self.is_npc(id) || !self.npc_is_dead(id) {
            return false;
        }
        self.get_component::<HealthComponent>(id)
            .map_or(true, |health| health.death_handled)
    }

    /// Also used by connected-client casts, which know only the replicated bit.
    pub fn rays_pass(&self, id: EntityId) -> bool {
        self.npc_lifecycle
            .declared
            .get(&id)
            .is_some_and(|life| life.profile.shots_pass)
            || self.npc_lifecycle.client_rays_pass.contains(&id)
    }

    pub fn set_replicated_rays_pass(&mut self, id: EntityId, rays_pass: bool) {
        if rays_pass && self.exists(id) {
            self.npc_lifecycle.client_rays_pass.insert(id);
        } else {
            self.npc_lifecycle.client_rays_pass.remove(&id);
        }
    }

    pub fn npc_splash_pass(&self, id: EntityId) -> bool {
        self.npc_lifecycle
            .declared
            .get(&id)
            .is_some_and(|life| life.profile.splash_pass)
    }

    /// Seed a spawn or rebind a retained actor without emitting an entry.
    pub fn bind_npc_life_states(
        &mut self,
        id: EntityId,
        block: Option<&LifeStatesDescriptor>,
        old_name: Option<&str>,
    ) {
        if !self.is_npc(id) {
            self.npc_lifecycle.declared.remove(&id);
            return;
        }
        // A reload can turn a body's state into a living one.
        let was_quiescent = is_quiescent(self, id);
        self.seat_npc_life_state(id, block, old_name);
        note_brain_recovered(self, id, was_quiescent);
    }

    fn seat_npc_life_state(
        &mut self,
        id: EntityId,
        block: Option<&LifeStatesDescriptor>,
        old_name: Option<&str>,
    ) {
        let old_body = self.npc_body(id);
        let Some(block) = block
            .or(self.npc_lifecycle.default_states.as_ref())
            .filter(|block| !block.npc_states.is_empty())
        else {
            self.npc_lifecycle.declared.remove(&id);
            if old_body == NpcBody::Corpse && !self.npc_is_dead(id) {
                self.clear_npc_death_latch(id);
            }
            if let Some(name) = old_name {
                log::warn!(
                    "[LifeState] NPC {id:?} descriptor no longer declares state `{name}`; clearing state"
                );
            }
            return;
        };
        let name = match old_name {
            Some(name) if block.npc_states.contains_key(name) => name,
            Some(name) => {
                log::warn!(
                    "[LifeState] NPC {id:?} state `{name}` removed by reload; entering initial"
                );
                &block.initial
            }
            None => &block.initial,
        };
        self.npc_lifecycle.declared.insert(
            id,
            DeclaredNpcLifeState {
                ids: block.state_ids.clone(),
                profiles: block.npc_states.clone(),
                current: block.state_ids[name],
                profile: block.npc_states[name],
            },
        );
        if old_body == NpcBody::Corpse && self.npc_body(id) != NpcBody::Corpse {
            self.clear_npc_death_latch(id);
        }
    }

    /// Apply a policy write against the descriptor table currently bound to
    /// the actor. An immediate write may still reach a staged removal.
    pub fn enter_npc_life_state(&mut self, id: EntityId, name: &str) -> bool {
        let was_quiescent = is_quiescent(self, id);
        let Some(life) = self.npc_lifecycle.declared.get_mut(&id) else {
            log::warn!("[LifeState] NPC target {id:?} does not declare state `{name}`; skipping");
            return false;
        };
        let Some((&next, &profile)) = life.ids.get(name).zip(life.profiles.get(name)) else {
            log::warn!("[LifeState] NPC target {id:?} does not declare state `{name}`; skipping");
            return false;
        };
        if next == life.current {
            return false;
        }
        let old_body = life.profile.body;
        life.current = next;
        life.profile = profile;
        match (old_body, profile.body) {
            (NpcBody::Corpse, NpcBody::Living | NpcBody::Down) => self.clear_npc_death_latch(id),
            (NpcBody::Living | NpcBody::Down, NpcBody::Corpse) => self.record_npc_death_order(id),
            _ => {}
        }
        let tags = self.get_tags(id).unwrap_or_default().to_vec();
        self.npc_lifecycle.entries.push(NpcLifeStateEntry {
            state: name.to_owned(),
            tags,
        });
        note_brain_recovered(self, id, was_quiescent);
        true
    }

    /// Only a settled corpse comes back with fresh weapons. One left before its
    /// sweep never died, so it keeps its switch and resources (entity_model.md
    /// §7c, Settling). Callers have already installed the new state, so this
    /// reads the latch rather than [`Self::npc_death_has_settled`].
    fn clear_npc_death_latch(&mut self, id: EntityId) {
        let settled = self
            .get_component::<HealthComponent>(id)
            .map_or(true, |health| health.death_handled);
        if settled {
            self.reset_npc_equipment_weapons(id);
        }
        if let Ok(super::ComponentValue::Health(health)) =
            self.get_component_value_mut(id, ComponentKind::Health)
        {
            health.death_handled = false;
            health.pending_kill_credit = None;
            health.contributor_ledger = Default::default();
        }
    }

    pub fn take_npc_life_state_entries(&mut self) -> Vec<NpcLifeStateEntry> {
        std::mem::take(&mut self.npc_lifecycle.entries)
    }

    pub(crate) fn record_stateless_npc_zero_crossing(&mut self, id: EntityId) {
        if self.npc_life_state_id(id).is_none() && self.is_npc(id) {
            self.record_npc_death_order(id);
        }
    }

    fn record_npc_death_order(&mut self, id: EntityId) {
        self.npc_lifecycle.next_order += 1;
        self.npc_lifecycle
            .dead_order
            .insert(id, self.npc_lifecycle.next_order);
    }

    pub fn take_npc_death_order(&mut self) -> HashMap<EntityId, u64> {
        std::mem::take(&mut self.npc_lifecycle.dead_order)
    }

    pub fn set_keep_corpse(&mut self, id: EntityId) {
        self.npc_lifecycle.exempt.insert(id);
    }

    pub fn keep_corpse(&self, id: EntityId) -> bool {
        self.npc_lifecycle.exempt.contains(&id)
    }

    pub fn is_leaving_frame(&self, id: EntityId) -> bool {
        self.get_component::<DeferredEffectComponent>(id)
            .is_ok_and(|effects| effects.inert)
    }

    pub fn take_counted_corpses(&mut self) -> Vec<EntityId> {
        std::mem::take(&mut self.npc_lifecycle.corpses)
    }

    pub fn store_counted_corpses(&mut self, corpses: Vec<EntityId>) {
        self.npc_lifecycle.corpses = corpses;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn counted_corpse_count(&self) -> usize {
        self.npc_lifecycle.corpses.len()
    }

    pub fn set_map_corpse_budget(&mut self, budget: Option<u32>) {
        self.npc_lifecycle.map_budget = budget;
    }

    pub fn set_default_npc_life_states(&mut self, states: Option<LifeStatesDescriptor>) {
        self.npc_lifecycle.default_states = states;
    }

    pub fn set_mod_corpse_budget(&mut self, budget: Option<u32>) {
        self.npc_lifecycle.mod_budget = budget;
    }

    pub fn corpse_budget(&mut self, default: u32, ceiling: u32) -> usize {
        let budget = self
            .npc_lifecycle
            .map_budget
            .or(self.npc_lifecycle.mod_budget)
            .unwrap_or(default);
        if budget > ceiling && !self.npc_lifecycle.warned_budget {
            log::warn!(
                "[LifeState] corpse budget {budget} exceeds engine ceiling {ceiling}; clamping"
            );
            self.npc_lifecycle.warned_budget = true;
        }
        budget.min(ceiling) as usize
    }

    fn npc_descriptor_label(&self, id: EntityId) -> String {
        self.get_component::<DescriptorProvenance>(id).map_or_else(
            |_| "<unknown NPC>".to_owned(),
            |provenance| provenance.canonical_name.clone(),
        )
    }

    pub fn warn_undeclared_npc_death(&mut self, id: EntityId) {
        let descriptor = self.npc_descriptor_label(id);
        if self
            .npc_lifecycle
            .undeclared_death
            .insert(descriptor.clone())
        {
            log::warn!(
                "[LifeState] descriptor `{descriptor}` removed at zero health without a corpse life state"
            );
        }
    }

    pub fn would_refuse_stateless_revive(&self, id: EntityId, value: f32) -> bool {
        if self.npc_life_state_id(id).is_some()
            || !self.is_npc(id)
            || value.is_nan()
            || !self
                .get_component::<HealthComponent>(id)
                .is_ok_and(|health| {
                    is_depleted(health)
                        && health.death_handled
                        && value.clamp(0.0, health.max) > 0.0
                })
        {
            return false;
        }
        true
    }

    pub fn refuses_stateless_revive(&mut self, id: EntityId, value: f32) -> bool {
        if !self.would_refuse_stateless_revive(id, value) {
            return false;
        }
        let descriptor = self.npc_descriptor_label(id);
        if self.npc_lifecycle.refused_revive.insert(descriptor.clone()) {
            log::warn!(
                "[LifeState] descriptor `{descriptor}` cannot revive a settled NPC without life states"
            );
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use postretro_foundation::data_descriptors::HealthDescriptor;

    use super::*;
    use crate::components::brain::BrainComponent;
    use crate::data_descriptors::{BehaviorGraphDescriptor, BehaviorGraphEnvelope};
    use crate::registry::{NpcEquipmentItems, NpcEquipmentSpawn, NpcEquipmentSwitchPhase};
    use crate::registry::{NpcWeaponOperation, Transform};

    fn life_states() -> LifeStatesDescriptor {
        let profile = |body: NpcBody| NpcLifeStateProfile {
            body,
            ..Default::default()
        };
        LifeStatesDescriptor {
            initial: "living".into(),
            states: BTreeMap::new(),
            rejoin: BTreeMap::new(),
            npc_states: Arc::new(BTreeMap::from([
                ("living".into(), profile(NpcBody::Living)),
                ("down".into(), profile(NpcBody::Down)),
                ("corpse".into(), profile(NpcBody::Corpse)),
            ])),
            state_ids: Arc::new(BTreeMap::from([
                ("living".into(), 0),
                ("down".into(), 1),
                ("corpse".into(), 2),
            ])),
            table_revision: 1,
        }
    }

    /// An NPC with life states, mid-lower from `rifle` to `pistol`.
    fn switching_npc(health: bool) -> (EntityRegistry, EntityId) {
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        let graph = BehaviorGraphDescriptor {
            envelope: BehaviorGraphEnvelope {
                initial: "rest".into(),
                activities: BTreeMap::new(),
                transitions: BTreeMap::new(),
                rest_exits: BTreeMap::new(),
            },
            candidate_filter: None,
            retaliation: None,
            patrol: None,
            attacks: BTreeMap::new(),
            engagement_radius: None,
            move_speed: 0.0,
            ai: Default::default(),
        };
        registry
            .set_component(id, BrainComponent::from_graph(&graph))
            .unwrap();
        if health {
            let health = HealthComponent::from_descriptor(&HealthDescriptor {
                max: 50.0,
                hitbox: None,
                zone_multipliers: Default::default(),
                ..Default::default()
            });
            registry.set_component(id, health).unwrap();
        }
        registry.bind_npc_life_states(id, Some(&life_states()), None);
        registry
            .install_npc_equipment(
                id,
                NpcEquipmentItems {
                    carried_weapons: vec!["rifle".into(), "pistol".into()],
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
        assert!(registry.begin_npc_equipment_switch(id, "pistol", None));
        (registry, id)
    }

    /// `queued` is what the registry still owes the controller: the switch's
    /// lower on the first check, nothing new (no cancel) after that.
    fn assert_switch_kept(
        registry: &mut EntityRegistry,
        id: EntityId,
        queued: &[NpcWeaponOperation],
    ) {
        let equipment = registry.npc_equipment(id).unwrap();
        assert_eq!(equipment.life_revision(), 0, "weapon resources stay");
        assert_eq!(
            equipment.switch().map(|switch| switch.phase),
            Some(NpcEquipmentSwitchPhase::Lowering)
        );
        assert_eq!(equipment.switch_target(), Some("pistol"));
        let mut operations = registry.take_npc_weapon_operations(id);
        assert_eq!(operations, queued, "the exit queues no cancel");
        operations.clear();
        registry.restore_npc_weapon_operations(id, operations);
    }

    fn assert_weapons_reset(registry: &mut EntityRegistry, id: EntityId) {
        let equipment = registry.npc_equipment(id).unwrap();
        assert_eq!(equipment.life_revision(), 1, "a raised corpse is fresh");
        assert!(!equipment.switching());
        assert_eq!(equipment.items().wielded_weapon.as_deref(), Some("rifle"));
        assert!(registry.take_npc_weapon_operations(id).is_empty());
    }

    #[test]
    fn a_reload_that_makes_a_downed_state_living_hands_the_brain_its_mesh_back() {
        let (mut registry, id) = switching_npc(true);
        assert!(registry.enter_npc_life_state(id, "down"));
        let owes_redraw = |registry: &EntityRegistry| {
            let brain = registry.get_component::<BrainComponent>(id).unwrap();
            brain.clip_clock.redraw
        };
        registry.bind_npc_life_states(id, Some(&life_states()), Some("down"));
        assert!(!owes_redraw(&registry), "still down");

        let mut living = life_states();
        let states = Arc::make_mut(&mut living.npc_states);
        states.get_mut("down").unwrap().body = NpcBody::Living;
        registry.bind_npc_life_states(id, Some(&living), Some("down"));
        assert_eq!(registry.npc_body(id), NpcBody::Living);
        assert!(owes_redraw(&registry), "the brain runs again");
    }

    // Regression: a corpse left before its death sweep lost its switch and weapons.
    #[test]
    fn npc_life_state_unsettled_corpse_exit_keeps_switch_and_weapon_resources() {
        let (mut registry, id) = switching_npc(true);
        assert!(registry.enter_npc_life_state(id, "corpse"));
        assert!(!registry.npc_death_has_settled(id));
        assert!(registry.enter_npc_life_state(id, "down"));
        let lower = NpcWeaponOperation::BeginLower {
            origin: "rifle".into(),
        };
        assert_switch_kept(&mut registry, id, &[lower]);

        assert!(registry.enter_npc_life_state(id, "corpse"));
        assert!(registry.enter_npc_life_state(id, "living"));
        assert_switch_kept(&mut registry, id, &[]);
    }

    #[test]
    fn npc_life_state_settled_corpse_exit_resets_weapons_and_cancels_switch() {
        let (mut registry, id) = switching_npc(true);
        assert!(registry.enter_npc_life_state(id, "corpse"));
        // Stands in for the death sweep, the latch's only production writer.
        let mut health = registry
            .get_component::<HealthComponent>(id)
            .unwrap()
            .clone();
        health.death_handled = true;
        registry.set_component(id, health).unwrap();
        assert!(registry.npc_death_has_settled(id));
        assert!(registry.enter_npc_life_state(id, "living"));
        assert_weapons_reset(&mut registry, id);
        assert!(
            !registry
                .get_component::<HealthComponent>(id)
                .unwrap()
                .death_handled
        );

        let (mut registry, id) = switching_npc(false);
        assert!(registry.enter_npc_life_state(id, "corpse"));
        assert!(registry.npc_death_has_settled(id), "no Health, no latch");
        assert!(registry.enter_npc_life_state(id, "down"));
        assert_weapons_reset(&mut registry, id);
    }
}
