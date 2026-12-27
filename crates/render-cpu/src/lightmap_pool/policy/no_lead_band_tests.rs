// A band pair with no lead, drawn for an optional planar mirror: it takes the place of the rest of the band and of nothing else.
// See: context/lib/rendering_pipeline.md §4 (Seam windows)

use super::pool_test_fixtures::*;
use super::*;

const FULL: (u32, u32) = (64, 64);
const HALF: (u32, u32) = (64, 32);

fn nothing_grew(h: &Harness) -> bool {
    let pools = &h.model.plan().pools;
    [&pools.lightmap, &pools.mask]
        .into_iter()
        .all(|pool| pool.growth.is_none() && pool.repack.is_none())
}

#[test]
fn a_band_pair_with_no_lead_takes_the_farthest_band_blocks_place() {
    let mut h = Harness::new(&[HALF; 5], 2);
    let set = [mandatory(0), visible(1), band(2, 3), band(3, 9)];
    h.drain(&set, &[], &[0, 1, 2, 3]);
    h.drain(&[band(4, 0)], &[], &[4]);
    assert_eq!(h.evicted(), [(3, EvictionReason::Pressure)]);
    assert_eq!(h.model.plan().installed, [4]);
    assert!(nothing_grew(&h));
}

#[test]
fn a_band_pair_with_a_lead_takes_no_blocks_place() {
    let mut h = Harness::new(&[HALF; 5], 2);
    let set = [mandatory(0), visible(1), band(2, 3), band(3, 9)];
    h.drain(&set, &[], &[0, 1, 2, 3]);
    h.drain(&[band(4, 1)], &[], &[4]);
    assert_eq!(refused(h.model.plan()), [4]);
    assert!(h.evicted().is_empty());
}

#[test]
fn a_band_pair_with_no_lead_that_still_does_not_fit_is_refused_and_every_block_stays() {
    // Each layer keeps half its room with the one band block gone.
    let mut h = Harness::new(&[HALF, HALF, HALF, FULL], 2);
    h.drain(&[band(2, 5)], &[], &[2]);
    h.drain(&[mandatory(0)], &[], &[0]);
    h.drain(&[band(1, 0)], &[], &[1]);
    assert_eq!(h.model.at(0).unwrap().layer, h.model.at(2).unwrap().layer);
    let before: Vec<_> = (0..3).map(|block| h.model.at(block)).collect();
    assert!(before.iter().all(Option::is_some));
    h.drain(&[band(3, 0)], &[], &[3]);
    assert_eq!(refused(h.model.plan()), [3]);
    assert!(h.evicted().is_empty() && nothing_grew(&h));
    let after: Vec<_> = (0..3).map(|block| h.model.at(block)).collect();
    assert_eq!(after, before);
}

#[test]
fn mandatory_work_takes_a_block_with_no_lead_last() {
    let mut h = Harness::new(&[HALF; 6], 2);
    let set = [mandatory(0), band(1, 0), band(2, 1), band(3, 2)];
    h.drain(&set, &[], &[0, 1, 2, 3]);
    h.drain(&[mandatory(4)], &[], &[4]);
    assert_eq!(h.evicted(), [(3, EvictionReason::Pressure)]);
    h.drain(&[mandatory(5)], &[], &[5]);
    assert_eq!(h.evicted(), [(2, EvictionReason::Pressure)]);
    assert!(h.model.is_resident(1));
}

#[test]
fn pairs_with_no_lead_seat_ahead_of_the_rest_and_never_displace_each_other() {
    let mut h = Harness::new(&[FULL; 4], 2);
    let set = [band(0, 4), band(1, 0), band(2, 0), band(3, 0)];
    h.drain(&set, &[], &[0, 1, 2, 3]);
    assert_eq!(h.model.plan().installed, [1, 2]);
    assert_eq!(refused(h.model.plan()), [0, 3]);
    assert!(h.evicted().is_empty());
}
