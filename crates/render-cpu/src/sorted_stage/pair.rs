// Which of two flat units draws over the other where they share a pixel.
// See: context/lib/rendering_pipeline.md §7.3a

use std::ops::Range;

use glam::{Vec2, Vec3};

use super::view::{ScreenPieces, clip_polygon, doubled_area};

/// Metres off a plane that still count as in it: a pane's foot at a pool's
/// level stands on the water, and two faces a hair apart are flush.
const PLANE_TOLERANCE: f32 = 1.0e-3;

/// Nearness differences below these shares, of the nearer surface and of the
/// terms summed, are rounding.
const NEARNESS_TOLERANCE: f32 = 1.0e-4;
const NEARNESS_ROUNDING: f32 = 1.0e-6;

/// Doubled clip-unit area, about a 4K pixel, under which the side a pair
/// disagrees on is a sliver no tangle comes from.
const MIN_TANGLE_DOUBLED_AREA: f32 = 1.0e-6;

/// One unit in view, ready to compare.
#[derive(Debug, Clone)]
pub(super) struct ViewedUnit {
    pub normal: Vec3,
    pub point: Vec3,
    /// The eye's signed height over the unit's plane.
    pub eye_height: f32,
    /// [`super::view::StageView::nearness`] of the plane.
    pub nearness: Vec3,
    /// Into the shared hull corners.
    pub hull: Range<u32>,
    /// Into the shared screen pieces.
    pub pieces: Range<u32>,
    /// Square distance from the eye to the unit's bounds.
    pub distance: f32,
}

/// How a pair draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Relation {
    /// No pixel in common.
    Apart,
    FirstOver,
    SecondOver,
    /// One surface where they meet: the stable index settles it.
    Flush,
    /// Each over the other somewhere.
    Tangled,
}

/// Where a unit's hull lies against another unit's plane, seen from the eye.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Near,
    Far,
    In,
    Across,
}

fn side_of(hull: &[Vec3], plane: &ViewedUnit) -> Side {
    if plane.eye_height.abs() <= PLANE_TOLERANCE {
        // The eye is in the plane, so neither side is nearer.
        return Side::Across;
    }
    let (mut near, mut far) = (false, false);
    for &corner in hull {
        let height = plane.normal.dot(corner - plane.point) * plane.eye_height.signum();
        near |= height > PLANE_TOLERANCE;
        far |= height < -PLANE_TOLERANCE;
    }
    match (near, far) {
        (true, true) => Side::Across,
        (true, false) => Side::Near,
        (false, true) => Side::Far,
        (false, false) => Side::In,
    }
}

/// What the two planes settle alone, for any pixel the pair shares.
fn settled_by_sides(
    first_hull: &[Vec3],
    first: &ViewedUnit,
    second_hull: &[Vec3],
    second: &ViewedUnit,
) -> Option<Relation> {
    let first_side = side_of(first_hull, second);
    let second_side = side_of(second_hull, first);
    if first_side == Side::In || second_side == Side::In {
        return Some(Relation::Flush);
    }
    let first_over = first_side == Side::Near || second_side == Side::Far;
    let second_over = first_side == Side::Far || second_side == Side::Near;
    match (first_over, second_over) {
        (true, false) => Some(Relation::FirstOver),
        (false, true) => Some(Relation::SecondOver),
        // Both only where rounding lets a pair meeting at a corner touch.
        _ => None,
    }
}

/// Buffers a depth comparison clips through.
#[derive(Debug, Default)]
pub(super) struct PairScratch {
    region: Vec<Vec2>,
    part: Vec<Vec2>,
    clip: Vec<Vec2>,
}

impl PairScratch {
    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.region.capacity() + self.part.capacity() + self.clip.capacity()
    }
}

/// How `first` and `second` draw. `hulls` and `pieces` hold every unit's.
pub(super) fn relate(
    first: &ViewedUnit,
    second: &ViewedUnit,
    hulls: &[Vec3],
    pieces: &ScreenPieces,
    scratch: &mut PairScratch,
) -> Relation {
    let hull = |unit: &ViewedUnit| &hulls[unit.hull.start as usize..unit.hull.end as usize];
    let mut settled = None;
    let mut asked = false;
    let (mut shares, mut first_over, mut second_over) = (false, false, false);
    for a in pieces.slice(&first.pieces) {
        for b in pieces.slice(&second.pieces) {
            if !pieces.overlap(a, b) {
                continue;
            }
            if !asked {
                settled = settled_by_sides(hull(first), first, hull(second), second);
                asked = true;
            }
            if let Some(relation) = settled {
                return relation;
            }
            shares = true;
            pieces.shared_region(a, b, &mut scratch.region, &mut scratch.clip);
            let (nearer, farther) = compare_nearness(first.nearness, second.nearness, scratch);
            first_over |= nearer;
            second_over |= farther;
            if first_over && second_over {
                return Relation::Tangled;
            }
        }
    }
    match (shares, first_over, second_over) {
        (false, ..) => Relation::Apart,
        (true, true, _) => Relation::FirstOver,
        (true, false, true) => Relation::SecondOver,
        (true, false, false) => Relation::Flush,
    }
}

/// Whether the first plane is nearer, and whether the second is, anywhere in
/// the scratch's shared region. Both nearnesses are linear on screen, so the
/// region's corners hold the extremes.
fn compare_nearness(first: Vec3, second: Vec3, scratch: &mut PairScratch) -> (bool, bool) {
    let difference = first - second;
    let rounding = (first.abs() + second.abs()).element_sum() * NEARNESS_ROUNDING;
    let (mut nearer, mut farther) = (false, false);
    for p in &scratch.region {
        let at = p.extend(1.0);
        let tolerance = first.dot(at).max(second.dot(at)).abs() * NEARNESS_TOLERANCE + rounding;
        nearer |= difference.dot(at) > tolerance;
        farther |= difference.dot(at) < -tolerance;
    }
    if nearer && farther {
        nearer = part_covers_a_pixel(difference, scratch);
        farther = part_covers_a_pixel(-difference, scratch);
    }
    (nearer, farther)
}

/// Whether the shared region where `difference` is positive is wider than a
/// sliver.
fn part_covers_a_pixel(difference: Vec3, scratch: &mut PairScratch) -> bool {
    scratch.part.clear();
    scratch.part.extend_from_slice(&scratch.region);
    clip_polygon(
        &mut scratch.part,
        &mut scratch.clip,
        |p| difference.dot(p.extend(1.0)),
        |a, b, t| a.lerp(b, t),
    );
    doubled_area(&scratch.part).abs() > MIN_TANGLE_DOUBLED_AREA
}
