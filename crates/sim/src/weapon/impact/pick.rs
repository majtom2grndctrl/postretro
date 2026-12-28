// What one contact throws: its target's effect for the damage type, and what
// the weapon does to it.
// See: context/lib/entity_model.md §8

use postretro_entities::DataRegistry;
use postretro_foundation::{ImpactShot, ImpactTarget, SurfaceId, WeaponImpactThrow};

use crate::scripting::builtins::data_archetype::find_descriptor;

/// The effects one contact throws, by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickedEffects<'a> {
    /// The target's own. `None` where it answers `false`, or the weapon's
    /// stands in its place.
    pub target: Option<&'a str>,
    /// The weapon's.
    pub weapon: Option<&'a str>,
}

/// Pick from this peer's own `data`. `surface` is the one a contact on the
/// world lies on; `None` where no surface claims the texture there, or the
/// face could not be told.
pub fn pick_effects<'a>(
    data: &'a DataRegistry,
    target: &ImpactTarget,
    surface: Option<SurfaceId>,
    shot: &ImpactShot,
) -> PickedEffects<'a> {
    let thrown = shot
        .weapon
        .as_deref()
        .and_then(|name| find_descriptor(&data.entities, name)?.weapon.as_ref())
        .and_then(|weapon| Some(&weapon.impact.as_ref()?.particles));
    let added = match thrown {
        Some(WeaponImpactThrow::Replace(effect)) => {
            return PickedEffects {
                target: None,
                weapon: Some(effect),
            };
        }
        Some(WeaponImpactThrow::Add(effect)) => Some(effect.as_str()),
        None => None,
    };
    let block = match target {
        ImpactTarget::World => surface
            .and_then(|id| data.surfaces.get(id))
            .map_or_else(|| data.impact_defaults.surface(), |surface| &surface.impact),
        ImpactTarget::Body(name) => find_descriptor(&data.entities, name)
            .and_then(|body| body.health.as_ref()?.impact.as_ref())
            .unwrap_or_else(|| data.impact_defaults.body()),
        ImpactTarget::UnknownBody => data.impact_defaults.body(),
    };
    PickedEffects {
        target: block
            .response(shot.damage_type.as_deref())
            .particles
            .as_deref(),
        weapon: added,
    }
}

#[cfg(test)]
#[path = "pick_tests.rs"]
mod tests;
