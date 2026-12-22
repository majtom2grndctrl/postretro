//! The billboard direct scatter stage: ids 47 and 48, baked after id 45 is
//! final, and the probe-point stages' one cache summary line.
//! See: context/lib/build_pipeline.md §Compiler pipeline

use std::sync::Arc;

use postretro_level_format::animated_billboard_direct_scatter_delta_volumes::AnimatedBillboardDirectScatterDeltaVolumesSection;
use postretro_level_format::billboard_direct_scatter_volume::BillboardDirectScatterVolumeSection;

use super::runtime_cells::RuntimeCells;
use super::{StageId, begin_stage, finish_stage, stage_units};
use crate::bake_control::BakeControl;
use crate::delta_sections::PostBakeDeltaSections;
use crate::delta_sh_cache::ProbePointCacheCounts;
use crate::governor::Governor;
use crate::light_namespaces::AnimatedBakedLights;
use crate::probe_grid::ProbeGrid;
use crate::reporter::{Reporter, Timings};
use crate::texel_footprint::EmbeddedEmitters;
use crate::{Args, billboard_direct_scatter_bake, cache, sh_bake};

/// What the billboard direct scatter stage reads.
pub(super) struct BillboardScatterInputs<'a, 'l> {
    pub(super) args: &'a Args,
    pub(super) sh_ctx: &'a sh_bake::ShBakeCtx<'l>,
    pub(super) sh_config: &'a sh_bake::ShConfig,
    pub(super) runtime: &'a RuntimeCells,
    /// The build's probe grid and affinity flood.
    pub(super) probe_grid: &'a ProbeGrid<'a>,
    pub(super) animated_baked_lights: &'a AnimatedBakedLights<'l>,
    pub(super) static_embedded_emitters: &'a EmbeddedEmitters,
    pub(super) animated_embedded_emitters: &'a EmbeddedEmitters,
    /// Finalized: id 45's layout as it ships.
    pub(super) delta_sections: &'a PostBakeDeltaSections,
    /// The earlier probe-point stages' outcomes; this stage adds its own and
    /// logs the line.
    pub(super) probe_point_counts: ProbePointCacheCounts,
    pub(super) stage_cache: &'a Option<cache::StageCache>,
    pub(super) governor: &'a Arc<Governor>,
    pub(super) reporter: &'a Arc<dyn Reporter>,
    pub(super) timings: &'a mut Timings,
}

/// The BillboardDirectScatterBake stage: id 47 and its animated companion,
/// id 48, each withheld when the other cannot ship.
pub(super) fn run_billboard_scatter(
    inputs: BillboardScatterInputs<'_, '_>,
) -> (
    Option<BillboardDirectScatterVolumeSection>,
    Option<AnimatedBillboardDirectScatterDeltaVolumesSection>,
) {
    let BillboardScatterInputs {
        args,
        sh_ctx,
        sh_config,
        runtime,
        probe_grid,
        animated_baked_lights,
        static_embedded_emitters,
        animated_embedded_emitters,
        delta_sections,
        mut probe_point_counts,
        stage_cache,
        governor,
        reporter,
        timings,
    } = inputs;
    // Billboard scatter is deliberately baked after `PostBakeDeltaSections`
    // finalizes id 45. The animated scatter section must duplicate id 45's
    // descriptor and CSR layout exactly, including any exact-zero entry drops.
    let stage_start = begin_stage(reporter.as_ref(), StageId::BillboardDirectScatterBake);
    let scatter_inputs = billboard_direct_scatter_bake::BillboardDirectScatterBakeInputs {
        sh_ctx,
        portals: &runtime.portals,
        animated_lights: animated_baked_lights,
        static_embedded_emitters,
        animated_embedded_emitters,
    };
    let animated_scatter_layout_fits_pack_cap =
        delta_sections
            .animated_direct
            .as_ref()
            .is_none_or(|direct_deltas| {
                billboard_direct_scatter_bake::animated_scatter_layout_fits_pack_cap(direct_deltas)
            });
    if !animated_scatter_layout_fits_pack_cap {
        log::warn!(
            "[Compiler] Billboard direct scatter sections 47/48 withheld: finalized section-45 layout would exceed section 48's encoded pack cap; billboards on this map take no baked direct light"
        );
    }
    let scatter_progress =
        stage_units::declare(reporter.as_ref(), StageId::BillboardDirectScatterBake);
    let scatter_control = BakeControl::new(Arc::clone(governor), &scatter_progress);
    let mut billboard_direct_scatter_volume_section = animated_scatter_layout_fits_pack_cap
        .then(|| {
            billboard_direct_scatter_bake::bake_billboard_direct_scatter_volume_with_tally(
                &scatter_inputs,
                probe_grid,
                sh_config,
                delta_sections
                    .animated_direct
                    .as_ref()
                    .is_some_and(|section| {
                        billboard_direct_scatter_bake::has_animated_static_light_map_entries(
                            section,
                            animated_baked_lights,
                        )
                    }),
                stage_cache.as_ref(),
                &scatter_control,
            )
        })
        .flatten()
        .map(|(section, tally)| {
            probe_point_counts.scatter = tally;
            section
        });
    // The animated scatter's units add to the base scatter's in one count.
    stage_units::close(&scatter_progress);
    let animated_scatter_control = BakeControl::continuing(Arc::clone(governor), &scatter_progress);
    let animated_billboard_direct_scatter_delta_volumes_section =
        billboard_direct_scatter_volume_section.as_ref().and_then(|_| {
            delta_sections.animated_direct.as_ref().and_then(|direct_deltas| {
                billboard_direct_scatter_bake::bake_animated_billboard_direct_scatter_delta_volumes_with_tally(
                    &scatter_inputs,
                    probe_grid,
                    sh_config,
                    direct_deltas,
                    stage_cache.as_ref(),
                    &animated_scatter_control,
                )
                .map(|(section, tally)| {
                    probe_point_counts.animated_scatter = tally;
                    section
                })
            })
        });
    if stage_cache.is_some() {
        probe_point_counts.log();
    }
    if billboard_direct_scatter_volume_section.is_some()
        && delta_sections.animated_direct.is_some()
        && animated_billboard_direct_scatter_delta_volumes_section.is_none()
    {
        log::warn!(
            "[Compiler] BillboardDirectScatterVolume withheld because its required animated scatter companion could not be baked; billboards on this map take no baked direct light"
        );
        billboard_direct_scatter_volume_section = None;
    }
    finish_stage(
        timings,
        reporter.as_ref(),
        StageId::BillboardDirectScatterBake,
        stage_start,
        billboard_direct_scatter_volume_section.is_some(),
    );
    if args.verbose {
        match (
            billboard_direct_scatter_volume_section.as_ref(),
            animated_billboard_direct_scatter_delta_volumes_section.as_ref(),
        ) {
            (Some(base), Some(animated)) => log::info!(
                "BillboardDirectScatter: {} base probes, {} animated CSR entries",
                base.total_probes().unwrap_or_default(),
                animated.affinity_lights.len(),
            ),
            (Some(base), None) => log::info!(
                "BillboardDirectScatter: {} base probes, no animated deltas",
                base.total_probes().unwrap_or_default(),
            ),
            (None, _) => log::info!(
                "BillboardDirectScatter: skipped (no static_light_map direct source or animated scatter entries)"
            ),
        }
    }
    (
        billboard_direct_scatter_volume_section,
        animated_billboard_direct_scatter_delta_volumes_section,
    )
}
