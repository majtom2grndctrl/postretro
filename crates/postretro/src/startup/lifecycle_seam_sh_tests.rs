//! Real streamed SH pools moved between a seam window's size and the whole
//! map's: what the frame samples is read back at every size, a planar mirror's
//! clusters past the window's are refused, and what a window is priced at is
//! what the ledger holds.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Bounded SH pool)

use std::collections::BTreeSet;

use postretro_level_format::lightmap_pool::PoolDemand;
use postretro_level_format::pool_window_cost::{PoolWindow, WindowRoleBytes, price_pool_window};
use postretro_level_format::sh_pool_size::ShPoolBound;
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::seam_window::SeamWindow;
use postretro_render_cpu::sh_residency::{ShResidencyPlan, plan_sh_residency};

use super::level::{BRICK_PROBES, CELLS, composed_texel, mandatory};
use super::*;
use crate::level_load::SeamLoad;

/// What `cell` cannot do without, by what the runtime holds each cluster in.
fn sh_demand(world: &LevelWorld, plan: &ShResidencyPlan, cell: u32) -> ShPoolBound {
    let (mut nodes, mut rows) = (BTreeSet::new(), BTreeSet::new());
    for cluster in mandatory(cell) {
        let storage = &plan.cluster_storage[cluster as usize];
        let probes = storage.dense.iter().cloned().flatten();
        nodes.extend(probes.filter_map(|probe| plan.dense_node[probe as usize]));
        for (section, range) in &storage.sparse {
            rows.extend(range.clone().map(|row| (*section, row)));
        }
    }
    let mut demand = ShPoolBound {
        dense_slots: nodes
            .iter()
            .map(|node| plan.node_layouts[node].tile_count)
            .sum(),
        ..ShPoolBound::default()
    };
    let sources = world.sh_stream_manifest().unwrap().sources();
    for (section, row) in rows {
        let row = postretro_render_cpu::sh_residency::sparse_row_demand(sources, 0, section, row);
        let (entries, tiles) = row.unwrap();
        let family = demand.sparse.entry(section).or_default();
        *family = (family.0 + entries, family.1 + tiles);
    }
    demand
}

fn worst(demands: impl Iterator<Item = ShPoolBound>) -> ShPoolBound {
    demands
        .reduce(|mut worst, demand| {
            worst.dense_slots = worst.dense_slots.max(demand.dense_slots);
            for (section, (entries, tiles)) in demand.sparse {
                let family = worst.sparse.entry(section).or_default();
                *family = (family.0.max(entries), family.1.max(tiles));
            }
            worst
        })
        .expect("a bound is over cells")
}

// The fixture writes its bounds itself, by the compiler's rule. The runtime's
// own plan of the level read back says the same.
#[test]
fn each_windows_bound_is_the_most_any_of_its_cells_needs() {
    for (case, seams) in [
        (left_case(), vec![SEAM, OTHER_SEAM]),
        (entered_case(SEAM), vec![SEAM]),
    ] {
        let path = case.map.to_str().expect("a utf-8 path");
        let world = postretro_level_loader::load_prl(path).expect("the level loads");
        let manifest = world.sh_stream_manifest().expect("its SH streams");
        let plan = plan_sh_residency(manifest, &world.cells, world.baked_max_lead()).unwrap();
        let blocks = world.lightmap_stream_manifest().expect("it streams");
        let layers = PoolDemand::of_indices(blocks.lightmap_index(), None);
        let layers = |cell: u32| {
            let of_set = blocks.lightmap_index().records.iter().zip(0..);
            let of_set = of_set.filter(|(record, _)| mandatory(cell).any(|c| c == record.cell_id));
            let of_set: Vec<u32> = of_set.map(|(_, block)| block).collect();
            let edge = postretro_level_format::lightmap::LIGHTMAP_POOL_LAYER_EDGE;
            let packed = layers.layers_of(&of_set, edge, &mut Default::default());
            packed.unwrap().lightmap
        };
        let whole = worst((0..CELLS).map(|cell| sh_demand(&world, &plan, cell)));
        assert_eq!(plan.pool_bound, whole, "{}", case.label);
        let whole_layers = (0..CELLS).map(layers).max().unwrap();
        assert_eq!(blocks.pool_bound().unwrap().layers().lightmap, whole_layers);
        for seam in seams {
            let window = SeamWindow::of_level(&world, seam).expect("it has a window there");
            let cells = || window.cells.window.iter().copied();
            let demand = worst(cells().map(|cell| sh_demand(&world, &plan, cell)));
            assert_eq!(window.pools.sh, demand, "{} at {seam}", case.label);
            assert_eq!(
                window.pools.lightmap.lightmap,
                cells().map(layers).max().unwrap()
            );
            assert!(demand.dense_slots < whole.dense_slots);
            assert!(window.pools.lightmap.lightmap < whole_layers);
        }
    }
}

#[test]
fn a_window_costs_the_ledger_what_it_is_priced_at_in_either_role() {
    let test = "a_window_costs_the_ledger_what_it_is_priced_at_in_either_role";
    // One level in both roles, so whatever else a family holds is the same.
    let level = entered_case(SEAM);
    let Some(mut walk) = Walk::start_heavier(test, &level, ENTRY_REGION) else {
        return;
    };
    let pools = windowed(walk.world());
    let (lightmap, sh) = window(walk.world(), SEAM);
    let price = |lightmap, sh| price_pool_window(&pools, &PoolWindow { sh, lightmap }).unwrap();
    let at_window = price(lightmap, sh);
    let (lightmap, sh) = whole_map(walk.world());
    let whole = price(lightmap, sh).first_pool;

    let running = walk.pair.running();
    let before = walk.family_bytes(running);
    assert!(walk.pair.begin(&level));
    let told = |walk: &Walk| walk.pair.app.level_loads.staged()?.seam_load();
    walk.until("the load's price", |walk| told(walk).is_some());
    let told = told(&walk).unwrap();
    let SeamLoad::Windowed(load) = &*told else {
        panic!("it has a window there");
    };
    let weighed = load.price().first_pools;
    assert_eq!(weighed, at_window.first_pool, "what the guard is told");
    walk.until("the held level", |walk| held(&walk.pair.app));
    let size = SeamSizes::left(walk.world(), SEAM).window;
    walk.until("its window's size", |walk| {
        walk.sizes_now() == size && walk.changing(running) == 0
    });
    let less = |than: WindowRoleBytes, price: WindowRoleBytes| {
        (
            than.lightmap.total() - price.lightmap.total(),
            than.sh - price.sh,
        )
    };
    let let_go = |now: (u64, u64)| (before.0 - now.0, before.1 - now.1);
    let shrunk = walk.family_bytes(running);
    assert_eq!(let_go(shrunk), less(whole, at_window.shrink));
    let entered = walk.family_bytes(walk.beside().unwrap());
    assert_eq!(let_go(entered), less(whole, at_window.first_pool));
}

/// The bricks whose every probe the running level's frames sample, each probe
/// showing its own tile and no other.
fn bricks_shown(walk: &Walk) -> BTreeSet<u32> {
    let running = walk.pair.running();
    let sampled = walk.pair.renderer().read_sampled_sh_tiles(running).unwrap();
    let mut probes = std::collections::BTreeMap::<u32, u32>::new();
    for (&probe, sampled) in &sampled {
        let [red, green] = composed_texel(probe);
        for &[r0, r1, g0, g1, ..] in sampled.texels.as_chunks::<8>().0 {
            let shown = [[r0, r1], [g0, g1]].map(u16::from_le_bytes);
            assert_eq!(
                shown,
                [red, green],
                "probe {probe} in slot {}",
                sampled.slot
            );
        }
        *probes.entry(level::brick_of(probe).0).or_default() += 1;
    }
    let whole = probes
        .into_iter()
        .filter(|&(_, count)| count == BRICK_PROBES);
    whole.map(|(brick, _)| brick).collect()
}

/// The highest slot any probe of the eye's own demand is sampled from.
fn highest_slot(walk: &Walk) -> u32 {
    let running = walk.pair.running();
    let sampled = walk.pair.renderer().read_sampled_sh_tiles(running).unwrap();
    let needed = level::bricks_needed(walk.pair.eye);
    let needed = |probe: u32| needed.contains(&level::brick_of(probe).0);
    let slots = sampled.iter().filter(|&(&probe, _)| needed(probe));
    slots.map(|(_, sampled)| sampled.slot).max().unwrap()
}

#[test]
fn every_probe_sampled_shows_its_own_tile_through_a_shrink_and_a_regrow() {
    let test = "every_probe_sampled_shows_its_own_tile_through_a_shrink_and_a_regrow";
    // The far end's view loads the dense cell's neighbours last, into the
    // highest slots, and the region needs one of them too.
    const REGION: u32 = 3;
    let level = left_case_at(REGION);
    let Some(mut walk) = Walk::start(test, &level, CELLS - 1) else {
        return;
    };
    let sizes = SeamSizes::left(walk.world(), SEAM);
    let running = walk.pair.running();
    walk.look_from(REGION);
    walk.until("what the region needs", Walk::resident);
    assert!(bricks_shown(&walk).is_superset(&level::bricks_needed(REGION).collect()));
    assert!(
        highest_slot(&walk) >= sizes.window.1,
        "nothing lies past the window's size, so nothing would move"
    );

    assert!(walk.pair.begin(&level));
    let shown_while = |walk: &mut Walk, what: &str, size: (u32, u32)| {
        let deadline = Instant::now() + PATIENCE;
        let mut changing = 0;
        while walk.sizes_now() != size || walk.changing(running) > 0 {
            assert!(Instant::now() < deadline, "{what}: never");
            walk.frame();
            let shown = bricks_shown(walk);
            assert!(
                shown.is_superset(&level::bricks_needed(REGION).collect()),
                "{what}: {shown:?}"
            );
            changing += walk.changing(running);
        }
        assert!(changing > 0);
    };
    shown_while(&mut walk, "the shrink", sizes.window);
    assert!(highest_slot(&walk) < sizes.window.1);
    assert!(walk.pair.app.cancel_beside_level_load());
    shown_while(&mut walk, "the regrow", sizes.whole);
    walk.frames(LONG_WAIT);
    assert!(bricks_shown(&walk).is_superset(&level::bricks_needed(REGION).collect()));
}

#[test]
fn a_mirrors_clusters_past_the_windows_size_are_refused_counted_and_stop_no_shrink() {
    // One past the window's room, and the dense one, past any window's.
    const ROOMS: [u32; 2] = [3, 6];
    let test = "a_mirrors_clusters_past_the_windows_size_are_refused_counted_and_stop_no_shrink";
    let (left, entered) = (left_case(), entered_case(SEAM));
    let Some(mut walk) = Walk::start(test, &left, REGION) else {
        return;
    };
    let sizes = SeamSizes::left(walk.world(), SEAM);
    walk.pair.mirrored = super::super::mirror::mirror_rooms(ROOMS);
    assert_eq!(walk.pair.mirrored, ROOMS);
    let sampled = |walk: &Walk| ROOMS.map(|room| walk.cluster_is_sampled(room));
    walk.until("the mirror's clusters", |walk| sampled(walk) == [true; 2]);
    let mirror_misses = |walk: &Walk| walk.sh_counters().mirror_misses;
    assert_eq!(mirror_misses(&walk), 0, "alone, they are the main view's");
    // What the mirror shows needs more than any one cell does.
    let alone = walk.sizes_now();
    walk.sizes.clear();

    let capture = LogCapture::start();
    assert!(walk.pair.begin(&entered));
    let running = walk.pair.running();
    walk.until("its window's size", |walk| {
        walk.sizes_now() == sizes.window && walk.changing(running) == 0
    });
    walk.until("the held level", |walk| held(&walk.pair.app));
    walk.frames(LONG_WAIT);
    assert_eq!(sampled(&walk), [false; 2]);
    assert_eq!(mirror_misses(&walk), 2, "each once, however long it stays");
    assert_eq!(walk.sh_counters().last_frame_drawn_not_resident, 0);
    assert_eq!(walk.sizes, lightmap_first(alone, sizes.window));
    assert_eq!(warnings(&capture), NONE);

    // At its whole map's size the dense one comes back, which that has room for.
    walk.pair.mirrored = vec![ROOMS[1]];
    assert!(walk.pair.app.cancel_beside_level_load());
    walk.until("the dense cluster again", |walk| {
        walk.cluster_is_sampled(ROOMS[1])
    });
    assert_eq!(walk.sizes_now(), sizes.whole);
    assert_eq!(walk.pair.need_growths(), 0);
}

#[test]
fn of_a_mirrors_clusters_those_the_windows_size_has_room_for_are_resident() {
    // Cell 4's three bricks fit beside the hop ring's demand; the dense do not.
    const ROOMS: [u32; 2] = [4, 6];
    let test = "of_a_mirrors_clusters_those_the_windows_size_has_room_for_are_resident";
    let (left, entered) = (left_case(), entered_case(OTHER_SEAM));
    let Some(mut walk) = Walk::start(test, &left, HOP_RING) else {
        return;
    };
    let sizes = SeamSizes::left(walk.world(), OTHER_SEAM);
    // The reach ahead of the eye comes in first and holds its room.
    walk.until("the cell ahead", |walk| walk.cluster_is_sampled(3));
    walk.pair.mirrored = super::super::mirror::mirror_rooms(ROOMS);
    let capture = LogCapture::start();
    assert!(walk.pair.begin_through(OTHER_SEAM, &entered));
    let running = walk.pair.running();
    walk.until("its window's size", |walk| {
        walk.sizes_now() == sizes.window && walk.changing(running) == 0
    });
    walk.until("the cluster that fits", |walk| walk.cluster_is_sampled(4));
    walk.frames(LONG_WAIT);
    assert!(walk.cluster_is_sampled(4) && !walk.cluster_is_sampled(6));
    assert_eq!(walk.sizes_now(), sizes.window);
    assert_eq!(warnings(&capture), NONE);
}

// Regression: a shrink takes optional clusters one by one until what is left
// fits, and one that left ahead of the dense one came back only once the eye
// moved.
#[test]
fn a_mirrors_cluster_a_shrink_evicted_comes_back_where_the_windows_size_has_room() {
    const ROOMS: [u32; 2] = [4, 6];
    let test = "a_mirrors_cluster_a_shrink_evicted_comes_back_where_the_windows_size_has_room";
    let (left, entered) = (left_case(), entered_case(OTHER_SEAM));
    let Some(mut walk) = Walk::start(test, &left, HOP_RING) else {
        return;
    };
    let sizes = SeamSizes::left(walk.world(), OTHER_SEAM);
    walk.pair.mirrored = super::super::mirror::mirror_rooms(ROOMS);
    // Both are there before the shrink, so it has to choose.
    walk.until("the mirror's clusters", |walk| {
        ROOMS.iter().all(|&room| walk.cluster_is_sampled(room))
    });
    let capture = LogCapture::start();
    assert!(walk.pair.begin_through(OTHER_SEAM, &entered));
    let running = walk.pair.running();
    walk.until("its window's size", |walk| {
        walk.sizes_now() == sizes.window && walk.changing(running) == 0
    });
    walk.until("the cluster that fits", |walk| walk.cluster_is_sampled(4));
    walk.frames(LONG_WAIT);
    assert!(walk.cluster_is_sampled(4) && !walk.cluster_is_sampled(6));
    assert_eq!(walk.sizes_now(), sizes.window);
    assert_eq!(warnings(&capture), NONE);
}
