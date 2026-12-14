// The streamed lightmap pools as memory pool rows, over real drains: live
// slot-aligned with the spare apart, mandatory in physical bytes, free whole
// layers and band headroom in bytes after growth, and the footprint's peak
// holding a growing generation.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use postretro_memory::{
    Amount, HighWaterRead, LayerRoom, Pool, PoolId, PoolPart, PoolRoom, PoolRow,
};

use super::growth_spread::{flush_upload_thread, spawn_attached};
use super::*;

fn edge_texels() -> u64 {
    u64::from(LIGHTMAP_POOL_LAYER_EDGE) * u64::from(LIGHTMAP_POOL_LAYER_EDGE)
}

/// `block`'s lightmap extent rounded up to its slot.
fn slot_texels(stream: &Stream, block: u32) -> u64 {
    let alignment =
        PoolDemand::of_indices(&stream.fixture.index, stream.fixture.shadowmask.as_ref())
            .alignment();
    let (width, height) = stream.state.model().extent(block);
    u64::from(width.next_multiple_of(alignment)) * u64::from(height.next_multiple_of(alignment))
}

fn pools(stream: &Stream) -> Vec<Pool> {
    stream.state.pool_rows(HighWaterRead::Peek)
}

fn pool(pools: &[Pool], id: PoolId) -> &Pool {
    pools.iter().find(|pool| pool.pool == id).unwrap()
}

/// A pool's usable-layers row and its spare row.
fn rows(pool: &Pool) -> (&PoolRow, &PoolRow) {
    match &pool.rows[..] {
        [layers, spare] if layers.part == PoolPart::Layers && spare.part == PoolPart::Spare => {
            (layers, spare)
        }
        rows => panic!("expected layers then spare: {rows:?}"),
    }
}

fn room(row: &PoolRow) -> LayerRoom {
    match row.room {
        PoolRoom::Layers(room) => room,
        ref room => panic!("expected layers, got {room:?}"),
    }
}

fn bytes(amount: &Amount) -> u64 {
    match amount {
        Amount::Bytes(bytes) => u64::try_from(*bytes).unwrap(),
        amount => panic!("expected bytes, got {amount:?}"),
    }
}

/// Both pools: the rows sum to the live generation, the spare is one layer
/// with nothing live, live ≤ high-water ≤ usable capacity, and the footprint
/// holds the live, growing and retiring generations.
fn assert_pool_shape(stream: &Stream, pools: &[Pool]) {
    let active = stream.state.counters().active_pool_bytes;
    for (id, kind) in [
        (PoolId::Lightmap, PoolKind::Lightmap),
        (PoolId::LightmapMask, PoolKind::Mask),
    ] {
        let pool = pool(pools, id);
        let (layers, spare) = rows(pool);
        let room = room(layers);
        assert_eq!(pool.capacity_bytes(), active[kind]);
        assert_eq!(room.layers, stream.state.model().live_layers(kind));
        assert_eq!(room.layer_bytes * u64::from(room.layers + 1), active[kind]);
        assert_eq!(
            layers.capacity_bytes,
            u64::from(room.layers) * room.layer_bytes
        );
        assert_eq!(
            spare.capacity_bytes, room.layer_bytes,
            "the spare on its own line"
        );
        assert_eq!((spare.live_bytes, spare.high_water_bytes), (0, 0));
        assert_eq!(spare.room, PoolRoom::Spare);
        assert!(layers.live_bytes <= layers.high_water_bytes);
        assert!(layers.high_water_bytes <= layers.capacity_bytes);
        assert_eq!(
            pool.retiring_bytes,
            stream.state.counters().retiring_pool_bytes[kind]
        );
        let growing = stream.state.counters().growing_pool_bytes[kind];
        assert!(
            pool.footprint_high_water_bytes
                >= pool.capacity_bytes() + growing + pool.retiring_bytes
        );
    }
}

// The texture's array layers are the model's usable layers plus the spare,
// and the spare takes what the usable layers leave. Should they disagree, the
// usable layers stay the model's and no spare is reported: never a stand-in
// 0, and never the rest folded into the layers row as free room.
#[test]
fn lightmap_layer_split_names_no_spare_when_texture_and_model_disagree() {
    use super::super::pool_rows::{LayerSplit, layer_split};
    assert_eq!(
        layer_split(3 * 400, 3, 2),
        LayerSplit {
            layer_bytes: 400,
            usable_bytes: 800,
            spare_bytes: Some(400),
        }
    );
    // One layer more than the model's usable layers and the spare.
    assert_eq!(
        layer_split(4 * 400, 4, 2),
        LayerSplit {
            layer_bytes: 400,
            usable_bytes: 800,
            spare_bytes: None,
        }
    );
    // Fewer: the model's layers, capped at what the texture holds.
    assert_eq!(
        layer_split(2 * 400, 2, 2),
        LayerSplit {
            layer_bytes: 400,
            usable_bytes: 800,
            spare_bytes: None,
        }
    );
    assert_eq!(
        layer_split(400, 1, 2),
        LayerSplit {
            layer_bytes: 400,
            usable_bytes: 400,
            spare_bytes: None,
        }
    );
}

/// Payload extents a level stores: whole BC blocks and direction texels, so
/// each one's slot is its extent here. Unaligned extents round up to their
/// slot in the model's own proof
/// (`occupancy_counts_slot_aligned_texels_and_mandatory_slots`).
const BLOCKS: [(u32, u32); 3] = [(12, 8), (WIDE, 32), (8, 8)];

// Live is each placement's slot priced in the layer's own bytes, the layer
// being the texture's bytes over its array layers; the spare layer is a row
// apart and never live.
#[test]
fn lightmap_live_bytes_slot_aligned_spare_apart() {
    let test = "lightmap_live_bytes_slot_aligned_spare_apart";
    let Some(mut stream) = Stream::new(test, &BLOCKS, 1) else {
        return;
    };
    let outcome = stream.drain(stream.reset(
        vec![mandatory(0), mandatory(1)],
        vec![stream.prepared(0), stream.prepared(1)],
    ));
    assert_eq!(outcome.installed, vec![0, 1], "{outcome:?}");
    let pools = pools(&stream);
    assert_pool_shape(&stream, &pools);
    let (layers, _) = rows(pool(&pools, PoolId::Lightmap));
    let layer_bytes = room(layers).layer_bytes;
    assert_eq!(room(layers).layers, 1, "one layer beside the spare");
    let texels = slot_texels(&stream, 0) + slot_texels(&stream, 1);
    assert_eq!(layers.live_bytes, texels * layer_bytes / edge_texels());
    assert!(layers.live_bytes > 0 && layers.live_bytes < layers.capacity_bytes);
    eprintln!("[MemoryProof] lightmap live slot-aligned, spare apart; ran on GPU");
}

// Mandatory is the mandatory targets' slots in physical bytes, resident or
// not: with only that set resident it equals live in both pools.
#[test]
fn lightmap_mandatory_bytes_are_physical() {
    let test = "lightmap_mandatory_bytes_are_physical";
    let Some(mut stream) = Stream::new(test, &BLOCKS, 1) else {
        return;
    };
    // Before the first batch the model holds no mandatory set: the figure
    // is unavailable with its reason, never 0. The spare never holds one.
    let before = pools(&stream);
    for id in [PoolId::Lightmap, PoolId::LightmapMask] {
        let (layers, spare) = rows(pool(&before, id));
        assert!(
            matches!(&layers.mandatory, Amount::Unavailable { reason } if reason.contains("no drain batch")),
            "{id:?}: {:?}",
            layers.mandatory
        );
        assert_eq!(bytes(&spare.mandatory), 0);
    }
    // Block 2 is mandatory and not yet read; block 1 is band.
    stream.drain(stream.reset(
        vec![mandatory(0), band(1, 3), mandatory(2)],
        vec![stream.prepared(0), stream.prepared(1)],
    ));
    let first = pools(&stream);
    let (layers, _) = rows(pool(&first, PoolId::Lightmap));
    let layer_bytes = room(layers).layer_bytes;
    let mandatory_texels = slot_texels(&stream, 0) + slot_texels(&stream, 2);
    assert_eq!(
        bytes(&layers.mandatory),
        mandatory_texels * layer_bytes / edge_texels()
    );
    assert_ne!(bytes(&layers.mandatory), layers.live_bytes);

    // Band block 1 leaves its targets and mandatory block 2 arrives.
    let outcome = stream.drain(stream.delta(vec![], vec![1], vec![stream.prepared(2)]));
    assert_eq!((outcome.evicted, outcome.installed), (vec![1], vec![2]));
    let settled = pools(&stream);
    assert_pool_shape(&stream, &settled);
    for id in [PoolId::Lightmap, PoolId::LightmapMask] {
        let (layers, spare) = rows(pool(&settled, id));
        assert_eq!(bytes(&layers.mandatory), layers.live_bytes, "{id:?}");
        assert_eq!(bytes(&spare.mandatory), 0);
    }
    eprintln!("[MemoryProof] lightmap mandatory priced in physical bytes; ran on GPU");
}

// After growth, room is stated in the grown layers' bytes: free whole layers,
// band headroom matching the model's texel report, and the retiring
// generation apart.
#[test]
fn lightmap_free_layers_and_headroom_bytes_after_growth() {
    let test = "lightmap_free_layers_and_headroom_bytes_after_growth";
    let Some(mut stream) = Stream::new(test, &[(WIDE, 1100), (WIDE, 1200), (8, 8)], 1) else {
        return;
    };
    stream.drain(stream.reset(vec![mandatory(0)], vec![stream.prepared(0)]));
    let first_generation = stream.state.counters().active_pool_bytes.lightmap;

    stream.drain(stream.delta(vec![mandatory(1)], vec![], vec![stream.prepared(1)]));
    let swap = stream
        .drain_out_hold()
        .pop()
        .expect("the growth held the level");
    assert!(swap.pool.lightmap.grew && swap.pool.lightmap.retiring);
    let outcome = stream.drain(stream.waiters(&[1]));
    assert_eq!(outcome.installed, vec![1]);
    assert!(outcome.pool.lightmap.retiring);
    let grown = pools(&stream);
    assert_pool_shape(&stream, &grown);
    let lightmap = pool(&grown, PoolId::Lightmap);
    let (layers, _) = rows(lightmap);
    let room_now = room(layers);
    assert_eq!(room_now.layers, 2);
    assert_eq!(lightmap.retiring_bytes, first_generation);
    assert_eq!(
        room_now.band_headroom_bytes,
        outcome.pool.lightmap.band_headroom_texels * room_now.layer_bytes / edge_texels()
    );
    assert_eq!(room_now.free_whole_layers, 0, "a block in each layer");
    let peak = layers.live_bytes;

    // Block 1 leaves: its layer is whole and free again.
    let outcome = stream.drain(stream.delta(vec![], vec![1], vec![]));
    assert_eq!(outcome.evicted, vec![1]);
    let emptied = pools(&stream);
    assert_pool_shape(&stream, &emptied);
    let (layers, _) = rows(pool(&emptied, PoolId::Lightmap));
    let room_after = room(layers);
    assert_eq!(room_after.free_whole_layers, 1);
    assert_eq!(room_after.free_whole_layer_bytes, room_after.layer_bytes);
    assert_eq!(room_after.held_room_bytes, 0);
    let free_texels = 2 * edge_texels() - slot_texels(&stream, 0);
    assert_eq!(
        room_after.band_headroom_bytes,
        free_texels * room_after.layer_bytes / edge_texels()
    );
    assert_eq!(
        room_after.band_headroom_bytes,
        outcome.pool.lightmap.band_headroom_texels * room_after.layer_bytes / edge_texels()
    );
    assert_eq!(
        layers.high_water_bytes, peak,
        "the peak outlives the eviction"
    );
    assert!(layers.live_bytes < peak);
    eprintln!("[MemoryProof] lightmap free layers and headroom in bytes after growth; ran on GPU");
}

// AC 50 (P29): mid-growth, before the swap, the rows read the live
// generation, the texture bound now: its layers and its spare as before the
// growth, no layer past them counted as room, and the growing generation in
// the footprint once it is created. In a debug build the row asserts the
// texture and the model agree.
#[test]
fn lightmap_rows_read_the_live_generation_mid_growth() {
    const LIVE: u32 = 4;
    let test = "lightmap_rows_read_the_live_generation_mid_growth";
    let Some(mut stream) = Stream::new(test, &[(WIDE, 1100); 2 * LIVE as usize], LIVE) else {
        return;
    };
    let blocks: Vec<u32> = (0..LIVE).collect();
    let ready = blocks.iter().map(|&block| stream.prepared(block)).collect();
    stream.drain(stream.reset(blocks.iter().map(|&b| mandatory(b)).collect(), ready));
    let before = pools(&stream);
    let room_before = room(rows(pool(&before, PoolId::Lightmap)).0);
    assert_eq!(
        (room_before.layers, room_before.free_whole_layers),
        (LIVE, 0)
    );

    let asked =
        stream.drain(stream.delta(vec![mandatory(LIVE)], vec![], vec![stream.prepared(LIVE)]));
    assert!(asked.held);
    assert!(
        stream.state.model().pool(PoolKind::Lightmap).layers() > LIVE,
        "the model already holds the grown layers"
    );
    let mut read_growing = false;
    loop {
        let mid = pools(&stream);
        assert_pool_shape(&stream, &mid);
        let lightmap = pool(&mid, PoolId::Lightmap);
        let room_mid = room(rows(lightmap).0);
        assert_eq!(room_mid.layers, LIVE, "the live generation's layers");
        assert_eq!(room_mid.layer_bytes, room_before.layer_bytes);
        assert_eq!(room_mid.free_whole_layers, 0, "no layer past the live ones");
        assert_eq!(room_mid.held_room_bytes, room_before.held_room_bytes);
        read_growing |= stream.state.counters().growing_pool_bytes.lightmap > 0;
        stream.state.settle_plan();
        let outcome = stream.drain(stream.delta(vec![], vec![], vec![]));
        if outcome.pool.lightmap.grew {
            break;
        }
        assert!(outcome.held);
    }
    assert!(
        read_growing,
        "the rows were read with the generation created"
    );
    assert_eq!(stream.drain(stream.waiters(&[LIVE])).installed, vec![LIVE]);
    assert_pool_shape(&stream, &pools(&stream));
}

// The footprint's peak holds a growing generation one drain receives and
// then drops: the reset drain that reads the creation's reply also drops the
// growth. Its peak is the live generation and the growing one together.
#[test]
fn lightmap_footprint_peak_holds_a_generation_received_and_dropped_in_one_drain() {
    const LIVE: u32 = 4;
    let test = "lightmap_footprint_peak_holds_a_generation_received_and_dropped_in_one_drain";
    let Some(mut stream) = Stream::new(test, &[(WIDE, 1100); 2 * LIVE as usize], LIVE) else {
        return;
    };
    let thread = spawn_attached(&mut stream);
    let blocks: Vec<u32> = (0..LIVE).collect();
    let full = |stream: &Stream| {
        stream.reset(
            blocks.iter().map(|&block| mandatory(block)).collect(),
            blocks.iter().map(|&block| stream.prepared(block)).collect(),
        )
    };
    stream.drain(full(&stream));
    let asked =
        stream.drain(stream.delta(vec![mandatory(LIVE)], vec![], vec![stream.prepared(LIVE)]));
    assert!(asked.held);
    // The creation runs and replies; no drain has read the reply yet.
    flush_upload_thread(&thread);
    assert_eq!(stream.state.counters().growing_pool_bytes.total(), 0);

    stream.generation += 1;
    stream.drain(full(&stream));
    assert!(stream.state.model().plan().pools.lightmap.growth_dropped);
    let counters = stream.state.counters();
    assert_eq!(
        counters.growing_pool_bytes.total(),
        0,
        "dropped in the drain that read it"
    );
    // Read as the generation arrived, beside both pools' live generations.
    let growing = counters
        .growth_transient_peak_bytes
        .saturating_sub(counters.active_pool_bytes.total());
    assert!(growing > 0, "the reply was read");
    let footprint = pool(&pools(&stream), PoolId::Lightmap).footprint_high_water_bytes;
    assert_eq!(
        footprint,
        counters.active_pool_bytes.lightmap + growing,
        "the live and the growing generation"
    );
}
