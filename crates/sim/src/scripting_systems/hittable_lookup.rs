// The one spatial lookup of bodies a strike or a blast may hit. The registry
// keeps it current, so a query answers what a walk of every hittable body would.
// See: context/lib/entity_model.md §7

use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_render_data::cone_frustum::Aabb;

use super::hit_zones::{HitZoneStore, damageable_volume};

/// Share of a region's size and place it grows by, so a body the caller's own
/// rounding would admit is never dropped here.
const SLACK: f32 = 1.0e-5;

/// Visit each body with health whose damageable volume comes near the box, with
/// that volume, in no set order. The caller tests the volume and the body's
/// eligibility.
pub(crate) fn for_each_hittable_near(
    registry: &EntityRegistry,
    store: &HitZoneStore,
    min: Vec3,
    max: Vec3,
    mut visit: impl FnMut(EntityId, Aabb),
) {
    let slack = Vec3::splat(min.abs().max(max.abs()).max_element() * SLACK);
    registry.for_each_volume_overlapping(
        store.revision(),
        |id| {
            // Both queries' eligibility asks for health, so nothing else is held.
            registry.get_component::<HealthComponent>(id).ok()?;
            let volume = damageable_volume(registry, store, id)?;
            Some((volume.min, volume.max))
        },
        (min - slack).max(Vec3::MIN),
        (max + slack).min(Vec3::MAX),
        |id| {
            #[cfg(test)]
            tests::record(id);
            if let Some(volume) = damageable_volume(registry, store, id) {
                visit(id, volume);
            }
        },
    );
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        /// Only while [`tested_by`] listens, so no other test pays for it.
        static TESTED: RefCell<Option<Vec<EntityId>>> = const { RefCell::new(None) };
    }

    pub(super) fn record(id: EntityId) {
        TESTED.with_borrow_mut(|tested| {
            if let Some(tested) = tested {
                tested.push(id);
            }
        });
    }

    /// The bodies `query` tested, in the order it met them.
    pub(crate) fn tested_by(query: impl FnOnce()) -> Vec<EntityId> {
        TESTED.set(Some(Vec::new()));
        query();
        TESTED.take().unwrap_or_default()
    }
}
