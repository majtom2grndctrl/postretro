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
        deferred_effect::DeferredEffectComponent,
        health::{HealthComponent, is_depleted},
    },
    provenance::DescriptorProvenance,
};

struct DeclaredNpcLifeState {
    ids: Arc<BTreeMap<String, u8>>,
    profiles: Arc<BTreeMap<String, NpcLifeStateProfile>>,
    current: u8,
    profile: NpcLifeStateProfile,
}

#[derive(Debug, PartialEq, Eq)]
pub struct NpcLifeStateEntry {
    pub state: String,
    pub tags: Vec<String>,
}

#[derive(Default)]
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
        true
    }

    fn clear_npc_death_latch(&mut self, id: EntityId) {
        self.reset_npc_equipment_weapons(id);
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

    pub fn refuses_stateless_revive(&mut self, id: EntityId, value: f32) -> bool {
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
        let descriptor = self.npc_descriptor_label(id);
        if self.npc_lifecycle.refused_revive.insert(descriptor.clone()) {
            log::warn!(
                "[LifeState] descriptor `{descriptor}` cannot revive a settled NPC without life states"
            );
        }
        true
    }
}
