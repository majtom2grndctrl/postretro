// What a carrier may hold now: each limit's expression evaluated on the spot and
// stored nowhere, so that what one sale changes, the next one reads. It costs an
// evaluation per call, so only takes, sales, grants and what answers them
// ask; every other reader takes the limit stored as the tick began.
// See: context/lib/items.md §1 · context/lib/scripting.md §11

use crate::components::ammo_reserve::AmmoReserve;
use crate::components::defense_layers::DefenseLayersComponent;
use crate::components::health::HealthComponent;
use crate::components::inventory::Inventory;
use crate::provenance::DescriptorProvenance;
use crate::registry::{EntityId, EntityRegistry};

fn descriptor_of(registry: &EntityRegistry, entity: EntityId) -> Option<&str> {
    registry
        .get_component::<DescriptorProvenance>(entity)
        .ok()
        .map(|provenance| provenance.canonical_name.as_str())
}

/// `None` where `carrier` has no entry for `resource`, or one nothing limits.
pub fn resource_max_now(
    registry: &EntityRegistry,
    carrier: EntityId,
    resource: &str,
) -> Option<u32> {
    let in_force = registry
        .get_component::<AmmoReserve>(carrier)
        .ok()?
        .max_for(resource)?;
    let max = registry.resource_parameters().map_or(in_force, |source| {
        source.max_now(registry, carrier, resource, in_force)
    });
    (max != u32::MAX).then_some(max)
}

/// `None` where `carrier` has no such layer.
pub fn layer_capacity_now(
    registry: &EntityRegistry,
    carrier: EntityId,
    layer: &str,
) -> Option<f32> {
    let component = registry
        .get_component::<DefenseLayersComponent>(carrier)
        .ok()?;
    let layer = component.layer(layer)?;
    Some(
        registry
            .defense_parameters()
            .map_or(layer.capacity, |source| {
                source.capacity_now(registry, carrier, component.descriptor.as_deref(), layer)
            }),
    )
}

/// `None` where `carrier` has no health.
pub fn health_max_now(registry: &EntityRegistry, carrier: EntityId) -> Option<f32> {
    let mut max = registry.get_component::<HealthComponent>(carrier).ok()?.max;
    if let (Some(source), Some(descriptor)) = (
        registry.defense_parameters(),
        descriptor_of(registry, carrier),
    ) {
        source.evaluate_health_max(registry, carrier, descriptor, &mut max, None);
    }
    Some(max)
}

/// `None` where `pawn` has no inventory. Silent: the limit that is stored owns
/// the warning.
pub fn weapon_slots_now(registry: &EntityRegistry, pawn: EntityId) -> Option<u8> {
    let in_force = registry.get_component::<Inventory>(pawn).ok()?.max_slots;
    let evaluated = registry
        .inventory_slots()
        .zip(descriptor_of(registry, pawn))
        .and_then(|(source, descriptor)| {
            source.evaluate_slots(registry, pawn, descriptor, &mut true, None)
        });
    Some(evaluated.unwrap_or(in_force))
}
