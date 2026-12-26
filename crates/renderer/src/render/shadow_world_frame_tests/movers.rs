//! Which mover faces a light's shadow draws hold, by the class of the brush
//! they bound, through the production recorder.

use super::*;
use crate::render::{KinematicMoverInstance, MoverOccluderAabb};
use postretro_level_format::geometry::Vertex;
use postretro_level_format::kinematic_geometry::KinematicFaceMeta;
use postretro_level_format::surface_class::SurfaceClass;
use postretro_level_loader::LoadedKinematicMover;
use postretro_render_data::cone_frustum::Aabb;

/// Texture indices of the level's table.
const OPAQUE: u32 = 0;
const CUTOUT: u32 = 1;
const GLASS: u32 = 2;

/// A mover of one triangle per `(brush, texture)` of `faces`.
fn mover(mover_id: u32, faces: &[(u32, u32)]) -> LoadedKinematicMover {
    let corners = [[-0.3, -0.3, 0.0], [0.3, -0.3, 0.0], [0.0, 0.3, 0.0]];
    LoadedKinematicMover {
        mover_id,
        name: format!("mover-{mover_id}"),
        tags: Vec::new(),
        origin: Vec3::ZERO,
        nodes: Vec::new(),
        speed_mps: 1.0,
        wait_ms: 0.0,
        move_mode: 1,
        start_on_spawn: false,
        vertices: faces
            .iter()
            .flat_map(|_| corners)
            .map(|position| {
                Vertex::new(
                    position,
                    [0.0; 2],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 0.0],
                    true,
                    [0.0; 2],
                    0,
                )
            })
            .collect(),
        indices: (0..faces.len() as u32 * 3).collect(),
        face_meta: faces
            .iter()
            .map(|&(source_brush, texture_index)| KinematicFaceMeta {
                leaf_index: 0,
                texture_index,
                source_brush,
            })
            .collect(),
        spin_axis: Vec3::ZERO,
        spin_speed_deg_s: 0.0,
        spin_accel_deg_s2: 0.0,
        carry_yaw: false,
        block_policy: "displace".into(),
        crush_damage: 0.0,
        crush_interval_ms: 0.0,
        auto_close_ms: None,
        open_event: None,
        close_event: None,
        blocked_event: None,
        crush_event: None,
        open_sound: None,
        close_sound: None,
        blocked_sound: None,
        crush_sound: None,
        sealed_portal_ids: Vec::new(),
        carried_lights: Vec::new(),
        crush_damage_type: None,
        light_ramp: Default::default(),
    }
}

/// The shadow draws of one frame: `(mover, indices)` in record order, and the
/// frame's spot occluder count.
fn mover_draws(renderer: &mut Renderer, movers: &[u32]) -> (Vec<(u32, Range<u32>)>, u32) {
    let at = Vec3::new(0.0, 0.0, -3.0);
    let instances: Vec<_> = movers
        .iter()
        .map(|&mover_id| KinematicMoverInstance {
            mover_id,
            transform: Mat4::from_translation(at),
        })
        .collect();
    let bounds: Vec<_> = movers
        .iter()
        .map(|&mover_id| MoverOccluderAabb {
            mover_id,
            world_aabb: Aabb {
                min: at - 0.4,
                max: at + 0.4,
            },
        })
        .collect();
    renderer.set_kinematic_mover_draws(&instances, &instances);
    renderer.set_mover_aabbs(&bounds);
    frame(renderer, true, VisibleCells::DrawAll, &[]);
    let full = renderer.full();
    (
        full.rigid_occluder_depth.take_recorded(),
        full.spot_entity_occluders_submitted,
    )
}

/// The movers of a mover-bounds list.
fn ids(bounds: &[MoverOccluderAabb]) -> Vec<u32> {
    bounds.iter().map(|mover| mover.mover_id).collect()
}

/// The spot's cone world with three movers: 4 all opaque, 5 an opaque frame
/// about see-through panels, 6 see-through in every brush.
fn mixed_world() -> World {
    let mut world = cone_world(true);
    world.lights[0].casts_entity_shadows = true;
    world.surfaces = [
        SurfaceClass::Opaque,
        SurfaceClass::Cutout,
        SurfaceClass::Translucent,
    ]
    .map(TextureSurface::with_default_rules)
    .to_vec();
    world.movers.movers = vec![
        mover(4, &[(0, OPAQUE), (0, OPAQUE), (1, OPAQUE)]),
        // An opaque frame in two brushes, about a cutout panel with opaque
        // trim and a glass one.
        mover(
            5,
            &[
                (0, OPAQUE),
                (1, OPAQUE),
                (1, CUTOUT),
                (2, GLASS),
                (3, OPAQUE),
            ],
        ),
        mover(6, &[(0, GLASS), (0, OPAQUE), (1, CUTOUT)]),
    ];
    world
}

#[test]
fn a_see_through_mover_brush_is_in_no_lights_shadow_draws() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut world = mixed_world();
    world.install(&mut renderer, true);

    let (draws, submitted) = mover_draws(&mut renderer, &[4, 5, 6]);
    assert_eq!(draws, [(4, 0..9), (5, 9..12), (5, 21..24)]);
    assert_eq!(submitted, 2, "the glass mover is no occluder");
    assert_eq!(ids(&renderer.full().mover_occluder_aabbs), [4, 5]);

    let (draws, submitted) = mover_draws(&mut renderer, &[6]);
    assert!(draws.is_empty() && submitted == 0);
    assert!(renderer.full().mover_occluder_aabbs.is_empty());

    // The same movers over an all-opaque table cast whole, one draw each.
    world.surfaces.fill(TextureSurface::Opaque);
    world.install(&mut renderer, true);
    let (draws, submitted) = mover_draws(&mut renderer, &[4, 5, 6]);
    assert_eq!(draws, [(4, 0..9), (5, 9..24), (6, 24..33)]);
    assert_eq!(submitted, 3);
    renderer.release_level_resources();
    eprintln!("[ShadowWorldFrameProof] mover shadow draws: 3 adapter frames executed");
}

// A selected static light shows its highlight and near shadow on a mover only
// while it is promoted. Nothing but the see-through mover is in its reach here,
// so that mover alone must promote it, and still draw into none of its shadow.
#[test]
fn a_see_through_mover_alone_promotes_the_static_light_on_it_and_casts_nothing() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut world = mixed_world();
    world.lights[0].is_dynamic = false;
    world.install(&mut renderer, true);

    let (draws, submitted) = mover_draws(&mut renderer, &[6]);
    let full = renderer.full();
    let promoted = &renderer.level().promoted_baked_records;
    assert_eq!(promoted.len(), 1, "the light holds a slot for the mover");
    assert!(promoted[0].weight > 0.0);
    assert_eq!(ids(&full.mover_receiver_aabbs), [6]);
    assert!(full.mover_occluder_aabbs.is_empty());
    assert!(draws.is_empty() && submitted == 0, "{draws:?}");
    assert_eq!(full.promoted_entity_occluders_submitted, 0);

    // Beside movers that cast, the same light's shadow holds theirs alone.
    let (draws, submitted) = mover_draws(&mut renderer, &[4, 5, 6]);
    assert_eq!(draws, [(4, 0..9), (5, 9..12), (5, 21..24)]);
    assert_eq!(submitted, 2);
    assert_eq!(renderer.full().promoted_entity_occluders_submitted, 2);
    renderer.release_level_resources();
    eprintln!("[ShadowWorldFrameProof] see-through promotion: 2 adapter frames executed");
}
