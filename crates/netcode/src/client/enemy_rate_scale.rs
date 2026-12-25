// The rate scale a host AI enemy's clip plays at, drawn with the state it came
// with.
// See: context/lib/networking.md §Time sync (Enemy animation)

use std::collections::HashMap;

use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_net::wire::{NetworkId, WireMeshAnimationState};

use super::ClientReplication;

/// Each enemy's newest host state that presentation has reached.
#[derive(Debug, Default)]
pub(super) struct PresentedEnemyStates(HashMap<NetworkId, WireMeshAnimationState>);

impl PresentedEnemyStates {
    pub(super) fn note(&mut self, network_id: NetworkId, state: WireMeshAnimationState) {
        self.0.insert(network_id, state);
    }

    pub(super) fn forget(&mut self, network_id: NetworkId) {
        self.0.remove(&network_id);
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl ClientReplication {
    /// Play `entity_id`'s clip at the scale its presented state came with. A mesh
    /// that draws another state, one the presented state could not enter, keeps
    /// its own. Entering a state resets the scale, so call after the state
    /// applies, each frame. An out-of-range or non-finite scale is clamped.
    pub(super) fn present_enemy_rate_scale(
        &self,
        registry: &mut EntityRegistry,
        network_id: NetworkId,
        entity_id: EntityId,
        frame_anim_time: f64,
    ) {
        let Some(presented) = self
            .enemy_presentation
            .presented_states()
            .0
            .get(&network_id)
        else {
            return;
        };
        let changes = registry
            .get_component::<MeshComponent>(entity_id)
            .ok()
            .and_then(|mesh| mesh.animation.as_ref())
            .is_some_and(|animation| {
                animation.current_state == presented.current_state
                    && animation.rate_scale_needs_update(presented.rate_scale)
            });
        if !changes {
            return;
        }
        let Ok(mut mesh) = registry.get_component::<MeshComponent>(entity_id).cloned() else {
            return;
        };
        let Some(animation) = mesh.animation.as_mut() else {
            return;
        };
        animation.set_rate_scale(presented.rate_scale, frame_anim_time);
        let _ = registry.set_component(entity_id, mesh);
    }
}
