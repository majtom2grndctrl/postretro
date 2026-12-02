// A remote player's projectile on the client seat: its blend from the shooter's
// launch point onto its sampled flight, kept with its presentation state.
// See: context/lib/networking.md §Time sync (Remote entities live on the render tick)

use glam::Vec3;
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_net::wire::{NetworkId, WireProjectilePresentation};

use super::ClientReplication;
use super::presentation_gate::GateVerdict;
use crate::descriptor_class::{ReplicatedDescriptorClass, decode_replicated_descriptor_class};
use crate::emergence_blend::{self, EmergenceBlend, LaunchShooter, OffsetSeat};

/// A mapped projectile's presentation state: its frozen visual facts and its
/// emergence blend, which ends with this state.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ProjectilePresentationState {
    pub(crate) facts: WireProjectilePresentation,
    emergence: ClientEmergence,
}

impl ProjectilePresentationState {
    pub(crate) fn new(facts: WireProjectilePresentation) -> Self {
        Self {
            facts,
            emergence: ClientEmergence::Unemerged,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum ClientEmergence {
    /// Not yet drawn.
    Unemerged,
    /// The gate let it emerge this frame; the seed pass decides its blend.
    Emerging { first_sample_tick: u32 },
    /// Seeded; the offset is non-zero until it converges or the shot ends.
    Active {
        entity: EntityId,
        blend: EmergenceBlend,
    },
    /// No blend, or one that already ended.
    Done,
}

impl ClientReplication {
    /// Record or refresh `network_id`'s visual facts, keeping its blend.
    pub(super) fn retain_projectile_facts(
        &mut self,
        network_id: NetworkId,
        facts: WireProjectilePresentation,
    ) {
        self.projectile_presentations
            .entry(network_id)
            .and_modify(|state| state.facts = facts)
            .or_insert_with(|| ProjectilePresentationState::new(facts));
    }

    /// Drop `network_id`'s presentation state. A blend still running ends its
    /// registry offset at the next flush, which every caller's apply or
    /// sampling pass reaches before a draw.
    pub(super) fn drop_projectile_presentation(&mut self, network_id: NetworkId) {
        if let Some(ProjectilePresentationState {
            emergence: ClientEmergence::Active { entity, .. },
            ..
        }) = self.projectile_presentations.remove(&network_id)
        {
            self.ended_emergence.push(entity);
        }
    }

    /// Zero the offset of every blend whose state was dropped.
    pub(super) fn flush_ended_emergence(&mut self, registry: &mut EntityRegistry) {
        for entity in self.ended_emergence.drain(..) {
            emergence_blend::end(registry, entity);
        }
    }

    /// End `network_id`'s blend now: its flight retired.
    pub(super) fn end_emergence(&mut self, registry: &mut EntityRegistry, network_id: NetworkId) {
        let Some(state) = self.projectile_presentations.get_mut(&network_id) else {
            return;
        };
        if let ClientEmergence::Active { entity, .. } = state.emergence {
            emergence_blend::end(registry, entity);
        }
        state.emergence = ClientEmergence::Done;
    }

    /// The gate's verdict for a projectile this frame. Only a gated emergence
    /// can seed a blend; one drawn from its mapping frame (the opening window)
    /// never does.
    pub(super) fn note_emergence_verdict(
        &mut self,
        network_id: NetworkId,
        verdict: GateVerdict,
        first_sample_tick: Option<u32>,
    ) {
        let Some(state) = self.projectile_presentations.get_mut(&network_id) else {
            return;
        };
        if !matches!(state.emergence, ClientEmergence::Unemerged) {
            return;
        }
        state.emergence = match (verdict, first_sample_tick) {
            (GateVerdict::Emerge, Some(first_sample_tick)) => {
                ClientEmergence::Emerging { first_sample_tick }
            }
            (GateVerdict::Present, _) | (GateVerdict::Emerge, None) => ClientEmergence::Done,
            (GateVerdict::Hidden | GateVerdict::Deferred, _) => ClientEmergence::Unemerged,
        };
    }

    /// A sampling pass begins: an emergence the last seed pass never saw seeds
    /// nothing.
    pub(super) fn expire_unseeded_emergence(&mut self) {
        for state in self.projectile_presentations.values_mut() {
            if matches!(state.emergence, ClientEmergence::Emerging { .. }) {
                state.emergence = ClientEmergence::Done;
            }
        }
    }

    /// Seed this frame's emerging remote player shots and advance every running
    /// blend. Runs after sampling and the avatar pose-input pass, so the
    /// shooter's pose, stance and aim are the ones drawn this frame.
    pub(crate) fn seed_emergence_offsets(
        &mut self,
        registry: &mut EntityRegistry,
        launch_point: &mut dyn FnMut(&EntityRegistry, LaunchShooter) -> Option<Vec3>,
    ) {
        self.flush_ended_emergence(registry);
        let mut pending = std::mem::take(&mut self.emergence_pending);
        pending.extend(
            self.projectile_presentations
                .iter()
                .filter(|(_, state)| {
                    matches!(
                        state.emergence,
                        ClientEmergence::Emerging { .. } | ClientEmergence::Active { .. }
                    )
                })
                .map(|(&network_id, _)| network_id),
        );
        for network_id in pending.drain(..) {
            let Some(state) = self.projectile_presentations.get(&network_id).copied() else {
                continue;
            };
            let next = match state.emergence {
                ClientEmergence::Emerging { first_sample_tick } => self
                    .seed_emergence(
                        registry,
                        network_id,
                        state.facts,
                        first_sample_tick,
                        launch_point,
                    )
                    .unwrap_or(ClientEmergence::Done),
                ClientEmergence::Active { entity, mut blend } => {
                    self.advance_emergence(registry, network_id, entity, &mut blend)
                }
                ClientEmergence::Unemerged | ClientEmergence::Done => continue,
            };
            if let Some(state) = self.projectile_presentations.get_mut(&network_id) {
                state.emergence = next;
            }
        }
        self.emergence_pending = pending;
    }

    fn seed_emergence(
        &self,
        registry: &mut EntityRegistry,
        network_id: NetworkId,
        facts: WireProjectilePresentation,
        first_sample_tick: u32,
        launch_point: &mut dyn FnMut(&EntityRegistry, LaunchShooter) -> Option<Vec3>,
    ) -> Option<ClientEmergence> {
        let entity = *self.map.get(&network_id)?;
        if !registry.presentation().draws(entity) {
            return None;
        }
        let shooter_id = NetworkId(facts.shot_id?.pawn);
        if self.local_pawn == Some(shooter_id) {
            return None;
        }
        let shooter = *self.map.get(&shooter_id)?;
        let is_player = self
            .remote_entity_classes
            .get(&shooter_id)
            .is_some_and(|class| {
                matches!(
                    decode_replicated_descriptor_class(class),
                    ReplicatedDescriptorClass::Pawn(_)
                )
            });
        if !is_player || !registry.presentation().draws(shooter) {
            return None;
        }
        // Drawn this frame: its presented pose, eye height and state tick.
        let eye_height = *self.presented_eye_heights.get(&shooter_id)?;
        let drawn_tick = *self.presented_state_ticks.get(&shooter_id)?;
        let drawn_generation = self
            .interp
            .teleport_generation_at_or_before(shooter_id, drawn_tick.floor() as u32);
        let fire_generation = self
            .interp
            .teleport_generation_at_or_before(shooter_id, first_sample_tick);
        if drawn_generation != fire_generation {
            return None;
        }
        let ((older_tick, older), (newer_tick, newer)) = self
            .interp
            .first_two_positions_from(network_id, first_sample_tick)?;
        let seconds = newer_tick.wrapping_sub(older_tick) as f32 * crate::SERVER_TICK_MICROS as f32
            / 1_000_000.0;
        let travel = newer - older;
        if seconds <= 0.0 {
            return None;
        }
        let speed = travel.length() / seconds;
        let s0 = registry.get_component::<Transform>(entity).ok()?.position;
        let launch = launch_point(
            registry,
            LaunchShooter {
                entity: shooter,
                eye_height,
            },
        )?;
        let mut blend = EmergenceBlend::plan(launch, s0, travel, speed)?;
        let contact = self.contact_plane_travel(network_id, &blend);
        blend.advance(s0, contact)?;
        emergence_blend::seed(registry, entity, &blend);
        Some(ClientEmergence::Active { entity, blend })
    }

    fn advance_emergence(
        &self,
        registry: &mut EntityRegistry,
        network_id: NetworkId,
        entity: EntityId,
        blend: &mut EmergenceBlend,
    ) -> ClientEmergence {
        let Ok(pose) = registry.get_component::<Transform>(entity) else {
            return ClientEmergence::Done;
        };
        let pose = pose.position;
        let contact = self.contact_plane_travel(network_id, blend);
        match blend.advance(pose, contact) {
            Some(offset) => {
                emergence_blend::write(registry, entity, OffsetSeat::Client, offset);
                ClientEmergence::Active {
                    entity,
                    blend: *blend,
                }
            }
            None => {
                emergence_blend::end(registry, entity);
                ClientEmergence::Done
            }
        }
    }

    /// The travel at which this flight reaches its known contact's clamp plane.
    fn contact_plane_travel(&self, network_id: NetworkId, blend: &EmergenceBlend) -> Option<f32> {
        let (point, direction) = self.flight_contact_plane(network_id)?;
        Some(blend.plane_travel(point, direction))
    }
}

#[cfg(test)]
impl ClientReplication {
    /// Whether `network_id`'s flight has a known contact: a matched cue.
    pub(crate) fn flight_contact_known(&self, network_id: NetworkId) -> bool {
        self.flight_contact_plane(network_id).is_some()
    }
}

#[cfg(test)]
#[path = "emergence_tests.rs"]
mod tests;
