// GPU proofs of the sky sweep: the shader against its CPU reference, skipping, and what else a sky changes.
// See: context/lib/testing_guide.md §3

use glam::{Mat4, UVec2, Vec2, Vec3};
use postretro_level_format::reflection_probes::ReflectionProbesSection;
use postretro_render_cpu::sky::description::SkyTexture;
use postretro_render_cpu::sky::reference::{Ray, shade};
use postretro_render_cpu::sky::source::rooftop;
use postretro_render_cpu::sky::test_fixtures::{MOMENTS, every_rule};
use postretro_render_cpu::sky::{LevelSky, PackedSky, SkyFrame, SkyMotion, SkyView};

use super::SkyTargets;
use crate::indirect_draw_plan::IndirectDrawCommand;
use crate::render::cutout_frame_test_fixtures::upright;
use crate::render::fluid_reflection_frame_test_fixtures::{
    FRAME, View, centre, read_back, read_scene, view_from,
};
use crate::render::fluid_reflection_sums_frame_test_fixtures::frame_at;
use crate::render::glossy_floor_frame_test_fixtures::{floor_frame, store_slack};
use crate::render::glossy_overlay_frame_test_fixtures::{
    FixtureFace, FloorMaterial, floor_faces, floor_probe, renderer, set_bucket_material, with_faces,
};
use crate::render::{LevelGeometry, LevelGeometryShStorage, Renderer};

/// The bucket the sky faces wear; the floor faces hold the two before it.
const SKY: u32 = 2;
/// How far ahead and behind the eye a sky face stands.
const WALL: f32 = 12.0;

/// The glossy proofs' floor between two tall sky faces.
fn faces() -> Vec<FixtureFace> {
    let mut faces = floor_faces();
    faces.extend([WALL, -WALL].map(|z| upright([-40.0, 40.0], [-10.0, 60.0], z, SKY)));
    faces
}

/// Ahead over the horizon, and behind and steeply up.
fn views() -> [View; 2] {
    let eye = Vec3::new(0.5, 1.5, 0.25);
    [
        view_from(eye, eye + Vec3::new(1.0, 2.6, 6.0)),
        view_from(eye, eye + Vec3::new(-2.0, 6.0, -5.0)),
    ]
}

fn install(renderer: &mut Renderer, sky: Option<&LevelSky>, glossy: bool) {
    renderer.release_level_resources();
    let probes: ReflectionProbesSection = floor_probe(true);
    let bound = glossy.then_some(&probes);
    with_faces(&faces(), bound, None, |geometry| {
        renderer
            .install_level_geometry(
                &LevelGeometry {
                    sky,
                    sh_storage: LevelGeometryShStorage::Legacy,
                    ..*geometry
                },
                Default::default(),
            )
            .expect("level resources install");
    });
    renderer.install_fluid_surfaces(&[], bound);
    set_bucket_material(renderer, 0, FloorMaterial::WHITE_SHARP, glossy);
    // Bright enough that any other sweep of a sky face would show.
    let loud = FloorMaterial {
        albedo: [255, 0, 255, 255],
        slot: [0, 127, 0, 255],
        glow: Some(([255; 4], 8.0)),
    };
    set_bucket_material(renderer, 1, loud, false);
    set_bucket_material(renderer, 2, loud, false);
}

fn worn(mut sky: LevelSky) -> LevelSky {
    sky.textures = vec![SkyTexture {
        texture: SKY,
        sky: 0,
    }];
    sky
}

fn example_sky() -> LevelSky {
    let skies =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/textures/skies");
    rooftop(&skies, Vec3::new(0.0, 25.0, 0.0), SKY).expect("the example sky's images decode")
}

/// The same sky, clock and controls as the renderer's, on the CPU.
struct Reference {
    level: LevelSky,
    packed: PackedSky,
    motion: SkyMotion,
}

impl Reference {
    fn new(level: &LevelSky) -> Self {
        Self {
            level: level.clone(),
            packed: PackedSky::new(level),
            motion: SkyMotion::default(),
        }
    }

    fn frame(&mut self, view: View, seconds: f64, controls: &[f32]) -> SkyFrame {
        self.motion.advance_to(seconds, &self.level, controls);
        SkyFrame::pack(
            &self.packed.plans[0],
            0,
            &self.motion,
            &SkyView {
                eye: view.eye,
                seconds,
                controls,
                plays: &vec![0; controls.len()],
                skipping: true,
            },
        )
    }

    fn colour(&self, frame: &SkyFrame, ray: &Ray) -> Vec3 {
        shade(&self.packed.images, &self.packed.skip, frame, ray)
    }
}

/// The way from the eye to the sky face behind frame point `at`, or `None`
/// where the floor or no face is.
fn way_to_wall(view: View, inverse: Mat4, at: Vec2) -> Option<Vec3> {
    let ndc = Vec2::new(
        at.x / FRAME as f32 * 2.0 - 1.0,
        1.0 - at.y / FRAME as f32 * 2.0,
    );
    let way = inverse.project_point3(ndc.extend(1.0)) - view.eye;
    let reach = (WALL * way.z.signum() - view.eye.z) / way.z;
    let point = view.eye + way * reach;
    let on_wall = reach > 0.0 && point.x.abs() < 39.0 && (0.5..59.0).contains(&point.y);
    on_wall.then_some(way * reach)
}

/// What `pixel` sees: the shader's derivatives are its quad's differences.
fn ray_at(view: View, inverse: Mat4, pixel: UVec2) -> Option<Ray> {
    let way = |pixel: UVec2| way_to_wall(view, inverse, centre(pixel));
    let quad = pixel / 2 * 2;
    Some(Ray {
        way: way(pixel)?,
        right: way(UVec2::new(quad.x + 1, pixel.y))? - way(UVec2::new(quad.x, pixel.y))?,
        down: way(UVec2::new(pixel.x, quad.y + 1))? - way(UVec2::new(pixel.x, quad.y))?,
    })
}

fn pixels() -> impl Iterator<Item = UVec2> {
    (0..FRAME).flat_map(|y| (0..FRAME).map(move |x| UVec2::new(x, y)))
}

/// Compares every sky pixel of the frame now on `renderer` with the CPU's.
fn agrees(renderer: &Renderer, reference: &Reference, frame: &SkyFrame, view: View, label: &str) {
    let drawn = read_scene(renderer);
    let inverse = view.view_proj.inverse();
    let (mut seen, mut off, mut worst) = (0, 0, 0.0_f32);
    for pixel in pixels() {
        let Some(ray) = ray_at(view, inverse, pixel) else {
            continue;
        };
        let expected = reference.colour(frame, &ray);
        let gap = (drawn.colour_at(pixel) - expected).abs().max_element();
        seen += 1;
        worst = worst.max(gap);
        off += u32::from(gap > 0.01 + 0.01 * expected.max_element());
    }
    assert!(seen > FRAME * FRAME / 2, "{label}: {seen} sky pixels");
    // A rounding step can put a pixel on the other side of a texel's edge.
    assert!(
        off * 100 <= seen,
        "{label}: {off} of {seen} pixels off, by up to {worst}"
    );
}

#[test]
fn sky_shader_matches_the_reference_for_every_rule_and_any_lean() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    // The tilted layer is one of the six; it leans three ways.
    for leans in [0.0, 130.0, 250.0] {
        let sky = worn(every_rule(leans));
        install(&mut renderer, Some(&sky), false);
        let mut reference = Reference::new(&sky);
        for (step, (moment, controls)) in MOMENTS.iter().enumerate() {
            renderer.set_sky_controls(controls);
            let seconds = step as f32 * 7.3;
            for (index, view) in views().into_iter().enumerate() {
                frame_at(&mut renderer, view, seconds);
                let frame = reference.frame(view, f64::from(seconds), controls);
                let label = format!("{moment}, leaning to {leans}, view {index}");
                agrees(&renderer, &reference, &frame, view, &label);
            }
        }
    }
}

#[test]
fn sky_shader_matches_the_reference_on_the_example_sky() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let sky = example_sky();
    install(&mut renderer, Some(&sky), false);
    let mut reference = Reference::new(&sky);
    for (label, controls) in [
        ("at rest", [1.0, 1.0, 1.0, 0.0, 0.0, 0.0]),
        ("mid collapse", [1.0, 0.7, 0.5, 0.6, 0.2, 0.0]),
    ] {
        renderer.set_sky_controls(&controls);
        for view in views() {
            frame_at(&mut renderer, view, 0.0);
            let frame = reference.frame(view, 0.0, &controls);
            agrees(&renderer, &reference, &frame, view, label);
        }
    }
}

/// The scene colour's own bytes.
fn frame_bytes(renderer: &mut Renderer, view: View, seconds: f32) -> Vec<u8> {
    frame_at(renderer, view, seconds);
    let texture = renderer
        .full()
        .screen_effects
        .scene_color_view()
        .texture()
        .clone();
    read_back(renderer, &texture, 8, wgpu::TextureAspect::All)
}

#[test]
fn skipping_changes_no_byte_of_a_frame() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let every: Vec<Vec<f32>> = MOMENTS.iter().map(|(_, held)| held.to_vec()).collect();
    let rooftop: Vec<Vec<f32>> = [
        [1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        [1.0, 0.7, 0.5, 0.6, 0.0, 0.0],
        [0.5, 0.0, 0.0, 0.0, 0.25, 1.0],
    ]
    .map(|held| held.to_vec())
    .into();
    for (name, sky, moments) in [
        (
            "every rule, one layer tilted",
            worn(every_rule(40.0)),
            every,
        ),
        ("the example", example_sky(), rooftop),
    ] {
        install(&mut renderer, Some(&sky), false);
        for (step, controls) in moments.iter().enumerate() {
            renderer.set_sky_controls(controls);
            for view in views() {
                let seconds = step as f32 * 11.7;
                renderer.set_sky_skipping(true);
                let skipped = frame_bytes(&mut renderer, view, seconds);
                renderer.set_sky_skipping(false);
                let whole = frame_bytes(&mut renderer, view, seconds);
                assert!(skipped == whole, "{name}, {controls:?}: the frames differ");
            }
        }
    }
}

#[test]
fn a_sky_face_looks_the_same_with_every_set_of_forward_targets() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let sky = worn(every_rule(40.0));
    let view = views()[0];
    let inverse = view.view_proj.inverse();
    install(&mut renderer, Some(&sky), false);
    frame_at(&mut renderer, view, 0.0);
    let alone = read_scene(&renderer);

    install(&mut renderer, Some(&sky), true);
    let frame = floor_frame(&mut renderer, view);
    assert!(frame.floor.is_some(), "the third target is drawn");
    for pixel in pixels().filter(|&pixel| ray_at(view, inverse, pixel).is_some()) {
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
    for pixel in pixels().filter(|&pixel| ray_at(view, inverse, pixel).is_some()) {
        assert_eq!(frame.colour(pixel), alone.colour_at(pixel), "{pixel}");
    }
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

#[test]
fn only_a_level_with_a_sky_builds_binds_or_draws_one() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let view = views()[0];
    let built = |renderer: &Renderer| {
        let sky = &renderer.full().sky;
        [SkyTargets::One, SkyTargets::Two, SkyTargets::Three]
            .map(|targets| sky.for_targets(targets).is_some())
    };
    install(&mut renderer, None, false);
    frame_at(&mut renderer, view, 0.0);
    assert!(renderer.level().sky.is_none());
    assert_eq!(built(&renderer), [false; 3]);
    // The pre-pass and forward's one sweep, each of every face.
    let all: Vec<u32> = (0..faces().len() as u32).collect();
    assert_eq!(drawn(&renderer), [all.clone(), all.clone()]);

    install(&mut renderer, Some(&worn(every_rule(0.0))), false);
    frame_at(&mut renderer, view, 0.0);
    assert_eq!(built(&renderer), [true, false, false]);
    let (floor, sky) = all.split_at(floor_faces().len());
    assert_eq!(
        drawn(&renderer),
        [all.clone(), floor.to_vec(), sky.to_vec()]
    );
}
