// GPU proofs of the sky sweep: the shader against its CPU reference, skipping, and what a level's sky holds.
// See: context/lib/testing_guide.md §3

use glam::{UVec2, Vec3};
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::level_load_cost::{
    LevelLoad, LoadAssets, LoadTerm, ModelLoad, price_level_load,
};
use postretro_level_format::sky::SkySection;
use postretro_memory::RowState;
use postretro_render_cpu::sky::DrawnControls;
use postretro_render_cpu::sky::images::FORMATS;
use postretro_render_cpu::sky::test_fixtures::{
    MOMENTS, drifting_ends, every_rule, strike_over_clear_sky,
};

use super::SkyTargets;
use crate::indirect_draw_plan::IndirectDrawCommand;
use crate::render::Renderer;
use crate::render::fluid_reflection_frame_test_fixtures::{
    FRAME, View, pixels, read_back, read_scene, view_from,
};
use crate::render::fluid_reflection_sums_frame_test_fixtures::frame_at;
use crate::render::glossy_floor_frame_test_fixtures::{floor_frame, store_slack};
use crate::render::glossy_overlay_frame_test_fixtures::{floor_faces, renderer};
use crate::render::gpu_test_harness::live_label_bytes;
use crate::render::sky_frame_test_fixtures::{Scene, SkyReference, frame_bytes, ray_at, worn};

mod beside;

/// Ahead over the horizon, and behind and steeply up.
fn views() -> [View; 2] {
    let eye = Vec3::new(0.5, 1.5, 0.25);
    [
        view_from(eye, eye + Vec3::new(1.0, 2.6, 6.0)),
        view_from(eye, eye + Vec3::new(-2.0, 6.0, -5.0)),
    ]
}

fn install(renderer: &mut Renderer, sky: &SkySection) {
    let scene = Scene {
        sky: Some(sky),
        ..Scene::default()
    };
    scene.install(renderer);
}

/// Draws each view at each moment and holds every sky pixel to the reference.
fn matches_reference(
    renderer: &mut Renderer,
    sky: &SkySection,
    name: &str,
    moments: &[(&str, Vec<f32>)],
) {
    install(renderer, sky);
    let mut reference = SkyReference::new(sky);
    for (step, (moment, controls)) in moments.iter().enumerate() {
        renderer.set_sky_controls(controls);
        let seconds = step as f32 * 7.3;
        for (index, view) in views().into_iter().enumerate() {
            frame_at(renderer, view, seconds);
            let frame = reference.frame(view.eye, seconds, controls);
            let scene = read_scene(renderer);
            let label = format!("{name}, {moment}, view {index}");
            let seen = reference.agrees(&frame, view, &label, |at| Some(scene.colour_at(at)));
            assert!(seen > FRAME * FRAME / 2, "{label}: {seen} sky pixels");
        }
    }
}

/// Draws each view at each moment with and without skipping.
fn skips_nothing_that_shows(
    renderer: &mut Renderer,
    sky: &SkySection,
    name: &str,
    moments: &[(&str, Vec<f32>)],
) {
    install(renderer, sky);
    for (step, (moment, controls)) in moments.iter().enumerate() {
        renderer.set_sky_controls(controls);
        for view in views() {
            let seconds = step as f32 * 11.7;
            renderer.set_sky_skipping(true);
            let skipped = frame_bytes(renderer, view, seconds);
            renderer.set_sky_skipping(false);
            let whole = frame_bytes(renderer, view, seconds);
            assert!(skipped == whole, "{name}, {moment}: the frames differ");
        }
    }
}

fn moments() -> Vec<(&'static str, Vec<f32>)> {
    MOMENTS.map(|(name, held)| (name, held.to_vec())).into()
}

#[test]
fn sky_shader_matches_the_reference_for_every_rule_and_any_lean() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    // The tilted layer is one of the six; it leans three ways.
    for leans in [0.0, 130.0, 250.0] {
        let sky = worn(every_rule(leans).level());
        let name = format!("leaning to {leans}");
        matches_reference(&mut renderer, &sky, &name, &moments());
    }
}

// One end stands in the middle of the first view, the other beside the second.
#[test]
fn a_drifting_banks_thinned_ends_match_the_reference_with_skipping_and_without() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let sky = worn(drifting_ends().level());
    let start = SkyReference::new(&sky).start_values();
    let moments = [("at first", start.clone()), ("drifted", start)];
    matches_reference(&mut renderer, &sky, "thinned ends", &moments);
    skips_nothing_that_shows(&mut renderer, &sky, "thinned ends", &moments);
}

// The two views hold the horizon, where the sheets fade out, and the ring's
// seam, where its image wraps; the later moments have drifted.
#[test]
fn skipping_changes_no_byte_of_a_frame() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let sky = worn(every_rule(40.0).level());
    skips_nothing_that_shows(&mut renderer, &sky, "every rule", &moments());
    let sky = worn(strike_over_clear_sky().level());
    let striking = SkyReference::new(&sky).start_values();
    let moments = [("striking", striking), ("after", vec![0.0; 2])];
    skips_nothing_that_shows(&mut renderer, &sky, "a strike in clear sky", &moments);
}

/// The dev content's rooftop as its scripts and the level compiler make it.
#[test]
#[ignore = "requires POSTRETRO_SKY_PRL: a compiled dev map with a face in sky/rooftop"]
fn a_compiled_level_draws_as_the_reference_with_skipping_and_without() {
    let path = std::env::var("POSTRETRO_SKY_PRL").expect("set POSTRETRO_SKY_PRL");
    let world = postretro_level_loader::load_prl(&path).expect("the level loads");
    let mut sky = worn(world.sky.expect("the level has a sky"));
    // The fixture's faces stand round the origin, wherever the level's did.
    sky.skies[0].anchor = [0.0, 25.0, 0.0];
    let Some(mut renderer) = renderer() else {
        return;
    };
    let names: Vec<String> = sky.controls.iter().map(|held| held.name.clone()).collect();
    let rest = SkyReference::new(&sky).start_values();
    let held = |changes: &[(&str, f32)]| {
        let mut values = rest.clone();
        for (name, value) in changes {
            let at = names.iter().position(|held| held == name);
            values[at.unwrap_or_else(|| panic!("no control {name} in {names:?}"))] = *value;
        }
        values
    };
    let moments = [
        ("at rest", rest.clone()),
        ("mid blackout", held(&[("power", 0.5)])),
        (
            "mid collapse",
            held(&[("tower", 0.5), ("dust", 0.6), ("clouds", 0.75)]),
        ),
        ("mid strike", held(&[("strike", 0.25)])),
        (
            "a strike in clear sky",
            held(&[("clouds", 0.0), ("strike", 0.25), ("storm", 1.0)]),
        ),
    ];
    matches_reference(&mut renderer, &sky, "the compiled sky", &moments);
    skips_nothing_that_shows(&mut renderer, &sky, "the compiled sky", &moments);
}

#[test]
fn a_sky_face_looks_the_same_with_every_set_of_forward_targets() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let section = worn(every_rule(40.0).level());
    let view = views()[0];
    let inverse = view.view_proj.inverse();
    let in_sky = |pixel: &UVec2| ray_at(view, inverse, *pixel).is_some();
    install(&mut renderer, &section);
    frame_at(&mut renderer, view, 0.0);
    let alone = read_scene(&renderer);

    let glossy = Scene {
        sky: Some(&section),
        glossy: true,
        ..Scene::default()
    };
    glossy.install(&mut renderer);
    let frame = floor_frame(&mut renderer, view);
    assert!(frame.floor.is_some(), "the third target is drawn");
    for pixel in pixels().filter(in_sky) {
        let colour = alone.colour_at(pixel);
        assert_eq!(frame.colour(pixel), colour, "{pixel}");
        assert_eq!(frame.glossy.static_diffuse(pixel), Vec3::ZERO, "{pixel}");
        let free = frame.highlight_free(pixel);
        let slack = store_slack(&renderer, colour.max_element());
        assert!(
            (free - colour).abs().max_element() <= slack,
            "{pixel}: {free} for {colour}"
        );
    }

    // Two targets: glossy faces with no floor layer to read the third.
    renderer.set_reflection_quality(
        postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality::Low,
    );
    let frame = floor_frame(&mut renderer, view);
    assert!(frame.floor.is_none() && frame.glossy.static_diffuse.is_some());
    for pixel in pixels().filter(in_sky) {
        assert_eq!(frame.colour(pixel), alone.colour_at(pixel), "{pixel}");
    }
}

// The bytes an author painted, on the GPU, however the level stores them; and
// so the same frame.
#[test]
fn a_raw_and_a_zstd_build_upload_the_same_images_and_draw_the_same_frame() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let authored = every_rule(40.0);
    let expected = SkyReference::new(&authored.level()).images;
    let mut frames = Vec::new();
    for codec in [BlockCodec::Raw, BlockCodec::Zstd] {
        install(&mut renderer, &worn(authored.built_with(codec)));
        let level = renderer.level().sky.as_ref().expect("the level has a sky");
        for (texture, format) in level.images().iter().zip(FORMATS) {
            assert_eq!(texture.depth_or_array_layers(), 1);
            let size = format.texel_bytes() as u32;
            let held = read_back(&renderer, texture, size, wgpu::TextureAspect::All);
            assert!(held == expected.bytes(format), "{codec:?} {format:?}");
        }
        frames.push(views().map(|view| frame_bytes(&mut renderer, view, 3.1)));
    }
    assert!(frames[0] == frames[1]);
}

/// The slots each draw of the last frame covered.
fn drawn(renderer: &Renderer) -> Vec<Vec<u32>> {
    let cull = renderer
        .level()
        .compute_cull
        .as_ref()
        .expect("the level culls");
    let slot = |offset: u64| (offset / 20) as u32;
    cull.draw_trace
        .borrow()
        .iter()
        .map(|commands| {
            commands
                .iter()
                .flat_map(|command| match *command {
                    IndirectDrawCommand::BindMaterial(_) => 0..0,
                    IndirectDrawCommand::MultiDraw { byte_offset, count } => {
                        slot(byte_offset)..slot(byte_offset) + count
                    }
                    IndirectDrawCommand::Draw { byte_offset } => {
                        slot(byte_offset)..slot(byte_offset) + 1
                    }
                })
                .collect()
        })
        .collect()
}

/// The labels of what the device holds for a sky.
fn held_for_a_sky(renderer: &Renderer) -> Vec<String> {
    let rows = renderer.device.ledger().snapshot().rows;
    rows.into_iter()
        .filter(|row| row.state == RowState::Live)
        .filter_map(|row| row.row.label.as_deref().map(str::to_owned))
        .filter(|label| label.starts_with("Sky "))
        .collect()
}

#[test]
fn only_a_level_with_a_sky_builds_binds_holds_or_draws_one() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let view = views()[0];
    let built = |renderer: &Renderer| {
        let sky = &renderer.full().sky;
        [SkyTargets::One, SkyTargets::Two, SkyTargets::Three]
            .map(|targets| sky.for_targets(targets).is_some())
    };
    let bare = Scene::default();
    bare.install(&mut renderer);
    frame_at(&mut renderer, view, 0.0);
    assert!(renderer.level().sky.is_none());
    assert_eq!(built(&renderer), [false; 3]);
    assert_eq!(held_for_a_sky(&renderer), [""; 0]);
    // The pre-pass and forward's one sweep, each of every face.
    let all: Vec<u32> = (0..bare.faces().len() as u32).collect();
    assert_eq!(drawn(&renderer), [all.clone(), all.clone()]);

    install(&mut renderer, &worn(every_rule(0.0).level()));
    frame_at(&mut renderer, view, 0.0);
    assert_eq!(built(&renderer), [true, false, false]);
    // Three textures, the skip map and a record for each eye.
    assert_eq!(held_for_a_sky(&renderer).len(), 6);
    let (floor, sky) = all.split_at(floor_faces().len());
    assert_eq!(
        drawn(&renderer),
        [all.clone(), floor.to_vec(), sky.to_vec()]
    );

    // The next level has none: everything goes with the level that had it.
    bare.install(&mut renderer);
    assert_eq!(held_for_a_sky(&renderer), [""; 0]);
}

struct NoAssets;

impl LoadAssets for NoAssets {
    fn material_sidecar(&mut self, _: &[u8; 32]) -> Option<Vec<u8>> {
        None
    }

    fn model(&mut self, _: &str) -> Option<ModelLoad> {
        None
    }
}

// The fit guard prices a load by this figure before its sky exists.
#[test]
fn a_skys_textures_allocate_what_its_section_is_priced_at() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let section = worn(every_rule(0.0).level());
    install(&mut renderer, &section);
    let load = LevelLoad {
        sky: Some(&section),
        ..LevelLoad::default()
    };
    let level = renderer.level().id.lifetime();
    let blocks = ["Sky Colour Blocks", "Sky Normal Blocks", "Sky Order Blocks"];
    let held = live_label_bytes(&renderer.device, Some(level), &blocks);
    let price = price_level_load(&load, &mut NoAssets).bytes(LoadTerm::SkyImages);
    assert!(held > 0);
    assert_eq!(held, price);
}

/// Holds the last frame's sky pixels to `reference` at its own `controls`.
fn last_frame_is(renderer: &mut Renderer, sky: &SkySection, controls: &[f32], label: &str) {
    let view = views()[0];
    let mut reference = SkyReference::new(sky);
    frame_at(renderer, view, 3.1);
    let frame = reference.frame(view.eye, 3.1, controls);
    let scene = read_scene(renderer);
    reference.agrees(&frame, view, label, |at| Some(scene.colour_at(at)));
}

// Live preview's swap: the new sky draws, one sky's images are held, and a
// control the engine does not yet drive stands at its start.
#[test]
fn a_replaced_sky_draws_and_holds_one_skys_images() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let next = worn(every_rule(40.0).level());
    let start = SkyReference::new(&next).start_values();
    assert!(start.iter().any(|&value| value != 1.0), "{start:?}");

    Scene::default().install(&mut renderer);
    assert!(!renderer.replace_level_sky(&next), "a level with no sky");
    assert_eq!(held_for_a_sky(&renderer), [""; 0]);

    install(&mut renderer, &worn(strike_over_clear_sky().level()));
    frame_at(&mut renderer, views()[0], 0.0);
    assert!(renderer.replace_level_sky(&next));
    assert_eq!(held_for_a_sky(&renderer).len(), 6);
    // The engine's controls reach none of the new sky's.
    renderer.draw_sky_controls(&DrawnControls::standing_at(Vec::new()));
    last_frame_is(&mut renderer, &next, &start, "a replaced sky");
}

// WebGPU promises a stage 16 sampled textures and 8 storage buffers. The
// layouts are fixed, so what a level holds cannot raise what a sky binds.
#[test]
fn a_sky_binds_within_the_smallest_devices_limits() {
    let module = naga::front::wgsl::parse_str(super::SKY_SHADER_SOURCE).expect("the shader parses");
    let (mut textures, mut storage) = (0, 0);
    for (_, global) in module.global_variables.iter() {
        let image = matches!(module.types[global.ty].inner, naga::TypeInner::Image { .. });
        textures += u32::from(image);
        storage += u32::from(matches!(global.space, naga::AddressSpace::Storage { .. }));
    }
    assert!((1..=16).contains(&textures), "{textures} textures");
    assert!((1..=8).contains(&storage), "{storage} storage buffers");
}
