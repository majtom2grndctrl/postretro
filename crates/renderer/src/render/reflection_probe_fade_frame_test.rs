//! Adapter-backed gates for the two weights on a reflection stack, over the
//! probe pools' mixed glossy room: a probe installed in play draws its faces
//! exactly as unbound on its install frame, between unbound and settled
//! while it fades, and exactly as settled from the engine duration on, on
//! water with its screen-space layer, a glossy wall and a glossy floor with
//! its screen-space layer; a reinstall restarts the fade; a light
//! switched mid-fade shows at once while the fade runs on; a mixed
//! probe's water and world slots each fade from their own install; and
//! the reflection distance read from the section weights the glossy stack by
//! camera distance while water never reads it.
//! See: context/lib/rendering_pipeline.md §7.3a (Per-probe sums, Glossy world faces)

use glam::Vec3;
use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbesSection};
use postretro_render_cpu::reflection_probe_pool::{
    PROBE_INSTALL_SETTLED_TIME, ProbeInstallMode, ProbeSlotEntry, REFLECTION_PROBE_FADE_SECONDS,
};

use super::Renderer;
use super::fluid_reflection_frame_test_fixtures::View;
use super::fluid_reflection_sums_frame_test_fixtures::descriptor_record;
use super::glossy_overlay_frame_test_fixtures::renderer;
use super::glossy_overlay_room_frame_test_fixtures::{Face, flat, room_floor_view, room_view};
use super::reflection_probe_pool_frame_test::{
    Frame, SOFT, Scene, assert_identical, differing, frame_at_time, pool_buffer, read_buffer,
};

use ProbeInstallMode::Settled;
use ReflectionProbeClass::{Water, World};

/// The install frame's scene clock: exact in f32 at every offset used here.
const T0: f32 = 2.0;
/// Half a fade.
const HALF: f32 = REFLECTION_PROBE_FADE_SECONDS / 2.0;
/// HDR rounding slack for a value lying between two frames' values.
const BETWEEN_SLACK: f32 = 2.0e-3;

fn play(scene_time: f32) -> ProbeInstallMode {
    ProbeInstallMode::Play { scene_time }
}

/// Install `scene` and draw one throwaway frame: a renderer's first frame
/// after its first install still lands uploads the fixture's later frames
/// already hold, so no proof compares against it.
fn install_warm(renderer: &mut Renderer, scene: &Scene) {
    scene.install(renderer, &SOFT);
    frame_at_time(renderer, room_view(), T0);
}

/// Assert every pixel of `mid` lies between `low` and `high`, channel by
/// channel, and that some pixel lies strictly inside: a weight between 0 and
/// 1 on a composite linear in it.
fn assert_between(low: &Frame, mid: &Frame, high: &Frame, case: &str) {
    let mut inside = 0;
    for (index, ((low, mid), high)) in low
        .scene
        .iter()
        .zip(&mid.scene)
        .zip(&high.scene)
        .enumerate()
    {
        let (min, max) = (low.min(*high), low.max(*high));
        let slack = Vec3::splat(BETWEEN_SLACK) * max.abs().max(Vec3::ONE);
        assert!(
            mid.cmpge(min - slack).all() && mid.cmple(max + slack).all(),
            "{case}: pixel {index} {mid} outside [{low}, {high}]"
        );
        if mid != low && mid != high {
            inside += 1;
        }
    }
    assert!(inside > 0, "{case}: no pixel strictly between");
}

/// `class`'s map as the GPU holds it.
fn read_map(renderer: &Renderer, class: ReflectionProbeClass) -> Vec<ProbeSlotEntry> {
    bytemuck::cast_slice(&read_buffer(renderer, &pool_buffer(renderer, class, 2))).to_vec()
}

// Installed in play at T0, a probe's faces draw exactly as unbound on
// T0's frame, between unbound and settled half a fade later, and exactly as
// settled at the engine duration and after: water with its screen-space
// layer, a glossy wall's probe term and a glossy floor with its screen-space
// layer alike. The map holds the install time beside the slot. Evicted
// mid-fade and reinstalled, the probe draws unbound again on the reinstall's
// frame. All-resident install wrote settled entries.
#[test]
fn a_probe_installed_in_play_fades_its_whole_stack_in_from_the_unbound_frame() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = Scene::mixed(128);
    let cases = [
        ("water with its screen-space layer", Water, 0, room_view()),
        ("glossy wall", World, Face::Wall.index() as u32, room_view()),
        (
            "glossy floor with its screen-space layer",
            World,
            Face::Floor.index() as u32,
            room_floor_view(),
        ),
    ];
    for (case, class, probe, view) in cases {
        install_warm(&mut renderer, &scene);
        for class in [Water, World] {
            assert!(
                read_map(&renderer, class)
                    .iter()
                    .filter(|entry| entry.slot != 0)
                    .all(|entry| entry.installed == PROBE_INSTALL_SETTLED_TIME),
                "{case}: all-resident install never fades"
            );
        }
        let times = [T0, T0 + HALF, T0 + REFLECTION_PROBE_FADE_SECONDS, T0 + 1.0];
        let settled = times.map(|time| frame_at_time(&mut renderer, view, time));
        scene.reside_as(&mut renderer, class, &[probe], &[], Settled);
        let unbound = times.map(|time| frame_at_time(&mut renderer, view, time));
        assert!(
            differing(&unbound[0], &settled[0]) > 0,
            "{case}: the probe shows"
        );

        scene.reside_as(&mut renderer, class, &[], &[probe], play(T0));
        assert_eq!(
            read_map(&renderer, class)[probe as usize].installed,
            T0,
            "{case}: the entry carries its install time"
        );
        let fading = times.map(|time| frame_at_time(&mut renderer, view, time));
        assert_identical(&fading[0], &unbound[0], &format!("{case}: install frame"));
        assert_between(&unbound[1], &fading[1], &settled[1], case);
        assert!(differing(&fading[1], &unbound[1]) > 0 && differing(&fading[1], &settled[1]) > 0);
        assert_identical(&fading[2], &settled[2], &format!("{case}: at the duration"));
        assert_identical(&fading[3], &settled[3], &format!("{case}: after it"));

        // Evicted at T0 + 0.1, reinstalled at T0 + 0.2.
        let again = T0 + 0.2;
        scene.reside_as(&mut renderer, class, &[probe], &[], play(T0 + 0.1));
        let unbound_again = frame_at_time(&mut renderer, view, again);
        scene.reside_as(&mut renderer, class, &[], &[probe], play(again));
        let reinstalled = frame_at_time(&mut renderer, view, again);
        assert_identical(
            &reinstalled,
            &unbound_again,
            &format!("{case}: reinstall restarts the fade"),
        );
        eprintln!(
            "[probe fade] {case}: unbound on the install frame, {} pixels between at half, \
             settled at the duration",
            differing(&fading[1], &unbound[1])
        );
    }
}

// Mid-fade, a light switched off changes the fading face's reflection on
// that frame, and the fade runs on: at the duration the face draws as a
// settled probe under the switched light.
#[test]
fn a_light_switched_mid_fade_shows_at_once_and_the_fade_continues() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = Scene::mixed(128);
    install_warm(&mut renderer, &scene);
    let wall = Face::Wall.index() as u32;
    let view = room_view();
    let settled_mid = frame_at_time(&mut renderer, view, T0 + HALF);
    scene.reside_as(&mut renderer, World, &[wall], &[], Settled);
    let unbound_mid = frame_at_time(&mut renderer, view, T0 + HALF);
    // The wall's reflection: pixels its probe changes.
    let reflected: Vec<usize> = (0..settled_mid.scene.len())
        .filter(|&index| settled_mid.scene[index] != unbound_mid.scene[index])
        .collect();
    assert!(!reflected.is_empty());

    scene.reside_as(&mut renderer, World, &[], &[wall], play(T0));
    let lit = frame_at_time(&mut renderer, view, T0 + HALF);
    // The wall's probe stores roster light 1.
    let mut roster = scene.room.roster.clone();
    roster[1] = flat([0.8, 0.6, 0.4], false);
    renderer.write_animated_compose_descriptor(1, &descriptor_record(&roster[1]));
    let switched = frame_at_time(&mut renderer, view, T0 + HALF);
    let moved = reflected
        .iter()
        .filter(|&&index| lit.scene[index] != switched.scene[index])
        .count();
    assert!(moved > 0, "the switch shows on the fading wall at once");

    let at_duration = frame_at_time(&mut renderer, view, T0 + REFLECTION_PROBE_FADE_SECONDS);
    scene.reside_as(&mut renderer, World, &[wall], &[wall], Settled);
    let settled_switched = frame_at_time(&mut renderer, view, T0 + REFLECTION_PROBE_FADE_SECONDS);
    assert_identical(
        &at_duration,
        &settled_switched,
        "the fade ran on to full weight",
    );
    eprintln!("[probe fade] mid-fade: the switch moved {moved} fading wall pixels mid-fade");
}

// Weight half: the floor's probe binds the pool's water and the
// glossy floor, a slot in each pool. Its water slot installs in play at T0
// and its world slot not yet: water reflects while the floor draws unbound.
// The world slot then installs at M: on M's frame the floor is still unbound
// and the water unchanged, and each class reaches full weight from its own
// install.
#[test]
fn a_mixed_probes_water_and_world_slots_each_fade_from_their_own_install() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = Scene::mixed(128);
    install_warm(&mut renderer, &scene);
    let (probe, view) = (0, room_floor_view());
    let m = T0 + REFLECTION_PROBE_FADE_SECONDS;
    let at_m = |renderer: &mut Renderer| frame_at_time(renderer, view, m);
    let at_m_full =
        |renderer: &mut Renderer| frame_at_time(renderer, view, m + REFLECTION_PROBE_FADE_SECONDS);
    let all_settled = at_m_full(&mut renderer);

    // Reference: water settled, the floor's world slot evicted.
    scene.reside_as(&mut renderer, World, &[probe], &[], Settled);
    let water_only = at_m(&mut renderer);
    assert!(
        differing(&water_only, &all_settled) > 0,
        "the floor's slot shows"
    );
    scene.reside_as(&mut renderer, Water, &[probe], &[], Settled);
    let neither = at_m(&mut renderer);
    assert!(
        differing(&neither, &water_only) > 0,
        "the water's slot shows"
    );

    scene.reside_as(&mut renderer, Water, &[], &[probe], play(T0));
    let water_faded_in = at_m(&mut renderer);
    assert_identical(
        &water_faded_in,
        &water_only,
        "water reflects from its own install; the floor draws unbound",
    );
    scene.reside_as(&mut renderer, World, &[], &[probe], play(m));
    let world_install_frame = at_m(&mut renderer);
    assert_identical(
        &world_install_frame,
        &water_only,
        "the world install starts at 0 and leaves water's weight unchanged",
    );
    let both = at_m_full(&mut renderer);
    assert_identical(&both, &all_settled, "each class at full weight");
}

/// `scene` with its section's reflection distance at `distance` metres.
fn at_distance(scene: &Scene, distance: f32) -> Scene {
    let mut scene = scene.clone();
    scene.section.reflection_distance = distance;
    scene
}

fn without_world_bindings(section: &ReflectionProbesSection) -> ReflectionProbesSection {
    ReflectionProbesSection {
        world_bindings: Vec::new(),
        ..section.clone()
    }
}

// Weight half: the room's glossy faces lie 1.5 to 8 m from the eye.
// At the section's own 24 m every one is before the band and draws as at
// 10 km; at 0.5 m every one is past it and draws exactly as an unbound face,
// probe term and floor layer alike, while the water, which has no reflection
// distance, draws unchanged; at 8 m the band (6 to 8 m) crosses the room and
// its fragments draw between. Each section draws at its own distance.
#[test]
fn the_glossy_stack_fades_by_the_sections_reflection_distance_and_water_never_does() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = Scene::mixed(128);
    let draw = |renderer: &mut Renderer, scene: &Scene, view: View| {
        scene.install(renderer, &SOFT);
        frame_at_time(renderer, view, T0)
    };
    let mut unbound = scene.clone();
    unbound.section = without_world_bindings(&scene.section);
    install_warm(&mut renderer, &scene);
    for (case, view) in [("room", room_view()), ("floor", room_floor_view())] {
        let ruled = draw(&mut renderer, &scene, view);
        let far = draw(&mut renderer, &at_distance(&scene, 1.0e4), view);
        assert_identical(&ruled, &far, &format!("{case}: before the band"));
        let past = draw(&mut renderer, &at_distance(&scene, 0.5), view);
        let unbound = draw(&mut renderer, &unbound, view);
        assert_identical(
            &past,
            &unbound,
            &format!("{case}: past the distance, glossy unbound and water unchanged"),
        );
        assert!(
            differing(&ruled, &past) > 0,
            "{case}: the glossy stack shows"
        );
        let banded = draw(&mut renderer, &at_distance(&scene, 8.0), view);
        assert_between(&past, &banded, &ruled, &format!("{case}: across the band"));
        eprintln!(
            "[reflection distance] {case}: {} pixels inside the 6-8 m band",
            differing(&banded, &ruled)
        );
    }
}
