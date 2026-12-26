// Host AI enemies on the render tick: their animation states, each with the rate
// scale it plays at (`enemy_rate_scale.rs`), and equipment
// redraws apply when the render tick reaches the server tick that selected
// them, and their removal presents when the render tick reaches their tombstone.
// See: context/lib/networking.md §Time sync (Remote entities live on the render
// tick: Enemy animation, Enemy removal)

use std::borrow::Borrow;
use std::collections::{HashMap, HashSet, VecDeque};

use postretro_entities::{ComponentKind, EntityId, EntityRegistry};
use postretro_net::wire::{NetworkId, WireMeshAnimationState, WireNpcEquipment};

use super::ClientReplication;
use super::enemy_rate_scale::PresentedEnemyStates;

/// Host values queued per enemy. Snapshots outpace presentation by the
/// interpolation delay, and a resend of the newest queued value is not queued
/// again, so the bound is reached only when the delay overruns; the oldest
/// value, superseded by the rest, is dropped first.
const MAX_QUEUED_ENEMY_STATES: usize = 16;

/// One host value awaiting presentation.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Queued<T> {
    server_tick: u32,
    value: T,
}

/// Per-enemy queue, in server-tick order.
#[derive(Debug)]
struct TickQueue<T>(VecDeque<Queued<T>>);

impl<T> Default for TickQueue<T> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<T> TickQueue<T> {
    fn queue<Q>(&mut self, server_tick: u32, value: &Q)
    where
        Q: ?Sized + PartialEq + ToOwned<Owned = T>,
        T: Borrow<Q>,
    {
        let queue = &mut self.0;
        // Accepted snapshot ticks only advance; one at or before the newest
        // queued tick supersedes it.
        while queue
            .back()
            .is_some_and(|queued| queued.server_tick >= server_tick)
        {
            queue.pop_back();
        }
        // The host resends an unchanged value with every delta; the earliest
        // tick naming it is when it began.
        if queue
            .back()
            .is_some_and(|queued| value == queued.value.borrow())
        {
            return;
        }
        if queue.len() == MAX_QUEUED_ENEMY_STATES {
            queue.pop_front();
        }
        queue.push_back(Queued {
            server_tick,
            value: value.to_owned(),
        });
    }

    /// The newest value the presentation has reached, dropping it and every
    /// older one it supersedes: a pain and a death due on one frame apply only
    /// the death. `None` releases the whole queue (no render tick yet).
    fn take_due(&mut self, presented_tick: Option<f64>) -> Option<T> {
        let mut due = None;
        while let Some(queued) = self.0.front() {
            if presented_tick.is_some_and(|tick| f64::from(queued.server_tick) > tick) {
                break;
            }
            due = self.0.pop_front().map(|queued| queued.value);
        }
        due
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// An NPC's carried identities as the wire gives them: `None` is an NPC without
/// an `equipment` block.
type NpcEquipmentIdentities = Option<WireNpcEquipment>;

/// An equipment change the render tick reached, for the descriptor-aware caller
/// to redraw.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DueNpcEquipment {
    pub(crate) network_id: NetworkId,
    pub(crate) entity_id: EntityId,
    pub(crate) equipment: NpcEquipmentIdentities,
}

/// Host AI enemy presentation timing. Both replication resets clear all of it
/// but the render tick.
#[derive(Debug, Default)]
pub(crate) struct EnemyPresentation {
    /// Remote entities materialized from a behavior-bearing descriptor.
    ai_enemies: HashSet<NetworkId>,
    queues: HashMap<NetworkId, TickQueue<WireMeshAnimationState>>,
    presented: PresentedEnemyStates,
    /// Equipment changes to complete NPC presentations; an entry leaves once
    /// its queue drains.
    equipment: HashMap<NetworkId, TickQueue<NpcEquipmentIdentities>>,
    /// Tombstoned enemies drawn until the render tick reaches the tombstone's
    /// tick, keyed to that tick.
    retiring: HashMap<NetworkId, u32>,
    /// The render tick remote sampling last reached; `None` until the render
    /// clock names one. The equipment redraw needs the descriptor table, which
    /// sampling lacks, so it runs apart and reads this. Time sync survives a
    /// reset, so this does too.
    presented_tick: Option<f64>,
}

impl EnemyPresentation {
    pub(crate) fn clear(&mut self) {
        self.ai_enemies.clear();
        self.queues.clear();
        self.presented.clear();
        self.equipment.clear();
        self.retiring.clear();
    }

    fn forget(&mut self, network_id: NetworkId) {
        self.ai_enemies.remove(&network_id);
        self.queues.remove(&network_id);
        self.presented.forget(network_id);
        self.equipment.remove(&network_id);
        self.retiring.remove(&network_id);
    }

    /// Queue a complete NPC's equipment change with its snapshot's server tick.
    pub(super) fn queue_equipment(
        &mut self,
        network_id: NetworkId,
        server_tick: u32,
        equipment: &NpcEquipmentIdentities,
    ) {
        self.equipment
            .entry(network_id)
            .or_default()
            .queue(server_tick, equipment);
    }

    pub(super) fn presented_states(&self) -> &PresentedEnemyStates {
        &self.presented
    }

    /// Entries held, for the resource-bound tests.
    #[cfg(test)]
    pub(crate) fn len(&self) -> (usize, usize, usize, usize) {
        (
            self.ai_enemies.len(),
            self.queues.len(),
            self.retiring.len(),
            self.equipment.len(),
        )
    }
}

impl ClientReplication {
    /// Record whether a materialized remote entity is a host AI enemy: its
    /// animation states and removal then wait for the render tick.
    pub(crate) fn cache_remote_ai_enemy(&mut self, network_id: NetworkId, ai_enemy: bool) {
        if ai_enemy {
            self.enemy_presentation.ai_enemies.insert(network_id);
        } else {
            self.enemy_presentation.ai_enemies.remove(&network_id);
        }
    }

    pub(super) fn is_ai_enemy(&self, network_id: NetworkId) -> bool {
        self.enemy_presentation.ai_enemies.contains(&network_id)
            && self.local_pawn != Some(network_id)
    }

    /// Queue a host enemy's state with the server tick that selected it.
    /// Returns `false` for any other entity, which applies its state on receipt.
    pub(super) fn queue_enemy_state(
        &mut self,
        network_id: NetworkId,
        server_tick: u32,
        state: &WireMeshAnimationState,
    ) -> bool {
        if !self.is_ai_enemy(network_id) {
            return false;
        }
        self.enemy_presentation
            .queues
            .entry(network_id)
            .or_default()
            .queue(server_tick, state);
        true
    }

    /// An enemy's first state, from its materialization. Inside the opening
    /// window it applies on the mapping frame; a gated enemy's waits for its
    /// emergence. Returns `true` when it was queued rather than applied.
    pub(crate) fn defer_initial_enemy_state(
        &mut self,
        network_id: NetworkId,
        state: &WireMeshAnimationState,
    ) -> bool {
        // A late materialization (a retry after the descriptor table arrived)
        // carries the current record's state, already queued at its own tick.
        if self.enemy_presentation.queues.contains_key(&network_id) {
            return true;
        }
        let Some(first_sample_tick) = self.presentation_gate.hidden_until(network_id) else {
            return false;
        };
        self.queue_enemy_state(network_id, first_sample_tick, state)
    }

    /// Record a first state the caller applied at once, so an enemy already
    /// under a scale when it is mapped plays at it from its first frame.
    pub(crate) fn note_applied_enemy_state(
        &mut self,
        network_id: NetworkId,
        state: &WireMeshAnimationState,
    ) {
        if self.is_ai_enemy(network_id) {
            self.enemy_presentation
                .presented
                .note(network_id, state.clone());
        }
    }

    /// Apply the newest queued state the render tick has reached.
    pub(super) fn apply_due_enemy_state(
        &mut self,
        registry: &mut EntityRegistry,
        network_id: NetworkId,
        entity_id: EntityId,
        presented_tick: Option<f64>,
    ) {
        let Some(state) = self
            .enemy_presentation
            .queues
            .get_mut(&network_id)
            .and_then(|queue| queue.take_due(presented_tick))
        else {
            return;
        };
        super::apply_mesh_animation_state(registry, entity_id, &state.current_state, true);
        self.enemy_presentation.presented.note(network_id, state);
    }

    /// Before the render clock names a tick: every queued enemy state applies.
    pub(crate) fn apply_all_enemy_states(&mut self, registry: &mut EntityRegistry) {
        let due: Vec<(NetworkId, EntityId)> = self
            .enemy_presentation
            .queues
            .keys()
            .filter_map(|network_id| Some((*network_id, *self.map.get(network_id)?)))
            .collect();
        for (network_id, entity_id) in due {
            self.apply_due_enemy_state(registry, network_id, entity_id, None);
        }
    }

    /// The render tick remote sampling reached this frame, or `None` while the
    /// render clock names none.
    pub(crate) fn note_presented_tick(&mut self, presented_tick: Option<f64>) {
        self.enemy_presentation.presented_tick = presented_tick;
    }

    /// The render tick remotes were last drawn at.
    pub(super) fn presented_tick(&self) -> Option<f64> {
        self.enemy_presentation.presented_tick
    }

    /// Take the newest equipment change per NPC that the render tick has
    /// reached; before the render clock names a tick, every queued change.
    pub(crate) fn take_due_npc_equipment(&mut self) -> Vec<DueNpcEquipment> {
        let presentation = &mut self.enemy_presentation;
        let presented_tick = presentation.presented_tick;
        let map = &self.map;
        let mut due = Vec::new();
        presentation.equipment.retain(|network_id, queue| {
            if let Some(equipment) = queue.take_due(presented_tick)
                && let Some(&entity_id) = map.get(network_id)
            {
                due.push(DueNpcEquipment {
                    network_id: *network_id,
                    entity_id,
                    equipment,
                });
            }
            !queue.is_empty()
        });
        due
    }

    /// A new presentation draws the current identities at once, so nothing
    /// queued before it redraws afterwards.
    pub(crate) fn drop_queued_npc_equipment(&mut self, network_id: NetworkId) {
        self.enemy_presentation.equipment.remove(&network_id);
    }

    /// A host enemy's tombstone: acked on receipt by the caller. The enemy stays
    /// drawn, presentation only, until the render tick reaches `server_tick`:
    /// shots stop intersecting it now, including its tagged mesh hit zones, and it
    /// takes up no space. Returns `true` when the removal is deferred.
    pub(super) fn tombstone_enemy(
        &mut self,
        registry: &mut EntityRegistry,
        network_id: NetworkId,
        server_tick: u32,
    ) -> bool {
        if !self.is_ai_enemy(network_id) {
            return false;
        }
        let Some(&entity_id) = self.map.get(&network_id) else {
            return false;
        };
        registry.set_replicated_rays_pass(entity_id, true);
        self.taken_up_space.forget(network_id);
        let _ = registry.remove_component_kind(entity_id, ComponentKind::HitVolume);
        self.enemy_presentation
            .retiring
            .entry(network_id)
            .or_insert(server_tick);
        true
    }

    /// Remove every retiring enemy whose tombstone tick the render tick has
    /// reached.
    pub(super) fn remove_due_enemies(&mut self, registry: &mut EntityRegistry, render_tick: f64) {
        if self.enemy_presentation.retiring.is_empty() {
            return;
        }
        let due: Vec<NetworkId> = self
            .enemy_presentation
            .retiring
            .iter()
            .filter(|(_, tick)| render_tick >= f64::from(**tick))
            .map(|(network_id, _)| *network_id)
            .collect();
        for network_id in due {
            self.enemy_presentation.retiring.remove(&network_id);
            self.apply_despawn_now(registry, network_id);
        }
    }

    /// Drop a cleared identity's enemy state, so nothing queued before a
    /// despawn applies afterwards.
    pub(super) fn forget_enemy(&mut self, network_id: NetworkId) {
        self.enemy_presentation.forget(network_id);
    }
}
