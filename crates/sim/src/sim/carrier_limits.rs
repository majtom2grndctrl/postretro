//! What a carrier may hold, evaluated at tick start.
//! See: context/lib/scripting.md §11

use postretro_entities::EntityRegistry;

/// Evaluate what each carrier may hold, before any step of the tick reads it:
/// how many of each resource, how fast they refill, and how many weapons.
pub fn evaluate_carrier_limits(registry: &mut EntityRegistry) {
    super::resource_parameters::evaluate_resource_parameters(registry);
    super::inventory_slots::evaluate_inventory_slots(registry);
}
