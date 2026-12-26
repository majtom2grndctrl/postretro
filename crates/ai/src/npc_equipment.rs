// Resolve graph-owned switch starts and clip endings after the complete
// decision/clip pass, before attack turns or firing can observe the hand.
// See: context/lib/entity_model.md §7c.
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::{
    EnemyOutcome,
    ai_host::AiHost,
    attack_cut::AttackCut,
    clip_clock::{self, ClipSource, WieldEvent},
    graph_eval::animation_for_path,
    launch,
    weapon_controller::AiWeaponControllers,
};
use postretro_entities::components::brain::{BrainComponent, TravelVariant};
use postretro_entities::{EntityRegistry, NpcWieldSource};
use postretro_foundation::ActionVerb;

pub(crate) fn wield_action(brain: &BrainComponent) -> Option<(usize, &str, Option<&str>)> {
    for depth in (0..brain.active_depth()).rev() {
        if let Some(action) = brain
            .activity_at_depth(depth)
            .and_then(|(_, activity)| activity.action.as_ref())
        {
            return match action {
                ActionVerb::Wield { name, at } => Some((depth, name, at.as_deref())),
                ActionVerb::Attack { .. } => None,
            };
        }
    }
    None
}

/// The animation behind the state the clip clock tracks: the path's own, whose
/// travel variants share it, or the drawn state itself at a locomotion rest.
fn paced_state(brain: &BrainComponent) -> Option<&str> {
    let drawn = brain.clip_clock.state.as_deref()?;
    let base = animation_for_path(brain, true)
        .filter(|base| TravelVariant::of_state(base, drawn).is_some());
    Some(base.unwrap_or(drawn))
}

pub(crate) fn apply_switches<H: AiHost + ?Sized>(
    registry: &mut EntityRegistry,
    outcomes: &mut [EnemyOutcome],
    weapons: &mut AiWeaponControllers,
    tick_dt: f32,
    clips: Option<&HitZoneStore>,
    host: &H,
) {
    for outcome in outcomes {
        let id = outcome.id;
        if registry.is_inventory_owned(id) || host.is_quiescent(registry, id) {
            continue;
        }
        // A knockback that throws the NPC into the air counts as leaving the
        // activity, though the brain stays in it: the lower's timer owns the
        // swap for the rest of the switch, so a landing never hands it back.
        let thrown = launch::thrown(&outcome.brain.launch);
        // Leaving and re-entering the same named activity is a new entry too.
        let invalidated = registry
            .npc_equipment(id)
            .and_then(|equipment| equipment.switch())
            .and_then(|switch| switch.source.as_ref())
            .is_some_and(|source| {
                outcome.graph_reseated
                    || outcome
                        .entry_depth
                        .is_some_and(|entry| entry <= source.depth)
                    || outcome.attack_cut == AttackCut::Flinch
                    || thrown
                    || outcome.brain.clip_clock.own_switch_failed
            });
        if invalidated {
            // Retire the old entry before a new request can own this switch.
            registry.clear_npc_wield_source(id);
        }
        // The activity's pace outlasts its hold on the swap: a flinch or a
        // launch leaves the NPC in the activity, so only an entry ends it.
        let left = registry
            .npc_equipment(id)
            .and_then(|equipment| equipment.wield_pace())
            .is_some_and(|pace| {
                outcome.graph_reseated
                    || outcome.entry_depth.is_some_and(|entry| entry <= pace.depth)
            });
        if left {
            registry.end_npc_wield_pace(id);
        }
        let mut new_event = None;
        if let Some((depth, name, at)) = wield_action(&outcome.brain)
            && outcome.entry_depth.is_some_and(|entry| entry <= depth)
        {
            let event = at.unwrap_or("swap");
            let timing = clip_clock::wield_event(
                &outcome.brain,
                &ClipSource {
                    registry,
                    clips,
                    id,
                },
                depth,
                event,
            );
            if weapons.request_graph_switch(
                registry,
                id,
                name,
                NpcWieldSource {
                    depth,
                    event: event.to_owned(),
                    explicit: at.is_some(),
                },
                tick_dt.max(0.0) * 1000.0,
            ) {
                // An entry made while thrown is timed by the lower's timer.
                let timing = if thrown {
                    WieldEvent::Unavailable
                } else {
                    timing
                };
                // Only a clip that times the swap plays at the switch speed.
                if timing != WieldEvent::Unavailable
                    && let Some(state) = paced_state(&outcome.brain)
                {
                    registry.begin_npc_wield_pace(id, depth, state);
                }
                new_event = Some(timing);
            }
        }
        let timing = new_event.or_else(|| {
            let source = registry.npc_equipment(id)?.switch()?.source.as_ref()?;
            Some(clip_clock::wield_event(
                &outcome.brain,
                &ClipSource {
                    registry,
                    clips,
                    id,
                },
                source.depth,
                &source.event,
            ))
        });
        weapons.settle_switch(
            registry,
            id,
            timing == Some(WieldEvent::Unavailable),
            timing == Some(WieldEvent::Reached),
        );
    }
}
