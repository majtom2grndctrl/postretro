// The brain's own draw on its mesh: planned before the launch, which reads
// whether it lands, then made, then accounted on the clip clock.
// See: context/lib/entity_model.md §7c

use std::collections::HashSet;

use postretro_entities::components::animation::{
    MeshAnimation, restart_animation_clip, restart_animation_clip_and_fade,
};
use postretro_entities::components::brain::{BrainComponent, TravelVariant};
use postretro_entities::components::mesh::{MeshComponent, SwitchResult, switch_animation_state};
use postretro_entities::{EntityId, EntityRegistry};

use crate::graph_eval::animation_for_path;
use crate::npc_launch::OwnDraw;
use crate::{EnemyOutcome, clip_clock, launch, travel_variants};

pub(crate) fn should_switch_animation(state_changed: bool, moving: bool, latch: bool) -> bool {
    state_changed || moving != latch
}

/// Whether this tick's entry draws an animation, and so draws over any
/// reaction played on the enemy since compute.
pub(super) fn entry_draws(outcome: &EnemyOutcome, moving: bool) -> bool {
    outcome.state_changed && animation_for_path(&outcome.brain, moving).is_some()
}

/// The brain's own draw this apply, planned before the launch.
pub(super) struct OwnDrawPlan {
    /// The knockback's airborne clip is what the enemy shows.
    airborne_presented: bool,
    travel_variant: TravelVariant,
    /// The state to draw, with its travel variant; `None` draws nothing.
    state: Option<String>,
    /// The path or the airborne clip names the state. Otherwise it is the mesh
    /// default, drawn over a reaction for a path that draws nothing, and its
    /// failure leaves no switch of the brain's to have failed.
    own_state: bool,
    /// The drawn clip starts over even when the mesh already draws its state.
    restart: bool,
    /// The mesh shows a clip that is not the activity's own and has had its
    /// time: a reaction, a death pose, the airborne clip. Should the draw fail,
    /// the mesh default goes over it.
    over_other_clip: bool,
    /// A redraw is owed on a mesh whose clip indices are still filling: draw
    /// once they have.
    waits: bool,
    /// What the launch reads of the draw.
    pub(super) own_draw: OwnDraw,
}

/// Plan the brain's own draw: on a state change, a stride stopping or
/// resuming, an airborne launch's clip starting or ending, a directional
/// travel variant changing, or a redraw. A redraw is owed at a flinch's end,
/// on a mesh handed back to the brain, and on landing.
///
/// A flinch stays on screen until it ends: the brain draws nothing over it,
/// not on a stop, a stride resuming, a travel variant changing or the airborne
/// clip coming due. What the enemy shows then is what the redraw picks. An
/// entry that draws has already ended the flinch.
pub(super) fn plan_own_draw(
    registry: &EntityRegistry,
    outcome: &EnemyOutcome,
    moving: bool,
) -> OwnDrawPlan {
    let brain = &outcome.brain;
    let clock = &brain.clip_clock;
    let airborne_clip = launch::airborne_clip(registry, outcome.id, &brain.launch);
    let own_name = airborne_clip.or_else(|| animation_for_path(brain, moving));
    let travel_variant = if airborne_clip.is_some() {
        TravelVariant::Base
    } else {
        travel_variants::presentable(registry, outcome.id, own_name, outcome.travel_variant)
    };
    let flinch_shows = clock.flinch.is_some() && !outcome.flinch_ends;
    let stride_or_entry =
        should_switch_animation(outcome.state_changed, moving, brain.locomotion_moving);
    let own_change = stride_or_entry || travel_variant != brain.presented_travel_variant;
    let landed = brain.launch.airborne_presented && airborne_clip.is_none();
    let took_off = airborne_clip.is_some() && !brain.launch.airborne_presented;
    let animation = registry
        .get_component::<MeshComponent>(outcome.id)
        .ok()
        .and_then(|mesh| mesh.animation.as_ref());
    // An enemy can enter its state before its model binds. That draw failed,
    // and a planted enemy makes no other, so it draws again once the mesh can.
    let bound_since = clock.own_switch_failed
        && !own_change
        && airborne_clip.is_none()
        && animation
            .zip(clock.state.as_deref())
            .is_some_and(|(animation, state)| animation.is_state_usable(state));
    let redraw = clock.redraw || outcome.flinch_ends || landed || bound_since;
    let switch_due = !flinch_shows && (own_change || took_off || redraw);

    let state = switch_due
        .then(|| {
            own_name.or_else(|| {
                animation
                    .filter(|_| redraw)
                    .map(|animation| animation.default_state.as_str())
            })
        })
        .flatten()
        // Only a variant the mesh declares is requested, so a missing
        // `X_left` plays `X` without warning.
        .map(|name| match travel_variant {
            TravelVariant::Base => name.to_string(),
            variant => format!("{name}{}", variant.suffix()),
        });
    // A dropped enemy's fresh mesh fills its clip indices after the tick it
    // lands. Only that draw waits: a waiting draw holds the clip clock, and a
    // model that never binds must not hold an enemy's strikes with it.
    let waits = state.is_some() && clock.redraw && clip_clock::awaits_clips(registry, outcome.id);
    let restart = redraw
        || clock.own_switch_failed
        || outcome.entry_over_flinch
        || animation.map(|animation| animation.switches.get()) != clock.mesh_switches;
    let own_draw = match (state.as_deref(), animation) {
        (Some(_), _) if redraw => OwnDraw::Redraws,
        // Taking off alone leaves the last pose drawn as the launch reads it.
        // An entry or stride the airborne clip hides was never drawn.
        (Some(_), _) if airborne_clip.is_some() && own_change => OwnDraw::Redraws,
        (Some(_), _) if airborne_clip.is_some() => OwnDraw::None,
        (Some(name), Some(animation)) if !animation.is_state_usable(name) => OwnDraw::Fails,
        (Some(_), Some(animation)) => OwnDraw::Aiming {
            restarts: restart || !draws_tracked(animation, brain),
        },
        _ => OwnDraw::None,
    };
    OwnDrawPlan {
        airborne_presented: airborne_clip.is_some() && !flinch_shows,
        travel_variant,
        state,
        own_state: own_name.is_some(),
        restart,
        over_other_clip: redraw || outcome.entry_over_flinch,
        waits,
        own_draw,
    }
}

fn draws_tracked(animation: &MeshAnimation, brain: &BrainComponent) -> bool {
    brain.clip_clock.state.as_deref() == Some(animation.current_state.as_str())
}

/// What making the own draw leaves for the brain's animation latches.
pub(super) struct Drawn {
    airborne_presented: bool,
    travel_variant: TravelVariant,
    result: DrawResult,
}

enum DrawResult {
    /// The brain drew nothing.
    Nothing,
    /// The mesh's clip indices are still filling: the draw stays owed.
    Waits,
    /// The mesh draws the state, having made `switches` switches in all.
    Landed {
        switches: Option<u32>,
        /// It is the state the clock tracks, drawn from its clip's start.
        restarts_clock: bool,
    },
    /// The mesh cannot draw the state. It kept its prior one, or shows its
    /// default instead, having made `default_switches` switches in all.
    Failed { default_switches: Option<u32> },
}

/// Make the planned draw. A failed switch (`UnknownState`/`NotAnimated`) warns
/// ONCE per distinct name and keeps the prior animation: it never aborts the
/// tick. The mesh default goes over a prior animation that has had its time, so
/// a flinch always ends on screen; the brain's own draw has still failed. The
/// latches are still persisted after failures so unresolved clips do not
/// re-request the same switch every tick.
pub(super) fn make_own_draw(
    registry: &mut EntityRegistry,
    outcome: &EnemyOutcome,
    plan: OwnDrawPlan,
    warned: &mut HashSet<String>,
) -> Drawn {
    let result = match plan.state.as_deref() {
        None => DrawResult::Nothing,
        Some(_) if plan.waits => DrawResult::Waits,
        Some(name) => {
            let drawn = match switch_animation_state(registry, outcome.id, name) {
                SwitchResult::Switched => Some(true),
                SwitchResult::AlreadyInState => {
                    if outcome.brain.clip_clock.redraw {
                        let _ = restart_animation_clip_and_fade(registry, outcome.id, name);
                    } else if plan.restart {
                        let _ = restart_animation_clip(registry, outcome.id, name);
                    }
                    Some(plan.restart)
                }
                SwitchResult::UnknownState | SwitchResult::NotAnimated => None,
            };
            match drawn {
                Some(from_start) => DrawResult::Landed {
                    switches: mesh_switches(registry, outcome.id),
                    restarts_clock: from_start
                        && outcome.brain.clip_clock.state.as_deref() == Some(name),
                },
                None => {
                    if warned.insert(format!("anim:{name}")) {
                        log::warn!(
                            "[AI] enemy animation state `{name}` could not be \
                             switched (undeclared/unresolved on the mesh); keeping \
                             the prior animation. Warned once per distinct name."
                        );
                    }
                    if plan.own_state {
                        DrawResult::Failed {
                            default_switches: plan
                                .over_other_clip
                                .then(|| draw_default(registry, outcome.id))
                                .flatten(),
                        }
                    } else {
                        DrawResult::Nothing
                    }
                }
            }
        }
    };
    Drawn {
        airborne_presented: plan.airborne_presented,
        travel_variant: plan.travel_variant,
        result,
    }
}

/// Switch the mesh to its default state. Its switch count if it did.
fn draw_default(registry: &mut EntityRegistry, id: EntityId) -> Option<u32> {
    let default_state = registry
        .get_component::<MeshComponent>(id)
        .ok()?
        .animation
        .as_ref()?
        .default_state
        .clone();
    match switch_animation_state(registry, id, &default_state) {
        SwitchResult::Switched => mesh_switches(registry, id),
        _ => None,
    }
}

impl Drawn {
    /// Fold the animation latches into `brain`, the component as it stands
    /// after this outcome's callbacks.
    pub(super) fn fold_into(
        self,
        brain: &mut BrainComponent,
        outcome: &EnemyOutcome,
        moving: bool,
    ) {
        brain.locomotion_moving = moving;
        brain.launch.airborne_presented = self.airborne_presented;
        brain.presented_travel_variant = self.travel_variant;
        let clock = &mut brain.clip_clock;
        if outcome.flinch_ends {
            clock.flinch = None;
        }
        let handed_back = clock.redraw;
        clock.redraw = matches!(self.result, DrawResult::Waits);
        match self.result {
            DrawResult::Nothing | DrawResult::Waits => {}
            DrawResult::Failed { default_switches } => {
                clock.own_switch_failed = true;
                // The default is the brain's doing, not a new reaction.
                if default_switches.is_some() {
                    clock.mesh_switches = default_switches;
                }
            }
            DrawResult::Landed {
                switches,
                restarts_clock,
            } => {
                // The brain accounts for every switch up to its own: a reaction
                // an earlier outcome played on an entry's tick is drawn over.
                clock.mesh_switches = switches;
                clock.own_switch_failed = false;
                if restarts_clock {
                    if handed_back {
                        clip_clock::rewind_release(clock);
                    }
                    clip_clock::redrawn(clock, outcome.id);
                }
            }
        }
    }
}

/// The mesh's switch count; `None` with no animated mesh.
fn mesh_switches(registry: &EntityRegistry, id: EntityId) -> Option<u32> {
    registry
        .get_component::<MeshComponent>(id)
        .ok()?
        .animation
        .as_ref()
        .map(|animation| animation.switches.get())
}
