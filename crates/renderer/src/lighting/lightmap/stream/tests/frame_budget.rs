// GPU proofs of the drain's time budget at the renderer: the production limits wired at construction, cut pairs owned back with their mark, band cuts dropped, settling drains lifted, and a reset's clears written as merged runs.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool, Streaming frame bounds)

use std::time::Duration;

use postretro_render_cpu::frame_budget::{BudgetClock, BudgetLimits};
use postretro_render_cpu::lightmap_pool::{
    LIGHTMAP_BUDGET_STEPS, LightmapBudgetStep, RESET_CLEARS_PER_DRAIN, TableWrite,
};

use super::super::install_job::{merged_table_writes, table_runs};
use super::super::{LIGHTMAP_DRAIN_TIME_BUDGET, lightmap_drain_limits};
use super::*;

/// A budget reached after `units` units, each priced at a nanosecond.
fn priced(units: u64) -> BudgetLimits<LIGHTMAP_BUDGET_STEPS> {
    BudgetLimits {
        time: Duration::from_nanos(units),
        clock: BudgetClock::UnitPriced([1; LIGHTMAP_BUDGET_STEPS]),
        ceilings: LightmapBudgetStep::CEILINGS,
    }
}

// The production limits: the wall clock, the lightmap's share of the frame,
// and the structural ceilings, clearing's a warmed staging buffer of entries.
#[test]
fn the_production_limits_are_the_wall_clock_the_lightmap_share_and_the_ceilings() {
    let limits = lightmap_drain_limits();
    assert_eq!(limits.time, Duration::from_micros(560));
    assert_eq!(limits.time, LIGHTMAP_DRAIN_TIME_BUDGET);
    assert!(matches!(limits.clock, BudgetClock::Wall));
    assert_eq!(limits.ceilings, LightmapBudgetStep::CEILINGS);
    assert_eq!(
        limits.ceilings[LightmapBudgetStep::Clearing as usize],
        RESET_CLEARS_PER_DRAIN as u64
    );
}

// A state as level install builds it plans its play drains on the budget.
#[test]
fn a_production_state_drains_on_the_lightmap_time_budget() {
    let Some(ctx) = bc_gpu_or_skip("a_production_state_drains_on_the_lightmap_time_budget") else {
        return;
    };
    let fixture = fixture(&[(64, 64); 2]);
    let layers = mask_holds_every_plane(&fixture, 1);
    let state = LightmapStreamState::new(
        &ctx.device,
        &ctx.queue,
        &plan(&ctx, &fixture, layers, u32::MAX),
        0,
    );
    assert!(state.model().budgets_drains());
}

// AC 18 (P11): a mandatory pair the clock cut comes back owned, in the
// outcome's `cut` and among its deferred pairs; a band pair it cut is in
// `band_cut`, its payload dropped. A settling drain places everything.
#[test]
fn a_cut_pair_comes_back_owned_with_its_mark_and_a_band_cut_drops() {
    let Some(mut stream) = Stream::new(
        "a_cut_pair_comes_back_owned_with_its_mark_and_a_band_cut_drops",
        &[(64, 64); 6],
        1,
    ) else {
        return;
    };
    stream.state.set_drain_limits(Some(priced(0)));
    let mut targets: Vec<LightmapTarget> = (0..3).map(mandatory).collect();
    targets.extend((3..6).map(|block| band(block, block)));
    let pairs = (0..6).map(|block| stream.prepared(block)).collect();
    let outcome = stream.drain(stream.reset(targets, pairs));
    assert_eq!(outcome.installed.len(), 2, "a new pair and a band pair");
    assert_eq!(outcome.cut.len(), 2);
    let mut owned: Vec<u32> = outcome.deferred.iter().map(|p| p.block).collect();
    owned.sort_unstable();
    let mut cut = outcome.cut.clone();
    cut.sort_unstable();
    assert_eq!(owned, cut, "every cut pair comes back owned");
    assert_eq!(outcome.band_cut.len(), 2);
    assert!(outcome.band_cut.iter().all(|&block| block >= 3));
    assert!(outcome.refused.is_empty() && !outcome.held);
    let counters = stream.state.counters();
    assert_eq!((counters.cut_pairs, counters.band_cuts), (2, 2));
    stream.assert_samples_own_texels();

    // The cut pairs ride back, cut, ahead of nothing new: one a drain.
    let first = outcome.cut[0];
    let batch = LightmapDrainBatch {
        cut: outcome.cut.clone(),
        ..stream.delta(vec![], vec![], outcome.deferred)
    };
    let outcome = stream.drain(batch);
    assert_eq!(outcome.installed, vec![first], "the oldest cut pair");
    assert_eq!(outcome.cut.len(), 1);

    // Settling: the band pairs and the last cut pair, whole.
    let mut ready = outcome.deferred;
    ready.extend(
        (3..6)
            .filter(|b| !stream.state.model().is_resident(*b))
            .map(|b| stream.prepared(b)),
    );
    let count = ready.len();
    let batch = LightmapDrainBatch {
        bounds: postretro_level_loader::DrainBounds::Lifted,
        ..stream.delta(vec![], vec![], ready)
    };
    let outcome = stream.drain(batch);
    assert_eq!(outcome.installed.len(), count, "a settling drain is lifted");
    assert!(outcome.cut.is_empty() && outcome.band_cut.is_empty());
    stream.assert_samples_own_texels();
}

// Q2: a reset's clears and the drain's writes merge by index, a write
// winning over a clear of its index, and contiguous entries write as one
// run.
#[test]
fn contiguous_old_entry_clears_write_as_one_run() {
    let missing = BlockTableEntry::Missing {
        width: 4,
        height: 4,
    };
    let resident = BlockTableEntry::Missing {
        width: 8,
        height: 8,
    };
    let at = |index, entry| TableWrite { index, entry };
    let clears = vec![
        at(5, missing),
        at(3, missing),
        at(4, missing),
        at(9, missing),
    ];
    let writes = [at(4, resident), at(6, resident)];
    let merged = merged_table_writes(clears, &writes);
    let indices: Vec<u32> = merged.iter().map(|write| write.index).collect();
    assert_eq!(indices, vec![3, 4, 5, 6, 9]);
    assert_eq!(merged[1].entry, resident, "the write wins at its index");
    let runs: Vec<Vec<u32>> = table_runs(&merged)
        .map(|run| run.iter().map(|write| write.index).collect())
        .collect();
    assert_eq!(runs, vec![vec![3, 4, 5, 6], vec![9]]);
}

// Q2 on the GPU: a reset's clears land, each old entry non-resident in the
// table the GPU holds, in fewer buffer writes than entries.
#[test]
fn a_reset_clears_land_as_merged_runs() {
    let Some(mut stream) = Stream::new("a_reset_clears_land_as_merged_runs", &[(64, 64); 8], 1)
    else {
        return;
    };
    let all: Vec<LightmapTarget> = (0..8).map(mandatory).collect();
    let pairs = (0..8).map(|block| stream.prepared(block)).collect();
    stream.drain(stream.reset(all, pairs));
    // An empty drain reads what landed.
    stream.drain(stream.delta(vec![], vec![], vec![]));
    let runs = stream.state.counters().table_write_runs;
    stream.generation = 2;
    stream.drain(stream.reset(vec![], vec![]));
    stream.drain(stream.delta(vec![], vec![], vec![]));
    let counters = stream.state.counters();
    assert_eq!(counters.entries_cleared, 8, "every old entry, lifted");
    assert!(
        counters.table_write_runs - runs < 8,
        "{} runs for 8 entries",
        counters.table_write_runs - runs
    );
    assert!(!stream.state.model().reset_spreading());
    stream.assert_samples_own_texels();
}

// AC 24 (P40), as the owner's slice ruling amends it: the renderer applies
// every target unit a batch carries on a spent clock, and its outcome
// reports them with the frame-thread time they took, which the controller
// sizes its slices from. A batch that carries none reports no time.
#[test]
fn an_outcome_reports_every_target_unit_applied_and_their_time() {
    let Some(mut stream) = Stream::new(
        "an_outcome_reports_every_target_unit_applied_and_their_time",
        &[(64, 64); 6],
        1,
    ) else {
        return;
    };
    stream.state.set_drain_limits(Some(priced(0)));
    let targets: Vec<LightmapTarget> = (0..6).map(mandatory).collect();
    let batch = stream.reset(targets, Vec::new());
    let sent = batch.target_units();
    let outcome = stream.drain(batch);
    assert_eq!(outcome.target_units_applied, sent);
    assert_eq!(sent, 6);
    assert!(outcome.target_apply_ns > 0, "the wall clock read the apply");
    outcome.validate_applied(sent).unwrap();
    for block in 0..6 {
        assert_eq!(
            stream.state.model().applied_target(block),
            Some(mandatory(block))
        );
    }
    let delta = stream.delta(vec![band(5, 5)], vec![0, 1], Vec::new());
    let outcome = stream.drain(delta);
    assert_eq!(outcome.target_units_applied, 3, "removes and sets alike");
    assert_eq!(stream.state.model().applied_target(0), None);
    let quiet = stream.drain(stream.empty());
    assert_eq!((quiet.target_units_applied, quiet.target_apply_ns), (0, 0));
}
