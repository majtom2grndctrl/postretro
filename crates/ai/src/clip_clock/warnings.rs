// Spawn-time warnings for clips that cannot time what a graph asks of them:
// clip-timed attacks, explicit wield events and repeating releases.
// See: context/lib/entity_model.md §7c (Clip-timed attacks; Stances and
//      attacks)

use postretro_entities::components::brain::TravelVariant;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::ActionVerb;

use super::wield;
use crate::scripting_systems::hit_zones::HitZoneStore;

/// Prefix of the warn-once keys for a clip-timed attack whose clip cannot time
/// it, keyed by entity class, drawn state and event: content, not entities.
const UNCLIPPED_MOMENT_WARNING: &str = "clip-event:";

/// Whether `entity`'s clips have bound, so its clip-timed attacks can be
/// checked: its mesh's model is loaded, or it has no animated mesh to wait on.
pub(crate) fn clips_bound(
    registry: &EntityRegistry,
    clips: &HitZoneStore,
    entity: EntityId,
) -> bool {
    registry
        .get_component::<MeshComponent>(entity)
        .ok()
        .filter(|mesh| mesh.animation.is_some())
        .is_none_or(|mesh| clips.get_by_name(&mesh.model).is_some())
}

/// Warn once per entity class and drawn state for every clip-timed attack its
/// clip cannot time: the clip did not resolve, or lacks the event. Checks each
/// activity whose own action fires `at` an event, in its own state and every
/// travel variant of it the mesh can draw. The attack then fires as without
/// `at`. A state the mesh does not declare is spawn validation's warning.
///
/// Also warns for each explicit wield event whose clip cannot time it
/// ([`wield::warn_unclipped_wields`]), then each repeating release
/// ([`warn_repeating_releases`]), against a tick of `tick_dt` seconds.
pub(crate) fn warn_unclipped_moments(
    graph: &postretro_foundation::BehaviorGraphDescriptor,
    registry: &EntityRegistry,
    clips: &HitZoneStore,
    entity: EntityId,
    tick_dt: f32,
    warned: &mut std::collections::HashSet<String>,
) {
    wield::warn_unclipped_wields(graph, registry, clips, entity, warned);
    let mut timed = Vec::new();
    collect_timed_activities(&graph.envelope, &mut timed);
    let mut repeating = Vec::new();
    collect_repeating_releases(&graph.envelope, &mut repeating);
    if timed.is_empty() && repeating.is_empty() {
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
    for (base, event) in timed {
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
                // base clip plays in its place, as `travel_variants::presentable`
                // picks.
                None if variant != TravelVariant::Base => continue,
                None => "did not resolve",
                Some(clip) if clip.event_time(event).is_none() => "has no such event",
                Some(_) => continue,
            };
            if warned.insert(format!("{UNCLIPPED_MOMENT_WARNING}{class}:{name}:{event}")) {
                log::warn!(
                    "[AI] `{class}` animation state `{name}`: clip `{clip}` {problem}, so attack \
                     event `{event}` cannot time it; the attack fires as without `at`. Warned \
                     once per entity class and state.",
                    clip = declared.clip,
                );
            }
        }
    }
    if let Some((mesh, animation)) = states {
        warn_repeating_releases(&repeating, class, mesh, animation, clips, tick_dt, warned);
    }
}

/// Prefix of the warn-once keys for a repeating release that cannot strike
/// once per pass, keyed by entity class and attack.
const REPEATING_RELEASE_WARNING: &str = "repeat:";

/// Warn once per entity class and attack for a repeating release
/// (`passes > 1`) that cannot strike once per pass: its moment, named or the
/// defaulted `hit`, cannot be timed on its state's clip, so it strikes once;
/// or a pass (`clip duration / playbackRate`) is shorter than a tick, so the
/// clock reaches one moment a tick and the passes in between whiff. A planted
/// release draws only its base state, at its fixed rate.
fn warn_repeating_releases(
    repeating: &[RepeatingRelease<'_>],
    class: &str,
    mesh: &MeshComponent,
    animation: &postretro_entities::components::mesh::MeshAnimation,
    clips: &HitZoneStore,
    tick_dt: f32,
    warned: &mut std::collections::HashSet<String>,
) {
    for release in repeating {
        let Some(declared) = animation.states.get(release.state) else {
            continue;
        };
        let clip = clips
            .get_by_name(&mesh.model)
            .and_then(|model| model.state_clip(declared.clip_index, &declared.clip));
        let (attack, state, passes) = (release.attack, release.state, release.passes);
        let untimed = match (clip, release.event) {
            (None, _) => Some("did not resolve"),
            (Some(clip), Some(event)) if clip.event_time(event).is_none() => {
                Some("has no such event")
            }
            _ => None,
        };
        if let Some(problem) = untimed {
            if warned.insert(format!(
                "{REPEATING_RELEASE_WARNING}{class}:{attack}:untimed"
            )) {
                log::warn!(
                    "[AI] `{class}` attack `{attack}`: its release repeats {passes} passes on \
                     state `{state}`, but clip `{clip}` {problem}, so its moment `{event}` cannot \
                     be timed and the release strikes once, not once per pass. Warned once per \
                     entity class and attack.",
                    clip = declared.clip,
                    event = release.event.unwrap_or_default(),
                );
            }
            continue;
        }
        let Some(clip) = clip else { continue };
        let rate = declared.playback_rate();
        let pass = clip.duration / rate;
        if pass < tick_dt
            && warned.insert(format!("{REPEATING_RELEASE_WARNING}{class}:{attack}:short"))
        {
            log::warn!(
                "[AI] `{class}` attack `{attack}`: its release repeats {passes} passes on state \
                 `{state}`, but a pass lasts {pass_ms:.1} ms (clip `{clip}`, {duration_ms:.1} ms, \
                 at playbackRate {rate}), shorter than one {tick_ms:.1} ms tick, so it strikes \
                 at most once a tick and the passes in between whiff. Warned once per entity \
                 class and attack.",
                clip = declared.clip,
                pass_ms = pass * 1000.0,
                duration_ms = clip.duration * 1000.0,
                tick_ms = tick_dt * 1000.0,
            );
        }
    }
}

/// A repeating stance release: its attack, state, pass count and moment.
struct RepeatingRelease<'a> {
    attack: &'a str,
    state: &'a str,
    passes: u32,
    /// The clip event it strikes at, named or the defaulted `hit`.
    event: Option<&'a str>,
}

/// Every activity, at any depth, that repeats its passes (`passes > 1`).
fn collect_repeating_releases<'a>(
    envelope: &'a postretro_foundation::BehaviorGraphEnvelope,
    repeating: &mut Vec<RepeatingRelease<'a>>,
) {
    for activity in envelope.activities.values() {
        if let (Some(passes @ 2..), Some(ActionVerb::Attack { name, at, .. }), Some(state)) = (
            activity.passes,
            activity.action.as_ref(),
            activity.animation.as_deref(),
        ) {
            repeating.push(RepeatingRelease {
                attack: name,
                state,
                passes,
                event: at.as_deref(),
            });
        }
        for layer in activity.layers.values() {
            if let postretro_foundation::BehaviorLayerDescriptor::Graph(child) = layer {
                collect_repeating_releases(child, repeating);
            }
        }
    }
}

/// Every activity, at any depth, whose own action fires at a clip event: its
/// animation state and the event.
fn collect_timed_activities<'a>(
    envelope: &'a postretro_foundation::BehaviorGraphEnvelope,
    timed: &mut Vec<(&'a str, &'a str)>,
) {
    for activity in envelope.activities.values() {
        // A defaulted `at` (a stance release's `hit`) binds silently: a clip
        // without it fires as `at: false` by design.
        if let (
            Some(ActionVerb::Attack {
                at: Some(event),
                at_default: false,
                ..
            }),
            Some(state),
        ) = (activity.action.as_ref(), activity.animation.as_deref())
        {
            timed.push((state, event));
        }
        for layer in activity.layers.values() {
            if let postretro_foundation::BehaviorLayerDescriptor::Graph(child) = layer {
                collect_timed_activities(child, timed);
            }
        }
    }
}
