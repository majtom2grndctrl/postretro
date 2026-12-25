//! A walk whose pools change size across drains: when a shrink and a regrow land, what each holds, and which misses waited on which.
//! See: context/lib/testing_guide.md

use std::sync::Arc;

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_render_cpu::lightmap_pool::{PerPool, PoolKind};
use postretro_visibility::VisibleCells;

use super::LightmapStreamingSession;
use super::baked_set::cell_block_ranges;
use super::frame_driver::{FrameDriver, FrameInput, FrameOutcome};
use super::levers::{SizeChangeLevers, WalkGrowth};
use super::modes::ReadsMode;
use super::pool_mirror::{
    BATCH_LANDING_DRAINS, HoldCause, PoolMirror, RetireClock, SizeChangeStats,
};
use super::seam_region::{RegionSwitch, SeamRegion};
use crate::lightmap_streaming::source::LightmapBlockSource;
use crate::lightmap_streaming::test_fixtures::{
    PORTAL, TestBlockSource, corridor_blocks, corridor_set,
};
use crate::session::level_streaming::test_fixture::RunningLoad;
use crate::streaming::cell_demand::CellDemand;

const LIGHTMAP: PoolKind = PoolKind::Lightmap;
/// Every block fills a layer, so the level's seven fit its full pool.
const FULL: u32 = 8;
/// What camera 0's three mandatory blocks take with the pool margin.
const WINDOW: u32 = 4;

/// The corridor level walked in completed reads, its pool's jobs landing as
/// the harness lands them.
struct Walked {
    driver: FrameDriver,
    set: CellResidencySetSection,
}

impl Walked {
    fn new(layers: u32, growth: WalkGrowth, creation_frames: Option<u64>) -> Self {
        let source = TestBlockSource::new(corridor_blocks(64, false));
        let set = corridor_set();
        let session = LightmapStreamingSession::with_source(
            Arc::clone(&source) as Arc<dyn LightmapBlockSource>,
            &set,
            None,
        )
        .unwrap();
        let levers = SizeChangeLevers {
            growth: Some(growth),
            region: None,
            creation_frames,
        };
        let mirror = PoolMirror::for_test_source(
            source.as_ref(),
            64,
            PerPool::both(layers),
            RetireClock::Frames,
            true,
        )
        .land_after(BATCH_LANDING_DRAINS)
        .size_changes(levers);
        let mut level = RunningLoad::default();
        level.install_cell_demand(CellDemand::new(set.max_lead));
        level.install_lightmap(session);
        let cell_blocks = cell_block_ranges(0..7, 8);
        Self {
            driver: FrameDriver::new(level, mirror, ReadsMode::CompletedReads, cell_blocks),
            set,
        }
    }

    /// A walk whose region is camera cell 0.
    fn with_region(growth: WalkGrowth, creation_frames: Option<u64>) -> Self {
        let mut walked = Self::new(FULL, growth, creation_frames);
        let full = PerPool::both(FULL);
        let layers = PerPool {
            lightmap: WINDOW,
            mask: FULL,
        };
        let region = SeamRegion {
            cells: vec![0],
            window_cells: 2,
            bound: layers,
            layers,
        };
        walked.driver.switch_at(RegionSwitch::new(region, full));
        walked
    }

    fn frame(&mut self, camera_cell: u32, drawn: &[u32]) -> FrameOutcome {
        let visible = VisibleCells::Culled(drawn.to_vec());
        self.driver.frame(
            FrameInput {
                visible_cells: &visible,
                sh_visible_cells: &visible,
                camera_cell,
                path: PORTAL,
                seconds: 0.0,
            },
            &self.set,
        )
    }

    /// Stand at `camera_cell` for `frames` frames, drawing its own cell.
    fn stand(&mut self, camera_cell: u32, frames: usize) {
        for _ in 0..frames {
            self.frame(camera_cell, &[camera_cell]);
        }
    }

    fn layers(&self) -> u32 {
        self.driver.mirror().model().live_layers(LIGHTMAP)
    }

    fn stats(&self) -> &SizeChangeStats {
        &self.driver.mirror().stats.size_changes
    }

    /// Settle at camera 3, enter the region, then leave it.
    fn cross(mut self) -> Self {
        self.stand(3, 12);
        assert_eq!(self.layers(), FULL);
        self.stand(0, 20);
        assert_eq!(self.layers(), WINDOW, "the pool shrank inside the region");
        self.stand(3, 20);
        assert_eq!(self.layers(), FULL, "and regrew outside it");
        self
    }

    fn holds(&self, cause: HoldCause) -> (u64, u64) {
        let tally = self.stats().hold(cause);
        (tally.holds, tally.longest)
    }
}

/// Each resize's layers, and its frames from ask to begin and to swap.
fn runs(stats: &SizeChangeStats) -> Vec<(u32, u32, u64, u64)> {
    stats
        .runs
        .iter()
        .map(|run| {
            let live = run.frames().expect("it went live");
            (run.from_layers, run.to_layers, run.begun - run.asked, live)
        })
        .collect()
}

// Crossing the region shrinks the pool and regrows it, in the frames the
// upload thread's jobs take: each creates a generation in three frames and
// zeroes five layers two a job, two frames more. The shrink's layout takes a
// frame first; its copies land in the frame it arrives, and a regrow's four
// layers, two a drain, in the next. Only how long the level is held differs.
#[test]
fn a_region_crossing_shrinks_and_regrows_the_pool_held_or_not() {
    let held = Walked::with_region(WalkGrowth::Held, None).cross();
    let unheld = Walked::with_region(WalkGrowth::Unheld, None).cross();
    for walked in [&held, &unheld] {
        let stats = walked.stats();
        assert_eq!(runs(stats), [(FULL, WINDOW, 1, 6), (WINDOW, FULL, 0, 6)]);
        assert_eq!((stats.shrinks_asked, stats.regrows_asked), (1, 1));
        assert_eq!((stats.misfits, stats.withdrawn), (0, 0));
        assert_eq!(stats.layouts.len(), 1);
        assert!(stats.runs[0].blocks_copied > 0);
        let region = walked.driver.region().unwrap().run();
        assert_eq!((region.entries, region.frames_inside), (1, 20));
        let counters = walked.driver.session().controller.counters();
        assert_eq!(stats.holds_begun(), counters.holds);
        let longest = HoldCause::ALL.map(|cause| stats.hold(cause).longest);
        assert_eq!(
            longest.iter().max(),
            Some(&u64::from(counters.longest_hold_frames))
        );
    }
    // Two drains a frame.
    assert_eq!(held.holds(HoldCause::Shrink), (1, 14));
    assert_eq!(held.holds(HoldCause::Regrow), (1, 13));
    assert_eq!(unheld.holds(HoldCause::Shrink), (1, 3), "the layout alone");
    assert_eq!(unheld.holds(HoldCause::Regrow), (0, 0));
}

// A generation's creation time moves every resize by itself, and a regrow's
// four layers copy whatever the hold.
#[test]
fn a_slower_creation_delays_each_swap_by_as_many_frames() {
    let usual = Walked::with_region(WalkGrowth::Unheld, None).cross();
    let slow = Walked::with_region(WalkGrowth::Unheld, Some(8)).cross();
    for (usual, slow) in runs(usual.stats()).iter().zip(runs(slow.stats())) {
        assert_eq!(slow.2, usual.2, "it begins as soon");
        assert_eq!(slow.3, usual.3 + 5);
    }
}

// Leaving a shrunk pool for a cell that wants more than it holds: unheld, the
// pair with no room waits for the swap and its miss is filed there; held, the
// same miss waits on the regrow's hold.
#[test]
fn a_drawn_block_short_of_room_waits_for_the_swap_unheld_and_on_the_hold_held() {
    let late = |growth| {
        let mut walked = Walked::with_region(growth, None);
        walked.stand(0, 25);
        assert_eq!(walked.layers(), WINDOW);
        let mut swap_waits = 0;
        for _ in 0..20 {
            swap_waits += walked.frame(3, &[3, 4, 5]).awaiting_swap;
        }
        assert_eq!(walked.layers(), FULL);
        let stats = walked.stats();
        let on_holds = stats.hold(HoldCause::Regrow).late;
        (
            swap_waits,
            on_holds,
            stats.swap_waits,
            stats.longest_swap_wait,
        )
    };
    assert_eq!(late(WalkGrowth::Unheld), (6, 0, 1, 11));
    assert_eq!(late(WalkGrowth::Held), (0, 12, 0, 0));
}

// A refused growth never begins: its pair waits, the level held only while
// each size is planned.
#[test]
fn a_refused_growth_waits_unheld_and_begins_nothing() {
    let mut refused = Walked::new(WINDOW, WalkGrowth::Refused, None);
    refused.stand(3, 12);
    assert_eq!(refused.layers(), WINDOW);
    let stats = refused.stats();
    assert_eq!((stats.growths_sized, stats.swap_waits), (1, 1));
    assert_eq!(refused.holds(HoldCause::Growth), (1, 3));
    assert_eq!(stats.sized_drains, 21, "from its size to the last drain");
    assert_eq!(refused.driver.mirror().stats.growths(), 0);

    let mut permitted = Walked::new(WINDOW, WalkGrowth::Unheld, None);
    permitted.stand(3, 12);
    assert!(permitted.layers() > WINDOW);
    assert_eq!(permitted.stats().sized_drains, 0);
    assert_eq!(permitted.driver.mirror().stats.growths(), 1);
}

// An eye that turns back before a shrink's layout lands takes the ask back,
// and one that turns back later gets the shrink, then the regrow.
#[test]
fn an_eye_that_turns_back_withdraws_a_shrink_that_has_not_begun() {
    let mut early = Walked::with_region(WalkGrowth::Unheld, None);
    early.stand(3, 12);
    early.stand(0, 1);
    early.stand(3, 20);
    assert_eq!(early.layers(), FULL);
    assert_eq!(early.stats().withdrawn, 1);
    assert_eq!(runs(early.stats()), []);

    let mut late = Walked::with_region(WalkGrowth::Unheld, None);
    late.stand(3, 12);
    late.stand(0, 3);
    late.stand(3, 20);
    assert_eq!(late.stats().withdrawn, 0);
    let layers: Vec<_> = runs(late.stats())
        .iter()
        .map(|run| (run.0, run.1))
        .collect();
    // The blocks it came back to found no room: the growth they need goes
    // ahead of the regrow, which then has the last layer to add.
    assert_eq!(layers, [(FULL, WINDOW), (7, FULL)]);
    assert_eq!(late.driver.mirror().stats.growths(), 1);
}
