// `impact.target.spawnParticles(effect)`: a throw here and the peers' copy.
// See: context/lib/scripting.md §2 (Impact-policy evaluation)

use postretro_entities::{SystemReactionCommand, ThrowSite};

use super::*;
use crate::emission::body_centre;

impl ImpactPolicyRuntime {
    /// Throw `effect` where the hit landed, else at the target's body centre,
    /// and queue the same throw for every peer. A target this hit has already
    /// despawned still stands until the frame's removal pass, so its centre is
    /// read either way round.
    pub(super) fn throw_at_hit(
        &self,
        registry: &mut EntityRegistry,
        dispatch: &ImpactDispatch,
        effect: String,
    ) {
        let point = match dispatch.point.filter(|point| point.is_finite()) {
            Some(point) => point,
            None if registry.exists(dispatch.target) => body_centre(registry, dispatch.target),
            None => {
                log::warn!("[Impact] target is gone; particle effect `{effect}` was skipped");
                return;
            }
        };
        let at = ThrowSite::Point {
            point,
            normal: dispatch.facing.normal,
            direction: dispatch.facing.direction,
        };
        registry.throw_named_effect(&effect, &at);
        self.ctx
            .system_commands
            .push_to_peers(SystemReactionCommand::SpawnParticles {
                audience: None,
                effect,
                at,
            });
    }
}
