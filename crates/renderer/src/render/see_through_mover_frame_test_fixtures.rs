//! Fixtures for the see-through mover GPU proofs: a mover of textured quads,
//! each face in the class its bucket wears, standing in an installed level.
//! See: context/lib/rendering_pipeline.md §7.2, §7.3a

use glam::{Mat4, Vec2, Vec3};
use postretro_level_format::geometry::Vertex;
use postretro_level_format::kinematic_geometry::KinematicFaceMeta;
use postretro_level_loader::KinematicGeometry;
use postretro_render_cpu::ghost_instance::{GhostInstanceLook, KinematicGhostInstance};

use super::Renderer;
use super::cutout_frame_test_fixtures::texel_point;
use super::glossy_overlay_frame_test_fixtures::FixtureFace;
use super::glossy_overlay_gate_frame_fixtures::{MOVER, mover_of, set_mover};
use super::rigid_occluder_depth::MoverOccluderAabb;

/// One mover of `faces`, each a brush of its own seen from both sides, its
/// texture spanning it once from its first corner, as a level's quads wear it.
pub(super) fn door_of(faces: &[FixtureFace]) -> KinematicGeometry {
    const UVS: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let mut geometry = mover_of(&faces[0].corners, [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]);
    let mover = &mut geometry.movers[0];
    let quad = std::mem::take(&mut mover.vertices);
    let both_sides = std::mem::take(&mut mover.indices);
    for (brush, face) in faces.iter().enumerate() {
        let base = mover.vertices.len() as u32;
        let corners = quad.iter().zip(face.corners).zip(UVS);
        mover
            .vertices
            .extend(corners.map(|((vertex, position), uv)| Vertex {
                position,
                uv,
                normal_oct: face.normal_oct,
                tangent_packed: [0; 2],
                ..vertex.clone()
            }));
        mover
            .indices
            .extend(both_sides.iter().map(|index| base + index));
        mover.face_meta.push(KinematicFaceMeta {
            leaf_index: 0,
            texture_index: face.bucket,
            source_brush: brush as u32,
        });
    }
    geometry
}

/// Replace the level's movers with `geometry`, each face in the class of the
/// level's texture its bucket names, as a level build leaves them.
pub(super) fn install_movers(renderer: &mut Renderer, geometry: &KinematicGeometry) {
    let device = renderer.device.clone();
    let level = renderer.level_mut();
    let materials = level.gpu_textures.len();
    let surfaces = level.texture_surfaces.clone();
    level
        .kinematic
        .replace_geometry_wearing(&device, geometry, materials, &surfaces);
    let (full, level) = (renderer.full(), renderer.level());
    full.kinematic_brush
        .see_through_pipelines()
        .prepare(&renderer.device, level);
    full.kinematic_ghost
        .cutout_pipelines()
        .prepare(&renderer.device, level);
}

/// [`install_movers`] with the one mover [`door_of`] `faces`.
pub(super) fn install_door(renderer: &mut Renderer, faces: &[FixtureFace]) {
    install_movers(renderer, &door_of(faces));
}

/// The mover at `pose` with its bounds, as a frame of play gives both, so it
/// can promote a static light that reaches it; or no mover.
pub(super) fn set_mover_and_bounds(renderer: &mut Renderer, pose: Option<Mat4>) {
    set_mover(renderer, pose);
    let bounds: Vec<_> = pose
        .map(|pose| MoverOccluderAabb {
            mover_id: MOVER,
            world_aabb: renderer
                .level()
                .kinematic
                .mover_bounds(MOVER)
                .expect("the level holds the mover")
                .transformed(&pose),
        })
        .into_iter()
        .collect();
    renderer.set_mover_aabbs(&bounds);
}

/// [`texel_point`] of a mover's `face` where `pose` puts it.
pub(super) fn posed_texel(pose: Mat4, face: FixtureFace, size: u32, at: Vec2) -> Vec3 {
    pose.transform_point3(texel_point(face, size, at))
}

/// Ghost each of `movers` at `pose`, half there, and no other.
pub(super) fn set_ghosts(renderer: &mut Renderer, movers: &[(u32, Mat4)]) {
    let ghosts: Vec<_> = movers
        .iter()
        .map(|&(mover_id, transform)| KinematicGhostInstance {
            mover_id,
            transform,
            look: GhostInstanceLook {
                opacity: 0.5,
                saturation: 1.0,
                tint: [1.0; 3],
            },
        })
        .collect();
    renderer.set_kinematic_ghost_draws(&ghosts);
    assert_eq!(
        renderer.full().kinematic_ghost.has_draws(),
        !movers.is_empty()
    );
}
