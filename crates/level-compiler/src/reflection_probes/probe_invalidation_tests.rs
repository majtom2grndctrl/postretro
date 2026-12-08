// Per-input invalidation without records: an edit a probe's summary faces derive re-captures that probe alone; an edit outside every summary hits.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)

use super::probe_cache_test_fixtures::{
    bytes, cold, delta_by_cell, fresh_cache, lit_rooms, room_face, room_pools, rooms_depth_tiles,
    rooms_sh, warm,
};
use super::tests::{LitFloorRoom, uniform_block, write_solid_prm};

/// Probes in rooms 0 and 1 of [`lit_rooms`]; room 2 holds no probe and no
/// ray reaches it. Built cold over a fresh cache, then edited by `edit` and
/// built warm over it: which probes their entries served. Each warm build
/// equals cold.
fn served_after(edit: impl FnOnce(&mut LitFloorRoom)) -> Vec<bool> {
    let mut room = lit_rooms();
    let environment = room_pools(&[0, 1]);
    let (_dir, cache) = fresh_cache();
    assert_eq!(warm(&room, &environment, &cache).served, [false, false]);
    edit(&mut room);
    let edited = warm(&room, &environment, &cache);
    assert_eq!(bytes(&edited), cold(&room, &environment));
    edited.served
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
