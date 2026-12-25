// Both pools under one worker chain: a repack beside a growth lands in one hold, and a both-pool repack writes each moved block's entry once a slice.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_level_format::lightmap_pool::PoolKind::{Lightmap, Mask};
use postretro_level_loader::{LightmapBlockClass, LightmapTarget};

use super::gpu_mirror::GpuMirror;
use super::*;

const EDGE: u32 = 64;
const ALIGN: u32 = 4;
const A: [bool; 2] = [true, false];
const NONE: [bool; 2] = [false, false];

fn mandatory(block: u32) -> LightmapTarget {
    LightmapTarget {
        block,
        class: LightmapBlockClass::Mandatory,
        lead: 0,
    }
}

fn band(block: u32, lead: u32) -> LightmapTarget {
    LightmapTarget {
        block,
        class: LightmapBlockClass::Band,
        lead,
    }
}

/// Both pools on a worker-planned model, every drain executed on a mirror
/// of both textures.
struct Worker {
    model: LightmapPoolModel,
    gpu: GpuMirror,
}

impl Worker {
    fn new(blocks: &[((u32, u32), [bool; 2])], lightmap: u32, mask: u32) -> Self {
        let demand = PoolDemand::new(
            ALIGN,
            blocks.iter().map(|&(extent, _)| extent).collect(),
            Some(blocks.iter().map(|&(_, planes)| planes).collect()),
        );
        let mut model = LightmapPoolModel::new(demand, EDGE, PerPool { lightmap, mask }).unwrap();
        model.plan_off_thread();
        let gpu = GpuMirror::new(&model);
        Self { model, gpu }
    }

    fn drain(
        &mut self,
        set: &[LightmapTarget],
        remove: &[u32],
        ready: &[u32],
        waiters: &[u32],
    ) -> &DrainPlan {
        self.model.plan_drain(DrainRequest {
            target_reset: None,
            target_set: set,
            target_remove: remove,
            ready,
            waiters,
            cut: &[],
            bounds: DrainBounds::Play,
        });
        self.gpu.execute(self.model.plan());
        if self.model.level_held() {
            // Between a spread chain's slices a block may sample the spare.
            self.gpu.assert_matches_mid_repack(&self.model);
        } else {
            self.gpu.assert_matches(&self.model);
        }
        self.model.plan()
    }

    fn held(&mut self) -> &DrainPlan {
        self.drain(&[], &[], &[], &[])
    }

    /// Run the request out and offer it after one held drain: the fixed
    /// landing two drains after the request. Returns the landing drain.
    fn land(&mut self) -> &DrainPlan {
        let chain = self
            .model
            .take_plan_request()
            .expect("the drain asked for a chain")
            .run()
            .expect("nothing dropped the request");
        let held = self.held();
        assert!(held.table_writes.is_empty() && held.installed.is_empty());
        self.model
            .offer_plan(chain)
            .expect("the request is the one out");
        self.held()
    }
}

/// A slice keeps its copy bound and writes a moved block's entry once, with
/// the addresses it holds after the slice.
fn check_slice(plan: &DrainPlan, model: &LightmapPoolModel) {
    let copies = plan.pools.lightmap.copies.len() + plan.pools.mask.copies.len();
    assert!(copies <= 1, "a slice keeps its bound: {copies}");
    let writes = written_entries(plan);
    let mut unique = writes.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(writes.len(), unique.len(), "one write per block a slice");
    for write in &plan.table_writes {
        assert_eq!(write.entry, model.table_entry(write.index - 1));
    }
}

fn written_entries(plan: &DrainPlan) -> Vec<u32> {
    plan.table_writes
        .iter()
        .map(|write| write.index - 1)
        .collect()
}

// AC 23: the mask pool repacks and the lightmap pool grows in one chain,
// which lands in one hold: one landing drain carries the repack's copies
// and the growth, the grown pool alone retires, and the pair the chain was
// for installs in the drain after.
#[test]
fn a_repack_beside_a_growth_lands_in_one_hold() {
    let blocks = [
        ((64, 24), A),
        ((64, 16), A),
        ((64, 40), A),
        ((64, 24), NONE),
    ];
    let mut h = Worker::new(&blocks, 1, 1);
    h.drain(
        &[mandatory(0), mandatory(1), mandatory(3)],
        &[],
        &[0, 1, 3],
        &[],
    );
    let asked = h.drain(&[mandatory(2)], &[0], &[2], &[]);
    assert_eq!(asked.deferred, vec![2]);
    assert!(asked.pools.mask.copies.is_empty() && asked.pools.lightmap.growth.is_none());
    assert!(h.model.level_held(), "one hold for both pools");

    let landed = h.land();
    assert!(
        landed.pools.mask.repack.is_some(),
        "{:?}",
        landed.pools.mask
    );
    assert!(!landed.pools.mask.copies.is_empty());
    assert!(landed.pools.mask.growth.is_none());
    assert!(
        landed.pools.lightmap.growth.is_some(),
        "{:?}",
        landed.pools.lightmap
    );
    assert!(h.model.retiring(Lightmap));
    assert!(!h.model.retiring(Mask), "only the grown pool retires");
    assert!(!h.model.level_held(), "the hold ends with the landing");
    assert_eq!(h.model.plan_counts().landed, 1);

    let seated = h.drain(&[], &[], &[2], &[2]);
    assert_eq!(seated.installed, vec![2]);
}

// AC 28: both pools repack in one chain, its copies spread a slice a drain.
// Each slice writes a moved block's entry once, with both its addresses as
// they stand after that slice, and the mirror samples every block on its
// own texels after every slice.
#[test]
fn a_both_pool_chain_writes_each_moved_block_once_a_slice() {
    let blocks = [((64, 24), A), ((64, 16), A), ((64, 40), A), ((4, 4), A)];
    let mut h = Worker::new(&blocks, 1, 1);
    h.model.set_repack_copies_per_drain(1);
    h.drain(
        &[mandatory(0), mandatory(1), band(3, 3)],
        &[],
        &[0, 1, 3],
        &[],
    );
    let was = (h.model.placement(1), h.model.plane_placement(1, 0));
    h.drain(&[mandatory(2)], &[0], &[2], &[]);

    h.land();
    let landed = h.model.plan();
    assert!(landed.pools.lightmap.repack.is_some() && landed.pools.mask.repack.is_some());
    check_slice(landed, &h.model);
    let mut slices = 0;
    while h.model.level_held() {
        slices += 1;
        assert!(slices < 64, "the spread ends");
        h.held();
        check_slice(h.model.plan(), &h.model);
    }
    assert!(slices > 0, "the chain spread");
    assert!(h.model.placement(1) != was.0 && h.model.plane_placement(1, 0) != was.1);
    let seated = h.drain(&[], &[], &[2], &[2]);
    assert_eq!(seated.installed, vec![2]);
}

// F8: a pair the chain deferred stays a jam however many slices the chain's
// copies spread over. The lightmap pool's generation is retiring, so the
// chain repacks and still defers the pair it was asked for; the drain after
// the hold reads that deferral as the last drain's and asks for no second
// chain.
#[test]
fn a_pair_a_spreading_chain_deferred_is_a_jam_after_the_hold() {
    let blocks = [
        ((64, 24), A),
        ((64, 16), A),
        ((64, 40), A),
        ((64, 24), NONE),
    ];
    let mut h = Worker::new(&blocks, 1, 1);
    h.model.set_repack_copies_per_drain(1);
    h.drain(
        &[mandatory(0), mandatory(1), mandatory(3)],
        &[],
        &[0, 1, 3],
        &[],
    );
    // Its growth cannot start until the old generation's work is done.
    h.model.retiring[Lightmap] = true;
    let asked = h.drain(&[mandatory(2)], &[0], &[2], &[]);
    assert_eq!(asked.deferred, vec![2]);
    assert!(h.model.plan_out(), "the drain asked for a chain");

    let landed = h.land();
    assert!(
        landed.pools.mask.repack.is_some(),
        "the chain repacks the mask pool: {:?}",
        landed.pools.mask
    );
    assert!(
        landed.pools.lightmap.growth.is_none(),
        "a retiring pool grows not"
    );
    assert!(
        h.model.level_held(),
        "the chain's copies spread past the landing drain"
    );
    let mut slices = 1;
    while h.model.level_held() {
        slices += 1;
        assert!(slices < 64, "the spread ends");
        h.held();
    }
    assert!(slices >= 2, "the chain spread over {slices} slices");
    let requested = h.model.plan_counts().requested;

    let after = h.drain(&[], &[], &[2], &[2]);
    assert_eq!(
        after.deferred,
        vec![2],
        "the pair still waits on the retirement"
    );
    assert!(after.installed.is_empty());
    assert!(!h.model.plan_out(), "the jam asks for no second chain");
    assert_eq!(h.model.plan_counts().requested, requested);
}
