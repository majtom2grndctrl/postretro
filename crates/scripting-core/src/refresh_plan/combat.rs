//! Health, defense-layer and weapon refresh builders for hot reload.
//! See: context/lib/entity_model.md §2 (Defense layers and damage types, Weapon state)

use super::*;

/// Defense layers ride with health: rebuild them by layer name, keeping
/// values, last good parameters and the last-hit stamp; add a layered
/// component the edit introduced, or remove one it dropped. An NPC's worn
/// capacity overrides replace the base capacities before kept values clamp,
/// and a reload that adds `equipment` fills each layer whose capacity the
/// addition changed.
pub(super) fn plan_defense_layers_refresh(
    entity: EntityId,
    provenance: &DescriptorProvenance,
    new_descriptor: &EntityTypeDescriptor,
    registry: &EntityRegistry,
    plan: &mut DescriptorRefreshPlan,
) {
    let live = registry
        .get_component::<DefenseLayersComponent>(entity)
        .ok();
    let worn = equipment::worn_capacities(entity, registry, plan);
    let refreshed = new_descriptor.health.as_ref().and_then(|health| {
        DefenseLayersComponent::refreshed(live, &equipment::effective_health(health, worn))
    });
    match refreshed {
        Some(mut refreshed) => {
            equipment::apply_worn_capacities(live, worn, &mut refreshed);
            equipment::fill_added_capacities(
                entity,
                plan,
                new_descriptor,
                live,
                worn,
                &mut refreshed,
            );
            refreshed.descriptor = Some(provenance.canonical_name.clone());
            plan.actions.push(DescriptorRefreshAction::Replace {
                entity,
                component: ComponentValue::DefenseLayers(refreshed),
            });
        }
        None if live.is_some() => plan.actions.push(DescriptorRefreshAction::Remove {
            entity,
            kind: ComponentKind::DefenseLayers,
        }),
        None => {}
    }
}

/// Removing health removes the layers that drain before it.
pub(super) fn plan_defense_layers_removal(
    entity: EntityId,
    component: DescriptorComponentKind,
    registry: &EntityRegistry,
    plan: &mut DescriptorRefreshPlan,
) {
    if component == DescriptorComponentKind::Health
        && registry
            .get_component::<DefenseLayersComponent>(entity)
            .is_ok()
    {
        plan.actions.push(DescriptorRefreshAction::Remove {
            entity,
            kind: ComponentKind::DefenseLayers,
        });
    }
}

pub(super) fn plan_weapon_replace(
    entity: EntityId,
    new_descriptor: &EntityTypeDescriptor,
    registry: &EntityRegistry,
) -> Result<ComponentValue, String> {
    let descriptor = new_descriptor
        .weapon
        .as_ref()
        .ok_or_else(|| "new descriptor has no weapon component".to_string())?;
    let live = registry
        .get_component::<WeaponComponent>(entity)
        .map_err(|err| format!("live weapon component unavailable: {err}"))?;
    // Clone the live component and refresh in-place so `WeaponComponent` stays
    // the single source of truth for which fields are live state versus
    // authored stats; copying preserved fields here would silently reset any
    // future live-state field the component starts tracking. Refresh cancels
    // the clone's execution before installing its new program; planning itself
    // leaves the live execution untouched until the plan is applied.
    let mut refreshed = live.clone();
    refreshed.refresh_from_descriptor(descriptor);
    Ok(ComponentValue::Weapon(refreshed))
}

pub(super) fn plan_health_replace(
    entity: EntityId,
    new_descriptor: &EntityTypeDescriptor,
    registry: &EntityRegistry,
) -> Result<ComponentValue, String> {
    let descriptor = new_descriptor
        .health
        .as_ref()
        .ok_or_else(|| "new descriptor has no health component".to_string())?;
    let live = registry
        .get_component::<HealthComponent>(entity)
        .map_err(|err| format!("live health component unavailable: {err}"))?;
    // Clone the live component and refresh in-place so `HealthComponent` stays
    // the single source of truth for which fields are live state (`current`,
    // `death_handled`) versus authored data (`max`, `hitbox`). `current` clamps
    // to the new max; the death latch is preserved.
    let mut refreshed = live.clone();
    refreshed.refresh_from_descriptor(descriptor);
    Ok(ComponentValue::Health(refreshed))
}
