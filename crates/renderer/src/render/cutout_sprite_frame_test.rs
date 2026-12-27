// GPU proofs that a cutout sprite is part of the opaque scene: water covers it
// or is covered by it, and fog ends at it as at a wall.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.4

use glam::{UVec2, Vec3};
use postretro_foundation::ParticleBlend;
use postretro_render_cpu::fog_volume::FogVolume;
use postretro_render_cpu::smoke::SpriteInstance;
use postretro_visibility::{CameraCullVisibility, VisibilityPath, VisibleCells};

use super::cutout_frame_test_fixtures::{
    SceneTexels, Worn, colour_gap, install, last_scene_texels, pixel_at, plain, scene_texels,
    upright,
};
use super::fluid_reflection_frame_test_fixtures::{FRAME, View, view_from};
use super::see_through_frame_test::glass_renderer;
use super::see_through_frame_test_fixtures::{Unit, install_scene, room};
use super::{
    ClearColor, FirstPersonPass, FrameScene, Renderer, ShSampleRegionSets, SpriteCollectionDraw,
    SpriteCollectionRegistration,
};

pub(super) const CHIP: &str = "chip";
/// Metres across.
pub(super) const CHIP_SIZE: f32 = 1.6;

/// Give the installed level the chip's sheet: a frame per colour, its left half
/// opaque, its right half just short of the cut.
pub(super) fn register_chip(renderer: &mut Renderer, view: View, frames: &[[u8; 3]]) {
    let frames = frames.iter().map(|&[r, g, b]| {
        image::RgbaImage::from_fn(8, 8, |x, _| {
            image::Rgba([r, g, b, if x < 4 { 255 } else { 120 }])
        })
    });
    register_art(renderer, view, frames);
}

/// Give the installed level `frames` as the chip's sheet. An install's uploads
/// leave the queue first, which a frame sees to.
pub(super) fn register_art(
    renderer: &mut Renderer,
    view: View,
    frames: impl IntoIterator<Item = image::RgbaImage>,
) {
    scene_texels(renderer, view);
    let root = tempfile::tempdir().expect("a sheet folder");
    let folder = root.path().join(CHIP);
    std::fs::create_dir_all(&folder).expect("the sheet's folder");
    for (frame, art) in frames.into_iter().enumerate() {
        art.save(folder.join(format!("{CHIP}_{frame:02}.png")))
            .expect("the sheet writes");
    }
    renderer.register_smoke_collection(
        CHIP,
        CHIP,
        &[root.path().to_path_buf()],
        root.path(),
        SpriteCollectionRegistration {
            spec_intensity: 0.0,
            spec_exponent: 16.0,
        },
    );
}

/// [`frame_with_sprites`] with one glowing chip at `position`, or none.
fn frame_with_chip(
    renderer: &mut Renderer,
    view: View,
    position: Option<Vec3>,
) -> (SceneTexels, Vec<u8>) {
    let chip = position.map(|at| SpriteInstance {
        emissive: 1.0,
        ..SpriteInstance::plain(at, CHIP_SIZE)
    });
    frame_with_sprites(renderer, view, ParticleBlend::Cutout, chip.as_slice())
}

/// [`frame_with_layers`] with one layer.
pub(super) fn frame_with_sprites(
    renderer: &mut Renderer,
    view: View,
    blend: ParticleBlend,
    sprites: &[SpriteInstance],
) -> (SceneTexels, Vec<u8>) {
    frame_with_layers(renderer, view, &[(blend, sprites)])
}

/// A frame through `view` with each layer's sprites from the chip's sheet: its
/// scene colour, and its bytes with fog over them.
pub(super) fn frame_with_layers(
    renderer: &mut Renderer,
    view: View,
    layers: &[(ParticleBlend, &[SpriteInstance])],
) -> (SceneTexels, Vec<u8>) {
    let all = VisibleCells::DrawAll;
    let packed: Vec<(ParticleBlend, Vec<u8>)> = layers
        .iter()
        .filter(|(_, sprites)| !sprites.is_empty())
        .map(|&(blend, sprites)| {
            (
                blend,
                sprites.iter().flat_map(SpriteInstance::pack).collect(),
            )
        })
        .collect();
    let draws: Vec<_> = packed
        .iter()
        .map(|(blend, instances)| SpriteCollectionDraw {
            collection: CHIP,
            blend: *blend,
            instances,
        })
        .collect();
    let bytes = renderer
        .capture_frame_indirect(
            CameraCullVisibility {
                cells: &all,
                path: VisibilityPath::EmptyWorldFallback,
            },
            &[],
            &[],
            &[],
            ShSampleRegionSets {
                visible_cells: &all,
                fog_cells: &[],
                movers: &[],
            },
            None,
            view.view_proj,
            view.eye,
            &draws,
            &[],
            0.0,
            ClearColor {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
            FrameScene::World(&Default::default()),
            FirstPersonPass::Omit,
        )
        .frame
        .expect("capture records");
    (last_scene_texels(renderer), bytes)
}

/// The middle of the chip's opaque half and of its cut one, on screen.
pub(super) fn halves(view: View, position: Vec3) -> [UVec2; 2] {
    let out = (view.eye - position).normalize();
    let right = Vec3::Y.cross(out).normalize();
    [-1.0, 1.0].map(|side| pixel_at(view, position + right * (side * CHIP_SIZE * 0.25), FRAME))
}

#[test]
fn water_covers_a_cutout_sprite_below_it_and_is_covered_by_one_above() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = view_from(Vec3::new(0.0, 4.0, 0.0), Vec3::new(0.0, 0.0, 4.0));
    let water = Unit::water_top([-6.0, 6.0], [0.0, 10.0], 0.0);
    let (below, above) = (Vec3::new(0.0, -1.0, 5.0), Vec3::new(0.0, 1.0, 3.0));
    let mut frame = |units: &[Unit], chip| {
        install_scene(&mut renderer, units);
        register_chip(&mut renderer, view, &[[230, 60, 20]]);
        frame_with_chip(&mut renderer, view, chip).0
    };
    let dry = frame(&[], None);
    let wet = frame(&[water], None);
    for (at, covered) in [(below, true), (above, false)] {
        let [art, cut] = halves(view, at);
        let alone = frame(&[], Some(at));
        let both = frame(&[water], Some(at));
        assert!(
            colour_gap(alone.at(art), dry.at(art)) > 0.1,
            "the chip shows at {at}: {}",
            alone.at(art)
        );
        assert_eq!(alone.at(cut), dry.at(cut), "cut away at {at}");
        assert_eq!(both.at(cut), wet.at(cut), "cut away over water at {at}");
        if covered {
            let tint = colour_gap(both.at(art), alone.at(art));
            assert!(tint > 0.05, "water tints the chip under it: {tint}");
            let through = colour_gap(both.at(art), wet.at(art));
            assert!(through > 0.05, "the chip shows through water: {through}");
        } else {
            assert_eq!(both.at(art), alone.at(art), "no water over the chip");
        }
    }
    renderer.release_level_resources();
}

/// Fog from in front of the chip to beyond it.
fn fill_with_fog(renderer: &mut Renderer) {
    let (min, max) = (Vec3::new(-8.0, -8.0, 2.0), Vec3::new(8.0, 8.0, 12.0));
    let half = (max - min) * 0.5;
    let fog = FogVolume {
        min: min.to_array(),
        density: 0.4,
        max_v: max.to_array(),
        edge_softness: 0.0,
        center: (min + half).to_array(),
        half_diag: half.length(),
        inv_half_ext: half.recip().to_array(),
        shape_mode: 0.0,
        tint: [1.0; 3],
        saturation: 1.0,
        radial_falloff: 0.0,
        glow: 1.0,
        plane_offset: 0,
        plane_count: 0,
        min_brightness: 0.5,
        light_range: 1.0,
        anisotropy: 0.0,
        ambient_scatter: 1.0,
    };
    renderer.upload_fog_volumes(bytemuck::bytes_of(&fog), &[Vec::new()], 1);
    renderer.set_fog_aabbs(&[(min, max)]);
}

// Everything is black, so a pixel's brightness is its fog: as much before the
// chip as before a wall where the chip hangs, and less than before the far wall.
#[test]
fn fog_ends_at_a_cutout_sprite_as_it_does_at_a_wall() {
    const BLACK: Worn = plain(|_, _| [0, 0, 0, 255]);
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let view = view_from(Vec3::ZERO, Vec3::new(0.0, 0.0, 4.0));
    let at = Vec3::new(0.0, 0.0, 5.0);
    let mut frame = |walled: bool, chip| {
        let mut faces = room(0).to_vec();
        faces.extend(walled.then(|| upright([-3.0, 3.0], [-3.0, 3.0], at.z, 0)));
        install(&mut renderer, &faces, &[BLACK], None, &[]);
        register_chip(&mut renderer, view, &[[0; 3]]);
        fill_with_fog(&mut renderer);
        frame_with_chip(&mut renderer, view, chip).1
    };
    let red = |frame: &[u8], pixel: UVec2| -> i32 {
        i32::from(frame[((pixel.y * FRAME + pixel.x) * 4) as usize])
    };
    let open = frame(false, None);
    let wall = frame(true, None);
    let chip = frame(false, Some(at));
    let [art, cut] = halves(view, at);
    let [far, near, hung] = [&open, &wall, &chip].map(|frame| red(frame, art));
    assert!(near > 0 && far > near + 20, "fog thickens: {near} to {far}");
    assert!(
        (hung - near).abs() <= 6,
        "{hung} at the chip, {near} at a wall"
    );
    let (seen, clear) = (red(&chip, cut), red(&open, cut));
    assert!(
        (seen - clear).abs() <= 6,
        "{seen} past the cut, {clear} clear"
    );
    renderer.release_level_resources();
}
