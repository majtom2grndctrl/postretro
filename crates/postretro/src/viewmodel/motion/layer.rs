// The motion layer's state and its one advance per render frame.
// See: context/lib/movement.md §1

use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{DataRegistry, EntityId, EntityRegistry};
use postretro_foundation::{
    PlayerMovementComponent, ResolvedViewmodelMotion, ViewmodelMotionGroup, ViewmodelMotionPose,
    resolve_viewmodel_motion,
};

use super::host_reload_clock::HostReloadClock;
use super::idle_drift::IdleDrift;
use super::kick::Kick;
use super::look_lag::LookLag;
use super::offset::ViewmodelOffset;
use super::reload_dip::ReloadDip;
use super::signals::{
    Equip, EquipPhase, WeaponInHand, fire_blocking_vault, landings_of, reload_cycle, shots_by,
    weapon_in_hand,
};
use super::switch_weight::SwitchWeight;
use super::vault_lower::{VaultLower, vault_shares};
use super::{FrameInputs, ResolvedClips};

/// What an empty hand moves by: nothing new, though what already moves settles.
const EMPTY_HAND: ResolvedViewmodelMotion = ResolvedViewmodelMotion {
    lowered: ViewmodelMotionGroup::Off,
    vault: ViewmodelMotionGroup::Off,
    look_lag: ViewmodelMotionGroup::Off,
    fire_kick: ViewmodelMotionGroup::Off,
    landing_kick: ViewmodelMotionGroup::Off,
    reload_dip: ViewmodelMotionGroup::Off,
    idle_drift: ViewmodelMotionGroup::Off,
};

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
    host_reload: HostReloadClock,
    reload_dip: ReloadDip,
    look_lag: LookLag,
    fire_kick: Kick,
    landing_kick: Kick,
    idle_drift: IdleDrift,
    offset: ViewmodelOffset,
}

impl ViewmodelMotion {
    /// Advance by one frame over the pawn's active weapon. Call it once per
    /// frame, after the frame's ticks and whether or not a weapon is drawn, so
    /// `clock.ticks` always counts from the last call. A change of pawn starts
    /// from rest.
    ///
    /// Weapon actions (the lower and the reload dip) always present in full:
    /// they show what the weapon is doing. One that the weapon's own clip shows
    /// does not present at all. The rest is view feel and presents
    /// at the view-feel scale. That scale never reaches an integrator, so
    /// restoring it picks each one up where it has got to.
    pub(crate) fn advance(
        &mut self,
        registry: &EntityRegistry,
        content: &DataRegistry,
        inputs: FrameInputs,
    ) {
        let FrameInputs {
            pawn,
            host_reload,
            look,
            weapon_events,
            movement_events,
            resolved_clips,
            view_feel_scale,
            clock,
        } = inputs;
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
        let profile = hand.map_or(EMPTY_HAND, |hand| {
            weapon_profile(registry, content, hand.weapon)
        });

        let stand_in = hand.map(|hand| equip_to_stand_in_for(hand, resolved_clips));
        let switch = self.switch.advance(stand_in, self.lowered_weight, clock);
        // With no weapon in hand there is nothing for a vault to lower.
        let vault = hand.and_then(|_| fire_blocking_vault(registry, pawn, clock));
        let pose_row = registry
            .get_component::<PlayerMovementComponent>(pawn)
            .ok()
            .and_then(|movement| movement.view_feel.as_ref()?.pose.as_ref()?.vault.as_ref());
        let shares = vault_shares(profile.vault, pose_row);
        let vault = self.vault.advance(vault, shares, clock);
        self.lowered_weight = switch.max(vault);

        let lowered = match profile.lowered {
            ViewmodelMotionGroup::On(pose) => pose.scaled(self.lowered_weight),
            ViewmodelMotionGroup::Off => ViewmodelMotionPose::default(),
        };

        let frame_dt = clock.frame_dt;
        let reload = reload_cycle(hand, host_reload, &mut self.host_reload, clock);
        let dip = self.reload_dip.advance(
            reload.filter(|_| !resolved_clips.reload),
            profile.reload_dip,
            frame_dt,
        );

        let shots = shots_by(pawn, weapon_events);
        let landings = landings_of(pawn, movement_events);
        let idle = !resolved_clips.idle && reload.is_none() && hand.is_some_and(|hand| hand.idle);
        let feel = self.fire_kick.advance(shots, profile.fire_kick, frame_dt)
            + self
                .landing_kick
                .advance(landings, profile.landing_kick, frame_dt)
            + self.idle_drift.advance(idle, profile.idle_drift, frame_dt);
        self.look_lag.advance(look, profile.look_lag, frame_dt);

        self.offset = ViewmodelOffset::from_pose(lowered + dip + feel.scaled(view_feel_scale))
            .swung(self.look_lag.swing(view_feel_scale));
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

/// `hand` without an equip transition that the weapon's own clip shows. Each weapon
/// of a switch answers for the half it is in hand for.
fn equip_to_stand_in_for(hand: WeaponInHand, clips: ResolvedClips) -> WeaponInHand {
    let clip_shows = |equip: &Equip| match equip.phase {
        EquipPhase::Lowering => clips.put_away,
        EquipPhase::Raising => clips.draw,
    };
    WeaponInHand {
        equip: hand.equip.filter(|equip| !clip_shows(equip)),
        ..hand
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

#[cfg(test)]
#[path = "layer_feel_tests.rs"]
mod feel_tests;
