//! Adapter-backed gates for streamed probe pools against the all-resident
//! baseline: after a walk from a far cell leaves every probe in another slot,
//! a settled stream-mode frame equals the all-resident frame pixel for pixel
//! at 128² and 512² in stream form, and the probe byte meter carries
//! each pool's slots, resident count and bound plus the level-id streams,
//! read anew after every install and at unload.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency), §7.3a · context/lib/resource_management.md §5.3

use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbesSection};
use postretro_level_loader::ReflectionProbeStreamingMode::{AllResident, Stream};
use postretro_render_cpu::reflection_probe_pool::ProbeInstallMode;

use super::glossy_overlay_frame_test_fixtures::renderer;
use super::glossy_overlay_room_frame_test_fixtures::{room_floor_view, room_view};
use super::reflection_probe_drain_frame_test::class_drain;
use super::reflection_probe_pool_frame_test::{SOFT, Scene, assert_identical, frame, slots};
use super::{
    REFLECTION_PROBE_FLUID_INDEX, REFLECTION_PROBE_WORLD_INDEX, ReflectionProbeClassDrain,
    ReflectionProbeDrainBatch, ReflectionProbePoolOccupancy, ReflectionProbeResidencyReport,
    Renderer,
};

use ReflectionProbeClass::{Water, World};

/// The room with streamed pools that hold every probe the room's views draw:
/// three world slots for its three world probes, two water slots for its two
/// water probes (bounds 2 and 1, plus the shared margin).
fn fitting_scene(authored: u32) -> Scene {
    let mut scene = Scene::mixed(authored);
    scene.section.world_pool_bound = 2;
    scene.section.water_pool_bound = 1;
    scene
}

/// One drain in play at scene time 0: its installs have faded in fully by
/// the frames' clock.
fn drain(renderer: &mut Renderer, classes: Vec<ReflectionProbeClassDrain>) {
    let batch = ReflectionProbeDrainBatch {
        set: renderer.active_level_set().expect("a level is active"),
        mode: ProbeInstallMode::Play { scene_time: 0.0 },
        bounds: postretro_level_loader::DrainBounds::Play,
        classes,
    };
    let outcome = renderer
        .drain_reflection_probe_residency(batch)
        .expect("the probe stream runs")
        .outcome
        .expect("the drain installs");
    assert!(outcome.refused.is_empty(), "{:?}", outcome.refused);
}

/// A walk from a far cell: the far cell's probes install first, one leaves
/// demand and evicts, and the view's probes install into the slots left, so
/// every world probe and both water probes end in a slot other than the
/// all-resident one.
fn walk_from_a_far_cell(renderer: &mut Renderer, section: &ReflectionProbesSection) {
    drain(
        renderer,
        vec![
            class_drain(section, Water, &[], &[1]),
            class_drain(section, World, &[], &[2, 1]),
        ],
    );
    drain(
        renderer,
        vec![
            class_drain(section, Water, &[], &[0]),
            class_drain(section, World, &[1], &[0]),
        ],
    );
    drain(renderer, vec![class_drain(section, World, &[], &[1])]);
}

// Stream form: at 128² and 512², with each class's drawn probes
// fitting its stream pool, a settled stream-mode frame after slot reuse
// equals the all-resident frame bit for bit, through the water and glossy
// overlay view and the glossy floor view with its screen-space layer; the
// floor's and wall's probes are mixed, so a mixed probe's water and glossy
// faces are both drawn.
#[test]
fn a_settled_stream_frame_after_slot_reuse_equals_the_all_resident_frame_at_128_and_512() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    // The renderer's first level install draws differently from every later
    // one (a fixture quirk on both paths, predating streaming): warm it.
    Scene::mixed(128).install(&mut renderer, &SOFT);
    frame(&mut renderer, room_view());
    for authored in [128, 512] {
        let scene = fitting_scene(authored);
        scene.install_in(&mut renderer, &SOFT, AllResident);
        let resident = [room_view(), room_floor_view()].map(|view| frame(&mut renderer, view));
        let all_resident_slots = [slots(&renderer, Water), slots(&renderer, World)];

        scene.install_in(&mut renderer, &SOFT, Stream);
        assert_eq!(slots(&renderer, World).slot_count(), 3);
        assert_eq!(slots(&renderer, Water).slot_count(), 2);
        walk_from_a_far_cell(&mut renderer, &scene.section);
        for (class, before) in [Water, World].into_iter().zip(&all_resident_slots) {
            let now = slots(&renderer, class);
            for probe in 0..scene.section.probes.len() as u32 {
                if let Some(slot) = before.slot_of(probe) {
                    let streamed = now.slot_of(probe).expect("every drawn probe resident");
                    assert_ne!(
                        streamed, slot,
                        "{authored}²: {class} probe {probe} was reused into another slot"
                    );
                }
            }
        }
        for (view, resident) in [room_view(), room_floor_view()].into_iter().zip(&resident) {
            assert_identical(
                resident,
                &frame(&mut renderer, view),
                &format!("{authored}² stream after a walk against all-resident"),
            );
        }
        eprintln!("[probe streaming] {authored}²: stream frames equal all-resident after reuse");
    }
}

fn report(renderer: &Renderer) -> ReflectionProbeResidencyReport {
    renderer
        .reflection_probe_residency_report()
        .expect("a full renderer reports")
}

fn pool(
    report: &ReflectionProbeResidencyReport,
    class: ReflectionProbeClass,
) -> ReflectionProbePoolOccupancy {
    report.pool(class).expect("each pool reports")
}

// The probe report carries each pool's rows, slots, resident count
// and bound, and the fluid and overlay level-id streams outside its total;
// it is read anew after every install, and unload empties it. All-resident
// pools hold their class's probes.
#[test]
fn the_probe_meter_reports_pools_and_index_streams_and_follows_installs_and_unload() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = fitting_scene(128);
    scene.install_in(&mut renderer, &SOFT, Stream);
    let streamed = report(&renderer);
    assert_eq!(streamed.mode, Some(Stream));
    assert_eq!(
        (pool(&streamed, Water), pool(&streamed, World)),
        (
            ReflectionProbePoolOccupancy {
                class: Water,
                slots: 2,
                resident: 0,
                bound: 1
            },
            ReflectionProbePoolOccupancy {
                class: World,
                slots: 3,
                resident: 0,
                bound: 2
            },
        )
    );
    let names: Vec<_> = streamed.index_streams.iter().map(|row| row.name).collect();
    assert_eq!(
        names,
        [REFLECTION_PROBE_FLUID_INDEX, REFLECTION_PROBE_WORLD_INDEX]
    );
    assert!(streamed.index_streams.iter().all(|row| row.bytes > 0));
    assert_eq!(
        streamed.total_bytes,
        streamed
            .allocations
            .iter()
            .map(|row| row.bytes)
            .sum::<u64>(),
        "the level-id streams stay outside the probe total"
    );
    assert!(
        streamed
            .allocations
            .iter()
            .all(|row| !names.contains(&row.name)),
        "the level-id streams are no probe row"
    );
    let line = streamed.log_line();
    assert!(
        line.contains(
            "pools water 0/2 slots resident (bound 1), world 0/3 slots resident (bound 2)"
        ),
        "{line}"
    );
    assert!(line.contains("index streams probe_fluid_index "), "{line}");

    walk_from_a_far_cell(&mut renderer, &scene.section);
    let walked = report(&renderer);
    assert_eq!(pool(&walked, Water).resident, 2);
    assert_eq!(pool(&walked, World).resident, 3);
    assert_eq!(
        walked.total_bytes, streamed.total_bytes,
        "fixed pools: installs move occupancy, not bytes"
    );

    // A frame submits the drains' writes before the unload.
    frame(&mut renderer, room_view());
    let set = renderer.active_level_set().unwrap();
    renderer.release_level_set(set);
    assert_eq!(report(&renderer), ReflectionProbeResidencyReport::EMPTY);

    scene.install_in(&mut renderer, &SOFT, AllResident);
    let resident = report(&renderer);
    assert_eq!(resident.mode, Some(AllResident));
    assert_eq!(
        (
            pool(&resident, Water).slots,
            pool(&resident, Water).resident
        ),
        (2, 2),
        "all-resident sizes the water pool to its class's probes"
    );
    assert_eq!(
        (
            pool(&resident, World).slots,
            pool(&resident, World).resident
        ),
        (3, 3)
    );
}
