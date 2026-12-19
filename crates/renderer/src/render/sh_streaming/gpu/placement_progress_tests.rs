//! GPU proof that a cohort placed under the play limits on a full pool makes
//! steady progress: each placement walks each of its records once, none is
//! undone or begun again, and the drains it takes are what the clock needs
//! plus at most one short drain per cluster placed or evicted.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Streaming frame bounds)

use std::sync::atomic::Ordering;
use std::time::Duration;

use super::limit_tests::replace_shape;
use super::*;
use crate::render::GpuDevice;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::sh_streaming::drain_limits::{DrainCeilings, DrainLimits, LimitedStep};

const BRICK: u32 = 64;
const BUDGET: Duration = Duration::from_micros(600);

/// 32 x 8 bricks in clusters of 2 x 2 bricks: 64 clusters. Each arriving
/// cluster (48..64) also names two bricks of the resident it evicts first,
/// so the storage it shares with its victim leaves under it.
fn sheet() -> (SyntheticMap, Vec<u32>) {
    let mut map = SyntheticMap::new([128, 32, 4], [2, 2, 1]).direct_base_only();
    let mut victims = Vec::new();
    for cluster in 48..64u32 {
        let victim = (cluster - 48) * 3 + 1;
        victims.push(victim);
        for row in map.cluster_rows(victim).into_iter().take(2) {
            map = map.with_halo_brick(cluster, row);
        }
    }
    (map, victims)
}

/// `map` over a pool of `bricks` bricks, four a layer, `residents` settled.
fn fixture(
    device: &GpuDevice,
    raw: &wgpu::Queue,
    queue: &UploadQueue,
    map: SyntheticMap,
    bricks: u32,
    residents: &[u32],
) -> UploadOrderSh {
    let mut f = UploadOrderSh::with_map(device, raw, 128, map);
    replace_shape(
        &mut f,
        device,
        raw,
        &device.limits(),
        AtlasShape {
            tiles_per_row: 8,
            tiles_per_layer: 4 * BRICK,
            layers: bricks / 4,
            slots: BRICK * bricks,
        },
    );
    let outcome = f.drain_many(device, queue, residents).unwrap();
    assert_eq!(outcome.placed, residents);
    f.compose(device, queue);
    f.drain_batch(device, queue, ShDrainBatch::default(), &[])
        .unwrap();
    f
}

/// What drains placing a cohort came to: drains, placement records, the
/// test clock's total, drains the clock did not end, and evictions.
struct Run {
    drains: u64,
    records: u64,
    clock_ns: u64,
    short_drains: u64,
    evicted: Vec<u32>,
}

/// Drain `arriving` as mandatory work, as the controller would: it re-sends
/// what waits, names `departures` until they leave and `victims` until they
/// are evicted (a victim then leaves the targets), with the clock priced at
/// `step_ns` a read.
fn place_cohort(
    f: &mut UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
    arriving: &[u32],
    mut departures: Vec<u32>,
    mut victims: Vec<u32>,
    step_ns: u64,
) -> Run {
    for cluster in &departures {
        f.state.targets.remove(cluster);
    }
    let (limits, clock) = DrainLimits::on_test_clock(DrainCeilings::PLAY, BUDGET, step_ns);
    f.state.limits = limits;
    let budget_ns = BUDGET.as_nanos() as u64;
    let mut unplaced = arriving.to_vec();
    let mut run = Run {
        drains: 0,
        records: 0,
        clock_ns: 0,
        short_drains: 0,
        evicted: Vec::new(),
    };
    while !unplaced.is_empty() {
        run.drains += 1;
        assert!(run.drains < 2_000, "the cohort places: {unplaced:?} left");
        let before = clock.now_ns.load(Ordering::Relaxed);
        let mut mandatory = unplaced.clone();
        mandatory.sort_unstable();
        let outcome = f
            .drain_batch(
                device,
                queue,
                ShDrainBatch {
                    evictions: departures.clone(),
                    mandatory,
                    victims: victims.clone(),
                    ..ShDrainBatch::default()
                },
                &unplaced,
            )
            .unwrap();
        let spent = clock.now_ns.load(Ordering::Relaxed) - before;
        run.clock_ns += spent;
        run.short_drains += u64::from(spent <= budget_ns);
        run.records += f.state.last_drain_work.records[LimitedStep::Placement as usize];
        assert!(outcome.refused.is_empty() && outcome.pool_refused.is_empty());
        assert!(outcome.deferred.is_empty() && outcome.dropped.is_empty());
        for cluster in outcome.evicted.iter().chain(&outcome.evicting) {
            if victims.contains(cluster) {
                f.state.targets.remove(cluster);
            }
        }
        victims.retain(|v| !outcome.evicted.contains(v) && !outcome.evicting.contains(v));
        departures.retain(|d| !outcome.evicted.contains(d));
        run.evicted.extend(outcome.evicted.iter().copied());
        unplaced.retain(|cluster| !outcome.placed.contains(cluster));
        f.compose_frame(device, queue, false);
    }
    run
}

// AC 26 (P88), AC 29 (P30) and AC 32 (P29): a full pool, departures leaving
// and a cohort of 16 mandatory clusters arriving, each needing a victim
// whose storage it shares. Under the play ceilings and a priced clock, each
// placement walks every one of its records once (the records equal the same
// cohort's on a pool with room), none is undone or begun again, and the
// cohort takes the drains its clock needs plus at most one short drain per
// cluster placed or evicted.
#[test]
fn a_cohort_needing_victims_places_with_each_record_walked_once() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH cohort placement progress") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let arriving: Vec<u32> = (48..64).collect();
    let residents: Vec<u32> = (0..48).collect();
    for step_ns in [2_000, 20_000] {
        // The same cohort on a pool with room for it: its records, once each.
        let (map, _) = sheet();
        let mut roomy = fixture(&device, &raw, &queue, map, 64 * 6, &residents);
        let once = place_cohort(
            &mut roomy,
            &device,
            &queue,
            &arriving,
            Vec::new(),
            Vec::new(),
            step_ns,
        );
        assert!(once.evicted.is_empty());

        // A full pool: a third of the residents depart, and each arriving
        // cluster's first victim is the resident it shares bricks with.
        let (map, mut victims) = sheet();
        let mut f = fixture(&device, &raw, &queue, map, 48 * 4, &residents);
        // Settling the residents sized the sparse pools.
        let settled_growths = f.growth_events();
        let departures: Vec<u32> = residents
            .iter()
            .copied()
            .filter(|cluster| cluster % 3 == 0)
            .collect();
        victims.extend(residents.iter().copied().filter(|cluster| cluster % 3 == 2));
        let full = place_cohort(
            &mut f, &device, &queue, &arriving, departures, victims, step_ns,
        );
        assert!(!full.evicted.is_empty(), "the cohort needed room");
        assert_eq!(f.growth_events(), settled_growths, "victims made the room");
        assert_eq!(
            f.state.placement_churn,
            Default::default(),
            "no placement undone or begun again"
        );
        assert_eq!(full.records, once.records, "each record walked once");
        let budget_ns = BUDGET.as_nanos() as u64;
        let ends = (arriving.len() + full.evicted.len()) as u64;
        eprintln!(
            "[cohort progress] step {step_ns}: {} drains, {} short, {} ns of clock, {} evicted, \
             {} records",
            full.drains,
            full.short_drains,
            full.clock_ns,
            full.evicted.len(),
            full.records
        );
        assert!(
            full.short_drains <= ends,
            "step {step_ns}: {} drains ended under the budget, {ends} placements and \
             evictions",
            full.short_drains
        );
        assert!(
            full.drains <= full.clock_ns.div_ceil(budget_ns) + ends,
            "step {step_ns}: {} drains for {} ns of clock",
            full.drains,
            full.clock_ns
        );
    }
}

// Placement per run against the per-patch reference (`placement_reference.rs`)
// on real pools: the same full-pool cohort, its arriving clusters sharing
// bricks with the victims they evict, placed unlimited both ways, leaves the
// same placed writes (slots, sparse ranges checked against the GPU pools,
// compose words), allocators, references and mirrors after every drain.
#[test]
fn a_cohort_needing_victims_places_per_run_as_the_reference_places_it() {
    let Some(GpuCtx { device, queue: raw }) =
        bc_gpu_or_skip("SH cohort placement per run against the reference")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let arriving: Vec<u32> = (48..64).collect();
    let residents: Vec<u32> = (0..48).collect();
    let mut twins = [false, true].map(|reference| {
        let (map, victims) = sheet();
        let mut f = fixture(&device, &raw, &queue, map, 48 * 4, &residents);
        f.state.placement_reference = reference;
        f.state.placed_log.clear();
        f.state.limits = DrainLimits {
            ceilings: DrainCeilings::UNLIMITED,
            time: None,
            clock: Default::default(),
        };
        (f, victims)
    });
    let snapshot = |f: &UploadOrderSh| {
        (
            crate::render::sh_streaming::eviction_tests::EvictionSnapshot::of(&f.state),
            f.state.placed_log.clone(),
        )
    };
    let mut unplaced = arriving.clone();
    let (mut drains, mut evicted) = (0, 0);
    while !unplaced.is_empty() {
        drains += 1;
        assert!(drains < 100, "the cohort places");
        let outcomes = twins.each_mut().map(|(f, victims)| {
            let mut mandatory = unplaced.clone();
            mandatory.sort_unstable();
            let outcome = f
                .drain_batch(
                    &device,
                    &queue,
                    ShDrainBatch {
                        mandatory,
                        victims: victims.clone(),
                        ..ShDrainBatch::default()
                    },
                    &unplaced,
                )
                .unwrap();
            for cluster in &outcome.evicted {
                f.state.targets.remove(cluster);
            }
            victims.retain(|victim| !outcome.evicted.contains(victim));
            f.compose_frame(&device, &queue, false);
            (outcome.placed, outcome.evicted)
        });
        assert_eq!(outcomes[0], outcomes[1], "drain {drains}");
        assert_eq!(
            snapshot(&twins[0].0),
            snapshot(&twins[1].0),
            "drain {drains}"
        );
        evicted += outcomes[0].1.len();
        unplaced.retain(|cluster| !outcomes[0].0.contains(cluster));
    }
    assert!(evicted > 0, "the cohort needed room");
    assert_eq!(twins[0].0.state.placed_log.len(), arriving.len());
}
