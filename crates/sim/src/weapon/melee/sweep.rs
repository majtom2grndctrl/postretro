// One tick of a strike's open window: which bodies it touches.
// See: context/lib/entity_model.md §Components (Weapon vocabulary)

use glam::Vec3;
use postretro_entities::{EntityId, EntityRegistry};

use super::shape::StrikeShape;
use crate::collision::StopRule;
use crate::collision::moving::CombinedCollisionWorld;
use crate::collision::shot_queries::line_of_sight_combined;
use crate::scripting_systems::health::shot_damage_eligible;
use crate::scripting_systems::hit_zones::{
    HitZoneStore, damageable_volume, for_each_hittable_candidate,
};
use crate::sim::allegiance::ShotAllegiance;

/// Bodies one strike may hit, nearest first.
pub const MAX_STRIKE_VICTIMS: usize = 32;
/// A point this close to the eye has no line to test: nothing stands between.
const TOUCHING: f32 = 1.0e-5;

/// A body a strike touched, at the point of it nearest the wielder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrikeContact {
    pub target: EntityId,
    pub point: Vec3,
    pub distance: f32,
}

/// Every new body the strike touches now, nearest first, as many as the strike
/// may still hit. `struck` are the bodies it already hit.
#[allow(clippy::too_many_arguments)]
pub fn sweep(
    registry: &EntityRegistry,
    hit_zone_store: &HitZoneStore,
    world: &CombinedCollisionWorld<'_>,
    allegiance: ShotAllegiance<'_>,
    wielder: EntityId,
    shape: StrikeShape,
    struck: &[EntityId],
) -> Vec<StrikeContact> {
    let mut contacts = Vec::new();
    for_each_hittable_candidate(registry, |target| {
        if target == wielder
            || struck.contains(&target)
            || registry.is_leaving_frame(target)
            || !shot_damage_eligible(registry, target, false)
            || allegiance.passes(registry, target)
        {
            return;
        }
        let Some((point, distance)) = damageable_volume(registry, hit_zone_store, target)
            .and_then(|volume| shape.nearest_covered_point(volume))
        else {
            return;
        };
        let eye = shape.body.eye;
        if eye.distance(point) > TOUCHING
            && !line_of_sight_combined(eye, point, world, StopRule::Shots)
        {
            return;
        }
        contacts.push(StrikeContact {
            target,
            point,
            distance,
        });
    });
    contacts.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    contacts.truncate(MAX_STRIKE_VICTIMS.saturating_sub(struck.len()));
    contacts
}
