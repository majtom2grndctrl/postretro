// One frame's draw order over the flat units in view.
// See: context/lib/rendering_pipeline.md §7.3a

use glam::Vec3;

use super::graph::DrawGraph;
use super::pair::{PairScratch, Relation, ViewedUnit, relate};
use super::view::{Projected, ScreenBox, ScreenPieces, StageView};

/// One flat unit in world space, borrowed for a push. A level's units come
/// from [`super::UnitOutline`]; a unit that moves passes its own corners.
#[derive(Debug, Clone, Copy)]
pub struct SortedUnit<'a> {
    /// Unit normal of the unit's plane, either way round.
    pub normal: Vec3,
    /// Any point in the plane.
    pub point: Vec3,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
    /// The corners of the convex hull of every piece.
    pub hull: &'a [Vec3],
    /// Every convex piece's corners in ring order, end to end.
    pub corners: &'a [Vec3],
    /// Where each piece ends in `corners`.
    pub piece_ends: &'a [u32],
}

/// The sorted stage's ordering, its buffers kept across frames.
#[derive(Debug, Default)]
pub struct SortedStageOrder {
    view: Option<StageView>,
    units: Vec<ViewedUnit>,
    /// Each unit's extent on screen.
    boxes: Vec<ScreenBox>,
    /// What the caller named each unit in `units`.
    ids: Vec<u32>,
    hulls: Vec<Vec3>,
    pieces: ScreenPieces,
    scratch: PairScratch,
    graph: DrawGraph,
    order: Vec<u32>,
}

impl SortedStageOrder {
    /// Start a frame's order through `view`, dropping the last one.
    pub fn begin(&mut self, view: StageView) {
        self.clear();
        self.view = Some(view);
    }

    /// Add a unit the caller knows as `id`. A unit wholly outside the view is
    /// left out: it draws nothing. One seen edge-on stays, ordered with none.
    /// Call [`Self::begin`] first.
    pub fn push(&mut self, id: u32, unit: SortedUnit<'_>) {
        let Some(view) = self.view.as_ref() else {
            return;
        };
        let first_piece = self.pieces.len();
        let mut in_view = false;
        let mut start = 0;
        for &end in unit.piece_ends {
            let polygon = &unit.corners[start..end as usize];
            in_view |= self.pieces.push(view, polygon) != Projected::Outside;
            start = end as usize;
        }
        if !in_view {
            return;
        }
        let first_corner = self.hulls.len() as u32;
        self.hulls.extend_from_slice(unit.hull);
        let eye_height = unit.normal.dot(view.eye - unit.point);
        let nearest = view.eye.clamp(unit.bounds_min, unit.bounds_max);
        let pieces = first_piece..self.pieces.len();
        self.boxes
            .push(ScreenBox::around(self.pieces.slice(&pieces)));
        self.units.push(ViewedUnit {
            normal: unit.normal,
            point: unit.point,
            eye_height,
            nearness: view.nearness(unit.normal, eye_height),
            hull: first_corner..self.hulls.len() as u32,
            pieces,
            distance: nearest.distance_squared(view.eye),
        });
        self.ids.push(id);
    }

    /// The pushed units' ids, first drawn first. Where two share a pixel the
    /// nearer one there comes later; two in one plane go by push order. Units
    /// caught in a ring go side by side, by nearer bounds, then push order,
    /// and everything outside the ring keeps its true place. The same pushes
    /// through the same view give the same order.
    pub fn resolve(&mut self) -> &[u32] {
        self.graph.reset(self.units.len());
        for (second, extent) in self.boxes.iter().enumerate() {
            for (first, earlier) in self.boxes[..second].iter().enumerate() {
                if !earlier.meets(extent) {
                    continue;
                }
                let relation = relate(
                    &self.units[first],
                    &self.units[second],
                    &self.hulls,
                    &self.pieces,
                    &mut self.scratch,
                );
                if matches!(
                    relation,
                    Relation::SecondOver | Relation::Flush | Relation::Tangled
                ) {
                    self.graph.draws_before(first, second);
                }
                if matches!(relation, Relation::FirstOver | Relation::Tangled) {
                    self.graph.draws_before(second, first);
                }
            }
        }
        self.order.clear();
        let units = &self.units;
        self.graph.order_into(&mut self.order, |ring| {
            ring.sort_unstable_by(|&a, &b| {
                let distance = |unit: u32| units[unit as usize].distance;
                distance(b).total_cmp(&distance(a)).then(a.cmp(&b))
            });
        });
        for unit in &mut self.order {
            *unit = self.ids[*unit as usize];
        }
        &self.order
    }

    /// Drop the last frame's units, keeping the buffers.
    pub fn clear(&mut self) {
        self.view = None;
        self.units.clear();
        self.boxes.clear();
        self.ids.clear();
        self.hulls.clear();
        self.pieces.clear();
        self.order.clear();
    }

    /// The order [`Self::resolve`] last settled.
    pub fn order(&self) -> &[u32] {
        &self.order
    }

    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.units.capacity()
            + self.boxes.capacity()
            + self.ids.capacity()
            + self.hulls.capacity()
            + self.pieces.capacity()
            + self.scratch.capacity()
            + self.graph.capacity()
            + self.order.capacity()
    }
}
