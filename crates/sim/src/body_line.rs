// Any body's feet and eye: the line a strike reaches from, and the eye that
// sight and shots start at.
// See: context/lib/entity_model.md §7c, §Components (Weapon vocabulary)

use glam::Vec3;
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::player_movement::PlayerMovementComponent;
use postretro_entities::{EntityId, EntityRegistry, Transform};

/// Fraction of the baked navigation-agent height used as an NPC's eye when an
/// authored health hitbox does not define the exact top-center origin.
pub const EYE_FACTOR: f32 = 0.9;

/// The upright line from a body's feet to its eye.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyLine {
    pub feet: Vec3,
    pub eye: Vec3,
}

impl BodyLine {
    /// A body's line at its live pose. A pawn's or an agent's position is its
    /// capsule's centre; any other body stands on its position. All but a pawn
    /// look from [`npc_eye`].
    pub fn of(registry: &EntityRegistry, body: EntityId, agent_height: f32) -> Option<Self> {
        let position = registry.get_component::<Transform>(body).ok()?.position;
        if let Ok(movement) = registry.get_component::<PlayerMovementComponent>(body) {
            let capsule = &movement.capsule;
            return Some(Self {
                feet: position - Vec3::Y * (capsule.half_height + capsule.radius),
                eye: position + Vec3::Y * capsule.eye_height,
            });
        }
        Some(Self {
            feet: position - Vec3::Y * agent_rise(registry, body),
            eye: npc_eye(registry, body, position, agent_height),
        })
    }

    pub fn distance(&self, point: Vec3) -> f32 {
        let y = point.y.clamp(self.feet.y, self.eye.y.max(self.feet.y));
        Vec3::new(self.eye.x, y, self.eye.z).distance(point)
    }
}

/// How far an agent's position, its capsule's centre, stands above its feet.
/// Any other body stands on its position.
fn agent_rise(registry: &EntityRegistry, body: EntityId) -> f32 {
    registry
        .get_component::<AgentComponent>(body)
        .map_or(0.0, |agent| agent.half_height() + agent.radius)
}

/// The one NPC eye point. An authored health hitbox is exact; otherwise the
/// baked navigation-agent height, 0 without a navmesh and measured from the
/// feet, supplies the consistent fallback for every NPC on the map.
pub fn npc_eye(
    registry: &EntityRegistry,
    npc: EntityId,
    position: Vec3,
    agent_height: f32,
) -> Vec3 {
    if let Ok(health) = registry.get_component::<HealthComponent>(npc)
        && let Some(hitbox) = health.hitbox
    {
        return position + hitbox.offset + Vec3::Y * hitbox.half_extents.y;
    }
    position + Vec3::Y * (EYE_FACTOR * agent_height - agent_rise(registry, npc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::tests::trigger_movement;
    use postretro_entities::components::health::Hitbox;

    fn assert_line(line: BodyLine, feet: f32, eye: f32) {
        assert!((line.feet - Vec3::new(1.0, feet, 2.0)).length() < 1.0e-5);
        assert!((line.eye - Vec3::new(1.0, eye, 2.0)).length() < 1.0e-5);
    }

    #[test]
    fn a_line_runs_from_the_sole_of_a_pawn_an_agent_and_a_body_with_neither_capsule() {
        let mut registry = EntityRegistry::new();
        let stand = |registry: &mut EntityRegistry, height: f32| {
            registry.spawn(Transform {
                position: Vec3::new(1.0, height, 2.0),
                ..Transform::default()
            })
        };
        let [pawn, agent, plain] = [5.0; 3].map(|height| stand(&mut registry, height));
        registry.set_component(pawn, trigger_movement()).unwrap();
        registry
            .set_component(agent, AgentComponent::new(0.35, 1.8, 0.4, 3.5))
            .unwrap();
        // Authored from the feet, a hitbox is stored about the capsule's centre.
        let mut health = HealthComponent::from_descriptor(&Default::default());
        health.hitbox = Some(Hitbox {
            half_extents: Vec3::new(0.4, 0.85, 0.4),
            offset: Vec3::Y * -0.05,
        });
        let bare = stand(&mut registry, 5.0);
        registry
            .set_component(bare, AgentComponent::new(0.35, 1.8, 0.4, 3.5))
            .unwrap();
        registry.set_component(agent, health).unwrap();

        let line = |body| BodyLine::of(&registry, body, 1.8).unwrap();
        assert_line(line(pawn), 5.0 - 1.2, 5.5);
        assert_line(line(agent), 5.0 - 0.9, 5.8);
        // With no hitbox an agent's eye is as far above its feet as any body's.
        assert_line(line(bare), 5.0 - 0.9, 5.0 - 0.9 + EYE_FACTOR * 1.8);
        assert_line(line(plain), 5.0, 5.0 + EYE_FACTOR * 1.8);
    }
}
