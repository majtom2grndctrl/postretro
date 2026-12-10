//! Adapter-backed gates for the probe drain on streamed pools: a drain that
//! evicts a probe and reuses its slot for another in one batch draws exactly
//! as the all-resident level with the evicted probe unbound, so no frame
//! samples one probe's tile under another's entry (S1, AC 22); a drain for
//! another load, after unload, into all-resident pools or carrying the wrong
//! bytes writes nothing (AC 32); unload frees both pools.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency), §7.3a

use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbesSection};
use postretro_level_loader::ReflectionProbeStreamingMode::Stream;
use postretro_render_cpu::reflection_probe_pool::ProbeInstallMode;

use super::Renderer;
use super::glossy_overlay_frame_test_fixtures::renderer;
use super::glossy_overlay_room_frame_test_fixtures::{Face, room_view};
use super::reflection_probe_pool_frame_test::{SOFT, Scene, assert_identical, frame, slots};
use super::reflection_probe_resources::ProbeRecordTiles;
use super::{
    ReflectionProbeClassDrain, ReflectionProbeDrainBatch, ReflectionProbeDrainError,
    ReflectionProbeInstall,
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
        classes,
    }
}

// S1 through the drain (AC 22, AC 23): a first drain installs two probes of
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
    // The drain writes through the frame writer, as the lightmap drain does:
    // every tile, row and entry staged in issue order into the frame's one
    // batch, none direct on the raw queue.
    let before = renderer.queue.counts();
    let outcome = renderer
        .drain_reflection_probe_residency(&first)
        .expect("the drain installs");
    let after = renderer.queue.counts();
    assert!(after.writes > before.writes, "the drain stages its writes");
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
    let outcome = renderer
        .drain_reflection_probe_residency(&reuse)
        .expect("the drain installs");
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

// AC 32: a drain planned for another load, or after the level unloads, and
// a drain into all-resident pools or carrying a record of the wrong size,
// are refused whole: no slot, entry or tile changes. Unload frees both pools.
#[test]
fn a_drain_for_another_load_or_unfit_pools_writes_nothing_and_unload_frees_the_pools() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = streamed_scene();
    scene.install_in(&mut renderer, &SOFT, Stream);
    let set = renderer.active_level_set().unwrap();
    let before = frame(&mut renderer, room_view());

    let mut stale = batch(
        &renderer,
        vec![class_drain(&scene.section, Water, &[], &[0])],
    );
    stale.set = super::LevelSetId::for_test(u64::MAX);
    assert_eq!(
        renderer.drain_reflection_probe_residency(&stale),
        Err(ReflectionProbeDrainError::StaleSet {
            batch: stale.set,
            active: Some(set),
        })
    );
    let mut short = batch(
        &renderer,
        vec![class_drain(&scene.section, Water, &[], &[0])],
    );
    short.classes[0].installs[0].distance.pop();
    assert!(matches!(
        renderer.drain_reflection_probe_residency(&short),
        Err(ReflectionProbeDrainError::InvalidBatch(_))
    ));
    let past = batch(
        &renderer,
        vec![class_drain(&scene.section, Water, &[9], &[])],
    );
    assert!(matches!(
        renderer.drain_reflection_probe_residency(&past),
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
        renderer.drain_reflection_probe_residency(&after),
        Err(ReflectionProbeDrainError::StaleSet {
            batch: set,
            active: None,
        })
    );

    scene.install(&mut renderer, &SOFT);
    let resident = batch(
        &renderer,
        vec![class_drain(&scene.section, Water, &[0], &[])],
    );
    assert_eq!(
        renderer.drain_reflection_probe_residency(&resident),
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
        classes,
    }
}
