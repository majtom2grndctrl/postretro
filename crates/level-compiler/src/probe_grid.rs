// The probe grid laid out once per build, with the affinity flood every SH reader shares.
// See: context/lib/build_pipeline.md §Build Cache (SH analysis)

use std::collections::HashSet;

use crate::affinity_grid::AffinityFlood;
use crate::geometry::GeometryResult;
use crate::partition::BspTree;
use crate::portals::Portal;
use crate::sh_bake::{ProbeGridLayout, ShBakeCtx, ShConfig, probe_grid_layout_of};

/// The SH probe grid and the affinity flood over it: what every probe-point
/// bake, delta bake, gate and mover stage of one build reads, laid out and
/// built once. Borrows the BSP and its exterior leaves; owns the rest.
pub(crate) struct ProbeGrid<'a> {
    pub(crate) layout: ProbeGridLayout,
    pub(crate) flood: AffinityFlood<'a>,
    /// The spacing both were built at.
    pub(crate) probe_spacing: f32,
}

impl<'a> ProbeGrid<'a> {
    /// Lay out the grid over `geometry` at `probe_spacing` and build the
    /// flood over `portals`, which share the tree's leaf ids.
    pub(crate) fn lay_out(
        geometry: &GeometryResult,
        tree: &'a BspTree,
        exterior_leaves: &'a HashSet<usize>,
        portals: &[Portal],
        probe_spacing: f32,
    ) -> Self {
        let vertices: Vec<[f32; 3]> = geometry
            .geometry
            .vertices
            .iter()
            .map(|vertex| vertex.position)
            .collect();
        Self {
            layout: probe_grid_layout_of(geometry, tree, exterior_leaves, probe_spacing),
            flood: AffinityFlood::new(&vertices, tree, exterior_leaves, portals, probe_spacing),
            probe_spacing,
        }
    }

    /// The grid a bake run outside a build lays out for itself, over its own
    /// context, portals and spacing.
    pub(crate) fn of_ctx(ctx: &ShBakeCtx<'a>, portals: &[Portal], config: &ShConfig) -> Self {
        Self::lay_out(
            ctx.geometry,
            ctx.tree,
            ctx.exterior_leaves,
            portals,
            config.probe_spacing,
        )
    }

    /// Whether `config` asks for the spacing this grid was laid out at.
    pub(crate) fn fits(&self, config: &ShConfig) -> bool {
        self.probe_spacing.to_bits() == config.probe_spacing.to_bits()
    }
}
