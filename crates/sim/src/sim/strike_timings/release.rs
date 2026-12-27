// The clip span that times an NPC's attack, for its row in the strike table. A
// running swing reads its own from the clip clock.
// See: context/lib/entity_model.md §7c (Clip-timed attacks)

use postretro_entities::EntityTypeDescriptor;
use postretro_entities::data_descriptors::MeshDescriptor;
use postretro_foundation::{ActionVerb, BehaviorGraphEnvelope, BehaviorLayerDescriptor, whole_ms};

use crate::scripting_systems::hit_zones::HitZoneStore;

/// The clip whose span times `attack`, and how long that span holds the window
/// open at the rate its state plays. `None` for an attack no span times.
pub(super) fn span_of_attack<'a>(
    descriptor: &'a EntityTypeDescriptor,
    attack: &str,
    models: &HitZoneStore,
) -> Option<(&'a str, u32)> {
    let graph = descriptor.behavior.as_ref()?;
    let mesh = descriptor.mesh.as_ref()?;
    in_envelope(&graph.envelope, None, attack, &|state, event| {
        span_of_state(mesh, state, event, models)
    })
}

/// The clip and span of a mesh state's named event.
type SpanOf<'a, 'r> = &'r dyn Fn(&'a str, &str) -> Option<(&'a str, u32)>;

/// The first span `read` finds among the activities that fire `attack`.
/// `inherited`: the state an activity without its own draws.
fn in_envelope<'a>(
    envelope: &'a BehaviorGraphEnvelope,
    inherited: Option<&'a str>,
    attack: &str,
    read: SpanOf<'a, '_>,
) -> Option<(&'a str, u32)> {
    envelope.activities.values().find_map(|activity| {
        let state = activity.animation.as_deref().or(inherited);
        let own = match &activity.action {
            Some(ActionVerb::Attack {
                name,
                at: Some(event),
                ..
            }) if name == attack => state.and_then(|state| read(state, event)),
            _ => None,
        };
        own.or_else(|| {
            activity.layers.values().find_map(|layer| match layer {
                BehaviorLayerDescriptor::Graph(nested) => in_envelope(nested, state, attack, read),
                BehaviorLayerDescriptor::Selector(_) => None,
            })
        })
    })
}

fn span_of_state<'a>(
    mesh: &'a MeshDescriptor,
    state: &str,
    event: &str,
    models: &HitZoneStore,
) -> Option<(&'a str, u32)> {
    let state = mesh.animations.get(state)?;
    let model = models.get_by_name(&mesh.model)?;
    let clip = model.state_clip(state.clip_index, &state.clip)?;
    let span = clip.events.iter().find(|marked| marked.name == event)?;
    let length = f64::from(span.end?) - f64::from(span.time);
    Some((
        &state.clip,
        whole_ms(length / f64::from(state.playback_rate())),
    ))
}
