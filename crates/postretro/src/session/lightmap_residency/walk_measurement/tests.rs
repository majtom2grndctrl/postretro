//! Completed-reads mode, miss causes and the paired-run split (AC 41).
//! See: context/lib/testing_guide.md

use std::sync::Arc;

use postretro_visibility::{VisibilityPath, VisibleCells};

use super::LightmapStreamingSession;
use super::baked_set::cell_block_ranges;
use super::frame_driver::{COMPLETED_READS_DRAINS, FrameDriver, FrameInput, FrameOutcome};
use super::modes::ReadsMode;
use super::pool_mirror::{PoolMirror, RetireClock};
use super::trip_record::{self, FrameRecord, RunRecord};
use crate::lightmap_streaming::source::LightmapBlockSource;
use crate::lightmap_streaming::test_fixtures::{
    PORTAL, TestBlockSource, corridor_blocks, corridor_set,
};
use crate::session::level_streaming::test_fixture::RunningLoad;
use crate::streaming::cell_demand::CellDemand;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_render_cpu::lightmap_pool::PerPool;

/// Each 64×64 corridor block fills one 64² pool layer, and the first
/// generation is one layer, so the camera's mandatory set grows the pool past
/// it. A growth reserves the targeted set's layers times the shared margin
/// (5/4): camera 0's three mandatory blocks reserve four.
const LAYER_EDGE: u32 = 64;
const FIRST_GENERATION_LAYERS: u32 = 1;
const STEP_LIMIT: VisibilityPath = VisibilityPath::PortalStepLimitFallback {
    considered: 0,
    accepted: 0,
};

/// The corridor level (cell c owns block c, default lead 16 m) streamed
/// through a real issuer into the pool mirror.
struct Corridor {
    driver: FrameDriver,
    set: CellResidencySetSection,
}

impl Corridor {
    /// Retirement and admission timing: growth in the drain that asks.
    fn new(reads: ReadsMode, clock: RetireClock) -> Self {
        Self::with_planner(reads, clock, false)
    }

    fn with_planner(reads: ReadsMode, clock: RetireClock, off_thread: bool) -> Self {
        let source = TestBlockSource::new(corridor_blocks(64, false));
        let set = corridor_set();
        let session = LightmapStreamingSession::with_source(
            Arc::clone(&source) as Arc<dyn LightmapBlockSource>,
            &set,
            None,
        )
        .unwrap();
        let mirror = PoolMirror::for_test_source(
            source.as_ref(),
            LAYER_EDGE,
            PerPool::both(FIRST_GENERATION_LAYERS),
            clock,
            off_thread,
        );
        let mut level = RunningLoad::default();
        level.install_cell_demand(CellDemand::new(set.max_lead));
        level.install_lightmap(session);
        let cell_blocks = cell_block_ranges(0..7, 8);
        Self {
            driver: FrameDriver::new(level, mirror, reads, cell_blocks),
            set,
        }
    }

    fn frame(&mut self, camera_cell: u32, path: VisibilityPath, drawn: &[u32]) -> FrameOutcome {
        let visible = VisibleCells::Culled(drawn.to_vec());
        self.driver.frame(
            FrameInput {
                visible_cells: &visible,
                sh_visible_cells: &visible,
                camera_cell,
                path,
                seconds: 0.0,
            },
            &self.set,
        )
    }

    fn deferred_drains(&self) -> u64 {
        self.driver.mirror().stats.deferred
    }

    /// Frame 1 at camera 0 grows the pool to four layers for its mandatory
    /// blocks 0–2; frame 2 moves to camera 3, whose mandatory blocks 1–5
    /// need five: 0 is freed, 3 and 4 take its layer and the reserved one,
    /// and 5 waits behind the retiring generation.
    fn grow_then_turn(&mut self) -> [FrameOutcome; 2] {
        let first = self.frame(0, PORTAL, &[0]);
        let second = self.frame(3, PORTAL, &[3, 4, 5]);
        [first, second]
    }
}

// AC 41 (O17, O29): completed reads land in the frame that issued them; a
// block deferred by both of a frame's drains counts once; retirement
// advances per frame, so a second drain does not release the generation.
#[test]
fn completed_reads_frame_counts_a_twice_deferred_block_once_and_retires_per_frame() {
    let mut corridor = Corridor::new(ReadsMode::CompletedReads, RetireClock::Frames);
    let [first, second] = corridor.grow_then_turn();
    assert_eq!(first.drains, COMPLETED_READS_DRAINS);
    assert!(
        first.grew,
        "camera 0's three mandatory blocks grow a one-layer pool"
    );
    assert_eq!(
        (first.deferred, first.left_behind),
        (0, 0),
        "frame 1's reads completed and installed before its misses were counted"
    );
    assert!(second.retiring_at_start);
    assert_eq!(
        (second.deferred, second.left_behind),
        (1, 0),
        "block 5 waits behind the retiring generation"
    );

    let before = corridor.deferred_drains();
    let third = corridor.frame(3, PORTAL, &[3, 4, 5]);
    assert_eq!(
        corridor.deferred_drains() - before,
        u64::from(COMPLETED_READS_DRAINS),
        "both drains carried and deferred block 5"
    );
    assert_eq!(
        (third.deferred, third.left_behind),
        (1, 0),
        "each drawn block counts once per frame, however many drains defer it"
    );
    assert!(
        third.retiring_at_start && corridor.driver.mirror().retiring(),
        "four drains since the growth, but only two frames: still retiring"
    );

    let fourth = corridor.frame(3, PORTAL, &[3, 4, 5]);
    assert!(
        !fourth.retiring_at_start,
        "released at this frame's start, after two ticks on frames 2 and 3"
    );
    assert!(fourth.grew);
    assert_eq!((fourth.deferred, fourth.left_behind), (0, 0));
}

// The contrast that makes the frame clock matter: retiring per drain call,
// the same two-drain frames release the generation a frame early.
#[test]
fn per_drain_retirement_releases_a_frame_early_under_two_drains_per_frame() {
    let mut corridor = Corridor::new(ReadsMode::CompletedReads, RetireClock::Drains);
    let [_, second] = corridor.grow_then_turn();
    assert_eq!(second.deferred, 1);
    let third = corridor.frame(3, PORTAL, &[3, 4, 5]);
    assert!(
        third.grew,
        "the drain clock released the generation by frame 3"
    );
    assert_eq!(third.deferred, 0);
}

// AC 41 (O28, O29): a drawn block nothing demanded is left behind by
// admission, never deferred: a step-limit frame holds only resident draws
// and reads only the camera cell's baked set.
#[test]
fn completed_reads_frame_counts_an_undemanded_drawn_block_as_left_behind() {
    let mut corridor = Corridor::new(ReadsMode::CompletedReads, RetireClock::Frames);
    corridor.frame(0, PORTAL, &[0]);
    // Camera 0's baked set is cells 0–4; cell 6 is outside it, and on a
    // step-limit frame its block is neither read nor demanded.
    let trip = corridor.frame(0, STEP_LIMIT, &[0, 6]);
    assert_eq!(
        (trip.deferred, trip.left_behind),
        (0, 1),
        "block 6 is left behind; resident block 0 is no miss"
    );
}

// P9: each frame carries the controller's late block-frames by cause, summing
// to its drawn-not-resident count, and every drain's admission; a lightmap-only
// drain never counts a same-class cut.
#[test]
fn frame_outcome_carries_the_controllers_buckets_and_each_drains_admission() {
    let mut corridor = Corridor::new(ReadsMode::CompletedReads, RetireClock::Frames);
    let [first, second] = corridor.grow_then_turn();
    for outcome in [first, second] {
        assert_eq!(
            outcome.lightmap_misses.total(),
            u64::from(outcome.not_resident)
        );
        assert_eq!(outcome.sh_miss_frames, None, "SH off");
        assert!(
            outcome.drain_samples[..outcome.drains as usize]
                .iter()
                .all(|sample| sample.sh_bytes == 0 && !sample.same_class_cut)
        );
    }
    assert!(
        first
            .drain_samples
            .iter()
            .any(|sample| sample.lightmap_bytes > 0),
        "frame 1's second drain admits the reads its first issued"
    );
    assert_eq!(
        second.lightmap_misses.deferred_by_pool, 1,
        "block 5 waits behind the retiring generation"
    );
}

// P9: a held (step-limit) frame's controller counts every drawn block,
// block 6 included though it holds no pair for it, so the walk's tally adds
// nothing past the controller's there; the run reports any excess apart.
#[test]
fn held_frame_controller_counts_every_drawn_block_the_walk_tallies() {
    let mut corridor = Corridor::new(ReadsMode::CompletedReads, RetireClock::Frames);
    corridor.frame(0, PORTAL, &[0]);
    let trip = corridor.frame(0, STEP_LIMIT, &[0, 6]);
    assert_eq!(
        (trip.deferred + trip.left_behind, trip.not_resident),
        (1, 1)
    );
    assert_eq!(
        trip.lightmap_misses.outside_reach, 1,
        "a held frame may not read block 6"
    );
}

/// A run's record from the fixture's frames, as the harness records them.
fn record(label: &str, frames: &[(VisibilityPath, FrameOutcome)]) -> RunRecord {
    RunRecord {
        label: label.to_string(),
        bake: "id51=fixture".to_string(),
        locate_mismatches: 0,
        frames: frames
            .iter()
            .enumerate()
            .map(|(i, (path, outcome))| FrameRecord::of(i as u64, i == 0, *path, outcome))
            .collect(),
    }
}

// AC 41 (O28, O38): a run records per frame whether its walk tripped, and a
// paired run on another build splits its frames by that record: the trip
// frame and the frames after it until a growth begun there has retired
// leave the gate, with both runs' totals reported apart.
#[test]
fn paired_run_splits_frames_by_the_recorded_runs_trips() {
    // Both runs stand at camera 0; the spawn frame's growth has retired by
    // frame 3. There the recorded (pre-change) run trips, so it reads only
    // the baked set while it draws cells 5 and 6. The rect run never trips:
    // it demands their blocks as visible, one more than the spawn growth's
    // reserved layer holds, and grows its pool for them.
    const TRIP_FRAME: usize = 3;
    let drawn = |frame: usize| {
        if frame == TRIP_FRAME {
            &[0, 5, 6][..]
        } else {
            &[0][..]
        }
    };
    let mut pre = Corridor::new(ReadsMode::CompletedReads, RetireClock::Frames);
    let pre_frames: Vec<_> = (0..7)
        .map(|frame| {
            let path = if frame == TRIP_FRAME {
                STEP_LIMIT
            } else {
                PORTAL
            };
            (path, pre.frame(0, path, drawn(frame)))
        })
        .collect();
    let mut rect = Corridor::new(ReadsMode::CompletedReads, RetireClock::Frames);
    let rect_frames: Vec<_> = (0..7)
        .map(|frame| (PORTAL, rect.frame(0, PORTAL, drawn(frame))))
        .collect();
    assert!(
        rect_frames[TRIP_FRAME].1.grew && !pre_frames[TRIP_FRAME].1.grew,
        "only the rect run grows on the recorded trip frame"
    );

    let pre_record = record("corridor", &pre_frames);
    let rect_record = record("corridor", &rect_frames);
    let tripped: Vec<bool> = pre_record.frames.iter().map(|f| f.tripped).collect();
    assert_eq!(
        tripped,
        [false, false, false, true, false, false, false],
        "the record keeps each frame's trip"
    );

    // Through the file, as two builds would exchange it.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trips.txt");
    let path = path.to_str().unwrap();
    trip_record::write_records(path, std::slice::from_ref(&pre_record)).unwrap();
    let read = trip_record::read_records(path).unwrap();
    assert_eq!(read, std::slice::from_ref(&pre_record));

    assert_eq!(
        trip_record::frames_apart(&read[0].frames, &rect_record.frames),
        [false, false, false, true, true, true, false],
        "the trip frame, then the two frames the rect run's growth retires over"
    );
    let split = trip_record::split(&read[0], &rect_record).unwrap();
    assert_eq!(split.spawn_frames, 1);
    assert_eq!((split.gate[0].frames, split.apart[0].frames), (3, 3));
    assert_eq!(split.held_after_trip, 2);
    assert_eq!(split.apart[1].trip_frames, 1);
    assert_eq!(
        split.apart[1].left_behind, 2,
        "the recorded run's undemanded draws on its trip frame are reported apart"
    );
    assert_eq!(
        (split.gate[0].not_resident(), split.gate[1].not_resident()),
        (0, 0)
    );
}

// O38: frame i must be the same pose in both runs; a pair whose poses or
// locate mismatches differ is invalid, not split.
#[test]
fn paired_run_with_a_different_pose_or_locate_count_is_invalid() {
    let frame = |fingerprint| FrameRecord {
        fingerprint,
        ..FrameRecord::default()
    };
    let recorded = RunRecord {
        label: "walk".to_string(),
        frames: vec![frame(1), frame(2)],
        ..RunRecord::default()
    };
    assert!(trip_record::split(&recorded, &recorded).is_ok());
    let moved = RunRecord {
        frames: vec![frame(1), frame(3)],
        ..recorded.clone()
    };
    assert!(trip_record::split(&recorded, &moved).is_err());
    let relocated = RunRecord {
        locate_mismatches: 1,
        ..recorded.clone()
    };
    assert!(trip_record::split(&recorded, &relocated).is_err());
    let other_modes = RunRecord {
        label: "walk at 130 deg".to_string(),
        ..recorded.clone()
    };
    assert!(trip_record::split(&recorded, &other_modes).is_err());
}

// A repack plan lands in a drain the controller sent as held. Its band drop
// evicts there, and the controller accepts it: the eviction is a band or
// untargeted block, never a mandatory or visible one.
#[test]
fn a_held_drain_that_lands_a_plan_may_evict_its_band_drop() {
    let mut corridor = Corridor::with_planner(ReadsMode::CompletedReads, RetireClock::Frames, true);
    for frame in 0..7 {
        let drawn: &[u32] = if frame == 3 { &[0, 5, 6] } else { &[0] };
        corridor.frame(0, PORTAL, drawn);
    }
    let stats = &corridor.driver.mirror().stats;
    assert!(stats.plans.landed > 0, "a plan landed: {:?}", stats.plans);
    assert!(stats.evictions > 0, "the landing dropped band");
}
