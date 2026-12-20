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

pub(super) fn plan_emitter_replace(
    entity: EntityId,
    provenance: &DescriptorProvenance,
    new_descriptor: &EntityTypeDescriptor,
    registry: &EntityRegistry,
) -> Result<ComponentValue, String> {
    let mut refreshed = new_descriptor
        .emitter
        .clone()
        .ok_or_else(|| "new descriptor has no emitter component".to_string())?;
    apply_emitter_overrides(entity, provenance, &mut refreshed, registry)?;
    validate_refreshed_emitter(&refreshed)?;
    let live = registry
        .get_component::<BillboardEmitterComponent>(entity)
        .map_err(|err| format!("live emitter component unavailable: {err}"))?;

    if refreshed.sprite != live.sprite {
        return Err(format!(
            "refreshed sprite `{}` differs from live sprite `{}`; preserving live particles",
            refreshed.sprite, live.sprite
        ));
    }

    refreshed.burst = live.burst;
    if live.spin_animation.is_some() {
        refreshed.spin_animation = live.spin_animation.clone();
        refreshed.spin_rate = live.spin_rate;
    }
    Ok(ComponentValue::BillboardEmitter(refreshed))
}

pub(super) fn validate_refreshed_emitter(
    component: &BillboardEmitterComponent,
) -> Result<(), String> {
    if !component.lifetime.is_finite() || component.lifetime <= 0.0 {
        return Err(format!(
            "refreshed emitter lifetime must be > 0, got {}",
            component.lifetime
        ));
    }
    if !component.rate.is_finite() || component.rate < 0.0 {
        return Err(format!(
            "refreshed emitter rate must be >= 0, got {}",
            component.rate
        ));
    }
    if !component.spread.is_finite() || component.spread < 0.0 {
        return Err(format!(
            "refreshed emitter spread must be >= 0, got {}",
            component.spread
        ));
    }
    if !component.drag.is_finite() || component.drag < 0.0 {
        return Err(format!(
            "refreshed emitter drag must be >= 0, got {}",
            component.drag
        ));
    }
    if component.size_over_lifetime.is_empty() {
        return Err("refreshed emitter size_over_lifetime must be nonempty".to_string());
    }
    if component.opacity_over_lifetime.is_empty() {
        return Err("refreshed emitter opacity_over_lifetime must be nonempty".to_string());
    }
    if component.sprite.is_empty() {
        return Err("refreshed emitter sprite must be nonempty".to_string());
    }
    if let Some(animation) = component.spin_animation.as_ref() {
        if !animation.duration.is_finite() || animation.duration <= 0.0 {
            return Err(format!(
                "refreshed emitter spin_animation.duration must be > 0, got {}",
                animation.duration
            ));
        }
        if animation.rate_curve.is_empty() {
            return Err("refreshed emitter spin_animation.rate_curve must be nonempty".to_string());
        }
    }
    Ok(())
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
            DescriptorMapOverride::EmitterInitialRate => {
                component.rate = parse_f32(&raw)
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            DescriptorMapOverride::EmitterInitialSpread => {
                component.spread = parse_f32(&raw)
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            DescriptorMapOverride::EmitterInitialLifetime => {
                component.lifetime = parse_f32(&raw)
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            DescriptorMapOverride::EmitterInitialBuoyancy => {
                component.buoyancy = parse_f32(&raw)
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            DescriptorMapOverride::EmitterInitialDrag => {
                component.drag = parse_f32(&raw)
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            DescriptorMapOverride::EmitterInitialSpinRate => {
                component.spin_rate = parse_f32(&raw)
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            DescriptorMapOverride::EmitterInitialBurst => {
                component.burst =
                    Some(raw.trim().parse::<u32>().map_err(|_| {
                        format!("map override `{}` is no longer valid", field.key())
                    })?);
            }
            DescriptorMapOverride::EmitterInitialSprite => {
                if raw.is_empty() {
                    return Err(format!("map override `{}` is no longer valid", field.key()));
                }
                component.sprite = raw;
            }
            DescriptorMapOverride::EmitterInitialColor => {
                component.color = parse_vec3(&raw)
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            DescriptorMapOverride::EmitterInitialVelocity => {
                component.velocity = parse_vec3(&raw)
                    .ok_or_else(|| format!("map override `{}` is no longer valid", field.key()))?;
            }
            _ => {}
        }
    }
    Ok(())
}
