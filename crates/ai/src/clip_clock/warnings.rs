// Spawn-time warnings for clips that cannot time what a graph asks of them:
// clip-timed attacks, explicit wield events and repeating releases.
// See: context/lib/entity_model.md §7c (Clip-timed attacks; Stances and
//      attacks)

use postretro_entities::components::brain::TravelVariant;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::{ActionVerb, ClipMoments};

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

/// Warn once per entity class and drawn state for every clip event an attack
/// fires at and its clip cannot time: the clip did not resolve, or lacks the
/// event. Checks each activity whose own action names events in `at`, in its own
/// state and every travel variant of it the mesh can draw. The attack then fires
/// at the events the clip has. With none of them a stance release tries once, on
/// its first tick, and any other activity fires as without `at`. A state the mesh
/// does not declare is spawn validation's warning.
///
/// Also warns for each explicit wield event whose clip cannot time it
/// ([`wield::warn_unclipped_wields`]), then each repeating release
/// ([`warn_repeating_releases`]), against a tick of `tick_dt` seconds. `swings`
/// says whether an attack swings a strike, its own or a carried weapon's.
pub(crate) fn warn_unclipped_moments(
    graph: &postretro_foundation::BehaviorGraphDescriptor,
    swings: &dyn Fn(&str) -> bool,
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
    collect_repeating_releases(&graph.envelope, swings, &mut repeating);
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
    for TimedActivity { base, at, release } in timed {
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
            let has = |event: &str| clip.is_some_and(|clip| clip.event_time(event).is_some());
            let problem = match clip {
                // A variant whose clip does not resolve is never drawn: the
                // base clip plays in its place, as `travel_variants::presentable`
                // picks.
                None if variant != TravelVariant::Base => continue,
                None => "did not resolve",
                Some(_) => "has no such event",
            };
            let outcome = if at.iter().any(has) {
                "never fires; the attack still fires at its others"
            } else if release {
                "cannot time it; the release tries once, on its first tick"
            } else {
                "cannot time it; the attack fires as without `at`"
            };
            for event in at.iter().filter(|event| !has(event)) {
                if warned.insert(format!("{UNCLIPPED_MOMENT_WARNING}{class}:{name}:{event}")) {
                    log::warn!(
                        "[AI] `{class}` animation state `{name}`: clip `{clip}` {problem}, so \
                         attack event `{event}` {outcome}. Warned once per entity class and state.",
                        clip = declared.clip,
                    );
                }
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
/// (`passes > 1`) that cannot strike on every pass: none of its moments, named
/// or the defaulted `hit`, can be timed on its state's clip, so it strikes once;
/// or it fires a gun, which starts at most once a tick, and a pass (`clip
/// duration / playbackRate`) is shorter than one. A swing counts every pass.
/// A planted release draws only its base state, at its fixed rate.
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
        let untimed = match (clip, release.at) {
            (None, _) => Some("did not resolve"),
            (Some(clip), Some(at)) if at.iter().all(|event| clip.event_time(event).is_none()) => {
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
                     state `{state}`, but clip `{clip}` {problem}, so it cannot time {events}, \
                     and the release strikes once, not once per pass. Warned once per \
                     entity class and attack.",
                    clip = declared.clip,
                    events = release.at.map_or(String::from("its strike"), event_names),
                );
            }
            continue;
        }
        let Some(clip) = clip.filter(|_| !release.swings) else {
            continue;
        };
        let rate = declared.playback_rate();
        let pass = clip.duration / rate;
        if pass < tick_dt
            && warned.insert(format!("{REPEATING_RELEASE_WARNING}{class}:{attack}:short"))
        {
            log::warn!(
                "[AI] `{class}` attack `{attack}`: its release repeats {passes} passes on state \
                 `{state}`, but a pass lasts {pass_ms:.1} ms (clip `{clip}`, {duration_ms:.1} ms, \
                 at playbackRate {rate}), shorter than one {tick_ms:.1} ms tick, and a gun fires \
                 at most once a tick, so the passes in between are lost. Warned once per entity \
                 class and attack.",
                clip = declared.clip,
                pass_ms = pass * 1000.0,
                duration_ms = clip.duration * 1000.0,
                tick_ms = tick_dt * 1000.0,
            );
        }
    }
}

/// A repeating stance release: its attack, state, pass count and moments.
struct RepeatingRelease<'a> {
    attack: &'a str,
    state: &'a str,
    passes: u32,
    /// The clip events it strikes at, named or the defaulted `hit`.
    at: Option<&'a ClipMoments>,
    /// It swings a strike, its own or a carried weapon's, rather than fire a gun.
    swings: bool,
}

/// Every activity, at any depth, that repeats its passes (`passes > 1`).
fn collect_repeating_releases<'a>(
    envelope: &'a postretro_foundation::BehaviorGraphEnvelope,
    swings: &dyn Fn(&str) -> bool,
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
                at: at.as_ref(),
                swings: swings(name),
            });
        }
        for layer in activity.layers.values() {
            if let postretro_foundation::BehaviorLayerDescriptor::Graph(child) = layer {
                collect_repeating_releases(child, swings, repeating);
            }
        }
    }
}

/// The events as a sentence lists them: `` `a`, `b` ``.
fn event_names(at: &ClipMoments) -> String {
    let names: Vec<_> = at.iter().map(|event| format!("`{event}`")).collect();
    names.join(", ")
}

/// An activity whose own action fires at clip events.
struct TimedActivity<'a> {
    /// Its animation state.
    base: &'a str,
    at: &'a ClipMoments,
    /// A stance's release, whose rows wait on the moment.
    release: bool,
}

/// Every activity, at any depth, whose own action fires at clip events.
fn collect_timed_activities<'a>(
    envelope: &'a postretro_foundation::BehaviorGraphEnvelope,
    timed: &mut Vec<TimedActivity<'a>>,
) {
    for (name, activity) in &envelope.activities {
        // A defaulted `at` (a stance release's `hit`) binds silently: a clip
        // without it fires as `at: false` by design.
        if let (
            Some(ActionVerb::Attack {
                at: Some(at),
                at_default: false,
                ..
            }),
            Some(state),
        ) = (activity.action.as_ref(), activity.animation.as_deref())
        {
            let rows = envelope.transitions.get(name);
            timed.push(TimedActivity {
                base: state,
                at,
                release: rows.is_some_and(|rows| rows.iter().any(|row| row.after_moment)),
            });
        }
        for layer in activity.layers.values() {
            if let postretro_foundation::BehaviorLayerDescriptor::Graph(child) = layer {
                collect_timed_activities(child, timed);
            }
        }
    }
}
