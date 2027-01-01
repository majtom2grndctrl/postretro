//! Mover light gate: the baked lights each kinematic mover blocks at its termini, plus the lights only a mid pose gates.
//! See: context/lib/build_pipeline.md §Compiler pipeline (step 12)

mod animated;
mod cache;
#[cfg(test)]
mod geometry_knot_tests;
mod geometry_knots;
mod layer_bands;
mod lights;
mod mid_pose_only;
mod placement;
mod pose;
mod probes;
mod report;
mod rows;
mod segment;
mod side_count;
mod summary;
mod tally;
mod texels;
mod travel;

#[cfg(test)]
mod tests;

pub(crate) use animated::{AnimatedScene, gate_animated};
pub(crate) use cache::{
    ANIMATED_MEMO, GateMemo, PROBE_MEMO, TEXEL_MEMO, fold_gate_light, fold_pose_brushes,
    gate_key_hasher,
};
#[cfg(test)]
pub(crate) use layer_bands::poses_in_band;
pub(crate) use lights::{GateLight, GateLights};
pub(crate) use mid_pose_only::MidPoseOnlyLights;
#[cfg(test)]
pub(crate) use placement::even_knots;
pub(crate) use placement::{KnotCounts, MAX_POSES};
#[cfg(test)]
pub(crate) use pose::Terminus;
pub(crate) use pose::{AnalysedMover, MoverPoses, Pose, mover_labels};
pub(crate) use probes::{ProbeScene, gate_probes, reached_probes};
pub(crate) use report::{log_mid_pose_only, log_rows, log_side_counts};
pub(crate) use rows::MoverTexels;
pub(crate) use segment::{BOX_SLACK_M, boxes_may_touch, segment_may_touch_box, sphere_touches_box};
pub(crate) use side_count::side_counts;
pub(crate) use summary::{LIGHTMAP_FAMILY, MoverLightSummary};
pub(crate) use tally::GateTally;
pub(crate) use texels::{CandidateMover, for_each_lit_texel, gate_partition, light_candidates};
