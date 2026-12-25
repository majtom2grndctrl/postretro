//! Fixtures for the glass GPU proofs: a closed grey room holding tinted panes
//! and one body of water, and the colour a stack of them blends to, each
//! layer taken from a frame that shows it alone.
//! See: context/lib/rendering_pipeline.md §7.3a

use glam::{Mat4, Quat, Vec3, Vec4};
use postretro_level_format::environment_volumes::{
    EnvironmentSurfaceFace, EnvironmentSurfaceVertex, EnvironmentVolumeRecord,
};
use postretro_render_cpu::fluid_surface::FluidSurfaceLook;

use super::Renderer;
use super::cutout_frame_test_fixtures::{
    SceneTexels, TRANSLUCENT, Worn, colour_gap, install, pixel_at, plain, scene_texels,
};
use super::fluid_reflection_frame_test_fixtures::{FRAME, View};
use super::fluid_reflection_sums_frame_test_fixtures::frame_at;
use super::fluid_surface_frame_test::look_draw;
use super::glossy_overlay_frame_test_fixtures::FixtureFace;
use super::glossy_overlay_gate_frame_fixtures::set_mover;
use super::glossy_overlay_room_frame_test_fixtures::TexelFn;
use super::see_through_mover_frame_test_fixtures::install_door;
use super::sorted_stage::StageRun;

const RED_TEXEL: [u8; 4] = [230, 30, 30, 128];
const GREEN_TEXEL: [u8; 4] = [20, 200, 40, 160];
const YELLOW_TEXEL: [u8; 4] = [230, 220, 30, 96];
/// Fluid takes bucket 0's texture; no face here wears it.
const WATER: Worn = plain(|_, _| [40, 80, 230, 255]);
const WATER_OPACITY: f32 = 0.6;
const ROOM: Worn = plain(|_, _| [110, 110, 110, 255]);
const ROOM_BUCKET: u32 = 1;
/// The panes' buckets.
pub(super) const RED: u32 = 2;
pub(super) const GREEN: u32 = 3;
pub(super) const YELLOW: u32 = 4;

/// A matte pane of `albedo`, blended by its alpha.
pub(super) const fn glass(albedo: TexelFn) -> Worn {
    Worn {
        surface: TRANSLUCENT,
        ..plain(albedo)
    }
}

/// What the scenes' buckets wear.
pub(super) const WORN: [Worn; 5] = [
    WATER,
    ROOM,
    glass(|_, _| RED_TEXEL),
    glass(|_, _| GREEN_TEXEL),
    glass(|_, _| YELLOW_TEXEL),
];

/// The room's walls, 14 m out on every side of the origin.
pub(super) fn room(bucket: u32) -> [FixtureFace; 4] {
    const OUT: f32 = 14.0;
    const TALL: f32 = 40.0;
    [Vec3::Z, Vec3::X, Vec3::NEG_Z, Vec3::NEG_X].map(|way| {
        let along = way.cross(Vec3::Y) * OUT;
        let up = Vec3::Y * TALL;
        FixtureFace {
            corners: [
                way * OUT - along - up,
                way * OUT + along - up,
                way * OUT + along + up,
                way * OUT - along + up,
            ]
            .map(|corner| corner.to_array()),
            normal_oct: [32768; 2],
            bucket,
        }
    })
}

/// One flat surface of a scene.
#[derive(Debug, Clone, Copy)]
pub(super) enum Unit {
    Pane(FixtureFace),
    /// One face of the scene's one mover, at rest, and where the mover stands.
    Door(FixtureFace, Mat4),
    /// One face of the scene's one body of water.
    Water([Vec3; 4]),
}

impl Unit {
    /// Water's top at height `y`, facing up.
    pub fn water_top(x: [f32; 2], z: [f32; 2], y: f32) -> Self {
        Self::Water([
            Vec3::new(x[0], y, z[0]),
            Vec3::new(x[0], y, z[1]),
            Vec3::new(x[1], y, z[1]),
            Vec3::new(x[1], y, z[0]),
        ])
    }

    /// Water's side at `z`, facing −Z.
    pub fn water_near_side(x: [f32; 2], y: [f32; 2], z: f32) -> Self {
        Self::Water([
            Vec3::new(x[0], y[0], z),
            Vec3::new(x[0], y[1], z),
            Vec3::new(x[1], y[1], z),
            Vec3::new(x[1], y[0], z),
        ])
    }

    /// Water's side at `z`, facing +Z.
    pub fn water_far_side(x: [f32; 2], y: [f32; 2], z: f32) -> Self {
        let Self::Water([a, b, c, d]) = Self::water_near_side(x, y, z) else {
            unreachable!("a side is water");
        };
        Self::Water([d, c, b, a])
    }

    /// The unit turned about the origin.
    pub fn turned(self, turn: Quat) -> Self {
        match self {
            Self::Pane(face) => Self::Pane(FixtureFace {
                corners: face
                    .corners
                    .map(|corner| (turn * Vec3::from(corner)).to_array()),
                ..face
            }),
            Self::Door(face, pose) => Self::Door(face, Mat4::from_quat(turn) * pose),
            Self::Water(corners) => Self::Water(corners.map(|corner| turn * corner)),
        }
    }

    /// How much of what lies behind it the unit covers.
    fn alpha(self) -> f32 {
        let byte = match self {
            Self::Water(_) => return WATER_OPACITY,
            Self::Pane(face) | Self::Door(face, _) => match face.bucket {
                RED => RED_TEXEL[3],
                GREEN => GREEN_TEXEL[3],
                YELLOW => YELLOW_TEXEL[3],
                other => panic!("bucket {other} holds no pane"),
            },
        };
        f32::from(byte) / 255.0
    }
}

/// One volume of every water face among `units`.
fn water_of(units: &[Unit]) -> Option<EnvironmentVolumeRecord> {
    let surface_faces: Vec<_> = units
        .iter()
        .filter_map(|unit| match unit {
            Unit::Water(corners) => Some(EnvironmentSurfaceFace {
                texture_index: 0,
                vertices: corners
                    .iter()
                    .map(|corner| EnvironmentSurfaceVertex {
                        position: corner.to_array(),
                        uv: [corner.x, corner.y + corner.z],
                    })
                    .collect(),
            }),
            Unit::Pane(_) | Unit::Door(..) => None,
        })
        .collect();
    (!surface_faces.is_empty()).then(|| EnvironmentVolumeRecord {
        source_entity: 0,
        priority: 0,
        gravity: None,
        push: None,
        fluid: "water".to_string(),
        brushes: Vec::new(),
        surface_faces,
    })
}

/// Install the room with `units` in it.
pub(super) fn install_scene(renderer: &mut Renderer, units: &[Unit]) {
    let mut faces = room(ROOM_BUCKET).to_vec();
    faces.extend(units.iter().filter_map(|unit| match unit {
        Unit::Pane(face) => Some(*face),
        Unit::Door(..) | Unit::Water(_) => None,
    }));
    faces.sort_by_key(|face| face.bucket);
    let water = water_of(units);
    install(renderer, &faces, &WORN, None, water.as_slice());
    let draws = water.map(|_| look_draw(0, FluidSurfaceLook::surface_only(WATER_OPACITY)));
    renderer.set_fluid_surface_draws(draws.as_slice());

    let (door, poses): (Vec<_>, Vec<_>) = units
        .iter()
        .filter_map(|unit| match unit {
            Unit::Door(face, pose) => Some((*face, *pose)),
            Unit::Pane(_) | Unit::Water(_) => None,
        })
        .unzip();
    assert!(
        poses.iter().all(|pose| *pose == poses[0]),
        "a scene holds one mover"
    );
    if !door.is_empty() {
        install_door(renderer, &door);
    }
    set_mover(renderer, poses.first().copied());
}

/// Install the room with `units` in it and draw it through `view`.
pub(super) fn show(renderer: &mut Renderer, units: &[Unit], view: View) -> SceneTexels {
    install_scene(renderer, units);
    scene_texels(renderer, view)
}

/// The colour at `point` of `layers`, farthest first, each over the last and
/// all over the empty room.
pub(super) fn stacked(renderer: &mut Renderer, layers: &[Unit], view: View, point: Vec3) -> Vec4 {
    let pixel = pixel_at(view, point, FRAME);
    let room = show(renderer, &[], view).at(pixel);
    layers.iter().fold(room, |behind, &layer| {
        let alone = show(renderer, &[layer], view).at(pixel);
        assert!(colour_gap(alone, room) > 0.03, "{layer:?} shows at {point}");
        let clear = 1.0 - layer.alpha();
        alone - room * clear + behind * clear
    })
}

/// Assert that `scene`, installed whole, shows at `point` the units `stack`
/// indexes, farthest first, blended in that order and in no other.
pub(super) fn assert_stack(
    renderer: &mut Renderer,
    label: &str,
    scene: &[Unit],
    view: View,
    point: Vec3,
    stack: &[usize],
) {
    let shown = show(renderer, scene, view).at(pixel_at(view, point, FRAME));
    dump(renderer, view, label);
    let layers: Vec<_> = stack.iter().map(|&unit| scene[unit]).collect();
    let expected = stacked(renderer, &layers, view, point);
    assert!(
        colour_gap(shown, expected) < 0.01,
        "{label}: {shown} at {point}, {expected} for {stack:?} far to near"
    );
    for swap in 1..layers.len() {
        let mut wrong = layers.clone();
        wrong.swap(swap - 1, swap);
        let wrong = stacked(renderer, &wrong, view, point);
        assert!(
            colour_gap(shown, wrong) > 0.03,
            "{label}: the other order would read alike: {wrong}"
        );
    }
}

/// Sorted-stage units the last frame drew.
pub(super) fn units(renderer: &Renderer) -> usize {
    renderer
        .full()
        .sorted_stage
        .runs()
        .map(|run| match run {
            StageRun::Fluid(ids)
            | StageRun::Panes { ids, .. }
            | StageRun::MoverPanes { ids, .. } => ids.len(),
        })
        .sum()
}

/// With `SEE_THROUGH_FRAME_DUMP` set to a directory, write the frame through
/// `view` there as a PNG named `label`, to look at.
pub(super) fn dump(renderer: &mut Renderer, view: View, label: &str) {
    let Ok(dir) = std::env::var("SEE_THROUGH_FRAME_DUMP") else {
        return;
    };
    let pixels = frame_at(renderer, view, 0.0);
    let side = (pixels.len() / 4).isqrt() as u32;
    let name: String = label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    image::RgbaImage::from_raw(side, side, pixels)
        .expect("a square RGBA frame")
        .save(std::path::Path::new(&dir).join(format!("{name}.png")))
        .expect("the dump writes");
}
