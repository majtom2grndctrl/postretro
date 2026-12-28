// GPU proofs of how direct light lands on a sprite: which way an additive one
// glows, where a cutout one glints, and which lights may turn either.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.4

use glam::Vec3;
use postretro_foundation::ParticleBlend;
use postretro_level_loader::{LightType, MapLight, ShadowType};
use postretro_render_cpu::smoke::SpriteInstance;

use super::Renderer;
use super::cutout_frame_test_fixtures::{SceneTexels, pixel_at};
use super::cutout_sprite_frame_test::{CHIP_SIZE, frame_with_sprites};
use super::fluid_baked_frame_test_fixtures::dynamic_directional;
use super::fluid_reflection_frame_test_fixtures::{FRAME, View, view_from};
use super::glossy_overlay_frame_test_fixtures::renderer;
use super::gpu_test_harness::{NamedCase, named_cases};
use super::sprite_light_frame_test_fixtures::{BakedLight, DIRECT, Sheet, install};

/// Metres from the eye to the sprite, and from the sprite to a light.
const EYE: f32 = 4.0;
const LIGHT: f32 = 6.0;

/// A dark, empty level's sprites, each lit by the lights a proof installs.
struct Stage {
    renderer: Renderer,
}

impl Stage {
    fn new() -> Option<Self> {
        let mut renderer = renderer()?;
        renderer.set_ambient_floor(0.0);
        Some(Self { renderer })
    }

    fn frame(&mut self, view: View, blend: ParticleBlend, sprite: SpriteInstance) -> SceneTexels {
        frame_with_sprites(&mut self.renderer, view, blend, &[sprite]).0
    }

    /// The middle of a sprite at the origin, seen from `side` of it.
    fn drawn(&mut self, side: Vec3, blend: ParticleBlend, sprite: SpriteInstance) -> Vec3 {
        let view = seen_from(side);
        let scene = self.frame(view, blend, sprite);
        scene.at(pixel_at(view, sprite.position, FRAME)).truncate()
    }
}

/// The view of the origin from [`EYE`] metres to `side`.
fn seen_from(side: Vec3) -> View {
    view_from(side.normalize() * EYE, Vec3::ZERO)
}

/// Near the left (-1) or right (1) edge of a sprite at the origin.
fn edge(scene: &SceneTexels, view: View, side: f32) -> Vec3 {
    let right = Vec3::Y.cross(view.eye.normalize());
    let point = right * (side * CHIP_SIZE * 0.375);
    scene.at(pixel_at(view, point, FRAME)).truncate()
}

fn sprite(scatter_bias: f32) -> SpriteInstance {
    SpriteInstance {
        scatter_bias,
        ..SpriteInstance::plain(Vec3::ZERO, CHIP_SIZE)
    }
}

/// A white static light, bright past every sprite here.
fn point(origin: Vec3) -> MapLight {
    MapLight {
        origin: origin.as_dvec3().to_array(),
        light_type: LightType::Point,
        falloff_range: 40.0,
        is_dynamic: false,
        ..dynamic_directional(Vec3::ONE, Vec3::NEG_Y)
    }
}

/// Fog's phase function over its value at no bias, for a light `cos` off the
/// eye's own direction.
fn relative_phase(cos: f32, scatter_bias: f32) -> f32 {
    let g = scatter_bias / 100.0 * 0.9;
    (1.0 - g * g) / (1.0 + g * g - 2.0 * g * cos).powf(1.5)
}

#[track_caller]
fn assert_near(drawn: Vec3, expected: Vec3, what: &str) {
    let allowed = 0.01 * expected.max_element().max(DIRECT);
    assert!(
        (drawn - expected).abs().max_element() < allowed,
        "{what}: {drawn}, not {expected}"
    );
}

/// The light a runtime point light [`LIGHT`] metres off gives with no phase.
fn runtime_flat(light: &MapLight) -> f32 {
    match light.light_type {
        LightType::Directional => 1.0,
        _ => 1.0 - LIGHT / light.falloff_range,
    }
}

/// Every case, on one renderer: each installs the whole level it draws.
#[test]
fn direct_light_shapes_a_sprites_glow_and_glint() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let cases: [NamedCase<Stage>; 7] = named_cases![
        additive_sprite_glows_between_the_eye_and_a_light_baked_or_runtime,
        directional_glow_follows_the_light_direction_wherever_its_entity_stands,
        sprite_the_bake_leaves_dark_neither_glows_nor_glints,
        glow_turns_to_one_animated_light_as_the_other_goes_dark,
        sdf_shadowed_light_neither_lights_a_sprite_nor_turns_its_glow_or_glint,
        cutout_glint_follows_the_eye_and_needs_a_normal_map,
        sprite_color_tints_its_glow_and_glint_and_emissive_adds_to_them,
    ];
    for (name, case) in cases {
        eprintln!("case: {name}");
        case(&mut stage);
        stage.renderer.release_level_resources();
    }
}

fn additive_sprite_glows_between_the_eye_and_a_light_baked_or_runtime(stage: &mut Stage) {
    for is_dynamic in [false, true] {
        let light = MapLight {
            is_dynamic,
            ..point(Vec3::Z * LIGHT)
        };
        let (flat, baked) = if is_dynamic {
            (runtime_flat(&light), BakedLight::NONE)
        } else {
            (DIRECT, BakedLight::EVEN)
        };
        install(&mut stage.renderer, &[light], baked, Sheet::Plain);
        for bias in [0.0, 60.0] {
            for (side, cos) in [(Vec3::NEG_Z, 1.0), (Vec3::Z, -1.0)] {
                let drawn = stage.drawn(side, ParticleBlend::Additive, sprite(bias));
                let expected = Vec3::splat(flat * relative_phase(cos, bias));
                let what = format!("runtime {is_dynamic}, bias {bias}, from {side}");
                assert_near(drawn, expected, &what);
            }
        }
    }
}

fn directional_glow_follows_the_light_direction_wherever_its_entity_stands(stage: &mut Stage) {
    for is_dynamic in [false, true] {
        for origin in [Vec3::new(-20.0, 3.0, -10.0), Vec3::new(5.0, 0.0, 30.0)] {
            // Shines along -Z, so its light comes from +Z.
            let sun = MapLight {
                origin: origin.as_dvec3().to_array(),
                is_dynamic,
                ..dynamic_directional(Vec3::ONE, Vec3::NEG_Z)
            };
            let (flat, baked) = if is_dynamic {
                (runtime_flat(&sun), BakedLight::NONE)
            } else {
                (DIRECT, BakedLight::EVEN)
            };
            install(&mut stage.renderer, &[sun], baked, Sheet::Plain);
            for (side, cos) in [(Vec3::NEG_Z, 1.0), (Vec3::Z, -1.0)] {
                let drawn = stage.drawn(side, ParticleBlend::Additive, sprite(60.0));
                let expected = Vec3::splat(flat * relative_phase(cos, 60.0));
                let what = format!("runtime {is_dynamic}, at {origin}, from {side}");
                assert_near(drawn, expected, &what);
            }
        }
    }
}

// The light list still names the light: only the bake knows of the wall.
fn sprite_the_bake_leaves_dark_neither_glows_nor_glints(stage: &mut Stage) {
    let view = seen_from(Vec3::NEG_Z);
    // Each light is placed where a leak would show most: beyond an additive
    // sprite, on the eye's side of a cutout one.
    for (blend, light) in [
        (ParticleBlend::Additive, Vec3::Z),
        (ParticleBlend::Cutout, Vec3::NEG_Z),
    ] {
        install(
            &mut stage.renderer,
            &[point(light * LIGHT)],
            BakedLight::WALLED,
            Sheet::Domed,
        );
        let mut middle = |x: f32| {
            let at = Vec3::X * x;
            let sprite = SpriteInstance {
                position: at,
                ..sprite(100.0)
            };
            let scene = stage.frame(view, blend, sprite);
            scene.at(pixel_at(view, at, FRAME)).truncate()
        };
        let lit = middle(-1.0).min_element();
        assert!(lit > DIRECT * 1.3, "{blend:?} in the light: {lit}");
        let dark = middle(1.0).max_element();
        assert!(dark < 1.0e-3, "{blend:?} behind the wall: {dark}");
    }
}

// Two animated lights stand on opposite sides of the sprite, the first beyond
// it and the second behind the eye. Each frame's light is divided by how much
// of it there is, which leaves only where it comes from.
fn glow_turns_to_one_animated_light_as_the_other_goes_dark(stage: &mut Stage) {
    let lights = [(Vec3::Z, 0), (Vec3::NEG_Z, 1)].map(|(side, slot)| MapLight {
        animated_slot: Some(slot),
        ..point(side * LIGHT)
    });
    let mut glow = |live: [f32; 2]| {
        install(
            &mut stage.renderer,
            &lights,
            BakedLight::animated(&live),
            Sheet::Plain,
        );
        let drawn = stage.drawn(Vec3::NEG_Z, ParticleBlend::Additive, sprite(60.0));
        drawn.x / (DIRECT * (live[0] + live[1]))
    };
    let both = glow([1.0, 1.0]);
    assert!((both - 1.0).abs() < 0.01, "neither side wins: {both}");
    let [beyond, beyond_alone] = [[1.0, 0.25], [1.0, 0.0]].map(&mut glow);
    let expected = relative_phase(1.0, 60.0);
    assert!(
        1.0 < beyond && beyond < beyond_alone && (beyond_alone / expected - 1.0).abs() < 0.01,
        "toward the one beyond: {beyond}, {beyond_alone}, not {expected}"
    );
    let [behind, behind_alone] = [[0.25, 1.0], [0.0, 1.0]].map(&mut glow);
    let expected = relative_phase(-1.0, 60.0);
    assert!(
        1.0 > behind && behind > behind_alone && (behind_alone / expected - 1.0).abs() < 0.05,
        "toward the one behind the eye: {behind}, {behind_alone}, not {expected}"
    );
}

fn sdf_shadowed_light_neither_lights_a_sprite_nor_turns_its_glow_or_glint(stage: &mut Stage) {
    let baked = point(Vec3::NEG_Z * LIGHT);
    let beside = |shadow_type| MapLight {
        intensity: 20.0,
        shadow_type,
        ..point(Vec3::X * LIGHT)
    };
    let view = seen_from(Vec3::NEG_Z);
    let mut drawn = |lights: &[MapLight], from: BakedLight<'_>| {
        install(&mut stage.renderer, lights, from, Sheet::Domed);
        [ParticleBlend::Additive, ParticleBlend::Cutout].map(|blend| {
            let scene = stage.frame(view, blend, sprite(60.0));
            [-1.0, 1.0].map(|side| edge(&scene, view, side))
        })
    };
    let alone = drawn(std::slice::from_ref(&baked), BakedLight::EVEN);
    let with_sdf = drawn(&[baked.clone(), beside(ShadowType::Sdf)], BakedLight::EVEN);
    assert_eq!(with_sdf, alone, "a baked light keeps its glow and glint");
    // The same light in the bake turns both, so the frame would show it.
    let with_baked = drawn(
        &[baked, beside(ShadowType::StaticLightMap)],
        BakedLight::EVEN,
    );
    for (blend, (turned, alone)) in with_baked.iter().zip(&alone).enumerate() {
        let gap = (turned[0] - alone[0])
            .abs()
            .max((turned[1] - alone[1]).abs())
            .max_element();
        assert!(gap > DIRECT * 0.1, "blend {blend} turns: {gap}");
    }
    let sdf_alone = drawn(&[beside(ShadowType::Sdf)], BakedLight::NONE);
    assert_eq!(sdf_alone, [[Vec3::ZERO; 2]; 2], "it lights no sprite");
}

// The sheet's normals lean out from its middle column, as a pillar's do, so its
// highlight stands on the side that faces the light.
fn cutout_glint_follows_the_eye_and_needs_a_normal_map(stage: &mut Stage) {
    let light = [point(Vec3::NEG_Z * LIGHT)];
    let flat = Vec3::splat(DIRECT);
    for sheet in [Sheet::Domed, Sheet::Plain] {
        install(&mut stage.renderer, &light, BakedLight::EVEN, sheet);
        // Sixty degrees to either side of the light.
        for (side, x) in [(1.0, 3.0_f32.sqrt()), (-1.0, -(3.0_f32.sqrt()))] {
            let view = seen_from(Vec3::new(x, 0.0, -1.0));
            for blend in [ParticleBlend::Additive, ParticleBlend::Cutout] {
                let what = format!("{sheet:?} {blend:?} from {side}");
                let scene = stage.frame(view, blend, sprite(0.0));
                let [toward, away] = [side, -side].map(|side| edge(&scene, view, side));
                assert_near(away, flat, &what);
                if sheet == Sheet::Domed && blend == ParticleBlend::Cutout {
                    let glint = toward.min_element();
                    assert!(glint > DIRECT * 1.5, "{what} glints: {glint}");
                } else {
                    assert_near(toward, flat, &what);
                }
            }
        }
    }
}

fn sprite_color_tints_its_glow_and_glint_and_emissive_adds_to_them(stage: &mut Stage) {
    let color = [1.0, 0.25, 0.0];
    for (blend, light) in [
        (ParticleBlend::Additive, Vec3::Z),
        (ParticleBlend::Cutout, Vec3::NEG_Z),
    ] {
        install(
            &mut stage.renderer,
            &[point(light * LIGHT)],
            BakedLight::EVEN,
            Sheet::Domed,
        );
        let white = stage.drawn(Vec3::NEG_Z, blend, sprite(60.0));
        assert!(white.min_element() > DIRECT * 1.3, "{blend:?}: {white}");
        for emissive in [0.0, 0.5] {
            let tinted = SpriteInstance {
                color,
                emissive,
                ..sprite(60.0)
            };
            let drawn = stage.drawn(Vec3::NEG_Z, blend, tinted);
            let expected = (white + emissive) * Vec3::from(color);
            assert_near(drawn, expected, &format!("{blend:?}, emissive {emissive}"));
        }
    }
}
