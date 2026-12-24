// Planar mirror fixture: a water room whose ceiling portals only the mirror sees.
// See: context/lib/testing_guide.md

use glam::{Vec3, camera::rh};
use postretro_level_format::environment_volumes::{
    EnvironmentSurfaceFace, EnvironmentSurfaceVertex, EnvironmentVolumeRecord,
};
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, REFLECTION_PROBE_LIGHTS_PER_PROBE,
    ReflectionProbeFluidBinding, ReflectionProbeLightShare, ReflectionProbeRecord,
    ReflectionProbesSection, reflection_probe_zero_distances,
};
use postretro_level_loader::{CellData, CellLocatorChild, LevelWorld, PortalData};
use postretro_render_cpu::fluid_surface::reflection_quality::FluidReflectionQuality;
use postretro_render_cpu::planar_reflection::planar_preset;
use postretro_visibility::{PortalWalkScratch, TimingGate, VisibleCells};

use super::PlanarRenderPreparation;
use crate::camera::RenderCamera;
use crate::render_preparation::VisibleRenderPreparation;

/// The lowest tier that runs planar.
pub(crate) const PLANAR: FluidReflectionQuality = FluidReflectionQuality::VeryHigh;

/// The water room: it holds the camera and the water at y = 0.
pub(crate) const WATER_ROOM: u32 = 0;
/// Rooms above the water room's ceiling portals: behind the main camera's
/// frustum, inside the mirror's. Their ids sit outside the lightmap corridor's
/// camera-0 baked set, so their blocks are demanded only as drawn cells.
pub(crate) const MIRROR_ROOMS: [u32; 2] = [5, 6];
/// An empty (faceless, non-solid) cell above room 6: the mirror reaches it,
/// draws nothing in it, and an entity may still stand there.
pub(crate) const EMPTY_ATTIC: u32 = 8;
/// A solid cell; a locator answering it puts the main view on the solid-cell
/// fallback at the same pose.
pub(crate) const SOLID_CAMERA_CELL: u32 = 7;

/// One water face's `min..max` in x and z.
pub(crate) type WaterRect = ([f32; 2], [f32; 2]);

/// The water room's whole floor.
pub(crate) const ROOM_WATER: WaterRect = ([-4.0, -4.0], [4.0, 4.0]);

fn cell(min: Vec3, max: Vec3, drawable: bool, solid: bool) -> CellData {
    CellData {
        bounds_min: min,
        bounds_max: max,
        face_start: 0,
        face_count: u32::from(drawable),
        portal_ref_start: 0,
        portal_ref_count: 0,
        is_solid: solid,
        is_exterior: false,
        is_drawable: drawable,
    }
}

/// Nine cells. Cell 0 (x, z ∈ [−4, 4], y ∈ [−1, 4]) straddles the water and
/// opens through two ceiling portals at y = 4 into rooms 5 (x < 0) and 6
/// (x > 0); room 6 opens at y = 8 into the empty attic 8. Cells 1–4 and 7 are
/// solid filler far away, so cell ids line up with the lightmap corridor's.
/// The locator answers `locator_cell` everywhere.
pub(crate) fn world(locator_cell: u32) -> LevelWorld {
    world_with_water(locator_cell, [-4.0, -4.0], [4.0, 4.0])
}

/// A pool in the water room's far right corner (x ∈ [3.5, 4], z ∈ [−4, −3]):
/// seen from the mirror eye, every ray through it lies more than the crop pad
/// right of room 5's ceiling portal, so the cropped mirror cannot reach room 5.
pub(crate) const CORNER_POOL: WaterRect = ([3.5, -4.0], [4.0, -3.0]);

/// A coplanar pool far behind the camera, out of the main frustum and out of
/// every cell: it lifts a small on-screen pool's plane over the area floor
/// without widening the crop, which projects only faces in view.
pub(crate) const BEHIND_POOL: WaterRect = ([-4.0, 40.0], [4.0, 48.0]);

/// [`world`] with its water face covering `min..max` in x and z.
pub(crate) fn world_with_water(locator_cell: u32, min: [f32; 2], max: [f32; 2]) -> LevelWorld {
    world_with_waters(locator_cell, &[(0.0, &[(min, max)])])
}

/// [`world`] with one water volume per `(height, faces)` entry, and every
/// face bound to one probe.
pub(crate) fn world_with_waters(locator_cell: u32, volumes: &[(f32, &[WaterRect])]) -> LevelWorld {
    let filler = |x: f32| {
        cell(
            Vec3::new(x, -1.0, 100.0),
            Vec3::new(x + 1.0, 0.0, 101.0),
            false,
            true,
        )
    };
    let mut cells = vec![
        cell(
            Vec3::new(-4.0, -1.0, -4.0),
            Vec3::new(4.0, 4.0, 4.0),
            true,
            false,
        ),
        filler(100.0),
        filler(102.0),
        filler(104.0),
        filler(106.0),
        cell(
            Vec3::new(-4.0, 4.0, -4.0),
            Vec3::new(0.0, 8.0, 4.0),
            true,
            false,
        ),
        cell(
            Vec3::new(0.0, 4.0, -4.0),
            Vec3::new(4.0, 8.0, 4.0),
            true,
            false,
        ),
        filler(108.0),
        cell(
            Vec3::new(0.0, 8.0, -4.0),
            Vec3::new(4.0, 10.0, 4.0),
            false,
            false,
        ),
    ];
    let cell_refs: [&[u32]; 9] = [&[0, 1], &[], &[], &[], &[], &[0], &[1, 2], &[], &[2]];
    let mut refs = Vec::new();
    for (cell, cell_refs) in cells.iter_mut().zip(cell_refs) {
        cell.portal_ref_start = refs.len() as u32;
        cell.portal_ref_count = cell_refs.len() as u32;
        refs.extend_from_slice(cell_refs);
    }
    let ceiling = |y: f32, x0: f32, x1: f32, front_cell, back_cell| PortalData {
        polygon: vec![
            Vec3::new(x0, y, -4.0),
            Vec3::new(x1, y, -4.0),
            Vec3::new(x1, y, 4.0),
            Vec3::new(x0, y, 4.0),
        ],
        front_cell,
        back_cell,
    };
    let mut world = LevelWorld::new_visibility_only(
        cells,
        refs,
        CellLocatorChild::Cell(locator_cell as usize),
        Vec::new(),
        vec![
            ceiling(4.0, -4.0, 0.0, 0, 5),
            ceiling(4.0, 0.0, 4.0, 0, 6),
            ceiling(8.0, 0.0, 4.0, 6, 8),
        ],
        true,
    )
    .expect("planar fixture world is valid");
    fill_with_water(&mut world, volumes);
    world
}

/// `world`'s water becomes one volume per `(height, faces)` entry, every face
/// bound to one probe.
pub(crate) fn fill_with_water(world: &mut LevelWorld, volumes: &[(f32, &[WaterRect])]) {
    world.environment_volumes.volumes = volumes
        .iter()
        .map(|&(h, faces)| water_volume(h, faces))
        .collect();
    world.reflection_probes = Some(probes_binding_every_face(
        &world.environment_volumes.volumes,
    ));
}

/// One water volume with an up-facing face at height `h` over each rect.
fn water_volume(h: f32, faces: &[WaterRect]) -> EnvironmentVolumeRecord {
    let face = |(min, max): WaterRect| EnvironmentSurfaceFace {
        texture_index: 0,
        vertices: [
            [min[0], h, min[1]],
            [min[0], h, max[1]],
            [max[0], h, max[1]],
            [max[0], h, min[1]],
        ]
        .into_iter()
        .map(|position| EnvironmentSurfaceVertex {
            position,
            uv: [0.0; 2],
        })
        .collect(),
    };
    EnvironmentVolumeRecord {
        source_entity: 0,
        priority: 0,
        gravity: None,
        push: None,
        fluid: "water".into(),
        brushes: Vec::new(),
        surface_faces: faces.iter().copied().map(face).collect(),
    }
}

/// A usable one-probe section binding every surface face of `volumes`:
/// planar keeps the reflecting gate's probe requirement per face.
fn probes_binding_every_face(volumes: &[EnvironmentVolumeRecord]) -> ReflectionProbesSection {
    let bindings = volumes
        .iter()
        .enumerate()
        .flat_map(|(volume, record)| {
            (0..record.surface_faces.len()).map(move |face| ReflectionProbeFluidBinding {
                volume: volume as u32,
                face: face as u32,
                probe: 0,
            })
        })
        .collect();
    ReflectionProbesSection {
        tile_border: 1,
        atlas_format: IRRADIANCE_FORMAT_BC6H,
        world_bindings: Vec::new(),
        probes: vec![ReflectionProbeRecord {
            source_entity: 0,
            box_min: [-50.0, -1.0, -50.0],
            box_max: [50.0, 10.0, 50.0],
            capture_point: [0.0, 0.01, 0.0],
            water_tile: 0,
            world_tile: postretro_level_format::reflection_probes::REFLECTION_PROBE_NO_TILE,
            lights: [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE],
        }],
        fluid_bindings: bindings,
        distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
        water: postretro_level_format::reflection_probes::ReflectionProbeClassTiles {
            tile_dimension: 4,
            colour_mip_count: 1,
            colour: vec![0; 16],
            distances: reflection_probe_zero_distances(1, 4),
        },
        world: postretro_level_format::reflection_probes::ReflectionProbeClassTiles::EMPTY,
        water_pool_bound: 0,
        world_pool_bound: 0,
        reflection_distance: postretro_level_format::reflection_probes::REFLECTION_DISTANCE_METRES,
        relation: postretro_level_format::reflection_probes::ReflectionProbeRelation::default(),
    }
}

/// The main camera: 2 m above the water, pitched down at it, so the ceiling
/// portals lie above its frustum while their reflections fill the mirror's.
pub(crate) fn camera() -> RenderCamera {
    camera_at(Vec3::new(0.0, 2.0, 3.0))
}

/// The main camera from `eye`, aimed where [`camera`] aims.
pub(crate) fn camera_at(eye: Vec3) -> RenderCamera {
    camera_aimed(eye, Vec3::new(0.0, 0.0, -1.0))
}

/// The main camera from `eye`, aimed at `target`.
pub(crate) fn camera_aimed(eye: Vec3, target: Vec3) -> RenderCamera {
    let view_matrix = rh::view::look_at_mat4(eye, target, Vec3::Y);
    RenderCamera {
        eye_position: eye,
        forward: (target - eye).normalize(),
        view_matrix,
        view_projection: rh::proj::directx::perspective(75.0_f32.to_radians(), 1.5, 0.1, 128.0)
            * view_matrix,
    }
}

/// The app's camera preparation at the fixture pose, from the real walk.
pub(crate) fn main_view(world: &LevelWorld) -> VisibleRenderPreparation {
    main_view_from(world, &camera())
}

/// The app's camera preparation from `camera`, from the real walk.
pub(crate) fn main_view_from(
    world: &LevelWorld,
    camera: &RenderCamera,
) -> VisibleRenderPreparation {
    VisibleRenderPreparation::for_level(
        world,
        camera.eye_position,
        camera.view_projection,
        &[],
        false,
        &mut PortalWalkScratch::new(),
        TimingGate::ON,
    )
}

/// A preparation with every one of the fixture's water volumes installed as
/// reflecting.
pub(crate) fn installed(world: &LevelWorld) -> PlanarRenderPreparation {
    let mut mirror = PlanarRenderPreparation::default();
    let volumes: Vec<u32> = (0..world.environment_volumes.volumes.len() as u32).collect();
    mirror.install(world, &volumes);
    mirror
}

/// One frame's mirror at `quality`'s preset, after `main`.
pub(crate) fn prepare(
    mirror: &mut PlanarRenderPreparation,
    world: &LevelWorld,
    main: &VisibleRenderPreparation,
    quality: FluidReflectionQuality,
) {
    prepare_from(mirror, world, &camera(), main, quality);
}

/// One frame's mirror from `camera` at `quality`'s preset, after `main`.
pub(crate) fn prepare_from(
    mirror: &mut PlanarRenderPreparation,
    world: &LevelWorld,
    camera: &RenderCamera,
    main: &VisibleRenderPreparation,
    quality: FluidReflectionQuality,
) {
    mirror.prepare(
        world,
        camera,
        main,
        planar_preset(quality),
        &[],
        &main.stats.cpu,
    );
}

/// Whether `h`, a plane height computed from face centroids, is `expected`
/// to within rounding.
pub(crate) fn is_height(h: Option<f32>, expected: f32) -> bool {
    h.is_some_and(|h| (h - expected).abs() <= 1.0e-4)
}

pub(crate) fn cells(visible: &VisibleCells) -> &[u32] {
    match visible {
        VisibleCells::Culled(cells) => cells,
        VisibleCells::DrawAll => panic!("the fixture culls explicit cells"),
    }
}

/// The installed level's visibility from `camera`, in the play frame's order:
/// its sealed portals, the camera walk, then the planar mirror at `preset`.
pub(crate) fn play_frame_walk(
    app: &mut crate::App,
    camera: &RenderCamera,
    preset: Option<postretro_render_cpu::planar_reflection::PlanarPreset>,
) -> VisibleRenderPreparation {
    let session = app.session.as_ref().expect("a session");
    let world = app.level.as_ref().expect("an installed level");
    crate::scene_presentation::rebuild_blocked_portals(
        &mut app.presentation.blocked_portals,
        Some(world),
        &session.scripting.script_ctx.registry.borrow(),
    );
    let main = VisibleRenderPreparation::for_level(
        world,
        camera.eye_position,
        camera.view_projection,
        &app.presentation.blocked_portals,
        false,
        &mut app.presentation.portal_walk_scratch,
        app.cpu_timer.gate(),
    );
    crate::scene_presentation::prepare_mirror(
        &mut app.presentation.planar_render,
        app.renderer.as_ref(),
        world,
        camera,
        &main,
        preset,
        &app.presentation.blocked_portals,
    );
    main
}
