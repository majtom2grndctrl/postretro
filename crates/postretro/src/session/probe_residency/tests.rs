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
use postretro_renderer::{LevelSetId, ReflectionProbeDrainError};
use postretro_stage_timing::StageFrame;
use postretro_test_log_capture::LogCapture;
use postretro_visibility::VisibleCells;

use super::test_fixture::{PROBES, PoolStandIn, StreamedProbePrl, stored_tiles};
use super::{ProbeLevelData, ProbeLevelView, ProbeStreamingSession};
use crate::cpu_timing::StreamingStage;
use crate::lightmap_streaming::test_fixtures::PORTAL;
use crate::probe_streaming::route::ProbeRouteLedger;
use crate::probe_streaming::tables::PerClass;
use crate::session::level_streaming::{
    DrainAdmission, LevelStreaming, MAX_CONSECUTIVE_ROLLED_BACK_DRAINS, StreamingFrame,
};
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::drain_budget::MAX_INSTALL_DECODED_BYTES_PER_DRAIN;
use crate::streaming::request::StreamResource;

/// A streamed-probe level on the level-scope streaming owner, its renderer
/// pools stood in for on CPU.
pub(super) struct Harness {
    _prl: StreamedProbePrl,
    pub(super) world: LevelWorld,
    pub(super) level: LevelStreaming,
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
        let mut level = LevelStreaming::default();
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
        let frame = StreamingFrame {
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
            .prepare_drains(&mut None, self.world.cell_residency_set.as_ref(), frame)
            .unwrap();
        let admission = self.level.admission();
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
        let pools = &mut self.pools;
        let result = self
            .level
            .probe_mut()
            .and_then(|probe| probe.drain_to_renderer(records, |batch| pools.drain(batch)));
        self.level.apply_probe_drain(result);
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

    pub(super) fn resident(&self) -> Vec<u32> {
        (0..PROBES)
            .filter(|&probe| self.probe().controller().is_resident(Water, probe))
            .collect()
    }
}

pub(super) fn session(world: &LevelWorld, set: u64) -> ProbeStreamingSession {
    let view = ProbeLevelView::of(world).expect("a streamed probe level");
    let data = ProbeLevelData::build(view, None).unwrap();
    ProbeStreamingSession::new(data, view.section, Some(LevelSetId::for_test(set))).unwrap()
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
// the pose's probes settled, several per drain, each slot holding its probe's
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
// probes install, installs them within the play budget by evicting the
// departed probes in the same drain, and fades each in from the frame whose
// scene clock it records. After every single write no entry names a slot
// holding another probe's tiles, so no frame reads a previous probe's tile.
#[test]
fn a_teleport_reuses_departed_slots_in_one_drain_and_never_reads_a_previous_tile() {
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
            if !harness.probe().controller().is_resident(Water, probe) {
                assert_eq!(
                    harness.pools.maps.water.slot_of(probe),
                    None,
                    "probe {probe} draws unbound until it installs"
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

    // Each install of 3 or 4 reused a departed probe's slot in the drain that
    // evicted it, the eviction's entry clear first.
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
            "probe {probe} fades in from weight 0 on the frame whose drain installed it"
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
        assert!(harness.probe().controller().is_resident(Water, probe));
    }

    let mut harness = Harness::new(5, 5);
    harness.run_until(2, true, "a first install", |h| !h.resident().is_empty());
    let resident = harness.pools.resident(Water).len();
    let mut refusals = 0;
    while harness.level.probe().is_some() {
        harness.pools.refuse_next = Some(ReflectionProbeDrainError::InvalidBatch("test".into()));
        let before = harness.pools.drains;
        harness.time += 1.0;
        harness.frame(4, false);
        if harness.pools.drains > before {
            refusals += 1;
        }
        assert!(
            refusals <= MAX_CONSECUTIVE_ROLLED_BACK_DRAINS,
            "never declined"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(refusals, MAX_CONSECUTIVE_ROLLED_BACK_DRAINS);
    assert_eq!(
        harness.pools.resident(Water).len(),
        resident,
        "a declined level keeps its resident records"
    );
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
    // A drain parks only with work: here, installs that again find no record.
    let drains = harness.pools.drains;
    harness.run_until(2, true, "two more drains with no record", |h| {
        h.pools.drains >= drains + 2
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
    a.level.clear(&mut None);
    let deadline = Instant::now() + Duration::from_secs(10);
    while a.level.is_retiring() {
        assert!(Instant::now() < deadline, "A's I/O never retired");
        a.level.poll_retirement();
        std::thread::sleep(Duration::from_millis(1));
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
    let drains = stale.pools.drains;
    stale.run_until(2, true, "the stale session's first drain", |h| {
        h.pools.drains > drains
    });
    assert_eq!(
        stale.pools.journal.len(),
        journal,
        "a drain for another load writes nothing"
    );
    assert!(
        stale.resident().is_empty(),
        "the refused drain is taken back"
    );
}
