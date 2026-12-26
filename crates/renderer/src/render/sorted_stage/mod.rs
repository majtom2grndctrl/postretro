// The sorted stage: a level's glass faces and fluid planes, drawn back to
// front in one pass after everything opaque.
// Submodules: the level's panes and their draws (`panes.rs`), the glass
// pipeline (`pipeline.rs`). A mover's panes are `kinematic_brush/panes.rs`. The
// order itself is `postretro_render_cpu::sorted_stage`; the pass is
// `renderer_fluid_frame.rs`.
// See: context/lib/rendering_pipeline.md §7.3a

mod panes;
pub(crate) mod pipeline;

use glam::{Mat4, Vec3};
use postretro_render_cpu::sorted_stage::{SortedStageOrder, SortedUnit, StageView, UnitOutline};
use postretro_visibility::VisibleCells;

use super::fluid_surface::InstalledFluidSurfaces;
pub(in crate::render) use panes::{LevelPanes, flat_runs};

/// One frame's sorted units. Every buffer is kept, so a warm frame sorts
/// without allocating.
///
/// A unit's id is its fluid plane's index, then for a pane its index past the
/// level's planes, then for a mover's pane its index past the level's panes.
/// Units push in id order, so an id is also the stable index the order's ties
/// fall back to.
#[derive(Default)]
pub(in crate::render) struct SortedStage {
    order: SortedStageOrder,
    /// Fluid planes the level holds, drawn or not: where pane ids start.
    plane_count: u32,
    /// Where movers' pane ids start: past the planes and the level's panes.
    first_mover_pane: u32,
    draws_fluid: bool,
    /// The corners of the mover's pane being pushed, posed.
    posed_hull: Vec<Vec3>,
    posed_corners: Vec<Vec3>,
    /// Passes opened so far.
    #[cfg(test)]
    pub(in crate::render) passes: u32,
}

/// Neighbours in the order that share a pipeline and its groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render) enum StageRun<'a> {
    /// Indices into the level's fluid planes.
    Fluid(&'a [u32]),
    /// Indices into the level's panes, each `first` too high.
    Panes { ids: &'a [u32], first: u32 },
    /// Indices into the level's movers' panes, each `first` too high.
    MoverPanes { ids: &'a [u32], first: u32 },
}

impl SortedStage {
    /// Sort the units this frame draws: every plane of a fluid volume drawn
    /// this frame, every pane that faces `eye` from a `visible` cell, and each
    /// of `mover_panes` that faces it once posed: its index in the level, its
    /// outline at rest and its mover's pose, in index order. The order drops
    /// what lies outside `view_proj`.
    pub(in crate::render) fn sort<'a>(
        &mut self,
        fluids: Option<&InstalledFluidSurfaces>,
        panes: &LevelPanes,
        mover_panes: impl Iterator<Item = (u32, &'a UnitOutline, Mat4)>,
        visible: &VisibleCells,
        view_proj: Mat4,
        eye: Vec3,
    ) {
        self.order.begin(StageView::new(view_proj, eye));
        let planes = fluids.map_or(&[][..], |fluids| fluids.planes());
        self.plane_count = planes.len() as u32;
        if let Some(fluids) = fluids {
            for (id, plane) in planes.iter().enumerate() {
                if fluids.draws_slot(plane.slot) {
                    self.order.push(id as u32, plane.outline.as_unit());
                }
            }
        }
        for (index, outline) in panes.facing(visible, eye) {
            self.order.push(self.plane_count + index, outline.as_unit());
        }
        self.first_mover_pane = self.plane_count + panes.len() as u32;
        for (index, outline, pose) in mover_panes {
            let unit = posed_unit(outline, pose, &mut self.posed_hull, &mut self.posed_corners);
            if unit.normal.dot(eye - unit.point) > 0.0 {
                self.order.push(self.first_mover_pane + index, unit);
            }
        }
        let plane_count = self.plane_count;
        self.draws_fluid = self.order.resolve().iter().any(|&id| id < plane_count);
    }

    /// Whether any unit is in view: an empty stage opens no pass.
    pub(in crate::render) fn has_draws(&self) -> bool {
        !self.order.order().is_empty()
    }

    /// Whether a fluid plane is in view. Fluid's own passes gate on this, so
    /// a pane in view changes none of them.
    pub(in crate::render) fn draws_fluid(&self) -> bool {
        self.draws_fluid
    }

    /// The sorted units, farthest first, in runs that share a pipeline.
    pub(in crate::render) fn runs(&self) -> impl Iterator<Item = StageRun<'_>> {
        let (panes, mover_panes) = (self.plane_count, self.first_mover_pane);
        let kind = move |id: u32| (id < panes, id < mover_panes);
        self.order
            .order()
            .chunk_by(move |&a, &b| kind(a) == kind(b))
            .map(move |ids| match kind(ids[0]) {
                (true, _) => StageRun::Fluid(ids),
                (false, true) => StageRun::Panes { ids, first: panes },
                (false, false) => StageRun::MoverPanes {
                    ids,
                    first: mover_panes,
                },
            })
    }

    /// Forget the last frame's units: their ids index a level now gone.
    pub(in crate::render) fn clear(&mut self) {
        self.order.clear();
        self.plane_count = 0;
        self.first_mover_pane = 0;
        self.draws_fluid = false;
    }
}

/// `outline` where `pose`, a rigid transform, puts it, in the caller's buffers.
/// Its bounds are the posed corners', so a turned pane keeps a tight box.
fn posed_unit<'a>(
    outline: &'a UnitOutline,
    pose: Mat4,
    hull: &'a mut Vec<Vec3>,
    corners: &'a mut Vec<Vec3>,
) -> SortedUnit<'a> {
    let rest = outline.as_unit();
    let posed = |points: &[Vec3], into: &mut Vec<Vec3>| {
        into.clear();
        into.extend(points.iter().map(|&point| pose.transform_point3(point)));
    };
    posed(rest.hull, hull);
    posed(rest.corners, corners);
    let point = pose.transform_point3(rest.point);
    let (bounds_min, bounds_max) = corners
        .iter()
        .fold((point, point), |(min, max), &p| (min.min(p), max.max(p)));
    SortedUnit {
        normal: pose.transform_vector3(rest.normal).normalize(),
        point,
        bounds_min,
        bounds_max,
        hull,
        corners,
        piece_ends: rest.piece_ends,
    }
}

#[cfg(test)]
mod tests;
