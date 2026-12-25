// Weapon actions on the wielder's drawn body: the local weapon's reload, played on
// the action layer over the body's locomotion.
// See: context/lib/entity_model.md §7b

use postretro_entities::components::mesh::{ActionClip, ActionLayer, MeshComponent};
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};

use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::viewmodel::motion::FrameClock;
use crate::viewmodel::motion::signals::weapon_in_hand;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WeaponAction {
    Reload,
}

/// The wielder's animation state that shows `weapon` doing `action`. A body that
/// does not declare the state plays nothing.
fn action_state(_weapon: EntityId, action: WeaponAction) -> Option<&'static str> {
    match action {
        WeaponAction::Reload => Some("rifle_reload"),
    }
}

/// Write every player body's action layer for this frame, after its ticks and
/// before anything samples a drawn body.
///
/// `pawn` is the local pawn, whose own weapon machine is the only one read here.
/// Every other player body is cleared, so one that stops being local cannot keep a
/// clip. A connected client's weapon machine does not run its reload, so it draws
/// none. Only player bodies are touched, and a frame allocates nothing.
pub(crate) fn present_weapon_actions(
    registry: &mut EntityRegistry,
    models: &HitZoneStore,
    pawn: Option<EntityId>,
    connected_client: bool,
    clock: FrameClock,
) {
    let playing = pawn
        .filter(|_| !connected_client)
        .and_then(|pawn| local_action(registry, models, pawn, clock));
    registry.for_each_with_kind_mut_reading(
        ComponentKind::Mesh,
        ComponentKind::PlayerMovement,
        |id, mesh, player| {
            let ComponentValue::Mesh(mesh) = mesh else {
                return;
            };
            if let Some(animation) = mesh.animation.as_mut().filter(|_| player.is_some()) {
                animation.action = playing
                    .filter(|_| Some(id) == pawn)
                    .map_or_else(ActionLayer::default, ActionLayer::playing);
            }
        },
    );
}

/// The clip `pawn`'s body plays for its weapon in hand, fitted to the time the
/// weapon latched for the action. It holds its last pose whatever its state's
/// `loop` says: the fit already ends the clip with the action.
fn local_action(
    registry: &EntityRegistry,
    models: &HitZoneStore,
    pawn: EntityId,
    clock: FrameClock,
) -> Option<ActionClip> {
    let hand = weapon_in_hand(registry, pawn)?;
    let progress = hand
        .reload?
        .presented_progress(clock.tick_dt, clock.alpha)?;
    let state = action_state(hand.weapon, WeaponAction::Reload)?;
    let mesh = registry.get_component::<MeshComponent>(pawn).ok()?;
    let clip_index = mesh.animation.as_ref()?.states.get(state)?.clip_index?;
    let clip = models.get_by_name(&mesh.model)?.clips.get(clip_index)?;
    Some(ActionClip {
        clip_index,
        time: clip.duration * progress,
        looping: false,
    })
}

#[cfg(test)]
mod dev_body_test_fixtures;
#[cfg(test)]
mod dev_body_tests;
#[cfg(test)]
mod tests;
