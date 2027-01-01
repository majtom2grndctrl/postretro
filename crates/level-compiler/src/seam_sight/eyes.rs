//! Where the seam checks put an eye: the places a player who touches a seam's
//! brushes could look from.
//! See: context/lib/build_pipeline.md §PRL section IDs (Seam compile checks)

use glam::Vec3;
use postretro_level_format::environment_volumes::EnvironmentBrush;
use postretro_level_loader::{CellLocatorChild, LevelWorld};

/// Metres between tried eyes across a brush, until [`MAX_EYES_ACROSS`] of them
/// would not span it.
const EYE_SPACING_METERS: f32 = 1.0;
const MIN_EYES_ACROSS: usize = 3;
const MAX_EYES_ACROSS: usize = 16;
/// Heights tried from a brush's floor to its top, for a player who jumps, rides
/// or crouches.
const EYES_UP: usize = 3;

/// The usual player's height, standing and crouched. A map does not say how tall
/// its player is.
const STANDING_METERS: f32 = 2.0;
const CROUCHED_METERS: f32 = 1.2;
/// How far up that player's body the eye is, in either pose.
const EYE_SHARE: f32 = 0.75;

/// A stretch of one vertical line, engine metres: its low end and its high end.
type Span = (f32, f32);

/// Eyes over a grid of columns through each brush: one standing on each floor
/// the brush meets a player on, and [`EYES_UP`] inside the brush, less those too
/// near the floor for a player's eye. A standing eye may be over a low brush,
/// and so in no cell of `seam`.
pub(super) fn player_eyes(
    brushes: &[EnvironmentBrush],
    seam: &[u32],
    world: &LevelWorld,
) -> Vec<Vec3> {
    let level = open_height(world);
    let across = |length: f32| {
        ((length / EYE_SPACING_METERS).ceil() as usize).clamp(MIN_EYES_ACROSS, MAX_EYES_ACROSS)
    };
    let share = |at: usize, of: usize| (at as f32 + 0.5) / of as f32;
    let mut eyes = Vec::new();
    for brush in brushes {
        for &cell in seam {
            let bounds = &world.cells[cell as usize];
            let min = bounds.bounds_min.max(Vec3::from(brush.aabb_min));
            let size = bounds.bounds_max.min(Vec3::from(brush.aabb_max)) - min;
            if size.min_element() <= 0.0 {
                continue;
            }
            let (along_x, along_z) = (across(size.x), across(size.z));
            for column in 0..along_x * along_z {
                let x = min.x + size.x * share(column % along_x, along_x);
                let z = min.z + size.z * share(column / along_x, along_z);
                let Some((low, high)) = brush_span(brush, x, z) else {
                    continue;
                };
                // Cells over one another share a column: each height is one's.
                let in_cell = |y: f32| world.locate_cell(Vec3::new(x, y, z)) == cell as usize;
                let mut add = |y: f32| eyes.push(Vec3::new(x, y, z));
                for (floor, ceiling) in open_runs(world, x, z, level) {
                    let room = ceiling - floor;
                    let body = room.min(STANDING_METERS);
                    let (feet, head) = (low.max(floor), high.min(floor + body));
                    if feet < head && in_cell((feet + head) * 0.5) {
                        add(floor + body * EYE_SHARE);
                    }
                    let lowest = floor + room.min(CROUCHED_METERS) * EYE_SHARE;
                    let (from, to) = (low.max(lowest), high.min(ceiling));
                    (0..EYES_UP)
                        .map(|at| min.y + size.y * share(at, EYES_UP))
                        .filter(|&y| (from..=to).contains(&y) && in_cell(y))
                        .for_each(&mut add);
                }
            }
        }
    }
    eyes
}

/// The heights the level's open cells reach between.
fn open_height(world: &LevelWorld) -> Span {
    world
        .cells
        .iter()
        .filter(|cell| !cell.is_solid && !cell.is_exterior)
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), cell| {
            (low.min(cell.bounds_min.y), high.max(cell.bounds_max.y))
        })
}

/// What `brush` holds of the vertical line through `x`, `z`.
fn brush_span(brush: &EnvironmentBrush, x: f32, z: f32) -> Option<Span> {
    let mut span = (brush.aabb_min[1], brush.aabb_max[1]);
    for plane in &brush.planes {
        let [normal_x, rise, normal_z] = plane.normal;
        let left = plane.distance - normal_x * x - normal_z * z;
        if rise.abs() < 1e-6 {
            if left < 0.0 {
                return None;
            }
        } else if rise > 0.0 {
            span.1 = span.1.min(left / rise);
        } else {
            span.0 = span.0.max(left / rise);
        }
    }
    (span.0 < span.1).then_some(span)
}

/// The open stretches of the vertical line through `x`, `z` within `level`,
/// lowest first, whatever cells each passes through.
fn open_runs(world: &LevelWorld, x: f32, z: f32, level: Span) -> Vec<Span> {
    let mut runs: Vec<Span> = Vec::new();
    let mut pending = vec![(world.cell_locator_root, level)];
    while let Some((child, (low, high))) = pending.pop() {
        let node = match child {
            CellLocatorChild::Node(node) => &world.cell_locator_nodes[node],
            CellLocatorChild::Cell(cell) => {
                let cell = &world.cells[cell];
                if cell.is_solid || cell.is_exterior {
                    continue;
                }
                match runs.last_mut() {
                    Some(run) if run.1 == low => run.1 = high,
                    _ => runs.push((low, high)),
                }
                continue;
            }
        };
        let side = |y: f32| node.plane_normal.dot(Vec3::new(x, y, z)) - node.plane_distance;
        // The locator's rule: on the plane is front.
        let child_at = |side: f32| if side >= 0.0 { node.front } else { node.back };
        let (at_low, at_high) = (side(low), side(high));
        if (at_low >= 0.0) == (at_high >= 0.0) {
            pending.push((child_at(at_low), (low, high)));
        } else {
            let cut = low + (high - low) * (at_low / (at_low - at_high));
            pending.push((child_at(at_high), (cut, high)));
            pending.push((child_at(at_low), (low, cut)));
        }
    }
    runs
}
