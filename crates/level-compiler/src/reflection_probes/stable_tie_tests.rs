// Stable-identity ties in the capture: a re-save that reverses brush and side order moves no probe's tiles.
// See: context/lib/build_pipeline.md §Build Cache (Stable identity) · resource_management.md §5.2 (Exclusion: Ties)

use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbesSection};

use super::capture_exclusion_test_fixtures::{
    CaptureFixture, FLOOR_TEXTURE, PILLAR_MAX, PILLAR_MIN, PILLAR_TEXTURE, ROOM_MAX, ROOM_MIN,
    TRIM_TEXTURE, pool_between, textured_room,
};
use super::exclusion::{ExclusionConstants, ExclusionScene, classify_probes_within_boxes};
use super::placement_test_fixtures::textured_box_brush;
use super::*;

/// The pillar's top, under the water's capture point's view: a short pillar,
/// so the size rule excludes it.
const PILLAR_TOP: f64 = 48.0;

/// The pool, ending short of the pillars: they stand on the dry floor
/// beside it. Brushes standing in water cut its surface into pieces whose
/// shape follows brush and side order (id 52's surface cut), which moves
/// the capture point's rounding; this fixture tests the capture's own ties.
pub(super) fn pool() -> String {
    pool_between(-96.0, PILLAR_MIN[0] - 16.0)
}

/// The pool room with three ties built in, beside the pool:
/// - two coincident pillars, one per texture: coincident faces with
///   different textures, and every exit from one excluded hull held by the
///   other at the same depth;
/// - the floor split under the pillars into two brushes whose top sides are
///   coplanar, so a ray leaving the pillars downward fills from either
///   covering side at one distance.
pub(super) fn tie_room() -> Vec<String> {
    let mut world = textured_room();
    // Replace the one floor slab with two meeting under the pillars' centre.
    let floor = world.remove(0);
    assert!(floor.contains(FLOOR_TEXTURE), "the first slab is the floor");
    let ([x0, y0, z0], [x1, y1, _]) = (ROOM_MIN, ROOM_MAX);
    let w = 16.0;
    let split = (PILLAR_MIN[0] + PILLAR_MAX[0]) / 2.0;
    world.push(textured_box_brush(
        [x0 - w, y0 - w, z0 - w],
        [split, y1 + w, z0],
        FLOOR_TEXTURE,
    ));
    world.push(textured_box_brush(
        [split, y0 - w, z0 - w],
        [x1 + w, y1 + w, z0],
        FLOOR_TEXTURE,
    ));
    let top = [PILLAR_MAX[0], PILLAR_MAX[1], PILLAR_TOP];
    world.push(textured_box_brush(PILLAR_MIN, top, PILLAR_TEXTURE));
    world.push(textured_box_brush(PILLAR_MIN, top, TRIM_TEXTURE));
    world
}

/// `world` re-saved with its brushes and each brush's sides in reverse.
pub(super) fn reversed(world: &[String]) -> Vec<String> {
    world
        .iter()
        .rev()
        .map(|brush| {
            let lines: Vec<&str> = brush.lines().collect();
            let (open, rest) = lines.split_first().expect("a brush opens");
            let (close, sides) = rest.split_last().expect("a brush closes");
            let mut out = vec![*open];
            out.extend(sides.iter().rev());
            out.push(close);
            out.join("\n")
        })
        .collect()
}

fn section(room: &CaptureFixture) -> ReflectionProbesSection {
    room.with_inputs(|inputs| {
        bake_or_load_reflection_probes(inputs, None, &BakeControl::unrestricted())
    })
    .unwrap()
    .section
    .expect("the pool keeps its probe")
}

/// The stage's excluded set for the room's one probe.
fn excluded(room: &CaptureFixture) -> Vec<u32> {
    let probes = room.world.place().unwrap();
    let sets = room.with_inputs(|inputs| {
        classify_probes_within_boxes(
            &ExclusionScene {
                brush_volumes: inputs.brush_volumes,
                see_through_brushes: inputs.see_through_brushes,
                capture_override: inputs.capture_override,
                face_brush: inputs.face_brushes,
                geometry: inputs.geometry,
                environment_volumes: inputs.environment_volumes,
                world_faces: &[],
            },
            &probes,
            &ExclusionConstants::PRODUCTION,
        )
    });
    assert_eq!(sets.len(), 1, "one probe");
    sets.into_iter().next().unwrap()
}

#[test]
fn a_reversed_resave_captures_the_same_tiles() {
    let world = tie_room();
    let first = CaptureFixture::compile(&world, &[pool()]);
    let resaved = CaptureFixture::compile(&reversed(&world), &[pool()]);
    // The ties are live: both coincident pillars are excluded, in either
    // save.
    let inside = [
        (PILLAR_MIN[0] + PILLAR_MAX[0]) / 2.0,
        (PILLAR_MIN[1] + PILLAR_MAX[1]) / 2.0,
        PILLAR_TOP / 2.0,
    ];
    for room in [&first, &resaved] {
        let pillars: Vec<u32> = (0..room.world.brushes.len() as u32)
            .filter(|&brush| {
                let aabb = &room.world.brushes[brush as usize].aabb;
                let p = super::placement_test_fixtures::engine(inside);
                (aabb.min.x..=aabb.max.x).contains(&p.x)
                    && (aabb.min.y..=aabb.max.y).contains(&p.y)
                    && (aabb.min.z..=aabb.max.z).contains(&p.z)
            })
            .collect();
        assert_eq!(pillars.len(), 2, "two coincident pillars");
        let set = excluded(room);
        assert!(
            pillars.iter().all(|pillar| set.contains(pillar)),
            "both pillars excluded: {pillars:?} of {set:?}"
        );
    }
    let (a, b) = (section(&first), section(&resaved));
    assert_eq!(a.probes.len(), 1);
    assert_eq!(a.probes[0].capture_point, b.probes[0].capture_point);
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
}

// Three small crates in a row, each touching the next, all excluded: each
// crate's excluded contacts list in stable brush order, the order an exit
// tie between them reads, whatever the file's brush order.
#[test]
fn excluded_contacts_list_in_stable_brush_order_in_either_map_order() {
    let crates = [
        ([-40.0, -8.0, 0.0], [-24.0, 8.0, 16.0], PILLAR_TEXTURE),
        ([-24.0, -8.0, 0.0], [-8.0, 8.0, 16.0], TRIM_TEXTURE),
        ([-8.0, -8.0, 0.0], [8.0, 8.0, 16.0], PILLAR_TEXTURE),
    ];
    let mut orders = Vec::new();
    for reverse in [false, true] {
        let mut world = textured_room();
        let mut boxes: Vec<String> = crates
            .iter()
            .map(|&(min, max, texture)| textured_box_brush(min, max, texture))
            .collect();
        if reverse {
            boxes.reverse();
        }
        world.extend(boxes);
        let world = if reverse { reversed(&world) } else { world };
        let room = CaptureFixture::compile(&world, &[pool_between(-96.0, 96.0)]);
        let middle = brush_with_box(&room, crates[1].0, crates[1].1);
        let set = excluded(&room);
        assert!(
            set.contains(&middle),
            "the middle crate is excluded: {set:?}"
        );
        room.with_scene(|scene, probes| {
            let exclusion =
                super::capture_exclusion_test_fixtures::exclusion(scene, &probes[0], &set);
            let slot = exclusion
                .excluded()
                .iter()
                .position(|&brush| brush == middle)
                .unwrap();
            let (_, others) = exclusion.contacts_of(slot);
            assert_eq!(others.len(), 2, "both neighbours excluded and touching");
            let ids: Vec<_> = others.iter().map(|&b| room.brush_ids[b as usize]).collect();
            let mut sorted = ids.clone();
            sorted.sort_unstable();
            assert_eq!(ids, sorted, "stable order");
            orders.push(ids);
        });
    }
    assert_eq!(orders[0], orders[1]);
}

/// The index of the brush whose box is `min`..`max` (map units).
fn brush_with_box(room: &CaptureFixture, min: [f64; 3], max: [f64; 3]) -> u32 {
    let (lo, hi) = super::placement_test_fixtures::engine_box(min, max);
    room.world
        .brushes
        .iter()
        .position(|brush| {
            (brush.aabb.min - lo).abs().max_element() < 1e-6
                && (brush.aabb.max - hi).abs().max_element() < 1e-6
        })
        .expect("the brush is in the map") as u32
}
