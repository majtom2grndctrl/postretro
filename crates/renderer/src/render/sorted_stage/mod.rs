// The sorted stage: a level's glass faces and fluid planes, drawn back to
// front in one pass after everything opaque.
// Submodules: the level's panes and their draws (`panes.rs`), the glass
// pipeline (`pipeline.rs`). The order itself is
// `postretro_render_cpu::sorted_stage`; the pass is `renderer_fluid_frame.rs`.
// See: context/lib/rendering_pipeline.md §7.3a

mod panes;
pub(crate) mod pipeline;

use glam::{Mat4, Vec3};
use postretro_render_cpu::sorted_stage::{SortedStageOrder, StageView};
use postretro_visibility::VisibleCells;

use super::fluid_surface::InstalledFluidSurfaces;
pub(in crate::render) use panes::LevelPanes;

/// One frame's sorted units. Every buffer is kept, so a warm frame sorts
/// without allocating.
///
/// A unit's id is its fluid plane's index, or for a pane its index past the
/// level's planes. Units push in id order, so an id is also the stable index
/// the order's ties fall back to.
#[derive(Default)]
pub(in crate::render) struct SortedStage {
    order: SortedStageOrder,
    /// Fluid planes the level holds, drawn or not: where pane ids start.
    plane_count: u32,
    draws_fluid: bool,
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
}

impl SortedStage {
    /// Sort the units this frame draws: every plane of a fluid volume drawn
    /// this frame, and every pane that faces `eye` from a `visible` cell. The
    /// order drops what lies outside `view_proj`.
    pub(in crate::render) fn sort(
        &mut self,
        fluids: Option<&InstalledFluidSurfaces>,
        panes: &LevelPanes,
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
        let first = self.plane_count;
        self.order
            .order()
            .chunk_by(move |&a, &b| (a < first) == (b < first))
            .map(move |ids| {
                if ids[0] < first {
                    StageRun::Fluid(ids)
                } else {
                    StageRun::Panes { ids, first }
                }
            })
    }

    /// Forget the last frame's units: their ids index a level now gone.
    pub(in crate::render) fn clear(&mut self) {
        self.order.clear();
        self.plane_count = 0;
        self.draws_fluid = false;
    }
}

#[cfg(test)]
mod tests;
