//! Fixtures for the cutout GPU proofs: a level of textured quads, each bucket
//! with a material and a see-through class, and the scene colour read back
//! with its alpha.
//! See: context/lib/rendering_pipeline.md §7.2

use glam::{DVec3, UVec2, Vec2, Vec3, Vec4};
use postretro_level_format::environment_volumes::EnvironmentVolumeRecord;
use postretro_level_format::octahedral::encode;
use postretro_level_format::reflection_probes::ReflectionProbesSection;
use postretro_level_format::surface_class::{SeeThroughRules, TextureSurface};
use postretro_level_loader::MapLight;
use postretro_render_cpu::sh_compose::f16_bits_to_f32;
use postretro_render_data::influence::LightInfluence;
use postretro_render_data::material::Material;

use super::fluid_reflection_frame_test_fixtures::{View, project, read_back};
use super::fluid_reflection_sums_frame_test_fixtures::frame_at;
use super::fluid_surface_frame_test::capture_encode;
use super::glossy_overlay_frame_test_fixtures::{FixtureFace, with_faces};
use super::glossy_overlay_room_frame_test_fixtures::{RoomMaterial, set_room_bucket_material};
use super::{LevelGeometry, LevelGeometryShStorage, Renderer};

pub(super) const CUTOUT: TextureSurface = TextureSurface::Cutout(SeeThroughRules::CUTOUT_DEFAULT);
pub(super) const TRANSLUCENT: TextureSurface =
    TextureSurface::Translucent(SeeThroughRules::TRANSLUCENT_DEFAULT);

/// What one material bucket wears.
#[derive(Clone, Copy)]
pub(super) struct Worn {
    pub material: RoomMaterial,
    /// The specular slot's opt-in verdict.
    pub reflects: bool,
    pub surface: TextureSurface,
}

/// A flat, matte, opaque material of one colour.
pub(super) const fn plain(albedo: super::glossy_overlay_room_frame_test_fixtures::TexelFn) -> Worn {
    Worn {
        material: RoomMaterial {
            size: 1,
            albedo,
            slot: |_, _| [0, 127, 0, 255],
            glow: None,
            material: Material::Default,
        },
        reflects: false,
        surface: TextureSurface::Opaque,
    }
}

/// An upright quad at `z` facing the eye (−Z).
pub(super) fn upright(x: [f32; 2], y: [f32; 2], z: f32, bucket: u32) -> FixtureFace {
    FixtureFace {
        corners: [
            [x[0], y[0], z],
            [x[1], y[0], z],
            [x[1], y[1], z],
            [x[0], y[1], z],
        ],
        normal_oct: encode(0.0, 0.0, -1.0),
        bucket,
    }
}

/// A quad at height `y` facing up.
pub(super) fn level(x: [f32; 2], z: [f32; 2], y: f32, bucket: u32) -> FixtureFace {
    FixtureFace {
        corners: [
            [x[0], y, z[0]],
            [x[1], y, z[0]],
            [x[1], y, z[1]],
            [x[0], y, z[1]],
        ],
        normal_oct: encode(0.0, 1.0, 0.0),
        bucket,
    }
}

/// The world position of texel coordinate `at` on `face`, whose texture of
/// `size` texels a side spans it once from its first corner.
pub(super) fn texel_point(face: FixtureFace, size: u32, at: Vec2) -> Vec3 {
    let [origin, u, _, v] = face.corners.map(Vec3::from);
    let uv = at / size as f32;
    origin + (u - origin) * uv.x + (v - origin) * uv.y
}

/// The pixel of an `extent`² frame through `view` holding `point`.
pub(super) fn pixel_at(view: View, point: Vec3, extent: u32) -> UVec2 {
    use super::fluid_reflection_frame_test_fixtures::FRAME;
    let (at, _) = project(view, point);
    let at = at * (extent as f32 / FRAME as f32);
    assert!(
        at.cmpge(Vec2::ZERO).all() && at.cmplt(Vec2::splat(extent as f32)).all(),
        "{point} is off screen"
    );
    at.as_uvec2()
}

/// Install `faces` (buckets ascending) in the level's place, bucket `i`
/// wearing `worn[i]`, each face's texture spanning it once.
pub(super) fn install(
    renderer: &mut Renderer,
    faces: &[FixtureFace],
    worn: &[Worn],
    probes: Option<&ReflectionProbesSection>,
    fluids: &[EnvironmentVolumeRecord],
) {
    install_lit(renderer, faces, worn, probes, fluids, &[]);
}

/// [`install`] under `lights`, each static one that casts entity shadows
/// selected for them, so a mover can promote it.
pub(super) fn install_lit(
    renderer: &mut Renderer,
    faces: &[FixtureFace],
    worn: &[Worn],
    probes: Option<&ReflectionProbesSection>,
    fluids: &[EnvironmentVolumeRecord],
    lights: &[MapLight],
) {
    renderer.release_level_resources();
    let influences: Vec<_> = lights
        .iter()
        .map(|light| LightInfluence {
            center: DVec3::from(light.origin).as_vec3(),
            radius: light.falloff_range,
        })
        .collect();
    let selected: Vec<u32> = (0..)
        .zip(lights)
        .filter(|(_, light)| !light.is_dynamic && light.casts_entity_shadows)
        .map(|(index, _)| index)
        .collect();
    let surfaces: Vec<_> = worn.iter().map(|worn| worn.surface).collect();
    with_faces(faces, probes, None, |geometry| {
        let mut vertices = geometry.vertices.to_vec();
        for face in vertices.as_chunks_mut::<4>().0 {
            for (vertex, uv) in
                face.iter_mut()
                    .zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]])
            {
                vertex.base_uv = uv;
            }
        }
        renderer
            .install_level_geometry(
                &LevelGeometry {
                    vertices: &vertices,
                    texture_surfaces: &surfaces,
                    lights,
                    light_influences: &influences,
                    entity_shadow_lights: &selected,
                    sh_storage: LevelGeometryShStorage::Legacy,
                    ..*geometry
                },
                Default::default(),
            )
            .expect("level resources install");
    });
    renderer.install_fluid_surfaces(fluids, probes);
    for (bucket, worn) in worn.iter().enumerate() {
        set_room_bucket_material(renderer, bucket, &worn.material, worn.reflects);
    }
}

/// Reclass bucket `bucket` in the installed level. Glass is built with the
/// geometry, so only an install makes a bucket translucent.
pub(super) fn set_surface(renderer: &mut Renderer, bucket: usize, surface: TextureSurface) {
    assert!(
        !matches!(surface, TextureSurface::Translucent(_)),
        "install the bucket as glass instead"
    );
    let level = renderer.level_mut();
    level.texture_surfaces[bucket] = surface;
    level.has_cutout_texture = level
        .texture_surfaces
        .iter()
        .any(|surface| matches!(surface, TextureSurface::Cutout(_)));
    // As a level build leaves it: a cutout with relief has its pipelines.
    let level = renderer.level();
    renderer.full().cutout_fill.prepare(&renderer.device, level);
}

/// A frame's HDR scene colour with its alpha.
pub(super) struct SceneTexels {
    extent: UVec2,
    pub texels: Vec<Vec4>,
}

impl SceneTexels {
    pub fn at(&self, pixel: UVec2) -> Vec4 {
        self.texels[(pixel.y * self.extent.x + pixel.x) as usize]
    }

    /// The frame above its middle row.
    pub fn upper_half(mut self) -> Self {
        self.extent.y /= 2;
        self.texels
            .truncate((self.extent.x * self.extent.y) as usize);
        self
    }
}

/// One frame through `view`: the scene colour it left.
pub(super) fn scene_texels(renderer: &mut Renderer, view: View) -> SceneTexels {
    frame_at(renderer, view, 0.0);
    last_scene_texels(renderer)
}

/// The scene colour the last frame left.
pub(super) fn last_scene_texels(renderer: &Renderer) -> SceneTexels {
    let texture = renderer
        .full()
        .screen_effects
        .scene_color_view()
        .texture()
        .clone();
    assert_eq!(texture.format(), wgpu::TextureFormat::Rgba16Float);
    let texels = read_back(renderer, &texture, 8, wgpu::TextureAspect::All)
        .as_chunks::<8>()
        .0
        .iter()
        .map(|texel| {
            Vec4::from(
                [0, 1, 2, 3]
                    .map(|c| f16_bits_to_f32(u16::from_le_bytes([texel[2 * c], texel[2 * c + 1]]))),
            )
        })
        .collect();
    SceneTexels {
        extent: UVec2::new(texture.width(), texture.height()),
        texels,
    }
}

/// With `SEE_THROUGH_FRAME_DUMP` set to a directory, write `scene` there as
/// `label`.png, encoded as a capture would be, to look at.
pub(super) fn dump_scene(label: &str, scene: &SceneTexels) {
    let pixels: Vec<u8> = scene
        .texels
        .iter()
        .flat_map(|texel| {
            let [r, g, b] = capture_encode(texel.truncate());
            [r, g, b, 255]
        })
        .collect();
    dump_pixels(label, scene.extent, &pixels);
}

/// [`dump_scene`] for a frame's captured RGBA bytes, enlarged to at least 512
/// pixels a side.
pub(super) fn dump_pixels(label: &str, extent: UVec2, pixels: &[u8]) {
    let Ok(dir) = std::env::var("SEE_THROUGH_FRAME_DUMP") else {
        return;
    };
    let frame =
        image::RgbaImage::from_raw(extent.x, extent.y, pixels.to_vec()).expect("an RGBA frame");
    let zoom = 512_u32.div_ceil(extent.x);
    image::imageops::resize(
        &frame,
        extent.x * zoom,
        extent.y * zoom,
        image::imageops::FilterType::Nearest,
    )
    .save(std::path::Path::new(&dir).join(format!("{label}.png")))
    .expect("the dump writes");
}

/// The largest channel difference of two colours.
pub(super) fn colour_gap(a: Vec4, b: Vec4) -> f32 {
    (a.truncate() - b.truncate()).abs().max_element()
}
