// How far a strike must reach to touch a body, measured as the sweep measures
// it but whatever the arc: the wielder may still turn.
// See: context/lib/entity_model.md §Components (Weapon vocabulary)

use glam::Vec3;
use postretro_entities::{EntityId, EntityRegistry};

use crate::body_line::BodyLine;
use crate::scripting_systems::hit_zones::{HitZoneStore, damageable_volume};

/// The least reach at which a strike from `body` touches `target`, across the
/// ground and in height alike. `None` for a target no strike can touch.
pub fn reach_to(
    registry: &EntityRegistry,
    hit_zones: Option<&HitZoneStore>,
    body: BodyLine,
    target: EntityId,
) -> Option<f32> {
    let volume = match hit_zones {
        Some(store) => damageable_volume(registry, store, target),
        None => damageable_volume(registry, &HitZoneStore::new(), target),
    }?;
    Some(reach_to_box(body, volume.min, volume.max))
}

/// [`reach_to`] for a body that stands from `min` to `max`.
pub fn reach_to_box(body: BodyLine, min: Vec3, max: Vec3) -> f32 {
    let top = body.eye.y.max(body.feet.y);
    // Where the two overlap in height, any shared height is nearest.
    let height = body.feet.y.max(min.y).min(top);
    let line = Vec3::new(body.eye.x, height, body.eye.z);
    body.distance(line.clamp(min, max))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weapon::melee::shape::StrikeShape;
    use postretro_render_data::cone_frustum::Aabb;

    #[test]
    fn a_strike_touches_a_body_from_exactly_the_reach_measured_to_it() {
        let body = BodyLine {
            feet: Vec3::ZERO,
            eye: Vec3::Y * 1.6,
        };
        let half = Vec3::new(0.4, 0.9, 0.4);
        for (centre, expected) in [
            // Level, on a step down, on a floor above, below the feet, diagonal.
            (Vec3::new(0.0, 0.9, -2.0), 1.6),
            (Vec3::new(0.0, -0.6, -2.0), 1.6),
            (Vec3::new(0.0, 5.9, 0.0), 3.4),
            (Vec3::new(0.0, -2.9, 0.0), 2.0),
            (Vec3::new(-3.4, 0.9, -4.4), 5.0),
        ] {
            let (min, max) = (centre - half, centre + half);
            let reach = reach_to_box(body, min, max);
            assert!((reach - expected).abs() < 1.0e-5, "{centre}: {reach}");
            let touches = |reach: f32| {
                StrikeShape {
                    body,
                    yaw: 0.0,
                    arc_degrees: 360.0,
                    reach,
                }
                .nearest_covered_point(Aabb { min, max })
                .is_some()
            };
            assert!(
                touches(reach + 1.0e-3) && !touches(reach - 1.0e-3),
                "{centre}"
            );
        }
    }
}
