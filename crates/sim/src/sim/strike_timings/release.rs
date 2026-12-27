// The clip moments that time an NPC's attack, for its rows in the strike table.
// A running swing reads its own from the clip clock.
// See: context/lib/entity_model.md §7c (Clip-timed attacks)

use postretro_entities::EntityTypeDescriptor;
use postretro_entities::data_descriptors::MeshDescriptor;
use postretro_foundation::{
    ActionVerb, BehaviorGraphEnvelope, BehaviorLayerDescriptor, ClipMoments, whole_ms,
};

use crate::scripting_systems::hit_zones::HitZoneStore;

/// One of an attack's moments: where its event is a span, the clip it is in and
/// how long it holds the window open at the rate its state plays. `None` for an
/// event with no length.
type Span<'a> = Option<(&'a str, u32)>;

/// The moments `attack` swings at, in the order its clip plays them: those of
/// the first activity that fires it at a span, else of the first that fires it
/// at any event its clip has. Empty for an attack no clip times.
pub(super) fn moments_of_attack<'a>(
    descriptor: &'a EntityTypeDescriptor,
    attack: &str,
    models: &HitZoneStore,
) -> Vec<Span<'a>> {
    let (Some(graph), Some(mesh)) = (&descriptor.behavior, &descriptor.mesh) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    in_envelope(&graph.envelope, None, attack, &mut |state, at| {
        found.push(moments_of_state(mesh, state, at, models));
    });
    let spanning = found
        .iter()
        .position(|moments| moments.iter().any(Option::is_some));
    let first = spanning.or_else(|| found.iter().position(|moments| !moments.is_empty()));
    first.map_or_else(Vec::new, |first| found.swap_remove(first))
}

/// Visit the state and events of every activity that fires `attack`.
/// `inherited`: the state an activity without its own draws.
fn in_envelope<'a>(
    envelope: &'a BehaviorGraphEnvelope,
    inherited: Option<&'a str>,
    attack: &str,
    visit: &mut dyn FnMut(&'a str, &'a ClipMoments),
) {
    for activity in envelope.activities.values() {
        let state = activity.animation.as_deref().or(inherited);
        if let (Some(ActionVerb::Attack { name, at, .. }), Some(state)) = (&activity.action, state)
            && let Some(at) = at.as_ref().filter(|_| name == attack)
        {
            visit(state, at);
        }
        for layer in activity.layers.values() {
            if let BehaviorLayerDescriptor::Graph(nested) = layer {
                in_envelope(nested, state, attack, visit);
            }
        }
    }
}

fn moments_of_state<'a>(
    mesh: &'a MeshDescriptor,
    state: &str,
    at: &ClipMoments,
    models: &HitZoneStore,
) -> Vec<Span<'a>> {
    let Some(state) = mesh.animations.get(state) else {
        return Vec::new();
    };
    let Some(clip) = models
        .get_by_name(&mesh.model)
        .and_then(|model| model.state_clip(state.clip_index, &state.clip))
    else {
        return Vec::new();
    };
    let mut marked: Vec<_> = at
        .iter()
        .filter_map(|event| clip.events.iter().find(|marked| marked.name == event))
        .collect();
    // Stable, so events at one time keep the order `at` lists, as they fire.
    marked.sort_by(|a, b| a.time.total_cmp(&b.time));
    let span = |time: f32, end: f32| {
        let length = f64::from(end) - f64::from(time);
        whole_ms(length / f64::from(state.playback_rate()))
    };
    marked
        .iter()
        .map(|event| Some((state.clip.as_str(), span(event.time, event.end?))))
        .collect()
}
