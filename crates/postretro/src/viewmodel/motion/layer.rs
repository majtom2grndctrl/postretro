// The motion layer's state and its one advance per render frame.
// See: context/lib/movement.md §1

use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{DataRegistry, EntityId, EntityRegistry};
use postretro_foundation::{
    PlayerMovementComponent, ResolvedViewmodelMotion, ViewmodelMotionGroup,
    resolve_viewmodel_motion,
};

use super::FrameClock;
use super::offset::ViewmodelOffset;
use super::signals::{fire_blocking_vault, weapon_in_hand};
use super::switch_weight::SwitchWeight;
use super::vault_lower::{VaultLower, vault_shares};

/// Everything the layer carries between frames. Not tick state: nothing in the
/// simulation, the aim or the camera reads it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct ViewmodelMotion {
    /// The pawn this state belongs to.
    pawn: Option<EntityId>,
    switch: SwitchWeight,
    vault: VaultLower,
    /// How far the weapon in hand is lowered, 0..=1, whatever lowers it.
    lowered_weight: f32,
    offset: ViewmodelOffset,
}

impl ViewmodelMotion {
    /// Advance by one frame over `pawn`'s active weapon. Call it once per
    /// frame, after the frame's ticks and whether or not a weapon is drawn, so
    /// `clock.ticks` always counts from the last call. A change of pawn starts
    /// from rest.
    pub(crate) fn advance(
        &mut self,
        registry: &EntityRegistry,
        content: &DataRegistry,
        pawn: Option<EntityId>,
        clock: FrameClock,
    ) {
        if self.pawn != pawn {
            *self = Self {
                pawn,
                ..Self::default()
            };
        }
        let Some(pawn) = pawn else {
            return;
        };

        let hand = weapon_in_hand(registry, pawn);
        let profile = hand.map(|hand| weapon_profile(registry, content, hand.weapon));

        let switch = self.switch.advance(hand, self.lowered_weight, clock);
        // With no weapon in hand there is nothing for a vault to lower.
        let vault = profile.and_then(|_| fire_blocking_vault(registry, pawn, clock));
        let shares = profile.and_then(|profile| {
            let pose_row = registry
                .get_component::<PlayerMovementComponent>(pawn)
                .ok()
                .and_then(|movement| movement.view_feel.as_ref()?.pose.as_ref()?.vault.as_ref());
            vault_shares(profile.vault, pose_row)
        });
        let vault = self.vault.advance(vault, shares, clock);
        self.lowered_weight = switch.max(vault);

        self.offset = match profile.map(|profile| profile.lowered) {
            Some(ViewmodelMotionGroup::On(pose)) => {
                ViewmodelOffset::from_pose(pose.scaled(self.lowered_weight))
            }
            Some(ViewmodelMotionGroup::Off) | None => ViewmodelOffset::REST,
        };
    }

    /// What this frame's weapon transform takes on top of its placement.
    pub(crate) fn offset(&self) -> ViewmodelOffset {
        self.offset
    }

    #[cfg(test)]
    pub(crate) fn lowered_weight(&self) -> f32 {
        self.lowered_weight
    }
}

/// The weapon's motion profile, from this peer's own content by archetype. The
/// weapon entity never supplies it: on a connected client that entity is built
/// from host tuning, which carries no profile.
fn weapon_profile(
    registry: &EntityRegistry,
    content: &DataRegistry,
    weapon: EntityId,
) -> ResolvedViewmodelMotion {
    let authored = registry
        .get_component::<DescriptorProvenance>(weapon)
        .ok()
        .and_then(|provenance| {
            content.entities.iter().find(|descriptor| {
                descriptor.canonical_name.as_deref() == Some(provenance.canonical_name.as_str())
            })
        })
        .and_then(|descriptor| descriptor.weapon.as_ref()?.viewmodel_motion.as_ref());
    resolve_viewmodel_motion(
        content.default_viewmodel_motion.as_ref(),
        None,
        authored,
        None,
    )
}

#[cfg(test)]
#[path = "layer_tests.rs"]
mod tests;
