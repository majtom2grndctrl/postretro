// Who takes up space, and where: the bodies one pawn or agent reads to keep the
// minimum distance. The distance and the velocity rule live in
// `postretro_physics::movement::body_spacing`.
// See: context/lib/movement.md §6 (Body spacing)

use glam::Vec3;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::{ComponentKind, EntityId, EntityRegistry, Transform};
use postretro_foundation::{Capability, PlayerMovementComponent};

use crate::movement::body_spacing::{BodyKind, BodySize, NearBodies, SpacedBody, player_size};
use crate::scripting_systems::health::is_quiescent;
use crate::sim::player_life::{is_player_pawn, pawn_capability};

/// Whether `entity` takes up space: a living NPC, or a player in play. In play
/// is the session-status sense (`scripting.md` §5): a declared life state
/// answers by its `occupancy` capability, any other pawn by its health. A
/// corpse, a downed player and an NPC held in an inventory do not.
pub fn takes_up_space(registry: &EntityRegistry, entity: EntityId) -> bool {
    if registry.is_inventory_owned(entity) {
        return false;
    }
    if is_player_pawn(registry, entity) {
        return pawn_capability(registry, entity, Capability::Occupancy)
            .unwrap_or_else(|| !is_quiescent(registry, entity));
    }
    registry.get_component::<AgentComponent>(entity).is_ok() && !is_quiescent(registry, entity)
}

/// The body `entity` takes up space with, where it stands now. `None` when it
/// takes up none.
pub fn spaced_body(registry: &EntityRegistry, entity: EntityId) -> Option<SpacedBody> {
    if !takes_up_space(registry, entity) {
        return None;
    }
    let centre = registry.get_component::<Transform>(entity).ok()?.position;
    if is_player_pawn(registry, entity) {
        let movement = registry
            .get_component::<PlayerMovementComponent>(entity)
            .ok()?;
        return Some(player_body(movement, centre));
    }
    let agent = registry.get_component::<AgentComponent>(entity).ok()?;
    Some(agent_body(agent, centre))
}

/// A player's body standing at `centre`.
pub fn player_body(movement: &PlayerMovementComponent, centre: Vec3) -> SpacedBody {
    SpacedBody {
        centre,
        size: player_size(movement),
        half_extent: movement.capsule.half_height + movement.capsule.radius,
    }
}

/// An agent's body standing at `centre`.
pub(crate) fn agent_body(agent: &AgentComponent, centre: Vec3) -> SpacedBody {
    SpacedBody {
        centre,
        size: agent_size(agent),
        half_extent: agent.half_height() + agent.radius,
    }
}

/// The room an agent needs.
pub fn agent_size(agent: &AgentComponent) -> BodySize {
    BodySize::npc(agent.radius).reaching(agent.authored_spacing_radius)
}

/// Every body that took up space at one moment. Host movement reads one taken
/// before any pawn moves, so no pawn sees another's write from the same tick.
#[derive(Debug, Default)]
pub struct BodySnapshot {
    bodies: Vec<(EntityId, SpacedBody)>,
}

impl BodySnapshot {
    /// Players and NPCs: what a player keeps its distance from.
    pub fn take(registry: &EntityRegistry) -> Self {
        let mut snapshot = Self::players(registry);
        snapshot.add(registry, ComponentKind::Agent, BodyKind::Npc);
        snapshot
    }

    /// Players alone: what an NPC keeps its distance from.
    pub fn players(registry: &EntityRegistry) -> Self {
        let mut snapshot = Self::default();
        snapshot.add(registry, ComponentKind::PlayerMovement, BodyKind::Player);
        snapshot
    }

    fn add(&mut self, registry: &EntityRegistry, component: ComponentKind, kind: BodyKind) {
        self.bodies.extend(
            registry
                .iter_with_kind(component)
                .filter_map(|(id, _)| Some((id, spaced_body(registry, id)?)))
                .filter(|(_, body)| body.size.kind == kind),
        );
    }

    /// The bodies near `entity`; none when it takes up no space itself.
    pub fn near(&self, entity: EntityId) -> NearBodies {
        self.bodies
            .iter()
            .find(|(id, _)| *id == entity)
            .map_or(NearBodies::EMPTY, |(_, body)| self.near_body(entity, body))
    }

    /// The bodies near `body`, which belongs to `entity`.
    pub(crate) fn near_body(&self, entity: EntityId, body: &SpacedBody) -> NearBodies {
        NearBodies::nearest(
            entity.to_raw().into(),
            body,
            self.bodies
                .iter()
                .map(|(id, body)| (id.to_raw().into(), *body)),
        )
    }
}
