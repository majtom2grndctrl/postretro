// Mover probe channel (PRL id 57): the renderer-owned direct table both
// direct-SH compose passes read, the bounce table the indirect SH compose
// reads, the per-frame mover t′ block inside each, each streamed block's
// per-cell residency, the per-mover rows the streamed planner recomposes
// when a mover travels, and the depth block's CPU-held closed-pose tiles with
// the live-tile plan. Mover state and residency drive every mover trigger and
// tile write here. A gated light's own curve or promotion weight is the direct
// passes' trigger, for which the table only names the rows holding its term.
// See: context/lib/rendering_pipeline.md §4 (Mover state lighting)

mod bounce;
mod cell_writes;
mod depth;
mod depth_blend;
mod direct_checks;
mod gpu;
mod knots;
mod layout;
mod pool;
mod rows;
mod state;
mod terms;

#[cfg(test)]
mod bounce_compose_tests;
#[cfg(test)]
mod bracket_tests;
#[cfg(test)]
mod compose_tests;
#[cfg(test)]
pub(in crate::render) mod depth_test_support;
#[cfg(test)]
pub(in crate::render) mod tests;

pub(in crate::render) use depth::DepthBases;
pub(in crate::render) use gpu::{
    ChannelCellBuilder, ChannelCellChecks, ChannelCellWrites, ClusterChannelWrites,
    ClusterSparseRow, ClusterTermRows, MoverChannelResources, stage_cell_writes,
};
#[cfg(test)]
pub(in crate::render) use layout::{MoverRows, NO_MOVER_ROWS};
/// A cell base word that names no pooled payload.
pub(in crate::render) const NO_BASE: u32 = layout::NO_BASE;
pub(in crate::render) use layout::{
    GatedLightRows, MoverChannelError, MoverChannelInputs, MoverChannelRows, TermFamily,
    WholeTermRows,
};

/// The WGSL reads both direct compose passes concatenate after their own
/// source; each binds `mover_channel` at binding 25 of its compose group.
pub(in crate::render) const MOVER_CHANNEL_WGSL: &str =
    include_str!("../../shaders/mover_channel.wgsl");

/// The binding both direct compose passes give the table.
pub(in crate::render) const BIND_MOVER_CHANNEL: u32 = 25;

/// The WGSL reads the indirect SH compose concatenates after its own source;
/// it binds `mover_bounce` at binding 25 of its compose group.
pub(in crate::render) const MOVER_BOUNCE_WGSL: &str =
    include_str!("../../shaders/mover_bounce.wgsl");
