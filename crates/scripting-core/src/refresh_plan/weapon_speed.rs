//! Weapon-speed refresh for hot reload: its own pass, because the block belongs
//! to the wielder rather than to a component provenance tracks.
//! See: context/lib/entity_model.md §Components; context/lib/scripting.md §2.

use super::*;
use crate::components::weapon_speed::WeaponSpeedComponent;

/// Add, rebuild or drop one live wielder's speeds to match its reloaded
/// descriptor; `None` is a deleted one. An expression keeps its last good speed
/// here and evaluates once the reload binds it. The wielder's weapons and any
/// switch or reload in flight are left alone.
pub(super) fn plan_weapon_speed(
    entity: EntityId,
    new_descriptor: Option<&EntityTypeDescriptor>,
    registry: &EntityRegistry,
    plan: &mut DescriptorRefreshPlan,
) {
    let live = registry.get_component::<WeaponSpeedComponent>(entity).ok();
    let refreshed = new_descriptor.and_then(|descriptor| {
        descriptor.weapon_speed.as_ref().map(|authored| {
            WeaponSpeedComponent::refreshed(live, authored, descriptor.canonical_name.as_deref())
        })
    });
    match refreshed {
        Some(refreshed) if live != Some(&refreshed) => {
            plan.actions.push(DescriptorRefreshAction::Replace {
                entity,
                component: ComponentValue::WeaponSpeed(refreshed),
            });
        }
        None if live.is_some() => plan.actions.push(DescriptorRefreshAction::Remove {
            entity,
            kind: ComponentKind::WeaponSpeed,
        }),
        _ => {}
    }
}
