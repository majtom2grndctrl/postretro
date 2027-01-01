// The per-tick defense-layer step: evaluate each layer's expression
// parameters, clamp the layer to its capacity in force and apply any pending
// lifecycle refill, then recharge it once its delay has passed since the
// entity's last hit.
// See: context/lib/scripting.md §11 (Defense layers) · context/lib/entity_model.md §Components

use postretro_entities::components::health::HealthComponent;
use postretro_entities::registry::EntityRegistry;
use postretro_foundation::defense::recharged_value;

#[cfg(test)]
thread_local! {
    /// Entities the step visited, for the per-tick cost tests.
    pub(crate) static VISITED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Run at tick start, after the respawn drain and before any hit, on the host
/// and in single player only: a connected client recharges nothing. Visits
/// only entities carrying layers, none that is held, and allocates nothing.
/// Every visited entity's parameters evaluate and its layers clamp; only one
/// above zero health recharges.
pub fn recharge_defense_layers(registry: &mut EntityRegistry) {
    let tick = registry.host_tick();
    let dt = postretro_foundation::TICK_DURATION.as_secs_f32();
    let source = registry.defense_parameters().cloned();
    if let Some(source) = &source
        && (source.has_any_dynamic_health_max() || registry.has_health_pending_settle())
    {
        registry.for_each_health_lent(|registry, id, health, pending| {
            let descriptor = registry
                .get_component::<postretro_entities::provenance::DescriptorProvenance>(id)
                .ok()
                .map(|p| p.canonical_name.as_str());
            let Some(descriptor) = descriptor else {
                return;
            };
            if !source.has_dynamic_health_max(descriptor)
                && *pending == postretro_entities::components::health::HealthPendingSettle::None
            {
                return;
            }
            if *pending == postretro_entities::components::health::HealthPendingSettle::IfFull {
                *pending = if health.current >= health.max {
                    postretro_entities::components::health::HealthPendingSettle::Fill
                } else {
                    postretro_entities::components::health::HealthPendingSettle::None
                };
            }
            let mut evaluated_max = health.max;
            source.evaluate_health_max(registry, id, descriptor, &mut evaluated_max, Some(tick));
            health.apply_evaluated_max(evaluated_max);
            let is_unseated_player = matches!(
                registry.has_component_kind(
                    id,
                    postretro_entities::registry::ComponentKind::PlayerMovement,
                ),
                Ok(true)
            ) && registry.seat_for_pawn(id).is_none();
            if !is_unseated_player {
                let taken = std::mem::take(pending);
                health.settle_with_pending(id, taken);
            }
        });
    }
    registry.for_each_defense_layers_lent(|registry, id, component| {
        if registry.is_held(id) {
            return;
        }
        #[cfg(test)]
        VISITED.with(|count| count.set(count.get() + 1));
        // A hot reload's pending refill reads the capacity in force before
        // this evaluation, and lands before this tick's hits.
        component.resolve_refills();
        if let Some(source) = &source {
            source.evaluate_at_tick_start(registry, id, component);
        }
        component.settle();
        let live = registry
            .get_component::<HealthComponent>(id)
            .is_ok_and(|health| health.current > 0.0);
        if !live {
            return;
        }
        let last_hit = component.last_hit_tick;
        for layer in &mut component.layers {
            layer.value = recharged_value(
                layer.value,
                layer.capacity,
                layer.recharge_delay_ms,
                layer.recharge_rate,
                last_hit,
                tick,
                dt,
            );
        }
    });
}
