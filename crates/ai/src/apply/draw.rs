// The brain's own draw on its mesh: planned before the launch, which reads
// whether it lands, then made, then accounted on the clip clock.
// See: context/lib/entity_model.md §7c

use std::collections::HashSet;

use postretro_entities::components::brain::{BrainComponent, Interruption, TravelVariant};
use postretro_entities::components::mesh::{MeshComponent, SwitchResult, switch_animation_state};

use crate::clip_clock;
use crate::graph_eval::animation_for_path;
use crate::npc_launch;
use crate::{launch, travel_variants};

pub(crate) fn should_switch_animation(state_changed: bool, moving: bool, latch: bool) -> bool {
    state_changed || moving != latch
}

/// The brain's own draw this apply, planned before the launch.
pub(super) struct OwnDrawPlan<'a> {
    /// The knockback's airborne clip to draw, if any.
    airborne_clip: Option<&'a str>,
    /// The state the path draws (or the airborne clip).
    animation_name: Option<&'a str>,
    travel_variant: TravelVariant,
    /// A dropped enemy's fresh mesh asks for a redraw.
    redraw: bool,
    /// The brain switches the mesh this apply.
    switch_due: bool,
    /// What the launch reads of the switch: an activity entry, or a stride or
    /// travel-variant change, onto a state the mesh can draw makes the enemy
    /// aiming; one onto a state it cannot draw fails and leaves no pose.
    pub(super) own_draw: npc_launch::OwnDraw,
}

/// Plan the brain's own draw: on a state change, a stride stopping or
/// resuming, an airborne launch's clip starting or ending, a directional
/// travel variant changing, or a dropped enemy's fresh mesh asking for a
/// redraw.
///
/// A flinch over a release or recover stays on screen until the enemy leaves
/// the activity: the brain never draws the strike over it, not on a stop, a
/// stride resuming or a travel variant changing. That holds for one an
/// earlier slot's contact hit just switched in too, which the next compute
/// reads as foreign and starts a flinch on. Not on an entry tick: there the
/// entry's own switch draws over such a flinch, a recover's as any other's,
/// and the next compute reads no foreign switch, so no flinch starts. That
/// absorption is the same one a clip-timed attack's entry makes.
pub(super) fn plan_own_draw<'a>(
    registry: &postretro_entities::EntityRegistry,
    outcome: &'a crate::EnemyOutcome,
    moving: bool,
) -> OwnDrawPlan<'a> {
    let airborne_clip = launch::airborne_clip(registry, outcome.id, &outcome.brain.launch);
    let animation_name = airborne_clip.or_else(|| animation_for_path(&outcome.brain, moving));
    let travel_variant = if airborne_clip.is_some() {
        TravelVariant::Base
    } else {
        travel_variants::presentable(registry, outcome.id, animation_name, outcome.travel_variant)
    };
    // A redraw request stays pending only while the fresh mesh's clip
    // indices are still filling; a drawn state restarts the clock. A switch
    // since compute (an earlier slot's contact hit) flinched the fresh mesh:
    // the flinch stays on screen and the redraw is dropped, as compute drops
    // it for a switch before the AI stage. The next compute's check reads
    // that switch as foreign and cancels the moment.
    let switches = mesh_switches(registry, outcome.id);
    let seen = outcome.brain.clip_clock.mesh_switches;
    let redraw = outcome.brain.clip_clock.redraw && switches == seen;
    let flinch_shows = !outcome.state_changed
        && (outcome.brain.clip_clock.flinch.is_some()
            || (clip_clock::routes_flinches(&outcome.brain) && switches != seen));
    let stride_or_entry = should_switch_animation(
        outcome.state_changed,
        moving,
        outcome.brain.locomotion_moving,
    );
    let variant_changed = travel_variant != outcome.brain.presented_travel_variant;
    let switch_due = !flinch_shows
        && (stride_or_entry
            || airborne_clip.is_some() != outcome.brain.launch.airborne_presented
            || variant_changed
            || redraw);
    // Only an entry or a stride or variant change makes the launch tick
    // aiming; a redraw tick and the airborne clip's edges do not. A redraw
    // whose clip is still filling waits rather than failing.
    let own_draw = match drawable_name(animation_name, travel_variant) {
        Some(name)
            if switch_due && airborne_clip.is_none() && (stride_or_entry || variant_changed) =>
        {
            let usable = registry
                .get_component::<MeshComponent>(outcome.id)
                .ok()
                .and_then(|mesh| mesh.animation.as_ref())
                .is_some_and(|animation| animation.is_state_usable(&name));
            if usable {
                npc_launch::OwnDraw::Aiming
            } else if redraw {
                npc_launch::OwnDraw::None
            } else {
                npc_launch::OwnDraw::Fails
            }
        }
        _ => npc_launch::OwnDraw::None,
    };
    OwnDrawPlan {
        airborne_clip,
        animation_name,
        travel_variant,
        redraw,
        switch_due,
        own_draw,
    }
}

/// What making the own draw leaves for the brain's animation latches.
pub(super) struct Drawn {
    airborne_presented: bool,
    travel_variant: TravelVariant,
    /// `None` when the brain made no switch.
    own_switch: Option<OwnSwitch>,
    /// The redraw a fresh mesh asked for still waits on its clip.
    redraw_pending: bool,
    /// The mesh draws the tracked state again, from its start.
    redrawn: bool,
    interruption: Interruption,
}

/// What the mesh draws in place of the brain's own state as the launch reads
/// it. A switch since compute (a reaction an earlier outcome's contact hit ran
/// on this enemy) is foreign.
pub(super) fn interruption_since_compute(
    registry: &postretro_entities::EntityRegistry,
    outcome: &crate::EnemyOutcome,
) -> Interruption {
    if mesh_switches(registry, outcome.id) != outcome.brain.clip_clock.mesh_switches {
        Interruption::Foreign
    } else {
        outcome.brain.clip_clock.interruption
    }
}

/// Make the planned draw: request the selected animation name for the new
/// graph/locomotion state. A failed switch (`UnknownState`/`NotAnimated`) warns
/// ONCE per distinct name and keeps the prior animation — it never aborts the
/// tick. The latches are still persisted after failures so unresolved clips do
/// not re-request the same switch every tick.
pub(super) fn make_own_draw(
    registry: &mut postretro_entities::EntityRegistry,
    outcome: &crate::EnemyOutcome,
    plan: OwnDrawPlan<'_>,
    mut interruption: Interruption,
    warned: &mut HashSet<String>,
) -> Drawn {
    let OwnDrawPlan {
        airborne_clip,
        animation_name,
        travel_variant,
        redraw,
        switch_due,
        ..
    } = plan;
    let mut own_switch = None;
    let mut redraw_pending = false;
    let mut redrawn = false;
    if switch_due {
        // Only a variant the mesh declares is requested, so a missing
        // `X_left` plays `X` without warning.
        let variant_name = animation_name
            .filter(|_| travel_variant != TravelVariant::Base)
            .map(|name| format!("{name}{}", travel_variant.suffix()));
        if let Some(name) = variant_name.as_deref().or(animation_name) {
            let tracked = outcome.brain.clip_clock.state.as_deref() == Some(name);
            let before = mesh_switches(registry, outcome.id);
            if redraw && declared_but_unresolved(registry, outcome.id, name) {
                // A dropped enemy's fresh mesh fills its clip indices after
                // the tick it lands: draw once they resolve.
                redraw_pending = true;
            } else {
                match switch_animation_state(registry, outcome.id, name) {
                    SwitchResult::Switched => {
                        redrawn = tracked;
                        own_switch = Some(OwnSwitch {
                            before,
                            after: mesh_switches(registry, outcome.id),
                        });
                        interruption = Interruption::None;
                    }
                    // The fresh mesh already draws the state, from its
                    // start at the drop.
                    SwitchResult::AlreadyInState => {
                        redrawn = redraw && tracked;
                        interruption = Interruption::None;
                    }
                    SwitchResult::UnknownState | SwitchResult::NotAnimated => {
                        // The mesh keeps its prior state: no pose to fire
                        // from, unless a switch the brain did not make shows.
                        if interruption != Interruption::Foreign {
                            interruption = Interruption::FailedOwnSwitch;
                        }
                        if warned.insert(format!("anim:{name}")) {
                            log::warn!(
                                "[AI] enemy animation state `{name}` could not be \
                                 switched (undeclared/unresolved on the mesh); keeping \
                                 the prior animation. Warned once per distinct name."
                            );
                        }
                    }
                }
            }
        }
    }
    Drawn {
        airborne_presented: airborne_clip.is_some(),
        travel_variant,
        own_switch,
        redraw_pending,
        redrawn,
        interruption,
    }
}

impl Drawn {
    /// Fold the animation latches into `brain`, the component as it stands
    /// after this outcome's callbacks.
    pub(super) fn fold_into(
        self,
        brain: &mut BrainComponent,
        outcome: &crate::EnemyOutcome,
        moving: bool,
    ) {
        brain.locomotion_moving = moving;
        brain.launch.airborne_presented = self.airborne_presented;
        brain.presented_travel_variant = self.travel_variant;
        // The brain's own switch overwrites the count a foreign switch
        // left, so it reads a switch absorbed since compute here: an
        // earlier outcome's contact hit playing an impact clip flinched
        // the swing under way, though this switch drew over it. On an
        // entry tick the entry's own clip replaced it before the swing
        // began. Without an own switch, the next compute's check reads
        // any later switch this tick.
        if let Some(own) = self.own_switch {
            if !outcome.state_changed
                && let (Some(seen), Some(before)) = (brain.clip_clock.mesh_switches, own.before)
                && seen != before
            {
                brain.clip_clock.moment_open = false;
            }
            brain.clip_clock.mesh_switches = own.after;
        }
        brain.clip_clock.redraw = self.redraw_pending;
        brain.clip_clock.interruption = self.interruption;
        if self.redrawn {
            clip_clock::redrawn(&mut brain.clip_clock, outcome.id);
        }
    }
}

/// The name the own draw requests: the travel variant's when one presents.
fn drawable_name(animation_name: Option<&str>, travel_variant: TravelVariant) -> Option<String> {
    let name = animation_name?;
    Some(if travel_variant == TravelVariant::Base {
        name.to_string()
    } else {
        format!("{name}{}", travel_variant.suffix())
    })
}

/// The brain's own animation switch this tick, as the clip clock accounts it.
struct OwnSwitch {
    /// The mesh's switch count just before the switch.
    before: Option<u32>,
    /// The mesh's switch count the switch left.
    after: Option<u32>,
}

/// The mesh declares `state`, but its clip index has not filled yet.
fn declared_but_unresolved(
    registry: &postretro_entities::EntityRegistry,
    id: postretro_entities::EntityId,
    state: &str,
) -> bool {
    registry
        .get_component::<postretro_entities::components::mesh::MeshComponent>(id)
        .ok()
        .and_then(|mesh| mesh.animation.as_ref())
        .and_then(|animation| animation.states.get(state))
        .is_some_and(|declared| declared.clip_index.is_none())
}

/// The mesh's switch count, read around the brain's own switch.
fn mesh_switches(
    registry: &postretro_entities::EntityRegistry,
    id: postretro_entities::EntityId,
) -> Option<u32> {
    registry
        .get_component::<postretro_entities::components::mesh::MeshComponent>(id)
        .ok()?
        .animation
        .as_ref()
        .map(|animation| animation.switches.get())
}
