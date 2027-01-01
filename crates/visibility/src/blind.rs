// The all-directions walk from one eye, and whether it sees past a set of cells.
// See: context/lib/rendering_pipeline.md §2

use glam::{Mat4, Vec3, Vec4};
use postretro_level_loader::LevelWorld;

use crate::region_walk::{PortalWalkScratch, SeededWalk, portal_walk_seeded};
use crate::visibility::FrustumPlane;

/// Depth range of each face's projection, metres: the render camera's.
const NEAR: f32 = 0.1;
const FAR: f32 = 4096.0;

/// View direction and up vector of each cube face; +Y is world up.
const CUBE_FACES: [(Vec3, Vec3); 6] = [
    (Vec3::X, Vec3::Y),
    (Vec3::NEG_X, Vec3::Y),
    (Vec3::Z, Vec3::Y),
    (Vec3::NEG_Z, Vec3::Y),
    (Vec3::Y, Vec3::Z),
    (Vec3::NEG_Y, Vec3::Z),
];

/// What an eye sees past a set of cells, whichever way it looks. Only
/// [`Blind::Blind`] says it sees nothing past them; every other answer must be
/// read as seeing out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blind {
    /// Every cell the eye reaches is in the set.
    Blind,
    /// The eye reaches this cell outside the set, the first in walk order.
    Sees { cell: u32 },
    /// A walk hit the step cap, so its reach is not known.
    Capped,
    /// Nothing to walk: the world has no portals, or a face reached no cell.
    NoReach,
    /// The eye is in a solid or exterior cell.
    EyeNotInOpenCell,
}

/// Whether an eye at `eye` sees out of `cells` (ascending), under door state
/// `blocked_portals`, `true` for a portal a closed door seals.
pub fn blind(
    eye: Vec3,
    cells: &[u32],
    world: &LevelWorld,
    blocked_portals: &[bool],
    scratch: &mut PortalWalkScratch,
) -> Blind {
    debug_assert!(cells.is_sorted(), "a cell set ascends");
    let mut past = None;
    let walked = walk_all_directions(eye, world, blocked_portals, scratch, |reached| {
        past = past.or_else(|| {
            let outside = |cell: &&u32| cells.binary_search(cell).is_err();
            reached.iter().find(outside).copied()
        });
        past.is_none()
    });
    match (walked, past) {
        (_, Some(cell)) => Blind::Sees { cell },
        (Err(unread), None) => unread,
        (Ok(()), None) => Blind::Blind,
    }
}

/// Every cell an eye at `eye` reaches, whichever way it looks, ascending; or
/// why its reach is not known, one of [`Blind`]'s last three.
pub fn cells_in_all_directions(
    eye: Vec3,
    world: &LevelWorld,
    blocked_portals: &[bool],
    scratch: &mut PortalWalkScratch,
) -> Result<Vec<u32>, Blind> {
    let mut cells = Vec::new();
    walk_all_directions(eye, world, blocked_portals, scratch, |reached| {
        cells.extend_from_slice(reached);
        true
    })?;
    cells.sort_unstable();
    cells.dedup();
    Ok(cells)
}

/// Six 90° seeded walks from the eye's own cell, one per cube face, the near
/// plane through the eye. `visit` takes that cell, then each face's reach in
/// turn, and returns whether to go on.
fn walk_all_directions(
    eye: Vec3,
    world: &LevelWorld,
    blocked_portals: &[bool],
    scratch: &mut PortalWalkScratch,
    mut visit: impl FnMut(&[u32]) -> bool,
) -> Result<(), Blind> {
    // The frame loop draws everything in a level with no portals.
    if !world.has_portals {
        return Err(Blind::NoReach);
    }
    let seed = world.locate_cell(eye);
    if !world
        .cells
        .get(seed)
        .is_some_and(|cell| !cell.is_solid && !cell.is_exterior)
    {
        return Err(Blind::EyeNotInOpenCell);
    }
    // An eye outside the set sees out of it before any walk.
    if !visit(&[seed as u32]) {
        return Ok(());
    }
    for (direction, up) in CUBE_FACES {
        let near = FrustumPlane {
            normal: direction,
            dist: -direction.dot(eye),
        };
        let view = glam::camera::rh::view::look_at_mat4(eye, eye + direction, up);
        match portal_walk_seeded(
            eye,
            face_projection() * view,
            near,
            &[seed],
            world,
            blocked_portals,
            scratch,
        ) {
            SeededWalk::Tripped { .. } => return Err(Blind::Capped),
            SeededWalk::Completed { reached: [] } => return Err(Blind::NoReach),
            SeededWalk::Completed { reached } => {
                if !visit(reached) {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

/// A square 90° projection. Written out, since its focal length is exactly 1
/// and a tangent of 45° in `f32` is not on every platform.
fn face_projection() -> Mat4 {
    let depth = 1.0 / (FAR - NEAR);
    Mat4::from_cols(
        Vec4::X,
        Vec4::Y,
        Vec4::new(0.0, 0.0, -FAR * depth, -1.0),
        Vec4::new(0.0, 0.0, -NEAR * FAR * depth, 0.0),
    )
}

#[cfg(test)]
mod cost_tests;
#[cfg(test)]
mod tests;
