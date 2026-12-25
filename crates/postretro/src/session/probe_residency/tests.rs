//! Probe streaming through the level's one issuer and drain, over a real
//! streamed PRL: settle installs, teleport slot reuse, runtime overflow,
//! rolled-back and declined renderer drains, and level change.
//! See: context/lib/testing_guide.md §Resource bounds · context/lib/rendering_pipeline.md §4

use std::sync::Arc;
use std::time::{Duration, Instant};

use log::Level;
use postretro_level_format::SectionId;
use postretro_level_format::reflection_probes::ReflectionProbeClass::Water;
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::reflection_probe_pool::{PROBE_INSTALL_SETTLED_TIME, ProbePoolWrite};
use postretro_renderer::{LevelSetId, ReflectionProbeDrainError, ReflectionProbeStreamFailed};
use postretro_stage_timing::StageFrame;
use postretro_test_log_capture::LogCapture;
use postretro_visibility::VisibleCells;

use super::test_fixture::{PROBES, PoolStandIn, StreamedProbePrl, stored_tiles};
use super::{ProbeLevelData, ProbeLevelView, ProbePlanRun, ProbeStreamingSession, landing_mode};
use crate::cpu_timing::StreamingStage;
use crate::lightmap_streaming::test_fixtures::PORTAL;
use crate::probe_streaming::MAX_PROBE_STREAM_PERMITS;
use crate::probe_streaming::route::ProbeRouteLedger;
use crate::probe_streaming::tables::PerClass;
use crate::session::level_streaming::test_fixture::{OneLoadFrame, RunningLoad};
use crate::session::level_streaming::{DrainAdmission, MAX_CONSECUTIVE_ROLLED_BACK_DRAINS};
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::drain_budget::MAX_INSTALL_DECODED_BYTES_PER_DRAIN;
use crate::streaming::load::LoadRank;
use crate::streaming::request::StreamResource;

/// A streamed-probe level on the level-scope streaming owner, its renderer
/// pools stood in for on CPU.
pub(super) struct Harness {
    _prl: StreamedProbePrl,
    pub(super) world: LevelWorld,
    pub(super) level: RunningLoad,
    pub(super) pools: PoolStandIn,
    pub(super) slots: usize,
    pub(super) time: f64,
    /// Set to hand the renderer drain no section records.
    pub(super) hide_records: bool,
    cpu: StageFrame<StreamingStage>,
}

impl Harness {
    /// The fixture at water pool bound `bound`, its session filling load
    /// `set`'s pools.
    pub(super) fn new(bound: u32, set: u64) -> Self {
        let prl = StreamedProbePrl::write(bound);
        let world = prl.load();
        Self::over(prl, world, set)
    }

    /// The harness over `world`, loaded from `prl`, its session filling load
    /// `set`'s pools.
    pub(super) fn over(prl: StreamedProbePrl, world: LevelWorld, set: u64) -> Self {
        let probes = world.reflection_probes.as_ref().unwrap().probes.len() as u32;
        let mut level = RunningLoad::on(LevelSetId::for_test(set));
        let session = session(&world, set);
        let slots = session.controller().tables().slots(Water);
        level.install_cell_demand(CellDemand::new(
            world.cell_residency_set.as_ref().unwrap().max_lead,
        ));
        level.install_probe(session);
        Self {
            _prl: prl,
            world,
            level,
            pools: PoolStandIn::with_probes(
                LevelSetId::for_test(set),
                PerClass {
                    water: slots,
                    world: 0,
                },
                probes,
            ),
            slots,
            time: 0.0,
            hide_records: false,
            cpu: StageFrame::default(),
        }
    }

    /// One frame's streaming step and renderer probe drain, the camera in
    /// `camera` seeing `visible`.
    pub(super) fn frame_seeing(
        &mut self,
        camera: u32,
        visible: VisibleCells,
        settling: bool,
    ) -> DrainAdmission {
        let frame = OneLoadFrame {
            visible_cells: &visible,
            main_visible_cells: &visible,
            sh_visible_cells: &visible,
            camera_cell: Some(camera as usize),
            path: PORTAL,
            monotonic_seconds: self.time,
            settling,
            cpu: &self.cpu,
        };
        self.level
            .prepare_drains(self.world.cell_residency_set.as_ref(), frame)
            .unwrap();
        let admission = self.level.streaming.admission();
        let records = match self.hide_records {
            false => self
                .world
                .reflection_probes
                .as_ref()
                .unwrap()
                .probes
                .as_slice(),
            true => &[],
        };
        let mode = landing_mode(LoadRank::Running, settling, self.time);
        let pools = &mut self.pools;
        let result = match self.level.probe_mut() {
            Some(probe) => {
                let bounds = probe.plan_run.unwrap_or_default().bounds;
                probe.drain_to_renderer(records, mode, bounds, |batch| Ok(pools.drain(batch)))
            }
            None => Ok(None),
        };
        self.level
            .apply_probe_drain(result)
            .expect("the stand-in's stream never fails");
        if self.level.probe().is_none() {
            self.pools.drop_out();
        }
        admission
    }

    pub(super) fn frame(&mut self, camera: u32, settling: bool) -> DrainAdmission {
        self.frame_seeing(camera, VisibleCells::Culled(vec![camera]), settling)
    }

    /// Frames at `camera` until `done`, the clock moving 1 ms a frame.
    pub(super) fn run_until(
        &mut self,
        camera: u32,
        settling: bool,
        what: &str,
        done: impl Fn(&Self) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            self.time += 0.001;
            self.frame(camera, settling);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn probe(&self) -> &ProbeStreamingSession {
        self.level.probe().expect("the probe session streams")
    }

    /// The probes the controller believes drawn: landed.
    pub(super) fn resident(&self) -> Vec<u32> {
        (0..PROBES)
            .filter(|&probe| self.probe().controller().is_landed(Water, probe))
            .collect()
    }

    /// The probes the controller gives a slot, landed or not.
    pub(super) fn planned(&self) -> Vec<u32> {
        (0..PROBES)
            .filter(|&probe| self.probe().controller().is_planned(Water, probe))
            .collect()
    }
}

pub(super) fn session(world: &LevelWorld, set: u64) -> ProbeStreamingSession {
    let view = ProbeLevelView::of(world).expect("a streamed probe level");
    let data = ProbeLevelData::build(view, None).unwrap();
    ProbeStreamingSession::new(data, view.section, LevelSetId::for_test(set)).unwrap()
}

/// Every resident probe's slot holds its own stored tiles, byte for byte.
fn assert_slots_hold_stored_tiles(pools: &PoolStandIn) {
    for (probe, colour, distance) in pools.resident(Water) {
        let (stored_colour, stored_distance) = stored_tiles(probe);
        assert_eq!(colour, stored_colour, "probe {probe}'s colour tile");
        assert_eq!(distance, stored_distance, "probe {probe}'s distance tile");
    }
}

pub(super) fn set_entries(pools: &PoolStandIn) -> impl Iterator<Item = (u32, f32)> + '_ {
    pools
        .journal
        .iter()
        .filter_map(|written| match written.write {
            ProbePoolWrite::SetEntry { probe, entry } => Some((probe, entry.installed)),
            _ => None,
        })
}

// Retained size and byte-range observation, two probes in one drain both
// resolving, and the settling budget: settling at cell 2 installs
// the pose's probes settled, several landing per drain, each slot holding its probe's
// stored tiles. The level read section 54's records prefix and, after that,
// exactly one whole record per install: no tile byte at load, none twice.
// Once settled the session, its reads and its route hold no tile byte.
#[test]
fn settling_installs_whole_records_several_per_drain_and_keeps_no_tile_bytes() {
    let mut harness = Harness::new(5, 1);
    assert_eq!(
        harness.slots, 5,
        "bound 5 plus the margin, capped at the probes"
    );
    let source = Arc::clone(harness.world.reflection_probe_stream.as_ref().unwrap());
    let counters = Arc::clone(source.read_counters());
    let section_bytes = || counters.section_bytes(SectionId::ReflectionProbes as u32);
    let at_load = section_bytes();
    assert!(
        harness
            .world
            .reflection_probes
            .as_ref()
            .unwrap()
            .water
            .colour
            .is_empty(),
        "the level keeps records, never tiles"
    );

    harness.run_until(2, true, "every probe of cell 2's set resident", |h| {
        h.resident().len() == PROBES as usize
    });
    assert_slots_hold_stored_tiles(&harness.pools);
    assert!(
        set_entries(&harness.pools).all(|(_, installed)| installed == PROBE_INSTALL_SETTLED_TIME),
        "a settling install draws at full weight"
    );
    let tile_bytes = source.tile_bytes(Water);
    assert_eq!(
        section_bytes() - at_load,
        u64::from(PROBES) * tile_bytes,
        "each install read its one whole record once"
    );
    let probe = harness.probe();
    assert_eq!(
        probe.tile_bytes_in_hand(),
        0,
        "no read record left after install"
    );
    assert_eq!(
        probe.ledger().in_memory_bytes(),
        0,
        "the route holds nothing"
    );
    assert!(probe.ledger().physical_reads() >= 1);

    // Two installs in one drain both resolve, each to the slot its tiles
    // fill (checked after every write by the stand-in, and here at the end).
    let mut per_drain = std::collections::BTreeMap::<u32, Vec<u32>>::new();
    for written in &harness.pools.journal {
        if let ProbePoolWrite::SetEntry { probe, .. } = written.write {
            per_drain.entry(written.drain).or_default().push(probe);
        }
    }
    let shared = per_drain
        .values()
        .find(|probes| probes.len() >= 2)
        .expect("some drain installed two probes");
    for &probe in shared {
        let slot = harness.pools.maps.water.slot_of(probe).expect("resolves");
        let holder = harness.pools.slot_tiles.water[slot as usize]
            .as_ref()
            .unwrap()
            .0;
        assert_eq!(holder, probe);
    }
}

// Through the drain, with the write journal: settled at cell 0 in
// a three-slot pool, a teleport to cell 4 draws its faces unbound until their
// probes' batches land, installs them within the play budget by evicting the
// departed probes ahead of them, and fades each in from the frame that landed
// it, whose scene clock its entry records. After every single write no entry names a slot
// holding another probe's tiles, so no frame reads a previous probe's tile.
#[test]
fn a_teleport_reuses_departed_slots_and_never_reads_a_previous_tile() {
    let mut harness = Harness::new(2, 2);
    assert_eq!(harness.slots, 3);
    harness.run_until(0, true, "cell 0's three probes resident", |h| {
        h.resident() == [0, 1, 2]
    });
    let settled_writes = harness.pools.journal.len();

    harness.time += 1.0;
    let teleport_time = harness.time;
    let mut max_admitted = 0u64;
    // The scene clock of the frame that ran each drain.
    let mut drain_times = std::collections::BTreeMap::new();
    let mut frames = 0;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !harness.resident().contains(&4) || !harness.resident().contains(&3) {
        assert!(Instant::now() < deadline, "cell 4's probes never installed");
        for probe in [3, 4] {
            if !harness.probe().controller().is_landed(Water, probe) {
                assert_eq!(
                    harness.pools.maps.water.slot_of(probe),
                    None,
                    "probe {probe} draws unbound until it lands"
                );
            }
        }
        let admission = harness.frame(4, false);
        drain_times.insert(harness.pools.drains, harness.time as f32);
        max_admitted = max_admitted.max(admission[StreamResource::ReflectionProbe].bytes);
        harness.time += 1.0 / 60.0;
        frames += 1;
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(max_admitted <= MAX_INSTALL_DECODED_BYTES_PER_DRAIN);
    assert!(frames >= 1);
    assert_slots_hold_stored_tiles(&harness.pools);

    // Each install of 3 or 4 reused a departed probe's slot behind its
    // eviction, whose entry clear landed first.
    let teleport = &harness.pools.journal[settled_writes..];
    for probe in [3, 4] {
        let tiles_at = teleport
            .iter()
            .position(|w| matches!(w.write, ProbePoolWrite::Tiles { probe: p, .. } if p == probe))
            .expect("the install wrote tiles");
        let ProbePoolWrite::Tiles { slot, .. } = teleport[tiles_at].write else {
            unreachable!()
        };
        let cleared_before = teleport[..tiles_at]
            .iter()
            .any(|w| matches!(w.write, ProbePoolWrite::FreeRow { slot: s } if s == slot));
        assert!(
            cleared_before,
            "probe {probe}'s slot {slot} was freed before reuse"
        );
        let set = teleport
            .iter()
            .find(|w| matches!(w.write, ProbePoolWrite::SetEntry { probe: p, .. } if p == probe))
            .expect("the install set its entry");
        let ProbePoolWrite::SetEntry { entry, .. } = set.write else {
            unreachable!()
        };
        assert_eq!(
            set.drain, teleport[tiles_at].drain,
            "entry set in its tiles' drain"
        );
        assert_eq!(
            entry.installed, drain_times[&set.drain],
            "probe {probe} fades in from weight 0 on the frame whose drain landed it"
        );
        assert!(entry.installed >= teleport_time as f32);
    }
}

// Through the drain: a hand-built section whose bound is past what a
// camera's drawn probes need refuses the excess as misses, installs what
// fits, and never evicts a mandatory probe for another.
#[test]
fn drawn_probes_past_the_pool_are_refused_and_the_pool_holds_what_fits() {
    let mut harness = Harness::new(2, 3);
    let every_cell = || VisibleCells::Culled((0..PROBES).collect());
    let deadline = Instant::now() + Duration::from_secs(10);
    while harness.resident().len() < harness.slots {
        assert!(Instant::now() < deadline, "the pool never filled");
        harness.time += 0.001;
        harness.frame_seeing(2, every_cell(), true);
        std::thread::sleep(Duration::from_millis(1));
    }
    let resident = harness.resident();
    for _ in 0..20 {
        harness.time += 0.001;
        harness.frame_seeing(2, every_cell(), true);
    }
    assert_eq!(
        harness.resident(),
        resident,
        "no mandatory probe evicts another"
    );
    let refused = harness.probe().controller().refused(Water);
    assert_eq!(refused.len(), PROBES as usize - harness.slots);
    assert!(refused.iter().all(|probe| !resident.contains(probe)));
    assert!(
        !harness
            .pools
            .journal
            .iter()
            .any(|w| matches!(w.write, ProbePoolWrite::ClearEntry { .. })),
        "nothing evicted"
    );
}

// The rollback seam: a renderer that refuses a drain whole leaves the
// controller believing nothing of it, and the records are read again; eight
// refusals in a row decline probe streaming for the level, which keeps its
// resident probes drawing.
#[test]
fn a_refused_renderer_drain_rolls_back_and_repeated_refusals_decline() {
    let mut harness = Harness::new(5, 4);
    harness.pools.refuse_next = Some(ReflectionProbeDrainError::InvalidBatch("test".into()));
    harness.run_until(2, true, "the refused drain's records read again", |h| {
        h.pools.refuse_next.is_none() && h.resident().len() == PROBES as usize
    });
    assert_slots_hold_stored_tiles(&harness.pools);
    for (probe, _, _) in harness.pools.resident(Water) {
        assert!(harness.probe().controller().is_landed(Water, probe));
    }

    let mut harness = Harness::new(5, 5);
    harness.run_until(2, true, "a first install", |h| !h.resident().is_empty());
    let mut refusals = 0;
    let mut resident = Vec::new();
    while harness.level.probe().is_some() {
        harness.pools.refuse_next = Some(ReflectionProbeDrainError::InvalidBatch("test".into()));
        let before = harness.pools.batches;
        harness.time += 1.0;
        // What was out at the first refusal still lands.
        resident = harness.resident();
        harness.frame(4, false);
        if harness.pools.batches > before {
            refusals += 1;
        }
        assert!(
            refusals <= MAX_CONSECUTIVE_ROLLED_BACK_DRAINS,
            "never declined"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(refusals, MAX_CONSECUTIVE_ROLLED_BACK_DRAINS);
    let kept: Vec<u32> = harness
        .pools
        .resident(Water)
        .into_iter()
        .map(|(probe, _, _)| probe)
        .collect();
    assert_eq!(kept, resident, "a declined level keeps its landed records");
}

// A drain that names a set which is gone says nothing of the level's probes:
// however often it recurs, the session keeps streaming, counts no failed
// drain, and lands its probes once the set is there.
#[test]
fn a_drain_on_a_gone_set_never_declines_the_probes() {
    let mut harness = Harness::new(2, 44);
    let live = std::mem::replace(&mut harness.pools.set, LevelSetId::for_test(45));
    harness.run_until(0, true, "refused batches past the decline bound", |h| {
        assert_eq!(h.probe().consecutive_rolled_back_drains(), 0);
        assert!(h.resident().is_empty());
        h.pools.batches > 2 * MAX_CONSECUTIVE_ROLLED_BACK_DRAINS
    });
    harness.pools.set = live;
    harness.run_until(0, true, "cell 0's three probes landed", |h| {
        h.resident() == [0, 1, 2]
    });
}

// AC 33 (P16): a batch refused while an earlier one is out, one that would
// evict that one's probes, rolls back in its own drain: the same probes
// planned, and the batch out lands in that very drain, its probes shown.
#[test]
fn a_refusal_with_a_batch_out_rolls_back_alone_and_that_batch_still_lands() {
    let mut harness = Harness::new(2, 41);
    assert_eq!(harness.slots, 3);
    harness.run_until(0, true, "cell 0's three probes landed", |h| {
        h.resident() == [0, 1, 2]
    });
    harness.pools.held = true;
    harness.run_until(4, false, "cell 4's probes placed", |h| {
        h.planned().contains(&3) && h.planned().contains(&4)
    });
    assert!(harness.pools.out() > 0);
    assert!(harness.resident().iter().all(|&probe| probe < 3));

    harness.pools.refuse_next = Some(ReflectionProbeDrainError::InvalidBatch("test".into()));
    let deadline = Instant::now() + Duration::from_secs(10);
    let (planned, landed) = loop {
        assert!(Instant::now() < deadline, "no batch was refused");
        let before = (harness.planned(), harness.resident());
        harness.time += 0.001;
        harness.frame(0, false);
        if harness.pools.refuse_next.is_none() {
            break before;
        }
        assert_eq!(harness.planned(), before.0, "nothing planned yet");
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(harness.planned(), planned, "taken back whole");
    let now = harness.resident();
    assert!(
        now.len() > landed.len() && landed.iter().all(|probe| now.contains(probe)),
        "the batch out landed beside the refusal: {landed:?}, then {now:?}"
    );
    assert_eq!(harness.probe().consecutive_rolled_back_drains(), 1);
    harness.run_until(4, false, "both batches landed and every permit back", |h| {
        h.resident().contains(&3)
            && h.resident().contains(&4)
            && h.probe().reads().permits_in_use() == 0
    });
    assert_slots_hold_stored_tiles(&harness.pools);
}

// AC 11 (P22): a placed probe holds its permit until its batch lands. With
// the builds held back, at N and 4N probes wanted, the same sixteen records
// go out and no more are read; released, the rest follow, never past the
// permits, and every permit and byte comes back.
#[test]
fn placed_probes_hold_their_permits_until_their_batches_land() {
    for (count, set) in [(20u32, 42), (80, 43)] {
        let prl = StreamedProbePrl::write_of(count, count);
        let world = prl.load();
        let tile = world
            .reflection_probe_stream
            .as_ref()
            .unwrap()
            .tile_bytes(Water);
        let bound = tile * MAX_PROBE_STREAM_PERMITS as u64;
        let mut harness = Harness::over(prl, world, set);
        assert_eq!(harness.slots, count as usize);
        let every_cell = || VisibleCells::Culled((0..PROBES).collect());
        harness.pools.held = true;
        let deadline = Instant::now() + Duration::from_secs(20);
        let frame = |harness: &mut Harness| {
            assert!(Instant::now() < deadline, "{count} probes: timed out");
            harness.time += 0.001;
            harness.frame_seeing(2, every_cell(), false);
            assert!(harness.probe().reads().permits_in_use() <= MAX_PROBE_STREAM_PERMITS);
            let held = harness.pools.out_tile_bytes() + harness.probe().tile_bytes_in_hand();
            assert!(held <= bound, "{count} probes: {held} bytes");
            std::thread::sleep(Duration::from_millis(1));
        };
        while harness.pools.out_tile_bytes() < bound {
            frame(&mut harness);
        }
        for _ in 0..20 {
            frame(&mut harness);
        }
        assert_eq!(harness.pools.out_tile_bytes(), bound, "no more is placed");
        assert_eq!(
            harness.probe().reads().permits_in_use(),
            MAX_PROBE_STREAM_PERMITS,
            "nor read"
        );
        assert_eq!(harness.probe().controller().landed_count(Water), 0);

        harness.pools.held = false;
        while harness.probe().controller().landed_count(Water) < count as usize {
            frame(&mut harness);
        }
        assert_eq!(harness.probe().reads().permits_in_use(), 0);
        assert_eq!(harness.pools.out_tile_bytes(), 0);
        assert_slots_hold_stored_tiles(&harness.pools);
    }
}

// AC 31, 36 and 37 (P15, P28, P34) from the controller's side: probes placed
// at cell 0, evicted while out by a move to cell 4, then read and placed
// again on the way back, all before a batch lands. The controller never
// believes in a landing that showed nothing, each probe's entry is written
// once, from its last batch, and every permit comes back.
#[test]
fn a_probe_evicted_and_placed_again_while_out_is_shown_once() {
    let mut harness = Harness::new(2, 44);
    assert_eq!(harness.slots, 3);
    harness.pools.held = true;
    harness.run_until(0, false, "cell 0's probes placed", |h| {
        h.planned() == [0, 1, 2]
    });
    harness.run_until(4, false, "cell 4's probes placed over them", |h| {
        h.planned().contains(&3) && h.planned().contains(&4)
    });
    harness.run_until(0, false, "cell 0's probes placed again", |h| {
        h.planned() == [0, 1, 2]
    });
    assert!(harness.resident().is_empty(), "nothing has landed");
    assert!(harness.pools.journal.is_empty());

    harness.pools.held = false;
    harness.run_until(0, false, "every batch landed", |h| {
        h.pools.out() == 0 && h.resident() == [0, 1, 2]
    });
    let mut shown: Vec<u32> = set_entries(&harness.pools)
        .map(|(probe, _)| probe)
        .collect();
    shown.sort_unstable();
    assert_eq!(shown, [0, 1, 2], "each once, and no probe of cell 4's");
    let tiles = harness
        .pools
        .journal
        .iter()
        .filter(|written| matches!(written.write, ProbePoolWrite::Tiles { .. }))
        .count();
    assert!(
        tiles > 5,
        "the batches of evicted probes landed too: {tiles}"
    );
    assert_slots_hold_stored_tiles(&harness.pools);
    assert_eq!(harness.probe().reads().permits_in_use(), 0);
}

// Regression: an install whose record was missing was skipped while the
// controller kept it resident, so no slot held it and it was never read
// again. It is taken back and read again once its record is there. The
// take-back repeats on every drain that meets one but warns once.
#[test]
fn an_install_with_no_record_is_taken_back_and_read_again() {
    let capture = LogCapture::start();
    let mut harness = Harness::new(5, 11);
    harness.hide_records = true;
    harness.run_until(2, true, "an install with no record", |_| {
        capture
            .records()
            .iter()
            .any(|record| record.message.contains("has no record"))
    });
    // Taken back, they are read again and again find no record.
    let reads = harness.probe().ledger().physical_reads();
    harness.run_until(2, true, "the records read twice more", |h| {
        h.probe().ledger().physical_reads() >= reads + 2
    });
    capture.assert_logged_once(Level::Warn, "has no record; its install is taken back");
    assert!(harness.resident().is_empty(), "{:?}", harness.resident());
    assert!(harness.pools.resident(Water).is_empty());
    harness.hide_records = false;
    harness.run_until(2, true, "the records read again", |h| {
        h.resident().len() == PROBES as usize
    });
    assert_slots_hold_stored_tiles(&harness.pools);
}

// Planning counts toward the one streaming ceiling, whichever step runs it
// (P45): each frame's plan leaves its time to be reported, once.
#[test]
fn each_frames_planning_time_is_reported_once() {
    let mut harness = Harness::new(5, 7);
    for _ in 0..2 {
        harness.frame(2, false);
        let probe = harness
            .level
            .probe_mut()
            .expect("the probe session streams");
        let planned = probe.plan_run.expect("the frame planned");
        assert_eq!(probe.take_plan_run(), planned);
        assert_eq!(probe.take_plan_run(), ProbePlanRun::default());
    }
}

// A failed probe stream is an error for the frame loop, never a decline:
// nothing lands after it, so there is nothing to go on with.
#[test]
fn a_failed_probe_stream_is_fatal() {
    let mut harness = Harness::new(5, 8);
    let failed = ReflectionProbeStreamFailed("the stream thread is gone".into());
    let error = harness.level.apply_probe_drain(Err(failed)).unwrap_err();
    assert!(error.to_string().contains("renderer drain"), "{error}");
    assert!(harness.level.probe().is_some(), "no decline hides it");
}

// A renderer without streamed pools declines at once.
#[test]
fn a_renderer_without_streamed_pools_declines_probe_streaming() {
    let mut harness = Harness::new(5, 6);
    harness.pools.refuse_next = Some(ReflectionProbeDrainError::NotStreaming);
    harness.run_until(2, true, "the decline", |h| h.level.probe().is_none());
    assert!(harness.pools.journal.is_empty());
}

// Level A's reads in flight at its unload are dropped with its
// session; level B's pools receive only B's batches, for B's load, holding
// B's records; a drain planned for A's load is refused by B's pools whole.
#[test]
fn a_level_change_drops_in_flight_reads_and_nothing_of_a_reaches_b() {
    let mut a = Harness::new(5, 7);
    // Requests go out at the end of this frame's drain; none has completed.
    a.frame(2, false);
    let a_ledger: Arc<ProbeRouteLedger> = Arc::clone(a.probe().ledger());
    assert!(
        a.probe().reads().permits_in_use() > 0,
        "reads in flight at unload"
    );
    a.level.next_level(LevelSetId::for_test(8));
    let deadline = Instant::now() + Duration::from_secs(10);
    // The route's own handle on the ledger goes last, once its bytes are back.
    while Arc::strong_count(&a_ledger) > 1 {
        assert!(Instant::now() < deadline, "A's route never retired");
        std::thread::yield_now();
    }
    assert_eq!(
        a_ledger.in_memory_bytes(),
        0,
        "A's in-flight bytes are released"
    );
    assert!(a.level.probe().is_none());

    // B: a new load on the same owner, its own pools.
    let prl = StreamedProbePrl::write(5);
    let world = prl.load();
    a.level.install_cell_demand(CellDemand::new(
        world.cell_residency_set.as_ref().unwrap().max_lead,
    ));
    a.level.install_probe(session(&world, 8));
    a.world = world;
    a._prl = prl;
    a.pools = PoolStandIn::new(
        LevelSetId::for_test(8),
        PerClass {
            water: a.slots,
            world: 0,
        },
    );
    a.run_until(2, true, "B settled", |h| {
        h.resident().len() == PROBES as usize
    });
    assert_slots_hold_stored_tiles(&a.pools);

    // A drain planned for another load (A's set) writes nothing into B's
    // pools, and its controller takes the drain back.
    let mut stale = Harness::new(5, 7);
    let journal = a.pools.journal.len();
    stale.pools = std::mem::replace(
        &mut a.pools,
        PoolStandIn::new(LevelSetId::for_test(0), PerClass::default()),
    );
    let batches = stale.pools.batches;
    stale.run_until(2, true, "the stale session's first batch", |h| {
        h.pools.batches > batches
    });
    assert_eq!(
        stale.pools.journal.len(),
        journal,
        "a drain for another load writes nothing"
    );
    assert!(
        stale.resident().is_empty() && stale.planned().is_empty(),
        "the refused drain is taken back"
    );
}
