//! Light and billboard-emitter refresh builders for hot reload.
//! See: context/lib/entity_model.md §2 (Components)

use super::*;

pub(super) fn plan_light_replace(
    entity: EntityId,
    provenance: &DescriptorProvenance,
    new_descriptor: &EntityTypeDescriptor,
    registry: &EntityRegistry,
) -> Result<ComponentValue, String> {
    let mut descriptor = new_descriptor
        .light
        .clone()
        .ok_or_else(|| "new descriptor has no light component".to_string())?;
    apply_light_overrides(entity, provenance, &mut descriptor, registry)?;
    let live = registry
        .get_component::<LightComponent>(entity)
        .map_err(|err| format!("live light component unavailable: {err}"))?;

    let mut refreshed = live.clone();
    refreshed.intensity = descriptor.intensity;
    refreshed.color = descriptor.color;
    refreshed.falloff_range = descriptor.range;
    // Descriptor-spawned lights are always runtime-dynamic: the engine updates
    // them per frame for position and animation. Baked indirect lighting (the
    // only path that produces static lights) comes from the level compiler, not
    // descriptor spawn, so an authored or overridden `is_dynamic = false` must
    // not stick on a descriptor-spawned light.
    refreshed.is_dynamic = true;
    if !matches!(refreshed.light_type, LightKind::Point) {
        refreshed.light_type = LightKind::Point;
    }
    if !matches!(refreshed.falloff_model, FalloffKind::InverseSquared) {
        refreshed.falloff_model = FalloffKind::InverseSquared;
    }
    Ok(ComponentValue::Light(refreshed))
}

/// The effect as now authored. A rate scale the reload did not edit stays as it
/// is live, so an emitter a reaction stopped stays stopped.
pub(super) fn plan_emitter_replace(
    entity: EntityId,
    provenance: &DescriptorProvenance,
    old_descriptor: &EntityTypeDescriptor,
    new_descriptor: &EntityTypeDescriptor,
    registry: &EntityRegistry,
) -> Result<ComponentValue, String> {
    let authored = |descriptor: &EntityTypeDescriptor| {
        let mut emitter = descriptor
            .emitter
            .clone()
            .ok_or_else(|| "descriptor has no emitter component".to_string())?;
        apply_emitter_overrides(entity, provenance, &mut emitter, registry)?;
        Ok::<_, String>(emitter)
    };
    let mut refreshed = authored(new_descriptor)?;
    if authored(old_descriptor).is_ok_and(|old| old.rate_scale == refreshed.rate_scale) {
        refreshed.rate_scale = registry
            .get_component::<BillboardEmitterComponent>(entity)
            .map_err(|err| format!("live emitter component unavailable: {err}"))?
            .rate_scale;
    }
    Ok(ComponentValue::BillboardEmitter(refreshed))
}

pub(super) fn apply_light_overrides(
    entity: EntityId,
    provenance: &DescriptorProvenance,
    descriptor: &mut LightDescriptor,
    registry: &EntityRegistry,
) -> Result<(), String> {
    for field in provenance.overrides_for(DescriptorComponentKind::Light) {
        let raw = override_raw(entity, registry, field)?;
        match field {
            DescriptorMapOverride::LightInitialIntensity => {
                descriptor.intensity = parse_nonneg_f32(&raw)
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            DescriptorMapOverride::LightInitialRange => {
                descriptor.range = parse_nonneg_f32(&raw)
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            DescriptorMapOverride::LightInitialIsDynamic => {
                descriptor.is_dynamic = parse_bool(&raw)
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            DescriptorMapOverride::LightInitialColor => {
                descriptor.color = parse_vec3(&raw)
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn apply_emitter_overrides(
    entity: EntityId,
    provenance: &DescriptorProvenance,
    component: &mut BillboardEmitterComponent,
    registry: &EntityRegistry,
) -> Result<(), String> {
    for field in provenance.overrides_for(DescriptorComponentKind::Emitter) {
        let raw = override_raw(entity, registry, field)?;
        match field {
            DescriptorMapOverride::EmitterInitialParticles => {
                if raw.is_empty() {
                    return Err(format!("map override `{}` is no longer valid", field.key()));
                }
                component.particles = raw;
            }
            DescriptorMapOverride::EmitterInitialRateScale => {
                component.rate_scale = parse_nonneg_f32(&raw)
                    .filter(|&scale| is_rate_scale(scale))
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            _ => {}
        }
    }
    Ok(())
}
