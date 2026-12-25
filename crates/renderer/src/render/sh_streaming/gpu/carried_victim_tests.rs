//! GPU proofs of the eviction limit meeting capacity: carried departures as
//! first victims, a mandatory install's walk under the limit with its room
//! held, optional installs within the departures' share, retirement waits,
//! and Settling's exemption. Real drains over one-brick pools.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Streaming frame bounds)

use crate::render::GpuDevice;
use std::sync::atomic::Ordering;

use super::limit_tests::{finish_retirement, hold_dense_retirement};
use super::pool_admission_tests::{admit, bricks, deferred_ids, fixture, settle_residents};
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::sh_streaming::drain_limits::{DrainCeilings, DrainLimits};

/// One brick's eviction is 64 probes and a node; at 16 walked records a
/// drain it spans five drains.
fn walk_limited(f: &mut UploadOrderSh) {
    f.state.limits = DrainLimits {
        ceilings: DrainCeilings {
            evict_walked: 16,
            evict_released_words: 16,
            evict_cleared_rows: 16,
            evict_requested_writes: 32,
            ..DrainCeilings::UNLIMITED
        },
        time: None,
        clock: Default::default(),
    };
}

fn waiting_ids(outcome: &postretro_level_loader::ShDrainOutcome) -> Vec<u32> {
    outcome
        .waiting
        .iter()
        .map(|prepared| prepared.chunk.cluster_id)
        .collect()
}

/// A drain naming `departures`, `mandatory` work and `victims`, over `ready`.
fn drain(
    f: &mut UploadOrderSh,
    device: &GpuDevice,
    queue: &UploadQueue,
    departures: &[u32],
    mandatory: &[u32],
    victims: &[u32],
    ready: &[u32],
) -> postretro_level_loader::ShDrainOutcome {
    f.drain_batch(
        device,
        queue,
        ShDrainBatch {
            evictions: departures.to_vec(),
            mandatory: mandatory.to_vec(),
            victims: victims.to_vec(),
            ..ShDrainBatch::default()
        },
        ready,
    )
    .unwrap()
}

/// Four residents filling a four-brick pool of a six-brick map.
fn full_pool(device: &GpuDevice, raw: &wgpu::Queue, queue: &UploadQueue) -> UploadOrderSh {
    let mut f = fixture(device, raw, bricks(6), 4);
    settle_residents(&mut f, device, queue, &[0, 1, 2, 3]);
    f
}

// AC 30 (P7): mandatory work ready while a departure is carried takes the
// departure before any target, and is placed once its room is made, waiting
// meanwhile; no target leaves and no pool grows. Its evictions go ahead of
// the drain's other departures.
#[test]
fn mandatory_work_takes_carried_departures_before_any_target() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH carried departure victim") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    // Unlimited: the departure goes, the named victim stays.
    let mut f = full_pool(&device, &raw, &queue);
    f.state.targets.remove(&0);
    let outcome = drain(&mut f, &device, &queue, &[0], &[4], &[1], &[4]);
    assert_eq!((outcome.evicted, outcome.placed), (vec![0], vec![4]));
    assert!(f.state.installed.contains_key(&1));
    assert_eq!(f.growth_events(), 0);

    // Under the limit: the departure leaves across drains, the install waits
    // and is placed once it has; the later departure goes after it.
    let mut f = full_pool(&device, &raw, &queue);
    walk_limited(&mut f);
    f.state.targets.remove(&0);
    f.state.targets.remove(&2);
    let outcome = drain(&mut f, &device, &queue, &[0, 2], &[4], &[1], &[4]);
    assert_eq!(waiting_ids(&outcome), [4]);
    assert_eq!(outcome.evicting, [0]);
    let mut evicted = Vec::new();
    let mut placed_at = None;
    for drain_index in 1..40 {
        let ready: &[u32] = if placed_at.is_some() { &[] } else { &[4] };
        let outcome = drain(&mut f, &device, &queue, &[2], &[4], &[1], ready);
        assert!(f.state.last_drain_work.evict_walked <= 16 + 1);
        evicted.extend(outcome.evicted.iter().copied());
        if outcome.placed == [4] {
            assert_eq!(evicted, [0], "placed once the departure's room is free");
            placed_at = Some(drain_index);
        }
        if evicted.len() == 2 {
            break;
        }
    }
    assert!(placed_at.is_some());
    assert_eq!(evicted, [0, 2], "the victim's eviction first");
    assert!(f.state.installed.contains_key(&1), "no target left");
    assert_eq!(f.growth_events(), 0);
    eprintln!("[ShPoolProof] a carried departure made mandatory room first; ran on GPU");
}

// AC 31 (P28, P41, P47): an optional install that fits only in a departure's
// room requested this drain evicts it and is placed, never refused; under
// the limit it waits, uncharged, until the room is free. While a mandatory
// install holds the room it is making, the optional one waits too.
#[test]
fn an_optional_install_takes_a_carried_departures_room() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH optional carried room") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = full_pool(&device, &raw, &queue);
    f.state.targets.remove(&0);
    let outcome = drain(&mut f, &device, &queue, &[0], &[], &[], &[4]);
    assert_eq!((outcome.evicted, outcome.placed), (vec![0], vec![4]));
    assert!(outcome.pool_refused.is_empty());

    let mut f = full_pool(&device, &raw, &queue);
    walk_limited(&mut f);
    f.state.targets.remove(&0);
    let mut placed = false;
    for _ in 0..40 {
        let outcome = drain(&mut f, &device, &queue, &[0], &[], &[], &[4]);
        assert!(
            outcome.pool_refused.is_empty(),
            "never refused for that room"
        );
        if outcome.placed == [4] {
            placed = true;
            break;
        }
        assert_eq!(waiting_ids(&outcome), [4]);
    }
    assert!(placed);

    // A mandatory install making its room holds it: the optional one waits
    // behind it, then takes the next departure's room.
    let mut f = full_pool(&device, &raw, &queue);
    walk_limited(&mut f);
    for cluster in [2, 3] {
        f.state.targets.remove(&cluster);
    }
    let outcome = drain(&mut f, &device, &queue, &[2, 3], &[5], &[1], &[5, 4]);
    assert_eq!(waiting_ids(&outcome), [5, 4]);
    let mut order = Vec::new();
    for _ in 0..80 {
        let ready: Vec<u32> = [5, 4]
            .into_iter()
            .filter(|cluster| !order.contains(cluster))
            .collect();
        if ready.is_empty() {
            break;
        }
        let outcome = drain(&mut f, &device, &queue, &[2, 3], &[5], &[1], &ready);
        assert!(outcome.pool_refused.is_empty());
        order.extend(outcome.placed.iter().copied());
    }
    assert_eq!(order, [5, 4], "the held room first");
    assert!(f.state.installed.contains_key(&1), "no target left");
    eprintln!("[ShPoolProof] optional work took carried rooms within the share; ran on GPU");
}

// AC 32 (P29, P39, P45) and AC 29 (P40): a mandatory install on a full pool
// walks its victims under the limit, a victim larger than the limit leaving
// across drains without stalling the walk; it waits meanwhile, retried first,
// and the room its victim freed goes to no other install. With no victim
// left, it grows.
#[test]
fn a_mandatory_walk_under_the_limit_holds_its_room() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH held room") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = full_pool(&device, &raw, &queue);
    walk_limited(&mut f);
    let outcome = drain(&mut f, &device, &queue, &[], &[4], &[1, 2], &[4]);
    assert_eq!(waiting_ids(&outcome), [4]);
    // A newly admitted optional cluster comes first in the hand-off; the
    // waiting mandatory one is retried ahead of it.
    let mut drains = 1;
    loop {
        drains += 1;
        assert!(drains < 40);
        let outcome = drain(&mut f, &device, &queue, &[], &[4], &[1, 2], &[5, 4]);
        assert!(f.state.last_drain_work.evict_walked <= 16 + 1);
        assert!(
            !outcome.placed.contains(&5),
            "the room goes to no other install"
        );
        if outcome.placed == [4] {
            assert_eq!(outcome.evicted, [1]);
            break;
        }
        assert_eq!(waiting_ids(&outcome), [4, 5]);
    }
    assert!(drains >= 4, "{drains}");
    assert!(f.state.installed.contains_key(&2), "one victim was enough");
    assert_eq!(f.growth_events(), 0);

    // No victim at all: it grows.
    let mut f = full_pool(&device, &raw, &queue);
    walk_limited(&mut f);
    let outcome = admit(&mut f, &device, &queue, &[4], &[], &[4]);
    assert_eq!(outcome.placed, [4]);
    assert_eq!(f.growth_events(), 1);
    eprintln!("[ShPoolProof] a mandatory walk held its room across drains; ran on GPU");
}

// AC 34 (P48): a held room returns to the pool once its install stops being
// mandatory: the optional install ahead of it takes the room.
#[test]
fn a_held_room_returns_when_its_install_stops_being_mandatory() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH held room returns") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = full_pool(&device, &raw, &queue);
    walk_limited(&mut f);
    let outcome = drain(&mut f, &device, &queue, &[], &[4], &[1], &[4]);
    assert_eq!(waiting_ids(&outcome), [4]);
    let outcome = drain(&mut f, &device, &queue, &[], &[4], &[1], &[5, 4]);
    assert_eq!(waiting_ids(&outcome), [4, 5]);
    assert_eq!(f.state.open_placement_cluster(), Some(4));
    // Demoted: its hold ends this drain; the victim keeps leaving, and its
    // room goes to the first install that fits.
    let mut placed = Vec::new();
    for _ in 0..40 {
        let outcome = drain(&mut f, &device, &queue, &[], &[], &[], &[5, 4]);
        assert_ne!(f.state.open_placement_cluster(), Some(4));
        placed.extend(outcome.placed.iter().copied());
        if !placed.is_empty() {
            break;
        }
    }
    assert_eq!(placed, [5]);

    // Leaving the hand-off ends the hold too.
    let mut f = full_pool(&device, &raw, &queue);
    walk_limited(&mut f);
    drain(&mut f, &device, &queue, &[], &[4], &[1], &[4]);
    assert_eq!(f.state.open_placement_cluster(), Some(4));
    f.state.targets.remove(&4);
    drain(&mut f, &device, &queue, &[], &[], &[], &[]);
    assert_eq!(f.state.open_placement_cluster(), None);
    eprintln!("[ShPoolProof] a held room returned to the pool; ran on GPU");
}

// AC 33 (P46) and AC 29 (P30): while a generation retires, a mandatory
// install parked behind it evicts no victim, the departures keep leaving
// under the limit, and the install is placed in the first drain their room
// lets it, the retirement still held.
#[test]
fn departures_leave_while_an_install_waits_out_a_retirement() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH departures during retirement")
    else {
        return;
    };
    let mut f = fixture(&device, &raw, bricks(4), 1);
    let queue = UploadQueue::new(&device, raw, true);
    settle_residents(&mut f, &device, &queue, &[0]);
    let outcome = admit(&mut f, &device, &queue, &[0, 1], &[], &[1]);
    assert_eq!(outcome.placed, [1]);
    assert_eq!(f.growth_events(), 1);
    let retirement = hold_dense_retirement(&mut f);
    walk_limited(&mut f);
    f.compose(&device, &queue);
    f.drain_batch(&device, &queue, ShDrainBatch::default(), &[])
        .unwrap();
    f.state.targets.remove(&0);
    let mut placed = false;
    for _ in 0..40 {
        let outcome = drain(&mut f, &device, &queue, &[0], &[1, 3], &[], &[3]);
        assert!(
            f.state.last_drain_work.evict_walked >= 1 || outcome.placed == [3],
            "a departure makes progress every drain"
        );
        if outcome.placed == [3] {
            placed = true;
            break;
        }
        assert_eq!(deferred_ids(&outcome), [3], "parked, charged as today");
        assert!(f.state.installed.contains_key(&1), "no victim walked");
    }
    assert!(placed, "placed once the departure's room is free");
    assert!(
        !retirement.load(Ordering::Acquire),
        "before the retirement completed"
    );
    assert_eq!(f.growth_events(), 1);
    retirement.store(true, Ordering::Release);
    finish_retirement(&mut f, &device);
    eprintln!("[ShPoolProof] departures left while a retirement held; ran on GPU");
}

// A walk begun as optional work honours a retirement once its cluster is
// mandatory: parked behind the retiring generation every drain, it evicts
// no victim, while the departure it began with keeps leaving.
#[test]
fn a_walk_begun_optional_waits_out_a_retirement_once_mandatory() {
    let Some(GpuCtx { device, queue: raw }) =
        bc_gpu_or_skip("SH optional walk turned mandatory during retirement")
    else {
        return;
    };
    // Cluster 3 names brick 2 as well: two bricks, more than the departure
    // frees.
    let mut f = fixture(&device, &raw, bricks(4).with_halo_brick(3, 2), 1);
    let queue = UploadQueue::new(&device, raw, true);
    settle_residents(&mut f, &device, &queue, &[0]);
    let outcome = admit(&mut f, &device, &queue, &[0, 1], &[], &[1]);
    assert_eq!(outcome.placed, [1]);
    assert_eq!(f.growth_events(), 1);
    let retirement = hold_dense_retirement(&mut f);
    walk_limited(&mut f);
    f.compose(&device, &queue);
    f.drain_batch(&device, &queue, ShDrainBatch::default(), &[])
        .unwrap();
    f.state.targets.remove(&0);
    // Optional: it walks the departure, and the limit stops it at the fit.
    let outcome = drain(&mut f, &device, &queue, &[0], &[], &[], &[3]);
    assert_eq!(waiting_ids(&outcome), [3]);
    assert!(
        f.state
            .open_placement
            .as_ref()
            .is_some_and(|open| open.cluster_id == 3 && open.walking),
        "its walk has begun"
    );
    // Mandatory from here: parked, its victim untouched.
    for _ in 0..12 {
        let outcome = drain(&mut f, &device, &queue, &[0], &[3], &[1], &[3]);
        assert_eq!(deferred_ids(&outcome), [3], "parked behind the retirement");
        assert!(!outcome.evicted.contains(&1) && !outcome.evicting.contains(&1));
        assert!(f.state.installed.contains_key(&1), "no victim walked");
    }
    assert!(
        !f.state.installed.contains_key(&0),
        "the departure left meanwhile"
    );
    assert_eq!(f.growth_events(), 1);
    assert!(!retirement.load(Ordering::Acquire));
    retirement.store(true, Ordering::Release);
    finish_retirement(&mut f, &device);
    eprintln!("[ShPoolProof] a walk begun optional parked behind a retirement; ran on GPU");
}

// Evictions that make room for mandatory work go first: an optional install
// still making its room at the fit when mandatory work is ready yields its
// placement, undone with nothing held, and waits with the controller,
// uncharged. The mandatory install takes the placement and the eviction
// limit, and is placed first; no target leaves.
#[test]
fn an_optional_placement_at_the_fit_yields_to_ready_mandatory_work() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH optional yields to mandatory")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = full_pool(&device, &raw, &queue);
    walk_limited(&mut f);
    for cluster in [0, 2] {
        f.state.targets.remove(&cluster);
    }
    let outcome = drain(&mut f, &device, &queue, &[0, 2], &[], &[], &[4]);
    assert_eq!(waiting_ids(&outcome), [4]);
    assert_eq!(f.state.open_placement_cluster(), Some(4));
    let abandons = f.state.placement_churn.abandons;
    // Mandatory work is ready; the open optional placement rides first.
    let outcome = drain(&mut f, &device, &queue, &[0, 2], &[5], &[1], &[4, 5]);
    assert_eq!(
        f.state.placement_churn.abandons,
        abandons + 1,
        "the optional placement was undone"
    );
    assert_eq!(waiting_ids(&outcome), [4, 5]);
    assert_eq!(f.state.open_placement_cluster(), Some(5));
    let mut order = Vec::new();
    for _ in 0..80 {
        let ready: Vec<u32> = [4, 5]
            .into_iter()
            .filter(|cluster| !order.contains(cluster))
            .collect();
        if ready.is_empty() {
            break;
        }
        // Victims name mandatory work, so they leave the batch with it.
        let (mandatory, victims): (&[u32], &[u32]) = if order.contains(&5) {
            (&[], &[])
        } else {
            (&[5], &[1])
        };
        let outcome = drain(&mut f, &device, &queue, &[0, 2], mandatory, victims, &ready);
        assert!(outcome.pool_refused.is_empty());
        order.extend(outcome.placed.iter().copied());
    }
    assert_eq!(order, [5, 4], "the mandatory install first");
    assert!(f.state.installed.contains_key(&1), "no target left");
    assert_eq!(f.growth_events(), 0);
    eprintln!("[ShPoolProof] an optional placement yielded to mandatory work; ran on GPU");
}

// An optional install that opens its placement earlier in the same drain
// yields it to mandatory work later in that drain's order: the mandatory
// install takes the placement there, not a drain later.
#[test]
fn an_optional_placement_opened_this_drain_yields_to_mandatory_work_after_it() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH optional yields within the drain")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = full_pool(&device, &raw, &queue);
    walk_limited(&mut f);
    for cluster in [0, 2] {
        f.state.targets.remove(&cluster);
    }
    let abandons = f.state.placement_churn.abandons;
    // 4 opens its placement first and stops at the fit; 5 meets it.
    let outcome = drain(&mut f, &device, &queue, &[0, 2], &[5], &[1], &[4, 5]);
    assert_eq!(
        f.state.placement_churn.abandons,
        abandons + 1,
        "the optional placement was undone in its own drain"
    );
    assert_eq!(waiting_ids(&outcome), [4, 5]);
    assert!(
        !outcome.waiting_blocked.contains(&5),
        "the mandatory install tried: {:?}",
        outcome.waiting_blocked
    );
    assert_eq!(f.state.open_placement_cluster(), Some(5));
    eprintln!("[ShPoolProof] an optional placement yielded within its drain; ran on GPU");
}

// The controller's in-hand cap kept mandatory work out of the hand-off only
// for the room an optional placing rider holds: that placement, still at the
// fit, yields though no mandatory cluster is ready this drain. It returns
// waiting, not placing, so the next hand-off has room; nothing else changes.
#[test]
fn an_optional_placement_at_the_fit_yields_to_mandatory_work_the_cap_held_out() {
    let Some(GpuCtx { device, queue: raw }) =
        bc_gpu_or_skip("SH optional yields to cap-held mandatory work")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = full_pool(&device, &raw, &queue);
    walk_limited(&mut f);
    for cluster in [0, 2] {
        f.state.targets.remove(&cluster);
    }
    let outcome = drain(&mut f, &device, &queue, &[0, 2], &[], &[], &[4]);
    assert_eq!(waiting_ids(&outcome), [4]);
    assert_eq!(f.state.open_placement_cluster(), Some(4));
    let abandons = f.state.placement_churn.abandons;
    let grown = f.growth_events();
    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                evictions: vec![0, 2],
                mandatory_cap_held: true,
                ..ShDrainBatch::default()
            },
            &[4],
        )
        .unwrap();
    assert_eq!(
        f.state.placement_churn.abandons,
        abandons + 1,
        "the optional placement was undone"
    );
    assert_eq!(waiting_ids(&outcome), [4], "it returns waiting");
    assert_eq!(outcome.open_placement, None, "not placing");
    assert_eq!(f.state.open_placement_cluster(), None);
    assert!(
        outcome.placed.is_empty() && outcome.pool_refused.is_empty(),
        "nothing else changes: nothing placed or refused"
    );
    assert!(outcome.waiting_blocked.is_empty() && !outcome.pool_held);
    assert_eq!(f.growth_events(), grown, "and nothing grew");
    eprintln!("[ShPoolProof] an optional placement yielded to cap-held mandatory work; ran on GPU");
}

// An optional placement at the fit yields only to mandatory work that can
// place this drain: one deferred behind a retiring generation would be
// deferred again, so the walk is kept and the mandatory install waits.
#[test]
fn an_optional_placement_keeps_its_walk_for_mandatory_work_that_cannot_place() {
    let Some(GpuCtx { device, queue: raw }) =
        bc_gpu_or_skip("SH optional keeps its walk for unplaceable mandatory work")
    else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = full_pool(&device, &raw, &queue);
    walk_limited(&mut f);
    for cluster in [0, 2] {
        f.state.targets.remove(&cluster);
    }
    let outcome = drain(&mut f, &device, &queue, &[0, 2], &[], &[], &[4]);
    assert_eq!(waiting_ids(&outcome), [4]);
    assert_eq!(f.state.open_placement_cluster(), Some(4));
    let abandons = f.state.placement_churn.abandons;
    f.state.growth.defer_behind_retirement(5);
    let outcome = drain(&mut f, &device, &queue, &[0, 2], &[5], &[1], &[4, 5]);
    assert_eq!(
        f.state.placement_churn.abandons, abandons,
        "no yield to a cluster deferred behind a retirement"
    );
    assert!(outcome.waiting_blocked.contains(&5), "it waits behind 4");
    assert_ne!(f.state.open_placement_cluster(), Some(5));
    eprintln!("[ShPoolProof] no yield to mandatory work that cannot place; ran on GPU");
}

// AC 23 (P91), the limits' half: a Settling drain evicts and places with no
// limit; the first drain of a frame that draws a world is limited again.
#[test]
fn settling_drains_lift_the_limits() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH settling limits") else {
        return;
    };
    let queue = UploadQueue::new(&device, raw.clone(), true);
    let mut f = full_pool(&device, &raw, &queue);
    walk_limited(&mut f);
    for cluster in [0, 1, 2] {
        f.state.targets.remove(&cluster);
    }
    let outcome = f
        .drain_batch(
            &device,
            &queue,
            ShDrainBatch {
                evictions: vec![0, 1],
                bounds: postretro_level_loader::DrainBounds::Lifted,
                ..ShDrainBatch::default()
            },
            &[4, 5],
        )
        .unwrap();
    assert_eq!(outcome.evicted, [0, 1]);
    assert_eq!(outcome.placed, [4, 5]);
    assert!(f.state.last_drain_work.evict_walked > 16);
    let outcome = drain(&mut f, &device, &queue, &[2], &[], &[], &[]);
    assert_eq!(outcome.evicting, [2]);
    assert!(f.state.last_drain_work.evict_walked <= 16);
    eprintln!("[ShPoolProof] Settling lifted the limits, play restored them; ran on GPU");
}
