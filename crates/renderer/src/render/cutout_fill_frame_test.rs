// GPU proofs for the cutout fill: a far grate's holes draw shut where its walls
// close them, in every pass that draws a cutout, and nowhere else.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.2, §7.3

use glam::Vec3;
use postretro_level_format::surface_class::TextureSurface;
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::surface_depth::{CutoutHoles, SurfaceDepthQuality};
use postretro_render_data::material::Material;

use super::Renderer;
use super::cutout_frame_test_fixtures::{
    CUTOUT, SceneTexels, Worn, colour_gap, dump_scene, install, level, plain, scene_texels,
    set_surface, upright,
};
use super::fluid_reflection_frame_test_fixtures::{View, view_from};
use super::glossy_overlay_frame_test_fixtures::{FixtureFace, floor_probe, renderer};
use super::glossy_overlay_room_frame_test_fixtures::RoomMaterial;

/// The playtest grate: bars three texels wide around holes of five. Three
/// terraces round its bars to a third above the plane; its holes are cut to the
/// floor. At its full depth, a ray more than 53° off square cannot pass.
fn on_bar(x: u32, y: u32) -> bool {
    x % 8 < 3 || y % 8 < 3
}

/// Bars and holes in one grey, so only relief and light tell filled pixels
/// apart, under a slot no reflection opts in.
pub(super) const FAR: RoomMaterial = RoomMaterial {
    size: 160,
    albedo: |x, y| [180, 180, 180, if on_bar(x, y) { 255 } else { 0 }],
    slot: |x, y| [0, if on_bar(x, y) { 84 } else { 255 }, 0, 255],
    glow: None,
    material: Material::Grate,
};
/// The same grate at a fifth of the texels, so from [`EYE_METERS`] its pixels
/// hold between two and four: the fill still blending in.
const NEARER: RoomMaterial = RoomMaterial { size: 32, ..FAR };
/// [`FAR`] with no height: a fence no wall closes.
const FENCE: RoomMaterial = RoomMaterial {
    slot: |_, _| [0, 127, 0, 255],
    ..FAR
};
/// [`FAR`] under a mirror's slot.
const MIRROR: RoomMaterial = RoomMaterial {
    slot: |x, y| [255, if on_bar(x, y) { 84 } else { 255 }, 255, 254],
    ..FAR
};
/// [`FAR`] with one bar texel sunk to the holes' floor: the same relief, but the
/// load can prove no travel closes a hole of it, so it never fills.
const UNPROVEN: RoomMaterial = RoomMaterial {
    slot: |x, y| [0, unproven_height(x, y), 0, 255],
    ..FAR
};
/// [`UNPROVEN`] under a mirror's slot.
const UNPROVEN_MIRROR: RoomMaterial = RoomMaterial {
    slot: |x, y| [255, unproven_height(x, y), 255, 254],
    ..FAR
};

fn unproven_height(x: u32, y: u32) -> u8 {
    if on_bar(x, y) && (x, y) != (0, 0) {
        84
    } else {
        255
    }
}

/// Far enough that a pixel spans the grates' texels as their notes say.
const EYE_METERS: f32 = 6.0;
const CENTRE: Vec3 = Vec3::new(0.0, 0.0, 4.0);

pub(super) const BLUE: Worn = plain(|_, _| [30, 40, 200, 255]);

/// An upright grate `side` metres wide about [`CENTRE`], a blue wall behind it,
/// and the eye `degrees` off square to it.
pub(super) fn wall_grate(side: f32, degrees: f32) -> Scene {
    let half = [-side / 2.0, side / 2.0];
    let (sin, cos) = degrees.to_radians().sin_cos();
    Scene {
        grate: upright(half, half, CENTRE.z, 0),
        behind: upright([-30.0, 30.0], [-30.0, 30.0], 8.0, 0),
        view: view_from(CENTRE - EYE_METERS * Vec3::new(sin, 0.0, cos), CENTRE),
    }
}

/// The same grate laid flat, a blue floor under it.
fn floor_grate(side: f32, degrees: f32) -> Scene {
    let (low, high) = (-side / 2.0, side / 2.0);
    let (sin, cos) = degrees.to_radians().sin_cos();
    Scene {
        grate: level([low, high], [CENTRE.z + low, CENTRE.z + high], CENTRE.y, 0),
        behind: level([-30.0, 30.0], [-30.0, 30.0], -3.0, 0),
        view: view_from(CENTRE + EYE_METERS * Vec3::new(0.0, cos, -sin), CENTRE),
    }
}

pub(super) struct Scene {
    pub grate: FixtureFace,
    pub behind: FixtureFace,
    pub view: View,
}

/// Which of a scene's surfaces reflect, so which passes draw its grate.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Glossy {
    Nothing,
    Behind,
    Grate,
}

/// A scene's frame without its grate, and which pixels the grate covers.
struct Bare {
    open: SceneTexels,
    covered: Vec<bool>,
}

impl Bare {
    fn grate_texels(&self) -> usize {
        self.covered.iter().filter(|covered| **covered).count()
    }

    /// The share of the grate's pixels in `frame` that show what is behind it.
    fn open_share(&self, frame: &SceneTexels) -> f32 {
        let open = frame
            .texels
            .iter()
            .zip(&self.open.texels)
            .zip(&self.covered)
            .filter(|((shown, open), covered)| **covered && colour_gap(**shown, **open) < 2.0e-3)
            .count();
        open as f32 / self.grate_texels() as f32
    }

    /// The share of the grate's pixels two frames colour differently.
    fn changed_share(&self, one: &SceneTexels, other: &SceneTexels) -> f32 {
        let changed = one
            .texels
            .iter()
            .zip(&other.texels)
            .zip(&self.covered)
            .filter(|((one, other), covered)| **covered && colour_gap(**one, **other) >= 2.0e-3)
            .count();
        changed as f32 / self.grate_texels() as f32
    }
}

/// Install `scene` with its grate wearing `material`, having drawn it bare and
/// with the grate opaque.
fn install_grate(
    renderer: &mut Renderer,
    scene: &Scene,
    material: RoomMaterial,
    glossy: Glossy,
) -> Bare {
    // A probe binds face 0, so what reflects takes the first bucket.
    let grate_first = glossy == Glossy::Grate;
    let (grate_bucket, behind_bucket) = if grate_first { (0, 1) } else { (1, 0) };
    let grate = FixtureFace {
        bucket: grate_bucket,
        ..scene.grate
    };
    let behind = FixtureFace {
        bucket: behind_bucket,
        ..scene.behind
    };
    let grate_worn = Worn {
        material,
        reflects: grate_first,
        surface: CUTOUT,
    };
    let behind_worn = Worn {
        reflects: glossy == Glossy::Behind,
        ..BLUE
    };
    let (faces, worn) = if grate_first {
        ([grate, behind], [grate_worn, behind_worn])
    } else {
        ([behind, grate], [behind_worn, grate_worn])
    };
    let bound = floor_probe(true);
    let unbound = floor_probe(false);
    let probes = |bound_face: bool| match glossy {
        Glossy::Nothing => None,
        _ if bound_face => Some(&bound),
        _ => Some(&unbound),
    };
    install(
        renderer,
        &[behind],
        &worn,
        probes(glossy == Glossy::Behind),
        &[],
    );
    let open = scene_texels(renderer, scene.view);
    install(renderer, &faces, &worn, probes(true), &[]);
    let bucket = grate_bucket as usize;
    set_surface(renderer, bucket, TextureSurface::Opaque);
    let solid = scene_texels(renderer, scene.view);
    set_surface(renderer, bucket, CUTOUT);
    let covered = solid
        .texels
        .iter()
        .zip(&open.texels)
        .map(|(solid, open)| colour_gap(*solid, *open) > 0.05)
        .collect();
    let bare = Bare { open, covered };
    let texels = bare.grate_texels();
    assert!(texels >= 60, "the grate covers {texels} pixels");
    bare
}

/// Set Surface Depth between two levels. On an installed one a change stages
/// uniform writes for the next frame, and a level may not unload on top of them;
/// the engine draws a frame between the two.
fn set_level_free_depth(renderer: &mut Renderer, quality: SurfaceDepthQuality) {
    renderer.release_level_resources();
    renderer.set_surface_depth(quality);
}

/// Every surface shows its texture's colour under full ambient light.
fn lit_renderer() -> Option<Renderer> {
    let mut renderer = renderer()?;
    renderer.set_ambient_floor(1.0);
    Some(renderer)
}

// The bug this fill is for: at 60° and past two texels a pixel, a march picks
// one texel by chance and the far wall flickers through a grate no ray passes.
// Off, the walls are gone and the same holes are open: the control.
#[test]
fn far_slanted_grate_shows_nothing_through_its_holes() {
    let Some(mut renderer) = lit_renderer() else {
        return;
    };
    for (name, material) in [("whole", FAR), ("blending", NEARER)] {
        for degrees in [60.0, 70.0] {
            for (shape, scene) in [
                ("wall", wall_grate(2.0, degrees)),
                ("floor", floor_grate(2.0, degrees)),
            ] {
                let label = format!("{shape}-{degrees}-{name}");
                set_level_free_depth(&mut renderer, SurfaceDepthQuality::On);
                let bare = install_grate(&mut renderer, &scene, material, Glossy::Nothing);
                let filled = scene_texels(&mut renderer, scene.view);
                dump_scene(&format!("fill-{label}"), &filled);
                assert_eq!(bare.open_share(&filled), 0.0, "{label}");

                renderer.set_surface_depth(SurfaceDepthQuality::Off);
                let off = bare.open_share(&scene_texels(&mut renderer, scene.view));
                assert!(off > 0.15, "{label}: Off leaves {off} open");
            }
        }
    }
    renderer.release_level_resources();
}

// Each sort of frame draws a cutout through its own forward form, and a glossy
// one through the overlay and the floor's march too. `frame_at` checks each for
// a validation error.
#[test]
fn far_slanted_grate_fills_in_every_reflecting_pass() {
    let Some(mut renderer) = lit_renderer() else {
        return;
    };
    for quality in [FluidReflectionQuality::Medium, FluidReflectionQuality::High] {
        renderer.set_reflection_quality(quality);
        for (glossy, material) in [(Glossy::Behind, FAR), (Glossy::Grate, MIRROR)] {
            for (shape, scene) in [
                ("wall", wall_grate(2.0, 60.0)),
                ("floor", floor_grate(2.0, 60.0)),
            ] {
                let label = format!("{quality:?}-{glossy:?}-{shape}");
                let bare = install_grate(&mut renderer, &scene, material, glossy);
                let filled = scene_texels(&mut renderer, scene.view);
                dump_scene(&format!("fill-{label}"), &filled);
                assert_eq!(bare.open_share(&filled), 0.0, "{label}");
            }
        }
    }
    renderer.release_level_resources();
}

// A whole fill is one shade over the grate and stays it as the eye moves: what
// is left to vary is how far down the slope strikes. The grate is one grey, so
// nothing here is the texture's.
#[test]
fn filled_grate_holds_one_shade_while_the_eye_moves() {
    let Some(mut renderer) = lit_renderer() else {
        return;
    };
    let scene = wall_grate(2.0, 60.0);
    let bare = install_grate(&mut renderer, &scene, FAR, Glossy::Nothing);
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    for step in 0..6 {
        // About a twentieth of a pixel a step.
        let aim = CENTRE + Vec3::new(0.0, step as f32 * 0.005, 0.0);
        let frame = scene_texels(&mut renderer, view_from(scene.view.eye, aim));
        // The edge pixels change hands as the view turns.
        for (at, texel) in frame.texels.iter().enumerate() {
            let side = (frame.texels.len() as f32).sqrt() as usize;
            let inside = [at.wrapping_sub(side), at.wrapping_sub(1), at + 1, at + side]
                .into_iter()
                .all(|near| bare.covered.get(near) == Some(&true));
            if bare.covered[at] && inside {
                low = low.min(texel.x);
                high = high.max(texel.x);
            }
        }
    }
    assert!(low > 0.0 && high - low < 0.05 * high, "{low} to {high}");
    renderer.release_level_resources();
}

// A cutout whose holes no wall is proven to close still keeps its walls as far
// off as any other, in every pass that draws it: at 40°, where nothing fills, it
// draws as the grate it copies. A solid's fade would have flattened it most of
// the way at the nearer size and wholly at the farther, which is Off's frame.
#[test]
fn unproven_grate_keeps_its_relief_as_far_as_one_that_closes() {
    let Some(mut renderer) = lit_renderer() else {
        return;
    };
    renderer.set_reflection_quality(FluidReflectionQuality::High);
    for (glossy, closing, unproven) in [
        (Glossy::Nothing, FAR, UNPROVEN),
        (Glossy::Behind, FAR, UNPROVEN),
        (Glossy::Grate, MIRROR, UNPROVEN_MIRROR),
    ] {
        // About 1.7 and 3.4 texels a pixel.
        for size in [24, 48] {
            for (shape, scene) in [
                ("wall", wall_grate(2.0, 40.0)),
                ("floor", floor_grate(2.0, 40.0)),
            ] {
                let label = format!("{glossy:?}-{shape}-{size}");
                set_level_free_depth(&mut renderer, SurfaceDepthQuality::On);
                let closing = RoomMaterial { size, ..closing };
                let bare = install_grate(&mut renderer, &scene, closing, glossy);
                let expected = scene_texels(&mut renderer, scene.view);
                renderer.set_surface_depth(SurfaceDepthQuality::Off);
                let flat = scene_texels(&mut renderer, scene.view);

                set_level_free_depth(&mut renderer, SurfaceDepthQuality::On);
                let unproven = RoomMaterial { size, ..unproven };
                install_grate(&mut renderer, &scene, unproven, glossy);
                assert!(renderer.full().cutout_fill.one_output().is_some());
                let frame = scene_texels(&mut renderer, scene.view);
                dump_scene(&format!("unproven-{label}"), &frame);

                let relief = bare.changed_share(&expected, &flat);
                let changed = bare.changed_share(&expected, &frame);
                eprintln!("[CutoutFill] {label}: {changed} changed, relief {relief}");
                // Off's frame is what a solid's fade leaves of the farther
                // grate, so the relief must be worth well over the pixels
                // allowed below. With that fade 0.12 to 0.19 of them change;
                // the few allowed are the sunk texel's own neighbourhood.
                assert!(relief > 0.1, "{label}: relief changes {relief}");
                assert!(changed < 0.05, "{label}: {changed} changed");
            }
        }
    }
    renderer.release_level_resources();
}

// Square on, no wall closes a hole however small it is on screen: the grate
// draws texel for texel as the same one with nothing to fill by.
#[test]
fn square_on_grate_stays_open_at_every_size() {
    let Some(mut renderer) = lit_renderer() else {
        return;
    };
    renderer.set_surface_depth(SurfaceDepthQuality::On);
    // Pixels are 0.108 m at the grate, so these are 0.6 to 5.8 texels a pixel;
    // none lands on the bars' own period.
    for side in [29.0, 13.3, 6.6, 4.7, 3.0] {
        let scene = wall_grate(side, 0.0);
        let bare = install_grate(&mut renderer, &scene, FAR, Glossy::Nothing);
        let frame = scene_texels(&mut renderer, scene.view);
        dump_scene(&format!("fill-square-on-{side}"), &frame);

        // Behind the grate is bucket 0. A level change rewrites its uniform.
        let plan = &mut renderer.level_mut().gpu_textures[1].uniform_plan;
        assert_ne!(plan.cutout_holes, CutoutHoles::NONE);
        plan.cutout_holes = CutoutHoles::NONE;
        renderer.set_surface_depth(SurfaceDepthQuality::Off);
        renderer.set_surface_depth(SurfaceDepthQuality::On);
        let unfilled = scene_texels(&mut renderer, scene.view);
        let changed = bare.changed_share(&unfilled, &frame);
        assert_eq!(changed, 0.0, "{side} m across: {changed} of it differs");
        let share = bare.open_share(&frame);
        eprintln!("[CutoutFill] {side} m across: {share} open");
        assert!(share > 0.12, "{side} m across: {share} open");
    }
    renderer.release_level_resources();
}

#[test]
fn fence_with_no_height_never_fills() {
    let Some(mut renderer) = lit_renderer() else {
        return;
    };
    for degrees in [45.0, 60.0, 75.0] {
        let scene = wall_grate(2.0, degrees);
        let bare = install_grate(&mut renderer, &scene, FENCE, Glossy::Nothing);
        let share = bare.open_share(&scene_texels(&mut renderer, scene.view));
        assert!(share > 0.15, "{degrees}°: {share} open");
    }
    assert!(
        renderer.full().cutout_fill.one_output().is_none(),
        "and builds no pipeline"
    );
    renderer.release_level_resources();
}
