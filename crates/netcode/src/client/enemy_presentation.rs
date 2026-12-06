// Host AI enemies on the render tick: their animation states apply when the
// render tick reaches the server tick that selected them, and their removal
// presents when the render tick reaches their tombstone.
// See: context/lib/networking.md §Time sync (Remote entities live on the render
// tick: Enemy animation, Enemy removal)

use std::collections::{HashMap, HashSet, VecDeque};

use postretro_entities::{ComponentKind, EntityId, EntityRegistry};
use postretro_net::wire::NetworkId;

use super::ClientReplication;

/// Host states queued per enemy. Snapshots outpace presentation by the
/// interpolation delay, and a resend of the newest queued state is not queued
/// again, so the bound is reached only when the delay overruns; the oldest
/// state, superseded by the rest, is dropped first.
const MAX_QUEUED_ENEMY_STATES: usize = 16;

/// One host animation state awaiting presentation.
#[derive(Debug, Clone, PartialEq, Eq)]
struct QueuedState {
    server_tick: u32,
    state: String,
}

/// Per-enemy queue, in server-tick order.
#[derive(Debug, Default)]
struct StateQueue(VecDeque<QueuedState>);

impl StateQueue {
    fn queue(&mut self, server_tick: u32, state: &str) {
        let queue = &mut self.0;
        // Accepted snapshot ticks only advance; one at or before the newest
        // queued tick supersedes it.
        while queue
            .back()
            .is_some_and(|queued| queued.server_tick >= server_tick)
        {
            queue.pop_back();
        }
        // The host resends an unchanged state with every delta; the earliest
        // tick naming it is when it began.
        if queue.back().is_some_and(|queued| queued.state == state) {
            return;
        }
        if queue.len() == MAX_QUEUED_ENEMY_STATES {
            queue.pop_front();
        }
        queue.push_back(QueuedState {
            server_tick,
            state: state.to_string(),
        });
    }

    /// The newest state the presentation has reached, dropping it and every
    /// older one it supersedes: a pain and a death due on one frame apply only
    /// the death. `None` releases the whole queue (no render tick yet).
    fn take_due(&mut self, presented_tick: Option<f64>) -> Option<String> {
        let mut due = None;
        while let Some(queued) = self.0.front() {
            if presented_tick.is_some_and(|tick| f64::from(queued.server_tick) > tick) {
                break;
            }
            due = self.0.pop_front().map(|queued| queued.state);
        }
        due
    }
}

/// Host AI enemy presentation timing, cleared by both replication resets.
#[derive(Debug, Default)]
pub(crate) struct EnemyPresentation {
    /// Remote entities materialized from a behavior-bearing descriptor.
    ai_enemies: HashSet<NetworkId>,
    queues: HashMap<NetworkId, StateQueue>,
    /// Tombstoned enemies drawn until the render tick reaches the tombstone's
    /// tick, keyed to that tick.
    retiring: HashMap<NetworkId, u32>,
}

impl EnemyPresentation {
    pub(crate) fn clear(&mut self) {
        self.ai_enemies.clear();
        self.queues.clear();
        self.retiring.clear();
    }

    fn forget(&mut self, network_id: NetworkId) {
        self.ai_enemies.remove(&network_id);
        self.queues.remove(&network_id);
        self.retiring.remove(&network_id);
    }

    /// Entries held, for the resource-bound tests.
    #[cfg(test)]
    pub(crate) fn len(&self) -> (usize, usize, usize) {
        (
            self.ai_enemies.len(),
            self.queues.len(),
            self.retiring.len(),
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
        state: &str,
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
    pub(crate) fn defer_initial_enemy_state(&mut self, network_id: NetworkId, state: &str) -> bool {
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
        super::apply_mesh_animation_state(registry, entity_id, &state, true);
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

    /// A host enemy's tombstone: acked on receipt by the caller. The enemy stays
    /// drawn, presentation only, until the render tick reaches `server_tick`:
    /// shots stop intersecting it now, including its tagged mesh hit zones. Returns `true`
    /// when the removal is deferred.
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
