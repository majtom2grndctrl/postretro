//! The mover probe channel at its pipeline seam: the Mover Pose Light stage's
//! direct-half q bake behind its per-light memo, and id 57's assembly with the
//! bounce half's blocks once ids 41 and 45 are final.
//! See: context/lib/build_pipeline.md §Compiler pipeline step 12 (Mover probe channel)

use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_level_format::mover_probe_channel::{
    MoverChannelBlock, MoverLightNamespace, MoverPayloadPlacement, MoverProbeChannelSection,
};
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use super::runtime_cells::RuntimeCells;
#[cfg(test)]
use super::window_ledger;
use super::{StageId, begin_stage, finish_stage, stage_units};
use crate::Args;
use crate::affinity_grid::AffinityReachInputs;
use crate::bake_control::BakeControl;
use crate::cache::StageCache;
use crate::delta_drop_policy::ScriptMutableDescriptorSlots;
use crate::delta_sections::PostBakeDeltaSections;
use crate::governor::Governor;
use crate::light_namespaces::{AlphaLightsNs, AnimatedBakedLights};
use crate::map_data::{MapData, MapKinematicMover};
use crate::mover_light_gate::{MidPoseOnlyLights, MoverPoses};
use crate::mover_probe_channel::{
    BounceBlocks, ChannelLightSources, DirectScene, EmittedDirectEntries, MoverDirectBake,
    MoverPayloadBars, MoverRecords, PosedMovers, ProbeCells, bake_direct, channel_lights,
    channel_section, mid_pose_only_lights,
};
use crate::portals::Portal;
use crate::reporter::Reporter;
use crate::sh_bake::{self, RaytracingCtx, ShBakeCtx, ShConfig};
use crate::texel_footprint::EmbeddedEmitters;

/// What the direct half reads from the pipeline.
pub(super) struct DirectHalfInputs<'a> {
    /// Every analysed mover posed at each of its poses, as the bounce half
    /// posed them.
    pub(super) posed: &'a PosedMovers,
    /// The poses `posed` holds, whose knots each mover's id-57 record
    /// carries.
    pub(super) poses: &'a MoverPoses,
    pub(super) movers: &'a [MapKinematicMover],
    pub(super) sh_ctx: &'a ShBakeCtx<'a>,
    pub(super) sh_config: &'a ShConfig,
    pub(super) portals: &'a [Portal],
    pub(super) alpha_lights: &'a AlphaLightsNs<'a>,
    pub(super) animated_lights: &'a AnimatedBakedLights<'a>,
    /// Keyed by position in `sh_ctx.static_lights`, as id 35 reads it.
    pub(super) static_embedded: &'a EmbeddedEmitters,
    /// Keyed by position in `animated_lights`, as id 45 reads it.
    pub(super) animated_embedded: &'a EmbeddedEmitters,
    pub(super) mutable_descriptors: &'a ScriptMutableDescriptorSlots,
    pub(super) cache: Option<&'a StageCache>,
    /// The Mover Pose Light stage's control: one unit per gated light and
    /// reached cell.
    pub(super) control: &'a BakeControl,
    /// The bounce half's blocks, which id 57 carries beside the direct block.
    pub(super) bounce: BounceBlocks,
    /// Each payload block's resident byte bar.
    pub(super) payload_bars: MoverPayloadBars,
}

/// The direct half's bake, the bounce half's blocks and the grid the section
/// is laid on.
pub(super) struct DirectHalf {
    bake: MoverDirectBake,
    bounce: BounceBlocks,
    cells: ProbeCells,
    mover_records: MoverRecords,
    payload_bars: MoverPayloadBars,
    /// Per mover, the lights the bake gates only at a mid pose, which the
    /// mover light gate's report counts.
    mid_pose_only: MidPoseOnlyLights,
}

/// Bake the direct half: per gated light, the entries of every analysed
/// mover its samples meet. `None` when no mover is analysed or the probe
/// grid is empty: then no light needs gating, and no memo is read.
pub(super) fn bake_direct_half(inputs: DirectHalfInputs<'_>) -> anyhow::Result<Option<DirectHalf>> {
    if inputs.posed.is_empty() {
        inputs.control.publish_total(0);
        return Ok(None);
    }
    let layout = sh_bake::probe_grid_layout(inputs.sh_ctx, inputs.sh_config);
    if layout.is_empty() {
        inputs.control.publish_total(0);
        return Ok(None);
    }
    let started = Instant::now();
    let lights = channel_lights(&ChannelLightSources {
        sh_ctx: inputs.sh_ctx,
        alpha_lights: inputs.alpha_lights,
        animated_lights: inputs.animated_lights,
        static_embedded: inputs.static_embedded,
        animated_embedded: inputs.animated_embedded,
        mutable_descriptors: inputs.mutable_descriptors,
    });
    let cells = ProbeCells::of_layout(&layout);
    let geometry_vertices: Vec<[f32; 3]> = inputs
        .sh_ctx
        .geometry
        .geometry
        .vertices
        .iter()
        .map(|vertex| vertex.position)
        .collect();
    let scene = DirectScene {
        ctx: RaytracingCtx {
            // Direct visibility rays never bounce, so they stay colour-blind.
            bounce_materials: None,
            bvh: inputs.sh_ctx.bvh,
            primitives: inputs.sh_ctx.primitives,
            geometry: inputs.sh_ctx.geometry,
        },
        layout: &layout,
        cells: &cells,
        reach: AffinityReachInputs {
            geometry_vertices: &geometry_vertices,
            tree: inputs.sh_ctx.tree,
            exterior_leaves: inputs.sh_ctx.exterior_leaves,
            portals: inputs.portals,
            probe_spacing: inputs.sh_config.probe_spacing,
        },
    };
    let bake = bake_direct(inputs.posed, &lights, &scene, inputs.cache, inputs.control)?;
    let bake_only =
        |namespace: MoverLightNamespace| namespace == MoverLightNamespace::BakeOnlyStaticLight;
    log::info!(
        "[MoverLight] probe channel direct half: {} entr(y/ies) over {} of {} gated light(s) \
         ({} of {} bake-only), {:.1} ms",
        bake.entry_count(),
        bake.lights.len(),
        lights.len(),
        bake.lights
            .iter()
            .filter(|light| bake_only(light.namespace))
            .count(),
        lights
            .iter()
            .filter(|light| bake_only(light.namespace))
            .count(),
        started.elapsed().as_secs_f64() * 1000.0,
    );
    let mid_pose_only = mid_pose_only_lights(&bake, &lights);
    Ok(Some(DirectHalf {
        mid_pose_only,
        bake,
        bounce: inputs.bounce,
        cells,
        mover_records: MoverRecords::new(inputs.movers, inputs.poses),
        payload_bars: inputs.payload_bars,
    }))
}

impl DirectHalf {
    /// The direct bake's heap, for the test ledger.
    #[cfg(test)]
    pub(super) fn heap_bytes(&self) -> u64 {
        self.bake.heap_bytes()
    }

    /// Id 57 with every optional own-tile flag clear (bake-only entries
    /// always carry theirs): what the storage classifiers read, before ids
    /// 41 and 45 are final. `None` with no entry. The
    /// grid must be id 34's.
    pub(super) fn provisional_section(
        &self,
        base: &OctahedralShVolumeSection,
    ) -> anyhow::Result<Option<MoverProbeChannelSection>> {
        self.check_grid(base)?;
        channel_section(
            &self.bake,
            &self.bounce,
            &self.cells,
            &self.mover_records,
            &self.payload_bars,
            |_, _, _| false,
            |_| true,
        )
    }

    /// Settle id 57's own-tile flags against ids 41 and 45 as emitted:
    /// after the exact-zero drop, id 41's classification under the channel's
    /// cap, and valid-probe compaction. With no id 45, no animated-baked
    /// record is written ([`EmittedDirectEntries::composes_gated`]). The
    /// provisional section drops before the final one is assembled, so the
    /// held blocks and one section are the only copies live, as the SH gate
    /// prices the direct phase.
    pub(super) fn finish_section(
        &self,
        sections: &mut PostBakeDeltaSections,
    ) -> anyhow::Result<()> {
        drop(sections.mover_channel.take());
        let emitted = EmittedDirectEntries {
            selection: sections.entity_shadow_lights.as_ref(),
            direct: sections.direct.as_ref(),
            animated: sections.animated_direct.as_ref(),
        };
        let section = channel_section(
            &self.bake,
            &self.bounce,
            &self.cells,
            &self.mover_records,
            &self.payload_bars,
            |cell, ns, light| !emitted.holds_per_probe(cell, ns, light),
            |ns| emitted.composes_gated(ns),
        )?;
        if let Some(section) = &section {
            let counts = section.direct_counts();
            let own = section
                .direct_records
                .iter()
                .filter(|record| record.carries_own_tile)
                .count();
            let bake_only = section
                .direct_records
                .iter()
                .filter(|record| record.namespace == MoverLightNamespace::BakeOnlyStaticLight)
                .count();
            let bytes = section.byte_breakdown();
            log::info!(
                "[MoverLight] MoverProbeChannel (id 57): {} term record(s) over {} cell(s), {own} \
                 carrying their own tile, {bake_only} naming {} bake-only light(s); {} mover \
                 entr(y/ies) over {} mover(s); {} masked probe(s); direct block {} B: {} B of \
                 cell index, {} B of direct index, {} B of records and mover ids, {} B of \
                 visibility, {} B of own tiles; bounce block {} B: {} B of index, {} B of payload; depth block {} B; \
                 mover records {} B; section {} B",
                counts.records,
                counts.cells,
                section.bake_only_light_count(),
                counts.mover_entries,
                section.mover_records.len(),
                counts.masked_probes,
                bytes.cell_index + bytes.direct_block(),
                bytes.cell_index,
                bytes.direct_index,
                bytes.direct_records,
                bytes.visibility,
                bytes.own_tiles,
                bytes.bounce_index + bytes.bounce_payload,
                bytes.bounce_index,
                bytes.bounce_payload,
                bytes.depth,
                bytes.mover_records,
                bytes.total(),
            );
            log::info!(
                "[MoverLight] {}",
                placement_line(section, &self.payload_bars)
            );
        }
        sections.mover_channel = section;
        Ok(())
    }

    /// Per mover, the lights the bake gates only at a mid pose.
    pub(super) fn mid_pose_only(&self) -> &MidPoseOnlyLights {
        &self.mid_pose_only
    }

    /// The Build Summary line for id 57's payload placement, once final.
    pub(super) fn summary_line(&self, section: &MoverProbeChannelSection) -> String {
        placement_line(section, &self.payload_bars)
    }

    fn check_grid(&self, base: &OctahedralShVolumeSection) -> anyhow::Result<()> {
        let base_cells = ProbeCells::new(base.grid_dimensions, |probe| {
            base.probes[probe].validity != 0
        });
        anyhow::ensure!(
            base_cells == self.cells,
            "mover probe channel: the direct bake's probe grid disagrees with id 34's"
        );
        Ok(())
    }
}

/// What the Mover Pose Light stage reads beside the direct half's inputs.
pub(super) struct MoverPoseLightInputs<'a> {
    pub(super) args: &'a Args,
    pub(super) map_data: &'a MapData,
    pub(super) has_movers: bool,
    /// Dropped once the direct half has baked.
    pub(super) posed_movers: PosedMovers,
    pub(super) mover_poses: &'a MoverPoses,
    pub(super) sh_ctx: &'a ShBakeCtx<'a>,
    pub(super) sh_config: &'a ShConfig,
    pub(super) runtime: &'a RuntimeCells,
    pub(super) alpha_lights_ns: &'a AlphaLightsNs<'a>,
    pub(super) animated_baked_lights: &'a AnimatedBakedLights<'a>,
    pub(super) static_embedded_emitters: &'a EmbeddedEmitters,
    pub(super) animated_embedded_emitters: &'a EmbeddedEmitters,
    pub(super) script_mutable_descriptor_slots: &'a ScriptMutableDescriptorSlots,
    pub(super) mover_bounce_blocks: BounceBlocks,
    /// Id 34 before its stored-set pack: the provisional id 57's grid.
    pub(super) sh_volume_section: &'a OctahedralShVolumeSection,
    pub(super) stage_cache: &'a Option<StageCache>,
    pub(super) governor: &'a Arc<Governor>,
    pub(super) reporter: &'a Arc<dyn Reporter>,
    pub(super) timings: &'a mut Vec<(&'static str, Duration)>,
    #[cfg(test)]
    pub(super) windows: &'a mut window_ledger::Windows,
}

/// The direct half, the lights it gates only at a mid pose, and the
/// provisional id 57 the storage classifiers read.
pub(super) struct MoverPoseLight {
    pub(super) mover_direct_half: Option<DirectHalf>,
    pub(super) mover_mid_pose_only: MidPoseOnlyLights,
    pub(super) provisional_mover_channel: Option<MoverProbeChannelSection>,
}

/// The Mover Pose Light stage. The mover probe channel's direct half bakes
/// before any storage classifier, so its cells cap id 41's levels and the
/// shared base levels of ids 34 and 35 as a grid-matched delta entry's do.
pub(super) fn run_mover_pose_light(
    inputs: MoverPoseLightInputs<'_>,
) -> anyhow::Result<MoverPoseLight> {
    let MoverPoseLightInputs {
        args,
        map_data,
        has_movers,
        posed_movers,
        mover_poses,
        sh_ctx,
        sh_config,
        runtime,
        alpha_lights_ns,
        animated_baked_lights,
        static_embedded_emitters,
        animated_embedded_emitters,
        script_mutable_descriptor_slots,
        mover_bounce_blocks,
        sh_volume_section,
        stage_cache,
        governor,
        reporter,
        timings,
        #[cfg(test)]
        windows,
    } = inputs;
    let mover_direct_stage = has_movers.then(|| {
        let started = begin_stage(reporter.as_ref(), StageId::MoverPoseLight);
        let progress = stage_units::declare(reporter.as_ref(), StageId::MoverPoseLight);
        (
            started,
            BakeControl::new(Arc::clone(governor), &progress),
            progress,
        )
    });
    let mover_direct_control = mover_direct_stage.as_ref().map_or_else(
        || {
            BakeControl::new(
                Arc::clone(governor),
                &crate::reporter::StageProgress::indeterminate(),
            )
        },
        |(_, control, _)| control.clone(),
    );
    let mover_direct_half = bake_direct_half(DirectHalfInputs {
        posed: &posed_movers,
        poses: mover_poses,
        movers: &map_data.kinematic_movers,
        sh_ctx,
        sh_config,
        portals: &runtime.portals,
        alpha_lights: alpha_lights_ns,
        animated_lights: animated_baked_lights,
        static_embedded: static_embedded_emitters,
        animated_embedded: animated_embedded_emitters,
        mutable_descriptors: script_mutable_descriptor_slots,
        cache: stage_cache.as_ref(),
        control: &mover_direct_control,
        bounce: mover_bounce_blocks,
        payload_bars: crate::mover_probe_channel::MoverPayloadBars::with_override(
            args.mover_payload_resident_bar,
        ),
    })?;
    if let Some((started, _, progress)) = mover_direct_stage {
        stage_units::close(&progress);
        finish_stage(
            timings,
            reporter.as_ref(),
            StageId::MoverPoseLight,
            started,
            mover_direct_half.is_some(),
        );
    }
    #[cfg(test)]
    if let Some(half) = mover_direct_half.as_ref() {
        windows.hold("mover direct entries", half.heap_bytes());
    }
    drop(posed_movers);
    #[cfg(test)]
    windows.release("posed solids");
    // The gate's report counts these beside its per-terminus rows, once
    // every tier's rows are in.
    let mover_mid_pose_only = mover_direct_half
        .as_ref()
        .map(|half| half.mid_pose_only().clone())
        .unwrap_or_default();
    let provisional_mover_channel = mover_direct_half
        .as_ref()
        .map(|half| half.provisional_section(sh_volume_section))
        .transpose()?
        .flatten();
    Ok(MoverPoseLight {
        mover_direct_half,
        mover_mid_pose_only,
        provisional_mover_channel,
    })
}

/// Where each of id 57's payload blocks lives, against its bar. Placement is
/// residency: a streamed payload is the same bytes, read with id 50's cells.
fn placement_line(section: &MoverProbeChannelSection, bars: &MoverPayloadBars) -> String {
    let placed = |block: MoverChannelBlock, bar: u64| {
        let where_ = match section.placement(block) {
            MoverPayloadPlacement::Resident => "resident in id 57",
            MoverPayloadPlacement::Streamed => "streams with id 50's cells",
        };
        format!(
            "{block} payload {} B {where_} (bar {bar} B)",
            section.payload_bytes(block)
        )
    };
    format!(
        "Mover probe channel payload: {}; {}",
        placed(MoverChannelBlock::Direct, bars.direct),
        placed(MoverChannelBlock::Bounce, bars.bounce),
    )
}
