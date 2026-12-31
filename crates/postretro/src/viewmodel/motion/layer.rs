// The motion layer's state and its one advance per render frame.
// See: context/lib/movement.md §1

use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{DataRegistry, EntityId, EntityRegistry};
use postretro_foundation::{
    PlayerMovementComponent, ResolvedViewmodelMotion, VaultPoseRow, ViewmodelMotionGroup,
    ViewmodelMotionPose, resolve_viewmodel_motion,
};

use super::idle_drift::IdleDrift;
use super::kick::Kick;
use super::look_lag::LookLag;
use super::offset::ViewmodelOffset;
use super::quick_dip::{QuickDip, quick_shares};
use super::reload_dip::ReloadDip;
use super::signals::{
    Equip, EquipPhase, WeaponInHand, fire_blocking_vault, landings_of, reload_cycle, shots_by,
    weapon_in_hand,
};
use super::switch_weight::SwitchWeight;
use super::vault_lower::{VaultLower, vault_shares};
use super::{FrameClock, FrameInputs, ResolvedClips};
use crate::life_state_eye::LookTurn;
use crate::seam_carry::Heirs;
use crate::view_feel::pose::VaultViewInput;

/// What an empty hand moves by: nothing new, though what already moves settles.
const EMPTY_HAND: ResolvedViewmodelMotion = ResolvedViewmodelMotion {
    lowered: ViewmodelMotionGroup::Off,
    vault: ViewmodelMotionGroup::Off,
    quick_melee: ViewmodelMotionGroup::Off,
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
    /// How far the weapon in hand is lowered, 0..=1, by a switch or a vault.
    lowered_weight: f32,
    quick_dip: QuickDip,
    reload_dip: ReloadDip,
    idle_drift: IdleDrift,
    hand: DrawnMotion,
    /// The quick-melee weapon's, at rest while the view does not draw it.
    quick: DrawnMotion,
}

/// What moves either weapon the view draws, each by its own profile.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct DrawnMotion {
    vault: VaultLower,
    look_lag: LookLag,
    fire_kick: Kick,
    landing_kick: Kick,
    offset: ViewmodelOffset,
}

/// What one frame does to every weapon the view draws.
#[derive(Clone, Copy)]
struct Moves<'a> {
    vault: Option<VaultViewInput>,
    vault_row: Option<&'a VaultPoseRow>,
    look: LookTurn,
    landings: u32,
    view_feel_scale: f32,
    clock: FrameClock,
}

impl DrawnMotion {
    fn vault_weight(&mut self, profile: &ResolvedViewmodelMotion, moves: Moves<'_>) -> f32 {
        let shares = vault_shares(profile.vault, moves.vault_row);
        self.vault.advance(moves.vault, shares, moves.clock)
    }

    /// Kick for `strikes`, lag behind the look, and set the offset over what the weapon
    /// is doing (`action`) and the `drift` of one that does nothing.
    fn settle(
        &mut self,
        profile: &ResolvedViewmodelMotion,
        moves: Moves<'_>,
        strikes: u32,
        action: ViewmodelMotionPose,
        drift: ViewmodelMotionPose,
    ) {
        let (scale, dt) = (moves.view_feel_scale, moves.clock.frame_dt);
        let feel = self.fire_kick.advance(strikes, profile.fire_kick, dt)
            + (self.landing_kick).advance(moves.landings, profile.landing_kick, dt)
            + drift;
        self.look_lag.advance(moves.look, profile.look_lag, dt);
        self.offset = ViewmodelOffset::from_pose(action + feel.scaled(scale))
            .swung(self.look_lag.swing(scale));
    }
}

impl ViewmodelMotion {
    /// Advance by one frame over the weapons the pawn's view draws. Call it once per
    /// frame, after the frame's ticks and whether or not a weapon is drawn, so
    /// `clock.ticks` always counts from the last call. A change of pawn starts
    /// from rest.
    ///
    /// Weapon actions (the lower and both dips) always present in full:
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
            swing,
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
        let profile_of = |weapon| weapon_profile(registry, content, weapon);
        let profile = hand.map_or(EMPTY_HAND, |hand| profile_of(hand.weapon));
        let quick = swing.quick;
        let movement = registry.get_component::<PlayerMovementComponent>(pawn).ok();
        let moves = Moves {
            // With no weapon drawn there is nothing for a vault to lower.
            vault: (hand.is_some() || quick.is_some())
                .then(|| fire_blocking_vault(registry, pawn, clock))
                .flatten(),
            vault_row: movement
                .and_then(|movement| movement.view_feel.as_ref()?.pose.as_ref()?.vault.as_ref()),
            look,
            landings: landings_of(pawn, movement_events),
            view_feel_scale,
            clock,
        };

        let stand_in = hand.map(|hand| equip_to_stand_in_for(hand, resolved_clips));
        let switch = self.switch.advance(stand_in, self.lowered_weight, clock);
        self.lowered_weight = switch.max(self.hand.vault_weight(&profile, moves));
        let lowered = lowered_pose(&profile);
        let (makes_way, posed) = match profile.quick_melee {
            ViewmodelMotionGroup::On(dip) => (dip.pose(lowered), dip.has_pose()),
            // What is left of the last weapon's dip.
            ViewmodelMotionGroup::Off => (lowered, false),
        };
        // It makes way for what is drawn, and stands in for what is not if told how.
        let unseen = swing.unseen.filter(|_| posed);
        let shares = quick_shares(profile.quick_melee);
        let quick_dip = self.quick_dip.advance(quick.or(unseen), shares, clock);

        let reload = reload_cycle(hand, host_reload, clock);
        let dip = self.reload_dip.advance(
            reload.filter(|_| !resolved_clips.reload),
            profile.reload_dip,
            clock.frame_dt,
        );
        let idle = !resolved_clips.idle && reload.is_none() && hand.is_some_and(|hand| hand.idle);
        let drift = (self.idle_drift).advance(idle, profile.idle_drift, clock.frame_dt);

        // Under both, no further down than the one that has it lower.
        let action = lowered.scaled(self.lowered_weight)
            + makes_way.scaled(quick_dip * (1.0 - self.lowered_weight))
            + dip;
        let kicks = match unseen {
            Some(_) => 0,
            None => swing.bare_strikes,
        };
        let strikes = shots_by(pawn, weapon_events) + kicks;
        self.hand.settle(&profile, moves, strikes, action, drift);

        let Some(quick) = quick else {
            self.quick = DrawnMotion::default();
            return;
        };
        let profile = profile_of(quick.weapon);
        let action = lowered_pose(&profile).scaled(self.quick.vault_weight(&profile, moves));
        let at_rest = ViewmodelMotionPose::default();
        self.quick
            .settle(&profile, moves, quick.bare_strikes, action, at_rest);
    }

    /// Past a seam: whoever stands in for the pawn, and for its weapons, moves on
    /// from here. Another pawn starts from rest.
    pub(crate) fn pass_to(&mut self, heirs: &Heirs) {
        let Some(pawn) = heirs.passed(self.pawn) else {
            *self = Self::default();
            return;
        };
        self.pawn = Some(pawn);
        self.switch.pass_to(heirs);
        self.quick_dip.pass_to(heirs);
    }

    /// What this frame's transform of the weapon in hand takes on top of its placement.
    pub(crate) fn offset(&self) -> ViewmodelOffset {
        self.hand.offset
    }

    /// [`Self::offset`] of the quick-melee weapon.
    pub(crate) fn quick_offset(&self) -> ViewmodelOffset {
        self.quick.offset
    }

    #[cfg(test)]
    pub(crate) fn lowered_weight(&self) -> f32 {
        self.lowered_weight
    }
}

fn lowered_pose(profile: &ResolvedViewmodelMotion) -> ViewmodelMotionPose {
    match profile.lowered {
        ViewmodelMotionGroup::On(pose) => pose,
        ViewmodelMotionGroup::Off => ViewmodelMotionPose::default(),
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

/// `weapon`'s motion profile, from this peer's own content by archetype. The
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
