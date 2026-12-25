//! Adapter-backed gates for the probe drain on streamed pools: a drain that
//! evicts a probe and reuses its slot for another in one batch draws exactly
//! as the all-resident level with the evicted probe unbound, so no frame
//! samples one probe's tile under another's entry; a drain for
//! another load, after unload, into all-resident pools, carrying the wrong
//! bytes or installing a probe twice writes nothing; unload frees both pools.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency), §7.3a

use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbesSection};
use postretro_level_loader::ReflectionProbeStreamingMode::Stream;
use postretro_render_cpu::reflection_probe_pool::{
    ProbeInstallMode, REFLECTION_PROBE_FADE_SECONDS,
};

use super::Renderer;
use super::glossy_overlay_frame_test_fixtures::renderer;
use super::glossy_overlay_room_frame_test_fixtures::{Face, room_view};
use super::reflection_probe_pool_frame_test::{
    SOFT, Scene, assert_identical, differing, frame, frame_at_time, slots,
};
use super::reflection_probe_resources::ProbeRecordTiles;
use super::uploads::stream_landing::LandingPolicy;
use super::{
    ReflectionProbeClassDrain, ReflectionProbeDrainBatch, ReflectionProbeDrainError,
    ReflectionProbeDrainOutcome, ReflectionProbeInstall,
};

use ReflectionProbeClass::{Water, World};

/// The room with streamed pools: two water slots (both water probes) and
/// two world slots for its three world probes, so a third install must reuse
/// a slot.
fn streamed_scene() -> Scene {
    let mut scene = Scene::mixed(128);
    scene.section.water_pool_bound = 2;
    scene.section.world_pool_bound = 1;
    scene
}

/// `class`'s drain evicting `evict` and installing `install`, each install
/// carrying its record and stored tiles cut from `section`, as a read does.
pub(super) fn class_drain(
    section: &ReflectionProbesSection,
    class: ReflectionProbeClass,
    evict: &[u32],
    install: &[u32],
) -> ReflectionProbeClassDrain {
    ReflectionProbeClassDrain {
        class,
        evict: evict.to_vec(),
        installs: install
            .iter()
            .map(|&probe| ReflectionProbeInstall {
                probe,
                record: section.probes[probe as usize],
                colour: section.colour_chain(class, probe).to_vec(),
                distance: section.distance(class, probe).to_vec(),
            })
            .collect(),
    }
}

fn batch(
    renderer: &Renderer,
    classes: Vec<ReflectionProbeClassDrain>,
) -> ReflectionProbeDrainBatch {
    ReflectionProbeDrainBatch {
        set: renderer.active_level_set().expect("a level is active"),
        mode: ProbeInstallMode::Settled,
        bounds: postretro_level_loader::DrainBounds::Lifted,
        classes,
    }
}

/// The renderer's answer to `batch`, which lands in the same call (the
/// renderer's unit tests land synchronously).
fn drain(
    renderer: &mut Renderer,
    batch: ReflectionProbeDrainBatch,
) -> Result<ReflectionProbeDrainOutcome, ReflectionProbeDrainError> {
    let report = renderer
        .drain_reflection_probe_residency(batch)
        .expect("the probe stream runs");
    if let Ok(outcome) = &report.outcome {
        assert_eq!(report.landed.len(), outcome.installed);
        assert!(report.landed.iter().all(|probe| probe.shown));
    }
    report.outcome
}

// Through the drain: a first drain installs two probes of
// each class at once; a second evicts the floor's probe and installs the
// ceiling's into the floor's old slot, in one batch. Each frame equals the
// all-resident room with exactly the non-resident probe's face unbound, so
// no reader samples the ceiling's tile under the floor's entry or the
// reverse.
#[test]
fn a_drain_reusing_a_slot_in_one_batch_draws_as_all_resident_with_the_evicted_probe_unbound() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = streamed_scene();
    let (floor, wall, ceiling) = (
        Face::Floor.index() as u32,
        Face::Wall.index() as u32,
        Face::Ceiling.index() as u32,
    );

    // The renderer's first level install draws differently from every later
    // one (a fixture quirk on both paths, seen before this slice): warm it.
    scene.install(&mut renderer, &SOFT);
    frame(&mut renderer, room_view());
    scene
        .without_world_binding(Face::Ceiling)
        .install(&mut renderer, &SOFT);
    let ceiling_unbound = frame(&mut renderer, room_view());
    scene
        .without_world_binding(Face::Floor)
        .install(&mut renderer, &SOFT);
    let floor_unbound = frame(&mut renderer, room_view());

    scene.install_in(&mut renderer, &SOFT, Stream);
    assert_eq!(slots(&renderer, World).slot_count(), 2);
    assert_eq!(slots(&renderer, Water).slot_count(), 2);
    let first = batch(
        &renderer,
        vec![
            class_drain(&scene.section, Water, &[], &[0, 1]),
            class_drain(&scene.section, World, &[], &[floor, wall]),
        ],
    );
    // The tiles and rows land as the stream's batch; the frame writer stages
    // the four map entries and no more, none direct on the raw queue.
    let before = renderer.queue.counts();
    let outcome = drain(&mut renderer, first).expect("the drain installs");
    let after = renderer.queue.counts();
    assert_eq!(after.writes - before.writes, 4, "one entry a probe");
    assert_eq!(
        after.direct_writes, before.direct_writes,
        "no drain write bypasses the frame writer"
    );
    assert_eq!(outcome.installed, 4);
    assert!(outcome.refused.is_empty());
    let floor_slot = slots(&renderer, World).slot_of(floor).expect("resident");
    assert_identical(
        &frame(&mut renderer, room_view()),
        &ceiling_unbound,
        "two installs in one drain, the ceiling not yet resident",
    );

    let reuse = batch(
        &renderer,
        vec![class_drain(&scene.section, World, &[floor], &[ceiling])],
    );
    let outcome = drain(&mut renderer, reuse).expect("the drain installs");
    assert_eq!((outcome.installed, outcome.evicted), (1, 1));
    assert_eq!(
        slots(&renderer, World).slot_of(ceiling),
        Some(floor_slot),
        "the ceiling's probe took the floor's slot"
    );
    assert_eq!(slots(&renderer, World).slot_of(floor), None);
    assert_identical(
        &frame(&mut renderer, room_view()),
        &floor_unbound,
        "slot reused in one drain",
    );
}

/// Land the active level's probe batches `drains` drains after the one that
/// asks, as the stream thread does while it keeps up at 1.
fn land_after(renderer: &mut Renderer, drains: u32) {
    renderer
        .full_mut()
        .level
        .as_mut()
        .and_then(|level| level.reflection_probes.as_mut())
        .expect("the level's probes installed")
        .set_stream_landing_policy(LandingPolicy::FixedCount(drains));
}

/// One drain in `mode`, and the probes it landed with whether each shows.
fn drain_as(
    renderer: &mut Renderer,
    mode: ProbeInstallMode,
    classes: Vec<ReflectionProbeClassDrain>,
) -> Vec<(u32, bool)> {
    let batch = ReflectionProbeDrainBatch {
        mode,
        ..batch(renderer, classes)
    };
    let report = renderer
        .drain_reflection_probe_residency(batch)
        .expect("the probe stream runs");
    report.outcome.expect("the pools take the batch");
    report
        .landed
        .iter()
        .map(|landed| (landed.probe, landed.shown))
        .collect()
}

// AC 30 (P14): a probe's faces draw unbound while its batch is out, and its
// fade starts from weight 0 on the frame of the drain that lands it, not of
// the one that asked: the whole fade runs where the probe can be drawn.
#[test]
fn a_probes_fade_starts_on_the_frame_that_lands_its_batch() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = streamed_scene();
    let wall = Face::Wall.index() as u32;
    scene.install(&mut renderer, &SOFT);
    frame(&mut renderer, room_view());
    scene.install_in(&mut renderer, &SOFT, Stream);
    land_after(&mut renderer, 1);

    let (asked, landed) = (2.0, 3.0);
    let faded = landed + REFLECTION_PROBE_FADE_SECONDS;
    let unbound = [asked, landed, faded].map(|at| frame_at_time(&mut renderer, room_view(), at));
    let install = vec![class_drain(&scene.section, World, &[], &[wall])];
    let play = |scene_time| ProbeInstallMode::Play { scene_time };
    assert!(drain_as(&mut renderer, play(asked), install).is_empty());
    assert_identical(
        &frame_at_time(&mut renderer, room_view(), asked),
        &unbound[0],
        "its batch still out",
    );
    assert_eq!(
        drain_as(&mut renderer, play(landed), Vec::new()),
        [(wall, true)]
    );
    assert_identical(
        &frame_at_time(&mut renderer, room_view(), landed),
        &unbound[1],
        "weight 0 on the first frame that can sample it",
    );
    let half = landed + REFLECTION_PROBE_FADE_SECONDS / 2.0;
    let fading = frame_at_time(&mut renderer, room_view(), half);
    let shown = frame_at_time(&mut renderer, room_view(), faded);
    assert!(differing(&shown, &unbound[2]) > 0, "the probe shows");
    assert!(differing(&fading, &shown) > 0, "half faded, not whole");
}

// AC 31 (P15): the floor's probe is replaced in its slot by the ceiling's
// while its batch is out. Its batch then lands and shows nothing; the
// ceiling's lands over it and draws its own tiles, as the all-resident room
// with the other two faces unbound.
#[test]
fn a_probe_replaced_in_its_slot_before_landing_never_shows_and_the_next_draws_its_own_tiles() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = streamed_scene();
    let (floor, ceiling) = (Face::Floor.index() as u32, Face::Ceiling.index() as u32);
    scene.install(&mut renderer, &SOFT);
    frame(&mut renderer, room_view());
    let walls_unbound = scene
        .without_world_binding(Face::Floor)
        .without_world_binding(Face::Wall);
    walls_unbound.install(&mut renderer, &SOFT);
    let ceiling_alone = frame(&mut renderer, room_view());

    scene.install_in(&mut renderer, &SOFT, Stream);
    land_after(&mut renderer, 2);
    let settled = ProbeInstallMode::Settled;
    let water = vec![class_drain(&scene.section, Water, &[], &[0, 1])];
    drain_as(&mut renderer, settled, water);
    drain_as(&mut renderer, settled, Vec::new());
    assert_eq!(drain_as(&mut renderer, settled, Vec::new()).len(), 2);
    let none_resident = frame(&mut renderer, room_view());

    let first = vec![class_drain(&scene.section, World, &[], &[floor])];
    assert!(drain_as(&mut renderer, settled, first).is_empty());
    let replace = vec![class_drain(&scene.section, World, &[floor], &[ceiling])];
    assert!(drain_as(&mut renderer, settled, replace).is_empty());
    assert_eq!(
        drain_as(&mut renderer, settled, Vec::new()),
        [(floor, false)]
    );
    assert_identical(
        &frame(&mut renderer, room_view()),
        &none_resident,
        "the replaced probe's tiles landed, and nothing reads them",
    );
    assert_eq!(
        drain_as(&mut renderer, settled, Vec::new()),
        [(ceiling, true)]
    );
    assert_eq!(slots(&renderer, World).slot_of(ceiling), Some(0));
    assert_identical(
        &frame(&mut renderer, room_view()),
        &ceiling_alone,
        "the slot's next probe draws its own tiles",
    );
}

// AC 12 (P23) through the renderer: an unload with batches out takes them
// with the level, and the next level on the same renderer lands none of them.
#[test]
fn a_level_change_with_probe_batches_out_lands_none_in_the_next_level() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = streamed_scene();
    scene.install_in(&mut renderer, &SOFT, Stream);
    land_after(&mut renderer, 3);
    let install = vec![
        class_drain(&scene.section, Water, &[], &[0, 1]),
        class_drain(&scene.section, World, &[], &[0, 1]),
    ];
    assert!(drain_as(&mut renderer, ProbeInstallMode::Settled, install).is_empty());
    frame(&mut renderer, room_view());
    let set = renderer.active_level_set().unwrap();
    renderer.release_level_set(set);

    scene.install_in(&mut renderer, &SOFT, Stream);
    land_after(&mut renderer, 1);
    for _ in 0..4 {
        assert!(drain_as(&mut renderer, ProbeInstallMode::Settled, Vec::new()).is_empty());
    }
    for class in [Water, World] {
        assert_eq!(slots(&renderer, class).resident(), 0, "{class}");
    }
}

// A drain for a set never built, or for one since released, and a drain into
// all-resident pools or carrying a record of the wrong size, are refused
// whole: no slot, entry or tile changes. Unload frees both pools.
#[test]
fn a_drain_for_an_unknown_set_or_unfit_pools_writes_nothing_and_unload_frees_the_pools() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = streamed_scene();
    scene.install_in(&mut renderer, &SOFT, Stream);
    let set = renderer.active_level_set().unwrap();
    let before = frame(&mut renderer, room_view());

    let mut unknown = batch(
        &renderer,
        vec![class_drain(&scene.section, Water, &[], &[0])],
    );
    unknown.set = super::LevelSetId::for_test(u64::MAX);
    assert_eq!(
        drain(&mut renderer, unknown),
        Err(ReflectionProbeDrainError::UnknownSet(
            super::LevelSetId::for_test(u64::MAX)
        ))
    );
    let mut short = batch(
        &renderer,
        vec![class_drain(&scene.section, Water, &[], &[0])],
    );
    short.classes[0].installs[0].distance.pop();
    assert!(matches!(
        drain(&mut renderer, short),
        Err(ReflectionProbeDrainError::InvalidBatch(_))
    ));
    let past = batch(
        &renderer,
        vec![class_drain(&scene.section, Water, &[9], &[])],
    );
    assert!(matches!(
        drain(&mut renderer, past),
        Err(ReflectionProbeDrainError::InvalidBatch(_))
    ));
    let twice = batch(
        &renderer,
        vec![class_drain(&scene.section, Water, &[], &[0, 0])],
    );
    assert!(matches!(
        drain(&mut renderer, twice),
        Err(ReflectionProbeDrainError::InvalidBatch(_))
    ));
    for class in [Water, World] {
        assert_eq!(
            slots(&renderer, class).resident(),
            0,
            "{class}: nothing written"
        );
    }
    assert_identical(
        &frame(&mut renderer, room_view()),
        &before,
        "refused drains",
    );

    assert!(renderer.reflection_probes().is_some());
    renderer.release_level_set(set);
    assert!(
        renderer.reflection_probes().is_none(),
        "unload frees both pools"
    );
    let after = batch_for(set, vec![class_drain(&scene.section, Water, &[], &[0])]);
    assert_eq!(
        drain(&mut renderer, after),
        Err(ReflectionProbeDrainError::UnknownSet(set))
    );

    scene.install(&mut renderer, &SOFT);
    let resident = batch(
        &renderer,
        vec![class_drain(&scene.section, Water, &[0], &[])],
    );
    assert_eq!(
        drain(&mut renderer, resident),
        Err(ReflectionProbeDrainError::NotStreaming),
        "all-resident pools take no drain"
    );
}

fn batch_for(
    set: super::LevelSetId,
    classes: Vec<ReflectionProbeClassDrain>,
) -> ReflectionProbeDrainBatch {
    ReflectionProbeDrainBatch {
        set,
        mode: ProbeInstallMode::Settled,
        bounds: postretro_level_loader::DrainBounds::Lifted,
        classes,
    }
}
