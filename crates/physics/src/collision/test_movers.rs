// Door fixtures for shot, splash and sight tests across crates.
// See: context/lib/testing_guide.md §4 (Test fixtures)

use std::collections::HashMap;

use glam::{Quat, Vec3};
use postretro_entities::Transform;
use postretro_level_format::kinematic_geometry::KinematicFaceMeta;
use postretro_level_format::surface_class::TextureSurface;

use super::moving::{MoverCollider, MoverPose, MoverPoseSource};
use super::test_surfaces::{fence, glass};

/// A closed box door, local to its origin: `half_thickness` along X, `height`
/// up from the origin, `half_width` along Z. Its sides come two triangles
/// each, facing -Z, +Z, down, up, -X and +X.
pub fn door_slab_triangles(
    half_thickness: f32,
    height: f32,
    half_width: f32,
) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let (x, y1, z) = (half_thickness, height, half_width);
    let vertices = vec![
        Vec3::new(-x, 0.0, -z),
        Vec3::new(x, 0.0, -z),
        Vec3::new(x, y1, -z),
        Vec3::new(-x, y1, -z),
        Vec3::new(-x, 0.0, z),
        Vec3::new(x, 0.0, z),
        Vec3::new(x, y1, z),
        Vec3::new(-x, y1, z),
    ];
    let triangles = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 6, 2],
        [3, 7, 6],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];
    (vertices, triangles)
}

/// [`door_slab_triangles`] as a mover collider.
pub fn door_slab(
    mover_id: u32,
    half_thickness: f32,
    height: f32,
    half_width: f32,
) -> MoverCollider {
    let (vertices, triangles) = door_slab_triangles(half_thickness, height, half_width);
    MoverCollider::from_local_triangles(mover_id, &vertices, &triangles)
        .expect("door slab is a valid mesh")
}

/// [`door_slab`] as one brush wearing `surface` on every side.
pub fn surfaced_door_slab(
    mover_id: u32,
    half_thickness: f32,
    height: f32,
    half_width: f32,
    surface: TextureSurface,
) -> MoverCollider {
    let brush = slab_brush(half_thickness, height, half_width, [surface; 6]);
    boxed_mover(mover_id, &[brush])
}

/// An opaque [`door_slab`] whose every side wears the level's texture `texture`.
pub fn textured_door_slab(
    mover_id: u32,
    half_thickness: f32,
    height: f32,
    half_width: f32,
    texture: u16,
) -> MoverCollider {
    let face = KinematicFaceMeta {
        leaf_index: 0,
        texture_index: texture.into(),
        source_brush: 0,
    };
    door_slab(mover_id, half_thickness, height, half_width)
        .with_face_surfaces(&[face; 6], |_| TextureSurface::Opaque)
}

/// [`door_slab`] as one brush wearing `broad` on its two large faces and
/// opaque on the four edges between them: a gate as mappers texture one.
pub fn trimmed_door_slab(
    mover_id: u32,
    half_thickness: f32,
    height: f32,
    half_width: f32,
    broad: TextureSurface,
) -> MoverCollider {
    let brush = slab_brush(half_thickness, height, half_width, trimmed(broad));
    boxed_mover(mover_id, &[brush])
}

/// The sides of a [`door_slab_triangles`] box wearing `broad` across X and
/// opaque edges.
pub fn trimmed(broad: TextureSurface) -> [TextureSurface; 6] {
    const EDGE: TextureSurface = TextureSurface::Opaque;
    [EDGE, EDGE, EDGE, EDGE, broad, broad]
}

/// How far an opaque post of [`panelled_door`] reaches along Z to each side,
/// and how far its panels do beyond that.
pub const POST_REACH: f32 = 0.5;
pub const PANEL_REACH: f32 = 2.0;

/// A door of three brushes side by side along Z: an opaque post about the
/// origin, a cutout panel on its +Z side and a glass one on its -Z side.
pub fn panelled_door(mover_id: u32, half_thickness: f32, height: f32) -> MoverCollider {
    let brush = |z0, z1, surface| BoxBrush {
        min: Vec3::new(-half_thickness, 0.0, z0),
        max: Vec3::new(half_thickness, height, z1),
        sides: [surface; 6],
    };
    boxed_mover(
        mover_id,
        &[
            brush(-POST_REACH, POST_REACH, TextureSurface::Opaque),
            brush(POST_REACH, PANEL_REACH, fence()),
            brush(-PANEL_REACH, -POST_REACH, glass()),
        ],
    )
}

/// One box brush of a [`boxed_mover`], local to the mover's origin.
#[derive(Debug, Clone, Copy)]
pub struct BoxBrush {
    pub min: Vec3,
    pub max: Vec3,
    /// What each side wears, in [`door_slab_triangles`]'s order.
    pub sides: [TextureSurface; 6],
}

fn slab_brush(
    half_thickness: f32,
    height: f32,
    half_width: f32,
    sides: [TextureSurface; 6],
) -> BoxBrush {
    BoxBrush {
        min: Vec3::new(-half_thickness, 0.0, -half_width),
        max: Vec3::new(half_thickness, height, half_width),
        sides,
    }
}

/// A mover of box brushes, each a source brush of its own.
pub fn boxed_mover(mover_id: u32, brushes: &[BoxBrush]) -> MoverCollider {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    let mut faces = Vec::new();
    let mut surfaces = Vec::new();
    for (source_brush, brush) in (0u32..).zip(brushes) {
        let half = (brush.max - brush.min) * 0.5;
        let foot = Vec3::new(brush.min.x + half.x, brush.min.y, brush.min.z + half.z);
        let (corners, sides) = door_slab_triangles(half.x, brush.max.y - brush.min.y, half.z);
        let base = vertices.len() as u32;
        vertices.extend(corners.into_iter().map(|corner| foot + corner));
        triangles.extend(sides.into_iter().map(|side| side.map(|index| index + base)));
        for surface in brush.sides {
            faces.push(KinematicFaceMeta {
                leaf_index: 0,
                texture_index: surfaces.len() as u32,
                source_brush,
            });
            surfaces.push(surface);
        }
    }
    MoverCollider::from_local_triangles(mover_id, &vertices, &triangles)
        .expect("box brushes are a valid mesh")
        .with_face_surfaces(&faces, |texture| surfaces[texture as usize])
}

/// A pose source holding one still transform per mover.
#[derive(Debug, Default, Clone)]
pub struct DoorPoses(pub HashMap<u32, Transform>);

impl DoorPoses {
    pub fn place(mut self, mover_id: u32, position: Vec3, rotation: Quat) -> Self {
        self.set(mover_id, position, rotation);
        self
    }

    pub fn set(&mut self, mover_id: u32, position: Vec3, rotation: Quat) {
        self.0.insert(
            mover_id,
            Transform {
                position,
                rotation,
                scale: Vec3::ONE,
            },
        );
    }
}

impl MoverPoseSource for DoorPoses {
    fn pose(&self, mover_id: u32) -> Option<MoverPose> {
        self.0.get(&mover_id).map(|transform| MoverPose {
            transform: *transform,
            linear_velocity: Vec3::ZERO,
            tick_delta: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            tick_rotation_delta: Quat::IDENTITY,
            carry_yaw: false,
            tick_dt: 1.0 / 60.0,
        })
    }
}
