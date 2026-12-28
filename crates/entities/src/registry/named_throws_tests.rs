use postretro_foundation::NamedThrowRequest;

use super::*;
use crate::reactions::emitter::{Emitter, EventMoment, ImpactContact, ThrowSite};

fn at_origin(moment: Option<EventMoment>) -> ThrowSite {
    ThrowSite::Event {
        emitter: Emitter::Entity {
            id: EntityId::from_raw(4),
            origin: Vec3::Y,
        },
        moment,
    }
}

fn stamps(throws: &[NamedThrowRequest]) -> Vec<(u64, u32, f32)> {
    throws
        .iter()
        .map(|throw| (throw.tick, throw.order, throw.age_secs))
        .collect()
}

/// Two ticks each raise two events whose reactions throw. Whether the ticks
/// share a frame or not, every throw keeps its event's tick, age and place.
#[test]
fn an_events_throw_is_placed_by_its_event_however_ticks_share_frames() {
    const AGES: [f32; 2] = [-0.02, -0.01];
    let run = |ticks_a_frame: usize| {
        let mut registry = EntityRegistry::new();
        let mut drained = Vec::new();
        let mut waiting = Vec::new();
        for (index, age_secs) in AGES.into_iter().enumerate() {
            registry.advance_host_tick();
            registry.set_hit_age_secs(age_secs);
            // A hit of the tick takes a place of its own.
            registry.next_throw_stamp();
            let moment = EventMoment {
                tick: registry.host_tick(),
                age_secs,
            };
            waiting.extend([moment, moment]);
            if (index + 1) % ticks_a_frame == 0 {
                registry.set_hit_age_secs(0.0);
                for moment in waiting.drain(..) {
                    registry.throw_named_effect("sparks", &at_origin(Some(moment)));
                }
                drained.extend(registry.take_named_throws());
            }
        }
        stamps(&drained)
    };
    let apart = run(1);
    assert_eq!(apart, run(2));
    assert_eq!(apart.len(), 4);
    let mut places: Vec<_> = apart
        .iter()
        .map(|(tick, order, _)| (*tick, *order))
        .collect();
    places.dedup();
    assert_eq!(places.len(), 4, "no two share a place");
}

#[test]
fn a_throw_with_no_moment_happens_now_among_the_ticks_hits() {
    let mut registry = EntityRegistry::new();
    let tick = registry.advance_host_tick();
    registry.set_hit_age_secs(-0.25);
    assert_eq!(registry.next_throw_stamp(), (tick, 0));
    registry.throw_named_effect("sparks", &at_origin(None));
    assert_eq!(registry.next_throw_stamp(), (tick, 2));
    assert_eq!(stamps(&registry.take_named_throws()), [(tick, 1, -0.25)]);
}

#[test]
fn contacts_throw_once_each_with_their_own_facts() {
    let mut registry = EntityRegistry::new();
    let contact = |x: f32| ImpactContact {
        direction: Vec3::NEG_Z,
        ..ImpactContact::new(Vec3::X * x, Vec3::Z, None)
    };
    let site = ThrowSite::Event {
        emitter: Emitter::Contacts(vec![contact(1.0), contact(f32::NAN), contact(2.0)]),
        moment: None,
    };
    registry.throw_named_effect("sparks", &site);
    let throws = registry.take_named_throws();
    let points: Vec<_> = throws.iter().map(|throw| throw.point).collect();
    assert_eq!(points, [Vec3::X, Vec3::X * 2.0]);
    assert!(
        throws
            .iter()
            .all(|throw| throw.normal == Vec3::Z && throw.direction == Vec3::NEG_Z)
    );

    registry.throw_named_effect("sparks", &site);
    registry.clear_for_level_unload();
    assert!(registry.take_named_throws().is_empty(), "a level's own");
}
