//! The install fade's CPU reference: its curve over frames, the pin-table
//! scenarios it carries (S3, S4, S6, S11, S14), the all-resident plan's
//! settled installs, and its composition with the stack's weight F on water
//! and glossy faces alike.
//! See: context/lib/rendering_pipeline.md §7.3a (Per-probe sums, Streaming)

use glam::{Vec3, Vec4};

use crate::fluid_surface::reflection::{FLUID_REFLECTION_NO_PROBE, reflection_layered_composite};
use crate::glossy_reflection::glossy_composite;
use crate::reflection_probe_pool::*;

/// A frame at 60 Hz.
const FRAME: f32 = 1.0 / 60.0;
/// A scene time whose sums with the duration stay exact in f32.
const T0: f32 = 10.0;

/// `probe`'s install fade at `time` in `map`.
fn fade(map: &ProbeSlotMap, probe: u32, time: f32) -> f32 {
    resolve_probe_fade(map.entries(), probe, time)
}

fn play(scene_time: f32) -> ProbeInstallMode {
    ProbeInstallMode::Play { scene_time }
}

// AC 21: a probe installed in play draws at weight 0 on its install frame,
// rises monotonically frame by frame at 60 Hz, spans several frames, reaches
// exactly 1 at the engine duration and never passes it.
#[test]
fn a_probe_installed_in_play_fades_from_zero_to_exactly_one_over_the_engine_duration() {
    let mut map = ProbeSlotMap::new(4, 2);
    map.plan(&[], &[3], play(T0));
    assert_eq!(fade(&map, 3, T0), 0.0, "weight 0 on the install frame");
    assert_eq!(fade(&map, 3, T0 + REFLECTION_PROBE_FADE_SECONDS), 1.0);
    assert_eq!(REFLECTION_PROBE_FADE_SECONDS, 0.25);

    let weights: Vec<f32> = (0..=30)
        .map(|frame| fade(&map, 3, T0 + frame as f32 * FRAME))
        .collect();
    assert!(
        weights.windows(2).all(|pair| pair[1] >= pair[0]),
        "monotone: {weights:?}"
    );
    assert!(weights.iter().all(|&weight| (0.0..=1.0).contains(&weight)));
    let partial = weights
        .iter()
        .filter(|&&weight| weight > 0.0 && weight < 1.0)
        .count();
    assert!(
        partial >= 10,
        "several frames at 60 Hz between 0 and 1: {partial}"
    );
    for later in [1.0, 60.0, 3600.0] {
        assert_eq!(fade(&map, 3, T0 + later), 1.0, "never above 1");
    }
    // Linear in the scene clock: half weight half way.
    assert!((fade(&map, 3, T0 + 0.125) - 0.5).abs() < 1.0e-5);
}

// S3: a probe evicted before full weight and installed again restarts at 0
// from its new install, whatever weight it had reached.
#[test]
fn a_reinstall_mid_fade_restarts_at_zero() {
    let mut map = ProbeSlotMap::new(4, 2);
    map.plan(&[], &[1], play(T0));
    let k = T0 + 0.1;
    assert!(fade(&map, 1, k) > 0.0);
    map.plan(&[1], &[], play(k));
    assert_eq!(fade(&map, 1, k), 0.0, "evicted: no stack at all");
    let m = T0 + 0.2;
    map.plan(&[], &[1], play(m));
    assert_eq!(fade(&map, 1, m), 0.0, "the reinstall starts again at 0");
    assert!(
        (fade(&map, 1, m + 0.1) - 0.4).abs() < 1.0e-5,
        "the fade runs from the reinstall, not the first install"
    );
    assert_eq!(fade(&map, 1, m + REFLECTION_PROBE_FADE_SECONDS), 1.0);
}

// S4 and S14: probes installed while settling draw at full weight on the
// reveal frame R; a probe installing in R's own drain, in play, draws at 0
// on R and fades in from there.
#[test]
fn settled_installs_draw_at_full_weight_on_the_reveal_frame_and_a_reveal_frame_install_fades() {
    let mut map = ProbeSlotMap::new(6, 4);
    // Settling frames before the reveal.
    map.plan(&[], &[0, 2], ProbeInstallMode::Settled);
    map.plan(&[], &[4], ProbeInstallMode::Settled);
    let reveal = T0;
    for probe in [0, 2, 4] {
        assert_eq!(fade(&map, probe, reveal), 1.0, "probe {probe} at R");
        assert_eq!(fade(&map, probe, 0.0), 1.0, "probe {probe} at scene time 0");
    }
    // Q installs in frame R's drain, in play.
    map.plan(&[], &[5], play(reveal));
    assert_eq!(fade(&map, 5, reveal), 0.0, "Q at weight 0 on R");
    assert!(fade(&map, 5, reveal + FRAME) > 0.0);
    assert_eq!(fade(&map, 5, reveal + REFLECTION_PROBE_FADE_SECONDS), 1.0);
}

// All-resident mode never fades: its plan installs every probe settled, so
// every entry draws at full weight from scene time 0 on.
#[test]
fn an_all_resident_install_never_fades() {
    let mut map = ProbeSlotMap::new(5, 5);
    map.plan(&[], &[0, 1, 2, 3, 4], ProbeInstallMode::Settled);
    for probe in 0..5 {
        for time in [0.0, FRAME, 1.0, 1.0e6] {
            assert_eq!(fade(&map, probe, time), 1.0, "probe {probe} at {time}");
        }
        assert_eq!(
            map.entries()[probe as usize].installed,
            PROBE_INSTALL_SETTLED_TIME
        );
    }
}

// A probe no slot holds, the no-probe id and an id past the map fade at 0:
// no stack, as unbound.
#[test]
fn a_probe_not_resident_has_no_stack() {
    let mut map = ProbeSlotMap::new(3, 1);
    map.plan(&[], &[0], ProbeInstallMode::Settled);
    assert_eq!(fade(&map, 1, T0), 0.0);
    assert_eq!(fade(&map, 7, T0), 0.0);
    assert_eq!(fade(&map, FLUID_REFLECTION_NO_PROBE, T0), 0.0);
}

// AC 20 (weight half), S11: a probe binding water and glossy faces holds a
// slot in each pool. Its water slot installs at N and its world slot later,
// at M: each fades from its own install, the world install leaves the water
// weight unchanged, and while only one is resident the other class resolves
// to no probe, drawing as unbound.
#[test]
fn a_mixed_probes_water_and_world_slots_fade_from_their_own_installs() {
    let probe = 2;
    let mut water = ProbeSlotMap::new(4, 2);
    let mut world = ProbeSlotMap::new(4, 3);
    let (n, m) = (T0, T0 + 0.4);
    water.plan(&[], &[probe], play(n));
    let at = |time: f32, water: &ProbeSlotMap, world: &ProbeSlotMap| {
        (fade(water, probe, time), fade(world, probe, time))
    };
    assert_eq!(at(n, &water, &world), (0.0, 0.0));
    assert_eq!(
        resolve_probe_slot(world.entries(), probe),
        FLUID_REFLECTION_NO_PROBE,
        "glossy faces draw unbound until M"
    );
    assert_ne!(
        resolve_probe_slot(water.entries(), probe),
        FLUID_REFLECTION_NO_PROBE
    );
    let before = at(n + 0.125, &water, &world);
    assert!(before.0 > 0.0 && before.0 < 1.0 && before.1 == 0.0);

    let water_at_m = fade(&water, probe, m);
    world.plan(&[], &[probe], play(m));
    assert_eq!(
        at(m, &water, &world),
        (water_at_m, 0.0),
        "the world install leaves water's weight unchanged and starts at 0"
    );
    let later = at(m + 0.125, &water, &world);
    assert_eq!(later.0, 1.0);
    assert!((later.1 - 0.5).abs() < 1.0e-5);
    assert_eq!(
        at(m + REFLECTION_PROBE_FADE_SECONDS, &water, &world),
        (1.0, 1.0)
    );
}

// The fade multiplies the stack's weight F: on water's layered composite the
// probe term, the screen-space layer and the planar fill (both ride `screen`)
// scale together, and at weight 0 only the surface is left. S6: the live
// ratio scales the capture alone, so a light switched mid-fade changes the
// reflection at once while the weight, and so the fade, stays where it was.
#[test]
fn the_install_fade_scales_waters_whole_stack_and_a_light_switch_shows_at_once() {
    let surface = Vec4::new(0.2, 0.3, 0.4, 0.6);
    let capture = Vec3::new(0.9, 0.7, 0.5);
    let screen = Vec4::new(0.3 * 0.5, 0.1 * 0.5, 0.2 * 0.5, 0.5);
    let fresnel = 0.6;
    let composite = |weight: f32, ratio: f32, screen: Vec4| {
        reflection_layered_composite(surface, capture * ratio, 0.8, screen, fresnel * weight)
    };
    // Weight 0 keeps the surface: no probe, SSR or planar contribution.
    for layer in [screen, Vec4::ZERO, Vec4::new(0.4, 0.4, 0.4, 1.0)] {
        let out = composite(0.0, 1.0, layer);
        assert_eq!(out.w, surface.w);
        assert!((out.truncate() - surface.truncate()).abs().max_element() < 1.0e-6);
    }
    // Coverage grows with the weight, the same whatever the capture.
    let half = composite(0.5, 1.0, screen);
    let full = composite(1.0, 1.0, screen);
    assert!(surface.w < half.w && half.w < full.w);
    // S6: mid-fade, a light switch (the ratio) changes the colour at once and
    // leaves the coverage, the weight, untouched.
    let switched = composite(0.5, 0.25, screen);
    assert_eq!(switched.w, half.w, "the fade does not read the light share");
    assert!((switched.truncate() - half.truncate()).abs().max_element() > 1.0e-3);
}

// The glossy overlay's composite under the stack weight: the probe term and
// the floor layer both scale with it, so at weight 0 the overlay adds exactly
// nothing and at weight w it adds w times the full addition (W below 1).
#[test]
fn the_install_fade_scales_a_glossy_faces_probe_term_and_floor_layer_together() {
    let static_diffuse = Vec3::new(0.3, 0.2, 0.1);
    let probe = Vec3::new(0.8, 0.6, 0.4);
    let colour = Vec3::new(0.9, 0.8, 0.7);
    let fresnel = 0.5;
    for screen in [Vec4::ZERO, Vec4::new(0.2, 0.15, 0.1, 0.4)] {
        let full = glossy_composite(static_diffuse, probe, 0.7, screen, fresnel, colour);
        assert_eq!(
            glossy_composite(static_diffuse, probe, 0.7, screen, 0.0, colour),
            Vec3::ZERO
        );
        for weight in [0.25, 0.5, 0.75] {
            let part =
                glossy_composite(static_diffuse, probe, 0.7, screen, fresnel * weight, colour);
            assert!(
                (part - full * weight).abs().max_element() < 1.0e-6,
                "{weight}"
            );
        }
    }
}
