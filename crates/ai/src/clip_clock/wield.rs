// A graph-owned hand swap reads the existing game-time clip clock. Switch
// ownership and its once-only completion live in canonical NPC equipment.
// See: context/lib/entity_model.md §7c (Equipment and switching).

use super::{
    BrainComponent, CLIP_TIME_SLACK, ClipSource, HitZoneStore, TravelVariant, reached, read_clip,
};
use postretro_entities::{EntityId, EntityRegistry, components::mesh::MeshComponent};
use postretro_foundation::{
    ActionVerb, BehaviorGraphDescriptor, BehaviorGraphEnvelope, BehaviorLayerDescriptor,
};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WieldEvent {
    /// The owner or its drawn clip/event cannot time the swap, or this one-shot
    /// instance already passed the event: use the lower's timer.
    Unavailable,
    /// The event is still ahead in this clip instance (a pending redraw starts
    /// a new one), and this window has not reached it.
    Pending,
    /// The event falls in the existing clock's current reached window.
    Reached,
}

/// Read after `settle`, which synchronizes the drawn state and the clock's
/// current window. That window is not per entry: activities sharing a state
/// share its clip. This never mutates attack moments, turn marks or release
/// state. The caller retains this exact activity entry as source until the
/// swap, clearing it on exit/re-entry, graph reseat, step retarget, down/held,
/// a flinch, a knockback throwing the NPC into the air, any foreign
/// interruption, or an `Unavailable` read. Clearing that source at swap
/// supplies the once-only latch, even on loops.
pub(crate) fn wield_event(
    brain: &BrainComponent,
    source: &ClipSource<'_>,
    owner: usize,
    event: &str,
) -> WieldEvent {
    if !brain.activity_at_depth(owner).is_some_and(|(_, activity)| {
        matches!(activity.action.as_ref(), Some(ActionVerb::Wield { .. }))
    }) {
        return WieldEvent::Unavailable;
    }
    let clock = &brain.clip_clock;
    let timing = clock
        .state
        .as_deref()
        .and_then(|state| read_clip(source, state, Some(event)))
        .and_then(|read| Some((read.event?, read.facts()?)));
    let Some((event, facts)) = timing else {
        return WieldEvent::Unavailable;
    };
    // Match the existing attack clock's redraw hold and restart/window rules.
    // Held/down sources use timer fallback at the caller before this read.
    if clock.redraw {
        return WieldEvent::Pending;
    }
    let event = f64::from(event);
    // A wield entered on a tracked one-shot continues its clip, so the window
    // can open past the event. Clip time only grows until a restart, so no
    // later window reaches it: the lower's timer ends the lower, as an attack
    // entered past its moment fires nothing. `reached` makes one pass of a
    // zero-length loop too.
    let one_pass = !(facts.looping && facts.duration > 0.0);
    if one_pass && clock.previous_time + CLIP_TIME_SLACK >= event {
        return WieldEvent::Unavailable;
    }
    if reached(clock.previous_time, clock.time, event, facts) {
        WieldEvent::Reached
    } else {
        WieldEvent::Pending
    }
}

/// Match clip-event attack warning scope: class, drawn state and event, across
/// every available travel variant. An omitted `at` means the silent swap
/// default, so it is deliberately absent from this collection.
pub(super) fn warn_unclipped_wields(
    graph: &BehaviorGraphDescriptor,
    registry: &EntityRegistry,
    clips: &HitZoneStore,
    entity: EntityId,
    warned: &mut HashSet<String>,
) {
    let mut explicit = Vec::new();
    collect_explicit(&graph.envelope, &mut explicit);
    if explicit.is_empty() {
        return;
    }
    let mesh = registry.get_component::<MeshComponent>(entity).ok();
    let class = registry
        .get_component::<postretro_entities::provenance::DescriptorProvenance>(entity)
        .map(|provenance| provenance.canonical_name.as_str())
        .ok()
        .or(mesh.map(|mesh| mesh.model.as_str()))
        .unwrap_or("<unnamed>");
    let states = mesh.and_then(|mesh| mesh.animation.as_ref().map(|animation| (mesh, animation)));
    for (base, event) in explicit {
        for variant in TravelVariant::ALL {
            let name = format!("{base}{}", variant.suffix());
            let Some((mesh, declared)) =
                states.and_then(|(mesh, animation)| Some((mesh, animation.states.get(&name)?)))
            else {
                continue;
            };
            // Read by index or by name, so a runtime spawn bound before its
            // indices fill is checked as it will draw.
            let clip = clips
                .get_by_name(&mesh.model)
                .and_then(|model| model.state_clip(declared.clip_index, &declared.clip));
            let problem = match clip {
                // A variant whose clip does not resolve is never drawn: the
                // base clip plays in its place.
                None if variant != TravelVariant::Base => continue,
                None => "did not resolve",
                Some(clip) if clip.event_time(event).is_none() => "has no such event",
                Some(_) => continue,
            };
            if warned.insert(format!("wield-clip-event:{class}:{name}:{event}")) {
                log::warn!(
                    "[AI] `{class}` animation state `{name}`: clip `{clip}` {problem}, so wield event `{event}` cannot time the swap; the switch uses its lower timer. Warned once per entity class and state.",
                    clip = declared.clip,
                );
            }
        }
    }
}

fn collect_explicit<'a>(
    envelope: &'a BehaviorGraphEnvelope,
    explicit: &mut Vec<(&'a str, &'a str)>,
) {
    for activity in envelope.activities.values() {
        if let (
            Some(ActionVerb::Wield {
                at: Some(event), ..
            }),
            Some(state),
        ) = (activity.action.as_ref(), activity.animation.as_deref())
        {
            explicit.push((state, event));
        }
        for layer in activity.layers.values() {
            if let BehaviorLayerDescriptor::Graph(child) = layer {
                collect_explicit(child, explicit);
            }
        }
    }
}
