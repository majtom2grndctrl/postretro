// Per-input invalidation: an edit a probe's summary faces derive re-shades that probe from its records (re-captures it with records priced off) and no other; an edit outside every summary hits.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)

use super::capture_exclusion_test_fixtures::{
    CEILING_TEXTURE, CaptureFixture, ROOM_MAX, pillar, pool_entity, textured_room,
};
use super::probe_cache_test_fixtures::{
    bytes, cold, delta_by_cell, fresh_cache, lit_rooms, room_face, room_pools, rooms_depth_tiles,
    rooms_sh, warm,
};
use super::probe_records::{CaptureWhy, ProbeWork};
use super::tests::{LitFloorRoom, uniform_block, write_solid_prm};
use super::{ReflectionProbeOutcome, bake_or_load_reflection_probes};
use crate::bake_control::BakeControl;

/// Probes in rooms 0 and 1 of [`lit_rooms`]; room 2 holds no probe and no
/// ray reaches it. Built cold over a fresh cache, then edited by `edit` and
/// built warm over it, once with records and once with them priced off:
/// which probes their entries served. Each warm build equals cold. With
/// records, an invalidated probe re-shades, tracing no primary ray; priced
/// off, it re-captures whole.
fn served_after(edit: impl Fn(&mut LitFloorRoom)) -> Vec<bool> {
    let environment = room_pools(&[0, 1]);
    let mut served = Vec::new();
    for records in [true, false] {
        let mut room = lit_rooms();
        let (_dir, cache) = fresh_cache();
        if !records {
            // A budget below one entry, set before any part exists: the
            // ceiling admits no record set.
            cache.prune_probe_parts(1);
        }
        assert_eq!(warm(&room, &environment, &cache).served, [false, false]);
        edit(&mut room);
        let edited = warm(&room, &environment, &cache);
        assert_eq!(bytes(&edited), cold(&room, &environment));
        let invalidated = if records {
            ProbeWork::Reshaded
        } else {
            ProbeWork::CapturedWhole(CaptureWhy::PricedOff)
        };
        for (work, served) in edited.work.iter().zip(&edited.served) {
            assert_eq!(
                *work,
                if *served { ProbeWork::Hit } else { invalidated },
                "records {records}"
            );
        }
        if records {
            assert_eq!(edited.primary_rays, 0, "a light edit traces no primary ray");
        }
        served.push(edited.served);
    }
    assert_eq!(served[0], served[1], "records change no verdict");
    served.swap_remove(0)
}

/// Room 0's probe re-captures; room 1's hits.
const ROOM_0: [bool; 2] = [false, true];
/// Every probe hits.
const NONE: [bool; 2] = [true, true];

// Lightmap (id 22): a hit face's block re-keys its probe.
#[test]
fn per_input_lightmap() {
    let edit = |room: u32| {
        move |lit: &mut LitFloorRoom| {
            lit.lightmap.blocks[room_face(room, 0)] = uniform_block(8, 8, 2.0);
        }
    };
    assert_eq!(served_after(edit(0)), ROOM_0);
    assert_eq!(served_after(edit(2)), NONE);
}

// Animated weight maps (id 25): a hit face's animated block re-keys its
// probe.
#[test]
fn per_input_weight_maps() {
    // Block 0 is room 0's ceiling, block 1 room 2's: 64 texels each.
    let edit = |first: usize| {
        move |lit: &mut LitFloorRoom| {
            lit.extras.weight_maps.as_mut().unwrap().texel_lights[first].weight = 0.4;
        }
    };
    assert_eq!(served_after(edit(0)), ROOM_0);
    assert_eq!(served_after(edit(64)), NONE);
}

// SH base (id 34): a lattice probe a hit face's bounds reach re-keys its
// probe. Room 0's faces reach lattice x 0–8, room 1's 10–18, room 2's 20–28.
#[test]
fn per_input_sh_base() {
    let edit = |touched: fn(u32) -> bool| {
        move |lit: &mut LitFloorRoom| {
            let descriptors = std::mem::take(&mut lit.extras.sh.animation_descriptors);
            lit.extras.sh = rooms_sh(|x, _, _| if touched(x) { [0.5; 3] } else { [0.25; 3] });
            lit.extras.sh.animation_descriptors = descriptors;
        }
    };
    assert_eq!(served_after(edit(|x| x <= 8)), ROOM_0);
    assert_eq!(served_after(edit(|x| x >= 20)), NONE);
}

// SH deltas (id 27): an affinity cell whose slots a hit face reads re-keys
// its probe. Cells 0–1 are room 0's alone, 5–7 room 2's.
#[test]
fn per_input_sh_deltas() {
    let edit = |touched: fn(u32) -> bool| {
        move |lit: &mut LitFloorRoom| {
            lit.extras.delta = Some(delta_by_cell(&lit.extras.sh, 2, 0, |bx| {
                if touched(bx) {
                    [0.2, 0.1, 0.05]
                } else {
                    [0.1, 0.05, 0.025]
                }
            }));
        }
    };
    assert_eq!(served_after(edit(|bx| bx <= 1)), ROOM_0);
    assert_eq!(served_after(edit(|bx| bx >= 5)), NONE);
}

// Depth tiles (id 59): the tile of a lattice probe a hit face reaches
// re-keys its probe.
#[test]
fn per_input_depth_tiles() {
    let edit = |room_0: [f32; 2], room_2: [f32; 2]| {
        move |lit: &mut LitFloorRoom| {
            lit.extras.depth_tiles = rooms_depth_tiles(room_0, room_2);
        }
    };
    let (base, edited) = ([100.0, 10_000.0], [50.0, 2_600.0]);
    assert_eq!(served_after(edit(edited, base)), ROOM_0);
    assert_eq!(served_after(edit(base, edited)), NONE);
}

// The sdf light selection at a hit's chunk cell (id 23 with id 18): a light
// in a cell a hit face's bounds reach re-keys its probe.
#[test]
fn per_input_sdf_cell() {
    let edit = |light: usize| {
        move |lit: &mut LitFloorRoom| {
            lit.extras.alpha_lights.lights[light].color = [0.2, 0.4, 1.0];
        }
    };
    assert_eq!(served_after(edit(0)), ROOM_0);
    assert_eq!(served_after(edit(2)), NONE);
}

// Area glow (id 62): a hit face's glow re-keys its probe.
#[test]
fn per_input_area_glow() {
    // Light 0 glows on room 0's west wall, light 1 on room 2's.
    let edit = |light: usize| {
        move |lit: &mut LitFloorRoom| {
            lit.extras.area_glow.as_mut().unwrap().lights[light].glow = 3.0;
        }
    };
    assert_eq!(served_after(edit(0)), ROOM_0);
    assert_eq!(served_after(edit(1)), NONE);
}

// Texture means: a hit face's material `.prm` key re-keys its probe.
#[test]
fn per_input_texture_key() {
    let edit = |room: u32| {
        move |lit: &mut LitFloorRoom| {
            let key = [77; 32];
            write_solid_prm(lit.prm_dir.path(), key, [20, 220, 20, 255]);
            lit.keys.insert(format!("floor{room}"), key);
        }
    };
    assert_eq!(served_after(edit(0)), ROOM_0);
    assert_eq!(served_after(edit(2)), NONE);
}

/// The pool room with a pillar to the ceiling, which the stage excludes:
/// rays through it fill from the ceiling slab's bottom side. The ceiling
/// slab's bottom side takes `offset` as its texture's u offset.
fn filled_room(offset: f64) -> CaptureFixture {
    let mut world = textured_room();
    let side = format!(
        "( 0 0 {z} ) ( 1 0 {z} ) ( 0 1 {z} ) {CEILING_TEXTURE}",
        z = ROOM_MAX[2]
    );
    assert!(
        world[1].contains(&format!("{side} 0 0 0 1 1")),
        "the ceiling slab"
    );
    world[1] = world[1].replace(
        &format!("{side} 0 0 0 1 1"),
        &format!("{side} {offset} 0 0 1 1"),
    );
    world.push(pillar(ROOM_MAX[2]));
    CaptureFixture::compile(&world, &[pool_entity()])
}

fn build(
    room: &CaptureFixture,
    cache: Option<&crate::cache::StageCache>,
) -> ReflectionProbeOutcome {
    room.with_inputs(|inputs| {
        bake_or_load_reflection_probes(inputs, cache, &BakeControl::unrestricted()).unwrap()
    })
}

// AC 8: an edit to a fill's covering side, its texture projection, with no
// triangle on any segment changed, re-shades the probe from its records,
// tracing no primary ray, and equals cold; with the side unedited, the
// probe hits.
#[test]
fn fill_covering_side_edit() {
    let (dir, cache) = fresh_cache();
    let first = filled_room(0.0);
    assert_eq!(
        build(&first, Some(&cache)).work,
        [ProbeWork::CapturedWhole(CaptureWhy::NoRecords)]
    );
    let sets = super::probe_records_test_fixtures::record_sets(
        dir.path(),
        super::tile::ProbeTile::DEFAULT.interior(),
    );
    assert!(
        sets[0].1.fills().0 > 0,
        "the probe's rays fill from the ceiling"
    );
    assert_eq!(
        build(&first, Some(&cache)).work,
        [ProbeWork::Hit],
        "the side unedited"
    );
    let edited = filled_room(16.0);
    let outcome = build(&edited, Some(&cache));
    assert_eq!(outcome.work, [ProbeWork::Reshaded]);
    assert_eq!(outcome.primary_rays, 0);
    let reference = build(&edited, None);
    assert_eq!(
        outcome.section.as_ref().map(|s| s.to_bytes()),
        reference.section.as_ref().map(|s| s.to_bytes())
    );
}

// A texture-scale edit moves no triangle id, so it keys through the summary
// faces' UVs: the probe that sees the face re-shades, the other hits.
#[test]
fn per_input_texture_uv() {
    let edit = |room: u32| {
        move |lit: &mut LitFloorRoom| {
            let face = room_face(room, 0);
            let range = lit.geometry.face_index_ranges[face];
            let first = range.index_offset as usize;
            for &index in &lit.geometry.geometry.indices[first..first + range.index_count as usize]
            {
                let vertex = &mut lit.geometry.geometry.vertices[index as usize];
                vertex.uv = vertex.uv.map(|value| value * 2.0);
            }
        }
    };
    assert_eq!(served_after(edit(0)), ROOM_0);
    assert_eq!(served_after(edit(2)), NONE);
}
