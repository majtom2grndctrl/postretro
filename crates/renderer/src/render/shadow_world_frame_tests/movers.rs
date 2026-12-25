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
        path: String::new(),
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
    renderer.set_mover_occluder_aabbs(&bounds);
    frame(renderer, true, VisibleCells::DrawAll, &[]);
    let full = renderer.full();
    (
        full.rigid_occluder_depth.take_recorded(),
        full.spot_entity_occluders_submitted,
    )
}

#[test]
fn a_see_through_mover_brush_is_in_no_lights_shadow_draws() {
    let Some(mut renderer) = renderer() else {
        return;
    };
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
    world.install(&mut renderer, true);

    let (draws, submitted) = mover_draws(&mut renderer, &[4, 5, 6]);
    assert_eq!(draws, [(4, 0..9), (5, 9..12), (5, 21..24)]);
    assert_eq!(submitted, 2, "the glass mover is no occluder");
    // Static-light promotion reads this list too.
    let occluders = |renderer: &Renderer| -> Vec<u32> {
        let bounds = &renderer.full().mover_occluder_aabbs;
        bounds.iter().map(|mover| mover.mover_id).collect()
    };
    assert_eq!(occluders(&renderer), [4, 5]);

    let (draws, submitted) = mover_draws(&mut renderer, &[6]);
    assert!(draws.is_empty() && submitted == 0);
    assert!(occluders(&renderer).is_empty());

    // The same movers over an all-opaque table cast whole, one draw each.
    world.surfaces.fill(TextureSurface::Opaque);
    world.install(&mut renderer, true);
    let (draws, submitted) = mover_draws(&mut renderer, &[4, 5, 6]);
    assert_eq!(draws, [(4, 0..9), (5, 9..24), (6, 24..33)]);
    assert_eq!(submitted, 3);
    renderer.release_level_resources();
    eprintln!("[ShadowWorldFrameProof] mover shadow draws: 3 adapter frames executed");
}
