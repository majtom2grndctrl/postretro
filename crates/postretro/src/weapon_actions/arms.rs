// The local player's first-person arms: which model, where it sits against the weapon
// in hand, and the warning each authoring error in it gets.
// See: context/lib/entity_model.md §Components (Weapon clips)

use std::collections::HashSet;

use glam::Mat4;
use postretro_entities::{DataRegistry, EntityId, EntityRegistry};
use postretro_foundation::WeaponPlacementDescriptor;
use postretro_model::elapsed_over_ticks_ms;

use super::clip_links::warn_once;
use super::{WeaponActions, archetype};
use crate::netcode::DEFAULT_WIELDER_CLASS;
use crate::scripting::builtins::data_archetype::find_descriptor;
use crate::scripting_systems::hit_zones::{HitZoneStore, ModelHitZones};
use crate::scripting_systems::viewmodel_arms::{
    ArmsDraw, GRIP_SOCKETS, HOLD_CLIP, RELEASE_SPANS, hold_clip,
};
use crate::viewmodel::motion::FrameClock;

/// The tags and socket each side of an arms model needs, left then right.
const SIDE_PARTS: [&str; 2] = [
    "poseMask `armL` on two bones, `handL` on the hand below them and socket `palm_l` under it",
    "poseMask `armR` on two bones, `handR` on the hand below them and socket `palm_r` under it",
];

/// How long the arms have been held up. It runs on the game tick like every weapon
/// clip.
#[derive(Debug, Default)]
pub(super) struct HoldClock {
    ticks: u64,
    seconds: f64,
}

impl HoldClock {
    pub(super) fn advance(&mut self, clock: FrameClock) {
        self.ticks += u64::from(clock.ticks);
        let behind = 1.0 - f64::from(clock.alpha.clamp(0.0, 1.0));
        let shown = (self.ticks as f64 - behind).max(0.0);
        self.seconds = elapsed_over_ticks_ms(shown, clock.tick_dt) / 1000.0;
    }
}

impl WeaponActions {
    /// The arms `pawn` holds its weapon with, that weapon being placed by `weapon`.
    /// `None` for a player without any.
    ///
    /// Read from `content` each frame, so an edited placement applies at once. The
    /// model it names is always the one the level loaded: a reload holds a new one back.
    pub(crate) fn arms<'a>(
        &self,
        registry: &EntityRegistry,
        content: &'a DataRegistry,
        pawn: EntityId,
        weapon: &WeaponPlacementDescriptor,
    ) -> Option<ArmsDraw<'a>> {
        let wielder = archetype(registry, pawn).unwrap_or(DEFAULT_WIELDER_CLASS);
        let arms = find_descriptor(&content.entities, wielder)?.arms.as_ref()?;
        Some(ArmsDraw {
            model: &arms.model,
            from_weapon: placed(weapon).inverse() * placed(&arms.placement),
            hold_seconds: self.hold_clock.seconds,
        })
    }
}

fn placed(placement: &WeaponPlacementDescriptor) -> Mat4 {
    let (offset, rotation) = placement.camera_space();
    Mat4::from_rotation_translation(rotation, offset)
}

/// Warn about what each player's arms model lacks. A side without its parts stays in
/// `hold`, and a model without that clip does not draw.
pub(super) fn check_arms(
    content: &DataRegistry,
    models: &HitZoneStore,
    warned: &mut HashSet<String>,
) {
    for player in &content.entities {
        let (Some(name), Some(arms)) = (&player.canonical_name, &player.arms) else {
            continue;
        };
        let mut warn = |problem: &str| {
            let model = &arms.model;
            warn_once(warned, format!("`{name}` arms model `{model}`: {problem}"));
        };
        let Some(model) = models.get_by_name(&arms.model) else {
            warn("it is not loaded; no arms draw");
            continue;
        };
        if hold_clip(model).is_none() {
            warn(&format!(
                "it has no skinned clip `{HOLD_CLIP}`; no arms draw"
            ));
            continue;
        }
        for (chain, parts) in model.pose_stack.arm_chains().iter().zip(SIDE_PARTS) {
            if chain.is_none() {
                warn(&format!(
                    "it lacks {parts}; that hand stays in `{HOLD_CLIP}`"
                ));
            }
        }
    }
}

/// Warn, through `warn`, for each span of `viewmodel`'s clip `clip_index` that frees no
/// hand: one the weapon has no grip for, or one that never ends.
pub(super) fn check_release_spans(
    viewmodel: &ModelHitZones,
    clip_index: usize,
    mut warn: impl FnMut(String),
) {
    let Some(clip) = viewmodel.clips.get(clip_index) else {
        return;
    };
    for (span, grip) in RELEASE_SPANS.into_iter().zip(GRIP_SOCKETS) {
        let mut events = clip.events.iter();
        let Some(event) = events.find(|event| event.name == span) else {
            continue;
        };
        let clip = &clip.name;
        if !viewmodel.has_socket(grip) {
            warn(format!(
                "clip `{clip}` frees a hand by `{span}`, but the model has no socket `{grip}`; \
                 the span does nothing"
            ));
        } else if event.end.is_none() {
            warn(format!(
                "clip `{clip}` frees a hand by `{span}`, but the event has no `end`; it does \
                 nothing"
            ));
        }
    }
}

#[cfg(test)]
#[path = "arms_tests.rs"]
mod tests;
