// Presentation descriptor retention across staged reloads.
// See: context/lib/resource_management.md §8.2 (Debug descriptor reload)

use crate::data_descriptors::ArmsDescriptor;

/// Mesh, arms and weapon-presentation descriptors are installed with the level:
/// their models are pre-uploaded, spawner caches retain resolved descriptors, and
/// live components carry transient animation and attachment bindings. Staged hot
/// reload cannot update those consumers atomically, so preserve presentation paths
/// until the next level load while still applying ordinary weapon tuning and
/// `arms.placement` changes immediately. `behavior` and `equipment` edits are
/// never deferred: graph and set edits reach the next spawn or `equip`; mount and
/// gear edits ride `mesh`.
pub(super) fn defer_visual_asset_descriptor_refreshes(
    old_descriptors: &[crate::data_descriptors::EntityTypeDescriptor],
    next_descriptors: &mut Vec<crate::data_descriptors::EntityTypeDescriptor>,
) -> bool {
    let mut deferred = false;
    for next in next_descriptors.iter_mut() {
        let Some(name) = next.canonical_name.as_deref() else {
            continue;
        };
        let old_descriptor = old_descriptors
            .iter()
            .find(|old| old.canonical_name.as_deref() == Some(name));
        let old_mesh = old_descriptor.and_then(|old| old.mesh.clone());
        if next.mesh != old_mesh {
            deferred = true;

            log::warn!(
                "[Scripting] staged descriptor refresh deferred components.mesh for `{name}`; active mesh bindings and model uploads remain in use until the next level load"
            );
            next.mesh = old_mesh;
        }

        let old_arms = old_descriptor.and_then(|old| old.arms.as_ref());
        if defer_arms_model(old_arms, &mut next.arms) {
            deferred = true;
            let meanwhile = match old_arms {
                Some(_) => "the installed arms model remains in use",
                None => "no arms are drawn",
            };
            log::warn!(
                "[Scripting] staged descriptor refresh deferred components.arms for `{name}`; {meanwhile} until the next level load"
            );
        }

        let old_weapon = old_descriptor.and_then(|old| old.weapon.as_ref());
        let old_projectile_asset = projectile_body_asset(old_weapon);
        let next_projectile_asset = projectile_body_asset(next.weapon.as_ref());
        if next_projectile_asset != old_projectile_asset {
            deferred = true;
            log::warn!(
                "[Scripting] staged descriptor refresh deferred components.weapon projectile presentation assets for `{name}`; active renderer uploads remain in use until the next level load"
            );

            if let Some(old_weapon) = old_weapon {
                if let Some(next_weapon) = next.weapon.as_mut() {
                    match (
                        old_weapon.projectile.as_ref(),
                        next_weapon.projectile.as_mut(),
                    ) {
                        (Some(old_projectile), Some(next_projectile))
                            if old_weapon.resolution == next_weapon.resolution =>
                        {
                            // A trail names an effect, which resolves when it is
                            // thrown and waits for no install.
                            let trail = next_projectile.visual.trail.take();
                            next_projectile.visual = old_projectile.visual.clone();
                            next_projectile.visual.trail = trail;
                        }
                        _ => {
                            next_weapon.resolution = old_weapon.resolution;
                            next_weapon.projectile = old_weapon.projectile.clone();
                        }
                    }
                } else {
                    next.weapon = Some(old_weapon.clone());
                }
            } else if let Some(next_weapon) = next.weapon.as_mut() {
                next_weapon.resolution = crate::data_descriptors::ResolutionMode::Hitscan;
                next_weapon.projectile = None;
            }
        }
        let presentation_paths = |weapon: Option<&crate::data_descriptors::WeaponDescriptor>| {
            weapon.and_then(|weapon| weapon.viewmodel.clone())
        };
        let old_presentation = presentation_paths(old_weapon);
        let next_presentation = presentation_paths(next.weapon.as_ref());
        if next_presentation == old_presentation {
            continue;
        }

        deferred = true;
        log::warn!(
            "[Scripting] staged descriptor refresh deferred components.weapon presentation models for `{name}`; active model uploads and socket bindings remain in use until the next level load"
        );
        if let Some(next_weapon) = next.weapon.as_mut() {
            next_weapon.viewmodel = old_weapon.and_then(|old_weapon| old_weapon.viewmodel.clone());
        } else if let Some(old_weapon) = old_weapon {
            // Removing a weapon with live presentation models would leave its
            // holder attachment stale. Keep the full descriptor until the next
            // level load.
            next.weapon = Some(old_weapon.clone());
        }
    }

    // Descriptor-backed network presentation and runtime spawners do not all
    // carry enough provenance to prove whether a removed descriptor has a live
    // holder. Treat the installed descriptor/resource snapshot as the lifetime
    // boundary: a completely removed presentation-bearing descriptor remains
    // addressable for this level even when no holder is currently observed.
    // Pure tuning descriptors have no such dependency and delete immediately.
    for old in old_descriptors {
        let Some(name) = old.canonical_name.as_deref() else {
            continue;
        };
        if next_descriptors
            .iter()
            .any(|next| next.canonical_name.as_deref() == Some(name))
        {
            continue;
        }
        let weapon_presentation_installed = old
            .weapon
            .as_ref()
            .is_some_and(|weapon| weapon.viewmodel.is_some() || weapon.projectile.is_some());
        if old.mesh.is_none() && old.arms.is_none() && !weapon_presentation_installed {
            continue;
        }

        deferred = true;
        log::warn!(
            "[Scripting] staged descriptor deletion deferred for presentation-bearing `{name}`; active model uploads and bindings remain addressable until the next level load"
        );
        next_descriptors.push(old.clone());
    }
    deferred
}

/// Keep the arms this level installed: their model where it changed, or the
/// whole block where it came or went. An edited `placement` of the same block
/// passes, because it names no asset. Returns whether anything waits.
fn defer_arms_model(old: Option<&ArmsDescriptor>, next: &mut Option<ArmsDescriptor>) -> bool {
    if old.map(|arms| &arms.model) == next.as_ref().map(|arms| &arms.model) {
        return false;
    }
    match (old, next) {
        (Some(old), Some(next)) => next.model.clone_from(&old.model),
        (old, next) => *next = old.cloned(),
    }
    true
}

fn projectile_body_asset(
    weapon: Option<&crate::data_descriptors::WeaponDescriptor>,
) -> Option<String> {
    let projectile = weapon.and_then(|weapon| weapon.projectile.as_ref())?;
    Some(match &projectile.visual.body {
        crate::data_descriptors::ProjectileBodyVisual::Sprite { sprite, .. } => {
            format!("sprite:{sprite}")
        }
        crate::data_descriptors::ProjectileBodyVisual::Model { model, .. } => {
            format!("model:{model}")
        }
    })
}
