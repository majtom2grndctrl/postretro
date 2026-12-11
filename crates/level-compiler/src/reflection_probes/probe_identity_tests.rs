// Per-probe identity: a re-save, prepended entities and lights, and a cap re-pick each hit every entry they leave in place, equal to cold.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Stable identity, Reflection-probe locality)

use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbesSection};

use super::capture_exclusion_test_fixtures::CaptureFixture;
use super::probe_cache_test_fixtures::{
    ROOM_PITCH, bytes, cold, delta_by_cell, fresh_cache, lit_rooms, room_pools, rooms,
    rooms_chunk_grid, run, warm,
};
use super::reflection_probes_test_fixtures::{fluid_volume, up_rect, volumes};
use super::stable_tie_tests::{pool as tie_pool, reversed, tie_room};
use super::tests::{LitFloorRoom, alpha_light, descriptor, with_inputs};
use super::*;
use crate::cache::StageCache;

fn section(outcome: &ReflectionProbeOutcome) -> &ReflectionProbesSection {
    outcome.section.as_ref().expect("the probes are kept")
}

// AC 7, restated (PR14): re-saving with brush and side order reversed hits
// every entry, and each probe's tiles equal the first build's, on a fixture
// whose water no brush cuts. It holds coincident pillars with different
// textures, a fill whose covering floor sides tie, and an excluded-hull
// exit held by the other pillar at the same depth.
#[test]
fn reversed_resave_hits_every_entry() {
    let world = tie_room();
    let first = CaptureFixture::compile(&world, &[tie_pool()]);
    let resaved = CaptureFixture::compile(&reversed(&world), &[tie_pool()]);
    let (_dir, cache) = fresh_cache();
    let a = first.with_inputs(|inputs| run(inputs, Some(&cache)));
    assert_eq!(a.served, [false]);
    assert_eq!(
        bytes(&a),
        first.with_inputs(|inputs| bytes(&run(inputs, None)))
    );
    let b = resaved.with_inputs(|inputs| run(inputs, Some(&cache)));
    assert_eq!(b.served, [true], "the re-save hits every entry");
    let (a, b) = (section(&a), section(&b));
    assert!(
        a.colour_tile(ReflectionProbeClass::Water, 0, 0)
            == b.colour_tile(ReflectionProbeClass::Water, 0, 0),
        "colour tile moved"
    );
    assert!(
        a.distance_tile(ReflectionProbeClass::Water, 0)
            == b.distance_tile(ReflectionProbeClass::Water, 0),
        "distance tile moved"
    );
    assert_eq!(a.probes[0].lights, b.probes[0].lights);
    let resaved_cold = resaved.with_inputs(|inputs| bytes(&run(inputs, None)));
    assert_eq!(
        Some(b.to_bytes()),
        resaved_cold,
        "equals a cold build of the re-save"
    );
}

// AC 9, first half (PR13): an entity, an sdf light and an animated light
// added ahead of every probe, none of which a hit reaches, hit every entry.
// The section's source entities and share roster indices follow the new
// numbering: each build equals cold.
#[test]
fn prepended_entities_hit() {
    let mut room = lit_rooms();
    let mut environment = room_pools(&[0, 1]);
    let (_dir, cache) = fresh_cache();
    assert_eq!(warm(&room, &environment, &cache).served, [false, false]);
    let step = |room: &LitFloorRoom, environment: &EnvironmentVolumesSection, what: &str| {
        let outcome = warm(room, environment, &cache);
        assert_eq!(outcome.served, [true, true], "{what}: every entry hits");
        assert_eq!(bytes(&outcome), cold(room, environment), "{what}");
        outcome
    };

    // An entity ahead of every fluid entity renumbers them.
    environment = volumes(
        [0u32, 1]
            .iter()
            .map(|&r| {
                let x = ROOM_PITCH * r as f32;
                fluid_volume(21 + r, &[up_rect(x - 1.0, -1.0, x + 1.0, 1.0, 0.5)])
            })
            .collect(),
    );
    let renumbered = step(&room, &environment, "an entity");
    assert_eq!(section(&renumbered).probes[0].source_entity, 21);

    // An sdf light in room 2, ahead of every light: every spec index moves.
    room.extras.alpha_lights.lights.insert(
        0,
        alpha_light(
            [f64::from(2.0 * ROOM_PITCH), 1.5, -1.0],
            [0.2, 1.0, 0.2],
            6.0,
            postretro_level_format::alpha_lights::AlphaShadowType::Sdf,
        ),
    );
    let mut grid = rooms_chunk_grid([1, 2, 0]);
    grid.offsets[2].count = 2;
    grid.light_indices.push(3);
    room.extras.chunk_list = grid;
    step(&room, &environment, "an sdf light");

    // An animated light ahead of the roster: every roster index moves.
    let lit = section(&step(&room, &environment, "unchanged"))
        .probes
        .iter()
        .map(|probe| probe.lights[0].roster_index)
        .collect::<Vec<_>>();
    room.extras
        .sh
        .animation_descriptors
        .insert(0, descriptor([0.9, 0.1, 0.4], vec![0.2, 1.0]));
    for light in &mut room.extras.weight_maps.as_mut().unwrap().texel_lights {
        light.light_index += 1;
    }
    room.extras.delta = Some(delta_by_cell(&room.extras.sh, 3, 1, |_| [0.1, 0.05, 0.025]));
    let shifted = step(&room, &environment, "an animated light");
    let shifted: Vec<u32> = section(&shifted)
        .probes
        .iter()
        .map(|probe| probe.lights[0].roster_index)
        .collect();
    assert_eq!(lit, [0, 0], "light 0 leads both probes' shares");
    assert_eq!(shifted, [1, 1], "the served shares name the new roster");
}

// AC 9, second half (PR13): under a cap of two, an edit that changes which
// probe the cap keeps captures only the newly kept one; the other hits.
#[test]
fn cap_repick_captures_only_new() {
    let room = rooms(3);
    let pools = |third: f32| {
        volumes(
            [(0u32, 1.0f32), (1, 0.75), (2, third)]
                .iter()
                .map(|&(r, half)| {
                    let x = ROOM_PITCH * r as f32;
                    fluid_volume(20 + r, &[up_rect(x - half, -half, x + half, half, 0.5)])
                })
                .collect(),
        )
    };
    let capped = |environment: &EnvironmentVolumesSection, cache: Option<&StageCache>| {
        with_inputs(&room, environment, |inputs| {
            run(
                &ReflectionProbeInputs {
                    probe_cap: 2,
                    ..*inputs
                },
                cache,
            )
        })
    };
    let (_dir, cache) = fresh_cache();
    let kept_room_1 = capped(&pools(0.5), Some(&cache));
    assert_eq!(kept_room_1.served, [false, false]);
    let kept_room_2 = capped(&pools(0.9), Some(&cache));
    let points: Vec<f32> = section(&kept_room_2)
        .probes
        .iter()
        .map(|probe| probe.capture_point[0])
        .collect();
    assert_eq!(points.len(), 2);
    assert!(
        points.contains(&0.0) && points.contains(&(2.0 * ROOM_PITCH)),
        "{points:?}"
    );
    let served: Vec<f32> = points
        .iter()
        .zip(&kept_room_2.served)
        .filter(|(_, served)| **served)
        .map(|(x, _)| *x)
        .collect();
    assert_eq!(served, [0.0], "only room 2's newly kept probe captures");
    assert_eq!(bytes(&kept_room_2), bytes(&capped(&pools(0.9), None)));
}
