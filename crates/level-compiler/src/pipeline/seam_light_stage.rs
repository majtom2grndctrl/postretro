// The seam light warning at its pipeline seams: the seams' own cells and the
// probes outside lights reach, before the probe grid drops; then the faces no
// lightmap record holds, and the warning, once every light bake is done.
// See: context/lib/build_pipeline.md §PRL section IDs (Seam compile checks)

use std::time::Instant;

use postretro_level_format::animated_light_chunks::AnimatedLightChunksSection;
use postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection;
use postretro_level_format::bsp::BspLeavesSection;
use postretro_level_format::kinematic_geometry::KinematicGeometrySection;
use postretro_level_format::seams::SeamMode;

use super::mover_probe_stage::DirectHalf;
use super::runtime_cells::RuntimeCells;
use crate::bvh_build::BvhPrimitive;
use crate::delta_drop_policy::ScriptMutableDescriptorSlots;
use crate::geometry::GeometryResult;
use crate::governor::Governor;
use crate::light_namespaces::{AlphaLightsNs, AnimatedBakedLights, StaticBakedLights};
use crate::lightmap_bake::Chart;
use crate::map_data::{MapData, MapLight};
use crate::mover_probe_channel::{ChannelLightSources, channel_lights};
use crate::pack;
use crate::reporter::{Timings, WallSpan};
use crate::seam_lights::{SeamLights, SeamProbes, TracedFaces};
use crate::seam_windows::seam_own_cells;
use crate::sh_bake::{ProbeGridLayout, RaytracingCtx, ShBakeCtx};
use crate::texel_footprint::EmbeddedEmitters;

/// The Build Summary row of the probe pass, on a map it runs for.
const SEAM_LIGHT_PROBES_ROW: &str = "Seam Light Probes";

pub(super) struct SeamProbeInputs<'a> {
    pub(super) map_data: &'a MapData,
    pub(super) runtime: &'a RuntimeCells,
    pub(super) leaves: &'a BspLeavesSection,
    pub(super) movers: Option<&'a KinematicGeometrySection>,
    /// The world and lights the SH bakes read, before any face is cut.
    pub(super) sh_ctx: &'a ShBakeCtx<'a>,
    pub(super) probe_layout: &'a ProbeGridLayout,
    pub(super) alpha_lights: &'a AlphaLightsNs<'a>,
    pub(super) static_embedded: &'a EmbeddedEmitters,
    pub(super) animated_embedded: &'a EmbeddedEmitters,
    pub(super) mutable_descriptors: &'a ScriptMutableDescriptorSlots,
    pub(super) direct_half: Option<&'a DirectHalf>,
    pub(super) governor: &'a Governor,
    pub(super) timings: &'a mut Timings,
}

/// The seams some baked light stands outside of, with the probes those lights
/// reach. `None` costs nothing: no seamless seam, or no light outside one.
pub(super) fn find_seam_lights(inputs: SeamProbeInputs<'_>) -> anyhow::Result<Option<SeamLights>> {
    let seams = &inputs.map_data.seams;
    if seams
        .seams
        .iter()
        .all(|seam| seam.mode != SeamMode::Seamless)
    {
        return Ok(None);
    }
    let started = Instant::now();
    // The face cut moves faces between records and changes neither a cell's
    // flags nor its hull, so these are the cells id 63 stores.
    let cells = &inputs.runtime.cells;
    let portals = pack::encode_portals(&inputs.runtime.portals)?;
    let records = pack::encode_cells(inputs.leaves, &portals, &cells.exterior_cells)?;
    let own_cells = seam_own_cells(seams, &records, &cells.hulls)?;
    let sh_ctx = inputs.sh_ctx;
    let lights = baked_lights(sh_ctx.static_lights, sh_ctx.animated_lights);
    let mut found = SeamLights::find(seams, own_cells, &cells.tree, &lights);
    if let Some(seam_lights) = &mut found {
        let lights = channel_lights(&ChannelLightSources {
            sh_ctx,
            alpha_lights: inputs.alpha_lights,
            animated_lights: sh_ctx.animated_lights,
            static_embedded: inputs.static_embedded,
            animated_embedded: inputs.animated_embedded,
            mutable_descriptors: inputs.mutable_descriptors,
        });
        seam_lights.count_probes(
            &SeamProbes {
                ctx: RaytracingCtx {
                    // Direct light never bounces, so it takes no material.
                    bounce_materials: None,
                    bvh: sh_ctx.bvh,
                    primitives: sh_ctx.primitives,
                    geometry: sh_ctx.geometry,
                },
                layout: inputs.probe_layout,
                tree: &cells.tree,
                lights: &lights,
                direct: inputs.direct_half.map(DirectHalf::bake),
                movers: inputs.movers,
                portals: &inputs.runtime.portals,
            },
            inputs.governor,
        );
    }
    inputs
        .timings
        .row(SEAM_LIGHT_PROBES_ROW, WallSpan::since(started));
    Ok(found)
}

/// Every baked light by its index in the map's light list, ascending within
/// each tier.
pub(super) fn baked_lights<'l>(
    statics: &StaticBakedLights<'l>,
    animated: &AnimatedBakedLights<'l>,
) -> Vec<(usize, &'l MapLight)> {
    let statics = statics.entries().iter().map(|e| (e.source_index, e.light));
    let animated = animated.entries().iter().map(|e| (e.source_index, e.light));
    statics.chain(animated).collect()
}

pub(super) struct SeamWarningInputs<'a> {
    pub(super) map_data: &'a MapData,
    pub(super) static_lights: &'a StaticBakedLights<'a>,
    pub(super) animated_lights: &'a AnimatedBakedLights<'a>,
    pub(super) animated_chunks: Option<&'a AnimatedLightChunksSection>,
    pub(super) animated_weights: Option<&'a AnimatedLightWeightMapsSection>,
    /// By face index, after the cut, as `geometry` and `bvh` are.
    pub(super) charts: &'a [Chart],
    pub(super) bvh: &'a bvh::bvh::Bvh<f32, 3>,
    pub(super) primitives: &'a [BvhPrimitive],
    pub(super) geometry: &'a GeometryResult,
    pub(super) governor: &'a Governor,
}

/// Add the faces the lightmap walk could not name, then warn.
pub(super) fn warn(seam_lights: Option<SeamLights>, inputs: &SeamWarningInputs<'_>) {
    let Some(mut seam_lights) = seam_lights else {
        return;
    };
    if let (Some(chunks), Some(weights)) = (inputs.animated_chunks, inputs.animated_weights) {
        seam_lights.add_animated(chunks, weights, inputs.animated_lights, inputs.charts);
    }
    seam_lights.trace_sdf_lights(
        &baked_lights(inputs.static_lights, inputs.animated_lights),
        &TracedFaces {
            ctx: RaytracingCtx {
                bounce_materials: None,
                bvh: inputs.bvh,
                primitives: inputs.primitives,
                geometry: inputs.geometry,
            },
            charts: inputs.charts,
        },
        inputs.governor,
    );
    seam_lights.warn(&inputs.map_data.seams, &inputs.map_data.light_source_labels);
}
