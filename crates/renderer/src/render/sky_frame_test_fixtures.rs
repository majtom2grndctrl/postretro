//! Fixtures for the sky GPU proofs: a level built from an authored sky between tall sky faces,
//! and the CPU reference seeing the same sky at the same moment.
//! See: context/lib/testing_guide.md §3

use glam::{DVec3, Mat4, UVec2, Vec2, Vec3};
use postretro_level_format::sky::{SkySection, SkyTexture};
use postretro_level_loader::MapLight;
use postretro_render_cpu::sky::reference::{Ray, shade};
use postretro_render_cpu::sky::{
    DrawnControls, LevelSky, PackedImages, PackedSky, SkyFrame, SkyMotion, SkyView,
};
use postretro_render_data::influence::LightInfluence;

use super::cutout_frame_test_fixtures::upright;
use super::fluid_reflection_frame_test_fixtures::{
    FRAME, View, base_pool, centre, green_probe, pixels, read_back,
};
use super::fluid_reflection_sums_frame_test_fixtures::frame_at;
use super::glossy_overlay_frame_test_fixtures::{
    FixtureFace, FloorMaterial, floor_faces, floor_probe, set_bucket_material, with_faces,
};
use super::{LevelGeometry, LevelGeometryShStorage, Renderer};

/// The bucket the sky faces wear; the floor faces hold the two before it.
pub(super) const SKY: u32 = 2;
/// How far ahead and behind the eye a sky face stands.
const WALL: f32 = 12.0;
/// How far under the pool its floor lies, out of the mirror's view.
const POOL_FLOOR: f32 = -2.0;

/// A level with a sky, or without one.
#[derive(Clone, Copy, Default)]
pub(super) struct Scene<'a> {
    pub sky: Option<&'a SkySection>,
    /// The nearest floor face is glossy, which gives forward its other targets.
    pub glossy: bool,
    pub lights: &'a [MapLight],
    /// The base pool of still water, its floor under it.
    pub water: bool,
}

impl Scene<'_> {
    /// The glossy proofs' floor between two tall faces of bucket [`SKY`].
    pub fn faces(self) -> Vec<FixtureFace> {
        let mut faces = floor_faces();
        if self.water {
            for corner in faces.iter_mut().flat_map(|face| &mut face.corners) {
                corner[1] = POOL_FLOOR;
            }
        }
        faces.extend([WALL, -WALL].map(|z| upright([-40.0, 40.0], [-10.0, 60.0], z, SKY)));
        faces
    }

    pub fn install(self, renderer: &mut Renderer) {
        renderer.release_level_resources();
        let probes = match (self.water, self.glossy) {
            (true, _) => Some(green_probe(&[(0, 0)])),
            (false, true) => Some(floor_probe(true)),
            (false, false) => None,
        };
        let influences: Vec<LightInfluence> = self
            .lights
            .iter()
            .map(|light| LightInfluence {
                center: DVec3::from(light.origin).as_vec3(),
                radius: light.falloff_range,
            })
            .collect();
        // A pool's probe binds no world face.
        let on_faces = probes.as_ref().filter(|_| !self.water);
        with_faces(&self.faces(), on_faces, None, |geometry| {
            renderer
                .install_level_geometry(
                    &LevelGeometry {
                        sky: self.sky,
                        lights: self.lights,
                        light_influences: &influences,
                        sh_storage: LevelGeometryShStorage::Legacy,
                        ..*geometry
                    },
                    Default::default(),
                )
                .expect("level resources install");
        });
        let pool = base_pool();
        let fluids = if self.water {
            std::slice::from_ref(&pool)
        } else {
            &[]
        };
        renderer.install_fluid_surfaces(fluids, probes.as_ref());
        set_bucket_material(renderer, 0, FloorMaterial::WHITE_SHARP, self.glossy);
        // Bright enough that any other sweep of a sky face would show.
        let loud = FloorMaterial {
            albedo: [255, 0, 255, 255],
            slot: [0, 127, 0, 255],
            glow: Some(([255; 4], 8.0)),
        };
        set_bucket_material(renderer, 1, loud, false);
        set_bucket_material(renderer, 2, loud, false);
    }
}

/// `section`, worn by the fixture's sky faces.
pub(super) fn worn(mut section: SkySection) -> SkySection {
    section.textures = vec![SkyTexture {
        texture: SKY,
        sky: 0,
    }];
    section
}

/// The renderer's sky on the CPU, at one moment.
pub(super) struct SkyReference {
    level: LevelSky,
    pub images: PackedImages,
    packed: PackedSky,
    motion: SkyMotion,
}

impl SkyReference {
    pub fn new(section: &SkySection) -> Self {
        let (level, images) = PackedImages::read(section);
        Self {
            packed: PackedSky::new(&level, &images.layout),
            level,
            images,
            motion: SkyMotion::default(),
        }
    }

    pub fn start_values(&self) -> Vec<f32> {
        self.level.start_values()
    }

    /// The first sky as `eye` sees it, on a clock that only runs forward.
    pub fn frame(&mut self, eye: Vec3, seconds: f32, controls: &[f32]) -> SkyFrame {
        let seconds = f64::from(seconds);
        self.motion.advance_to(seconds, &self.level, controls);
        let controls = DrawnControls::standing_at(controls.to_vec());
        let view = SkyView {
            eye,
            seconds,
            controls: &controls,
            skipping: true,
        };
        SkyFrame::pack(&self.packed.plans[0], 0, &self.motion, &view)
    }

    /// Compares every sky pixel that `colour_at` gives with the CPU's, and
    /// gives how many there were.
    pub fn agrees(
        &self,
        frame: &SkyFrame,
        view: View,
        label: &str,
        colour_at: impl Fn(UVec2) -> Option<Vec3>,
    ) -> u32 {
        let inverse = view.view_proj.inverse();
        let (mut seen, mut off, mut worst) = (0, 0, 0.0_f32);
        for pixel in pixels() {
            let (Some(ray), Some(drawn)) = (ray_at(view, inverse, pixel), colour_at(pixel)) else {
                continue;
            };
            let expected = shade(&self.images, &self.packed.skip, frame, &ray);
            let gap = (drawn - expected).abs().max_element();
            seen += 1;
            worst = worst.max(gap);
            off += u32::from(gap > 0.01 + 0.01 * expected.max_element());
        }
        // A rounding step can put a pixel on the other side of a texel's edge.
        assert!(
            off * 100 <= seen,
            "{label}: {off} of {seen} pixels off, by up to {worst}"
        );
        seen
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
/// `inverse` undoes `view`'s projection.
pub(super) fn ray_at(view: View, inverse: Mat4, pixel: UVec2) -> Option<Ray> {
    let way = |pixel: UVec2| way_to_wall(view, inverse, centre(pixel));
    let quad = pixel / 2 * 2;
    Some(Ray {
        way: way(pixel)?,
        right: way(UVec2::new(quad.x + 1, pixel.y))? - way(UVec2::new(quad.x, pixel.y))?,
        down: way(UVec2::new(pixel.x, quad.y + 1))? - way(UVec2::new(pixel.x, quad.y))?,
    })
}

/// The scene colour's own bytes after a frame.
pub(super) fn frame_bytes(renderer: &mut Renderer, view: View, seconds: f32) -> Vec<u8> {
    frame_at(renderer, view, seconds);
    let texture = renderer
        .full()
        .screen_effects
        .scene_color_view()
        .texture()
        .clone();
    read_back(renderer, &texture, 8, wgpu::TextureAspect::All)
}
