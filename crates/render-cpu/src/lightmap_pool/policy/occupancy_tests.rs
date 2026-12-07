// Pool occupancy as the memory snapshot reads it: slot-aligned live texels, held
// room, free whole layers and band headroom, and the mandatory set's slots.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use super::pool_test_fixtures::*;
use super::*;

// Extents off the 4-texel alignment: live and mandatory count each slot,
// rounded up, never the true extent; every texel of the usable layers is
// live, held or headroom, and the spare is none of them.
#[test]
fn occupancy_counts_slot_aligned_texels_and_mandatory_slots() {
    let mut h = Harness::new(&[(10, 6), (30, 18), (7, 9)], 2);
    let plan = h.drain(&[mandatory(0), band(1, 3), mandatory(2)], &[], &[0, 1]);
    assert_eq!(plan.installed, vec![0, 1]);
    let layer_texels = u64::from(EDGE * EDGE);
    let occupancy = h.model.pool(POOL).occupancy();
    assert_eq!(occupancy.layer_texels, layer_texels);
    assert_eq!(occupancy.live_texels, 12 * 8 + 32 * 20);
    assert_eq!(
        occupancy.band_headroom_texels,
        h.model.plan().report[POOL].band_headroom_texels
    );
    assert_eq!(
        occupancy.live_texels + occupancy.held_texels + occupancy.band_headroom_texels,
        2 * layer_texels
    );
    // Block 2 is mandatory and not resident; band block 1 is never counted.
    assert_eq!(h.model.mandatory_texels(POOL), 12 * 8 + 8 * 12);

    // Every block leaves: both layers whole and free again.
    h.drain(&[], &[0, 1, 2], &[]);
    let empty = h.model.pool(POOL).occupancy();
    assert_eq!((empty.live_texels, empty.held_texels), (0, 0));
    assert_eq!(empty.free_whole_layers, 2);
    assert_eq!(empty.band_headroom_texels, 2 * layer_texels);
    assert_eq!(h.model.mandatory_texels(POOL), 0);
}
