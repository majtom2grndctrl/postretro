//! Probe streaming on the uncapped glossy `stress-warren-mini` (537 world-face probes,
//! more than the old 256 cap and than the world pool's 119 slots): it
//! decodes and loads in stream mode, settles at a pose with every mandatory
//! probe resident and every drawn fit-set probe holding its own record, and
//! a walk to a far cell installs probes whose level ids lie past 256. Reads
//! run on the real issuer over the real file; the pools are the renderer's
//! slot maps on the CPU, checked after every write. The GPU half (a settled
//! capture equal to the all-resident one) is `capture::probe_stream_heavy_tests`.
//!
//! Compile the map per its README (`prl-build`, glossy reflections on by
//! default, about 15–18 min cold), then run
//! `GLOSSY_STRESS_PRL=<absolute path to stress-warren-mini-glossy.prl>
//! cargo test -p postretro-engine --bin postretro-engine -- --ignored stress_heavy_tests --nocapture`.
//! See: context/lib/rendering_pipeline.md §4

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use postretro_level_format::reflection_probes::ReflectionProbeClass::{self, Water, World};
use postretro_level_loader::ReflectionProbeStreamingMode::Stream;
use postretro_level_loader::{DrainBounds, LevelWorld};
use postretro_renderer::LevelSetId;
use postretro_stage_timing::StageFrame;
use postretro_visibility::VisibleCells;

use super::test_fixture::PoolStandIn;
use super::{ProbeLevelData, ProbeLevelView, ProbeStreamingSession, landing_mode};
use crate::lightmap_streaming::test_fixtures::PORTAL;
use crate::probe_streaming::tables::{PerClass, ProbeLevelTables};
use crate::session::level_streaming::settle::ResourceSettle;
use crate::session::level_streaming::test_fixture::{OneLoadFrame, RunningLoad};
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::cluster_hints::decode_level_hints;
use crate::streaming::load::LoadRank;

/// The old level cap: level ids past it prove the cap is gone.
const OLD_LEVEL_CAP: u32 = 256;

/// The compiled map. An ignored run without it fails rather than passing on
/// a skip.
pub(crate) fn stress_prl() -> String {
    std::env::var("GLOSSY_STRESS_PRL")
        .expect("set GLOSSY_STRESS_PRL to the compiled stress-warren-mini-glossy.prl")
}

/// The cells a camera cell draws, as id 51 bakes them: its lead-0 entries,
/// its own sampled visible set dilated one hop, and the cell itself.
pub(crate) fn drawn_cells(world: &LevelWorld, camera: u32) -> Vec<u32> {
    let residency = world.cell_residency_set.as_ref().expect("id 51");
    let mut cells: BTreeSet<u32> = residency
        .entries_for(camera as usize)
        .iter()
        .filter(|entry| entry.lead == 0)
        .map(|entry| entry.cell_id)
        .collect();
    cells.insert(camera);
    cells.into_iter().collect()
}

/// Every camera cell's world fit set, as the compiler's bound counts it.
pub(crate) fn world_fit_sets(
    world: &LevelWorld,
    tables: &ProbeLevelTables,
) -> Vec<(u32, Vec<u32>)> {
    let residency = world.cell_residency_set.as_ref().expect("id 51");
    (0..tables.cell_count() as u32)
        .filter(|&cell| !residency.entries_for(cell as usize).is_empty())
        .map(|cell| (cell, tables.fit_set(residency, cell, World)))
        .collect()
}

struct Walk {
    world: LevelWorld,
    level: RunningLoad,
    pools: PoolStandIn,
    time: f64,
    cpu: StageFrame<crate::cpu_timing::StreamingStage>,
}

impl Walk {
    fn frame(&mut self, camera: u32, settling: bool) {
        let drawn = VisibleCells::Culled(drawn_cells(&self.world, camera));
        let frame = OneLoadFrame {
            visible_cells: &drawn,
            main_visible_cells: &drawn,
            sh_visible_cells: &drawn,
            camera_cell: Some(camera as usize),
            path: PORTAL,
            monotonic_seconds: self.time,
            settling,
            cpu: &self.cpu,
        };
        self.level
            .prepare_drains(self.world.cell_residency_set.as_ref(), frame)
            .unwrap();
        let records = &self.world.reflection_probes.as_ref().unwrap().probes;
        let pools = &mut self.pools;
        let mode = landing_mode(LoadRank::Running, settling, self.time);
        let probe = self.level.probe_mut().expect("probes stream");
        let result = probe.drain_to_renderer(records, mode, DrainBounds::Play, |batch| {
            Ok(pools.drain(batch))
        });
        self.level.apply_probe_drain(result).unwrap();
    }

    fn resident(&self, class: ReflectionProbeClass) -> BTreeSet<u32> {
        let controller = self.level.probe().expect("probes stream").controller();
        (0..controller.tables().probe_count() as u32)
            .filter(|&probe| controller.is_landed(class, probe))
            .collect()
    }
}

#[test]
#[ignore = "needs GLOSSY_STRESS_PRL: the compiled uncapped glossy stress-warren-mini"]
fn the_uncapped_glossy_stress_map_streams_settles_and_installs_ids_past_the_old_cap() {
    let started = Instant::now();
    let world =
        postretro_level_loader::load_prl_with_reflection_probe_streaming(&stress_prl(), Stream)
            .expect("the stress map loads");
    let load_s = started.elapsed().as_secs_f64();
    assert_eq!(world.reflection_probe_streaming, Stream);
    let section = world.reflection_probes.as_ref().expect("section 54");
    let probe_count = section.probes.len() as u32;
    assert!(
        probe_count > OLD_LEVEL_CAP,
        "{probe_count} probes, past the old cap"
    );
    assert!(
        section.world.colour.is_empty() && section.water.colour.is_empty(),
        "a streamed level keeps no tile"
    );
    let view = ProbeLevelView::of(&world).expect("a streamed probe level");
    let hints = decode_level_hints(world.cluster_directory()).unwrap();
    let data = ProbeLevelData::build(view, hints.as_deref()).unwrap();
    let tables = data.tables.clone();
    let slots = PerClass {
        water: tables.slots(Water),
        world: tables.slots(World),
    };
    assert!(
        tables.class_count(World) > slots.world,
        "more world probes ({}) than the world pool holds ({})",
        tables.class_count(World),
        slots.world
    );

    // A: the camera cell whose world fit set is largest, the one the bound
    // comes from. B: the camera cell whose fit set adds the most probes past
    // the old cap that A's does not hold.
    let fit_sets = world_fit_sets(&world, &tables);
    let (cell_a, fit_a) = fit_sets
        .iter()
        .max_by_key(|(cell, set)| (set.len(), std::cmp::Reverse(*cell)))
        .cloned()
        .unwrap();
    assert_eq!(fit_a.len() as u32, tables.bound(World), "A sets the bound");
    let (cell_b, fit_b) = fit_sets
        .iter()
        .max_by_key(|(cell, set)| {
            (
                set.iter()
                    .filter(|&&probe| probe >= OLD_LEVEL_CAP && !fit_a.contains(&probe))
                    .count(),
                std::cmp::Reverse(*cell),
            )
        })
        .cloned()
        .unwrap();

    let set = LevelSetId::for_test(1515);
    let session = ProbeStreamingSession::new(data, view.section, set).unwrap();
    let mut level = RunningLoad::on(set);
    level.install_cell_demand(CellDemand::new(
        world.cell_residency_set.as_ref().unwrap().max_lead,
    ));
    level.install_probe(session);
    let mut walk = Walk {
        pools: PoolStandIn::with_probes(set, slots, probe_count),
        world,
        level,
        time: 0.0,
        cpu: StageFrame::default(),
    };

    // Settle at A.
    let settle_started = Instant::now();
    let mut frames = 0;
    while walk.level.probe_settle() != ResourceSettle::Settled {
        assert!(
            settle_started.elapsed() < Duration::from_secs(60),
            "A never settled: {:?}",
            walk.level.probe_settle()
        );
        walk.time += 1.0 / 60.0;
        walk.frame(cell_a, true);
        frames += 1;
        std::thread::sleep(Duration::from_millis(1));
    }
    let settle_ms = settle_started.elapsed().as_millis();
    let controller = walk.level.probe().unwrap().controller();
    let settle_set = controller.settle_set(World);
    let refused = controller.refused(World);
    let resident_a = walk.resident(World);
    for &probe in &settle_set {
        assert!(
            resident_a.contains(&probe) || refused.contains(&probe),
            "settle-set probe {probe} neither resident nor refused"
        );
    }
    assert!(
        refused.iter().all(|probe| !fit_a.contains(probe)),
        "no fit-set probe is refused"
    );
    // Every drawn probe of A's fit set reads its own record from its slot.
    let drawn_fit: Vec<u32> = drawn_cells(&walk.world, cell_a)
        .into_iter()
        .flat_map(|cell| tables.probes_in(cell).to_vec())
        .filter(|probe| fit_a.contains(probe))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    assert!(!drawn_fit.is_empty(), "A draws glossy faces");
    let held: BTreeSet<u32> = walk
        .pools
        .resident(World)
        .into_iter()
        .map(|(probe, _, _)| probe)
        .collect();
    for probe in &drawn_fit {
        assert!(
            held.contains(probe),
            "drawn fit-set probe {probe} resolves to a slot holding its record"
        );
    }

    // Walk to B in play.
    let walk_started = Instant::now();
    let mut play_frames = 0;
    let target: BTreeSet<u32> = fit_b.iter().copied().collect();
    loop {
        walk.time += 1.0 / 60.0;
        walk.frame(cell_b, false);
        play_frames += 1;
        let controller = walk.level.probe().unwrap().controller();
        if controller.unsettled() == Some(0) && play_frames > 1 {
            break;
        }
        assert!(
            walk_started.elapsed() < Duration::from_secs(60),
            "B's mandatory probes never installed"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    let resident_b = walk.resident(World);
    let installed_past_cap: Vec<u32> = resident_b
        .iter()
        .copied()
        .filter(|&probe| probe >= OLD_LEVEL_CAP && !resident_a.contains(&probe))
        .collect();
    assert!(
        !installed_past_cap.is_empty(),
        "the walk installs probes whose level ids lie past 256"
    );
    let held: BTreeSet<u32> = walk
        .pools
        .resident(World)
        .into_iter()
        .map(|(probe, _, _)| probe)
        .collect();
    assert_eq!(
        held, resident_b,
        "the pools hold what the controller believes"
    );
    let counters = walk.level.probe().unwrap().controller().counters(World);
    eprintln!(
        "[probe stress] load {load_s:.2} s; {probe_count} probes ({} water, {} world); bounds water {} \
         world {}; slots water {} world {}; A = cell {cell_a}: fit set {}, settle set {}, \
         refused {}, resident {} after {frames} settling frames ({settle_ms} ms); B = cell \
         {cell_b}: fit set {}, {} of them in B's set resident after {play_frames} play frames; \
         installed past 256: {} (highest {}); installs {} evictions {}",
        tables.class_count(Water),
        tables.class_count(World),
        tables.bound(Water),
        tables.bound(World),
        slots.water,
        slots.world,
        fit_a.len(),
        settle_set.len(),
        refused.len(),
        resident_a.len(),
        fit_b.len(),
        target.intersection(&resident_b).count(),
        installed_past_cap.len(),
        installed_past_cap.last().unwrap(),
        counters.installs,
        counters.evictions,
    );
}
