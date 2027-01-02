// One tick of a strike's open window: which bodies it touches.
// See: context/lib/entity_model.md §Components (Weapon vocabulary)

use glam::Vec3;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_render_data::cone_frustum::Aabb;

use super::shape::StrikeShape;
use crate::collision::StopRule;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::shot_queries::line_of_sight_combined;
use crate::scripting_systems::health::shot_damage_eligible;
use crate::scripting_systems::hit_zones::{HitZoneStore, entity_hit};
use crate::scripting_systems::hittable_lookup::for_each_hittable_near;
use crate::sim::allegiance::ShotAllegiance;

pub use postretro_entities::components::weapon::MAX_STRIKE_VICTIMS;

/// Where the wielder looks: the ray that picks a hit's zone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AimRay {
    pub origin: Vec3,
    /// Unit length.
    pub direction: Vec3,
}

/// A body a strike touched, at the point of it nearest the wielder.
#[derive(Debug, Clone, PartialEq)]
pub struct StrikeContact {
    pub target: EntityId,
    pub point: Vec3,
    pub distance: f32,
    /// Back toward the wielder's eye.
    pub normal: Vec3,
    /// The zone the aim ray strikes on this body, whatever stands before it.
    pub zone: Option<String>,
}

/// Every new body the strike touches now, nearest first, as many as the strike
/// may still hit. `struck` are the bodies it already hit.
#[allow(clippy::too_many_arguments)]
pub fn sweep(
    registry: &EntityRegistry,
    hit_zone_store: &HitZoneStore,
    world: &CombinedCollisionWorld<'_>,
    allegiance: ShotAllegiance<'_>,
    anim_time: f64,
    wielder: EntityId,
    shape: StrikeShape,
    aim: AimRay,
    struck: &[EntityId],
) -> Vec<StrikeContact> {
    let mut touched = Vec::new();
    let (min, max) = shape.bounds();
    for_each_hittable_near(registry, hit_zone_store, min, max, |target, volume| {
        // A held body takes no damage, so it is left for a later tick of the window.
        if target == wielder
            || struck.contains(&target)
            || registry.is_held(target)
            || !shot_damage_eligible(registry, target, false)
        {
            return;
        }
        // A body the row reduces to nothing is a non-event, so it takes no place
        // among the victims.
        let verdict = allegiance.verdict(registry, target);
        if verdict.passes || verdict.is_reduced_to_nothing() {
            return;
        }
        if let Some((point, distance)) = shape.nearest_covered_point(volume) {
            touched.push(Touched {
                target,
                volume,
                point,
                distance,
            });
        }
    });
    touched.sort_unstable_by(|a, b| {
        a.distance
            .total_cmp(&b.distance)
            .then(a.target.slot_index().cmp(&b.target.slot_index()))
    });
    let eye = shape.body.eye;
    touched
        .into_iter()
        // Sight costs a cast, so only as many bodies are tried as may still be hit.
        .filter(|body| {
            shape.sees(body.point, |eye, point| {
                line_of_sight_combined(eye, point, world, StopRule::Shots)
            })
        })
        .take(MAX_STRIKE_VICTIMS.saturating_sub(struck.len()))
        .map(|body| StrikeContact {
            zone: aimed_zone(registry, hit_zone_store, anim_time, aim, &body),
            target: body.target,
            point: body.point,
            distance: body.distance,
            normal: (eye - body.point).try_normalize().unwrap_or(-aim.direction),
        })
        .collect()
}

struct Touched {
    target: EntityId,
    volume: Aabb,
    point: Vec3,
    distance: f32,
}

fn aimed_zone(
    registry: &EntityRegistry,
    hit_zone_store: &HitZoneStore,
    anim_time: f64,
    aim: AimRay,
    body: &Touched,
) -> Option<String> {
    if !aim.origin.is_finite() || !aim.direction.is_normalized() {
        return None;
    }
    // Past the far side of the body, wherever on it the ray crosses.
    let range = aim.origin.distance(body.volume.min) + body.volume.min.distance(body.volume.max);
    entity_hit(
        registry,
        hit_zone_store,
        anim_time,
        body.target,
        aim.origin,
        aim.direction,
        range,
        0.0,
    )?
    .zone
}
