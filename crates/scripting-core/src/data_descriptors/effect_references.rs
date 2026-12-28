// Where a component names the effect it throws: an emitter's `particles` and a
// projectile's `trail`. Both runtimes convert to JSON and share these parsers.
// See: context/lib/entity_model.md §8

use super::declaration_list::{EntryPath, shape};
use super::*;
use postretro_entities::components::billboard_emitter::{
    BillboardEmitterComponent, LAYER_OWNED_EMITTER_KEYS, MAX_RATE_SCALE, is_rate_scale,
};
use serde_json::Value;

const EMITTER_PATH: &str = "components.emitter";
const WEAPON_PATH: &str = "components.weapon";

/// Parse `components.emitter`: `{ particles, rateScale? }`.
pub(crate) fn emitter_component_from_json(
    value: &Value,
) -> Result<BillboardEmitterComponent, DescriptorError> {
    let at = EntryPath::at(EMITTER_PATH);
    let layers_own = |key: &&String| LAYER_OWNED_EMITTER_KEYS.contains(&key.as_str());
    if let Some(moved) = value
        .as_object()
        .and_then(|map| map.keys().find(layers_own))
    {
        return Err(shape(format!(
            "`{}` has moved; author it on a layer of a `defineParticles` effect, and pass that effect as `{}`, instead",
            at.field(moved),
            at.field("particles"),
        )));
    }
    let fields = at.open(value, "emitter", &["particles", "rateScale"])?;
    let particles = at.required(fields, "particles")?;
    let mut emitter =
        BillboardEmitterComponent::new(effect_reference(at.field("particles"), particles)?);
    if let Some(scale) = at.optional_number(fields, "rateScale")? {
        if !is_rate_scale(scale) {
            return Err(shape(format!(
                "`{}` must be from 0 to {MAX_RATE_SCALE}, got {scale}",
                at.field("rateScale")
            )));
        }
        emitter.rate_scale = scale;
    }
    Ok(emitter)
}

/// Replace each trail handle of a weapon, its own and its attack modes', with the
/// effect's name, which is all a descriptor holds. Runs once the modes are
/// lowered to plain declarations.
pub(crate) fn lower_projectile_trails(weapon: &mut Value) -> Result<(), DescriptorError> {
    lower_projectile_trail(weapon, WEAPON_PATH)?;
    let modes = weapon.get_mut("modes").and_then(Value::as_array_mut);
    for (index, mode) in modes.into_iter().flatten().enumerate() {
        lower_projectile_trail(mode, &format!("{WEAPON_PATH}.modes[{index}]"))?;
    }
    Ok(())
}

/// `owner` is the weapon or mode that carries the projectile. `null` is no trail.
fn lower_projectile_trail(owner: &mut Value, path: &str) -> Result<(), DescriptorError> {
    let trail = owner
        .get_mut("projectile")
        .and_then(|projectile| projectile.get_mut("visual"))
        .and_then(|visual| visual.get_mut("trail"))
        .filter(|trail| !trail.is_null());
    if let Some(trail) = trail {
        let path = format!("{path}.projectile.visual.trail");
        *trail = Value::String(effect_reference(path, trail)?);
    }
    Ok(())
}

fn effect_reference(path: String, handle: &Value) -> Result<String, DescriptorError> {
    effect_handle_name(handle)
        .map(str::to_owned)
        .ok_or_else(|| shape(format!("`{path}` must be a `defineParticles` effect")))
}
