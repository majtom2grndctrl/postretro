// Normal-free direct scatter baker for billboard shading.
// See: context/lib/build_pipeline.md §PRL section IDs

use glam::Vec3;
use postretro_level_format::billboard_direct_scatter_volume::{
    BILLBOARD_DIRECT_SCATTER_VALIDITY_ONE_F16, BillboardDirectScatterVolumeSection,
};
use postretro_level_format::lightmap::f32_to_f16_bits;

use crate::bake_control::BakeControl;
use crate::cache::StageCache;
use crate::delta_sh_cache::ProbeEntryTally;
use crate::direct_sh_bake::{
    DirectBakeInputs, direct_early_outs, direct_reach_csr, for_each_cell_slot,
    static_direct_lights, static_probe_lights,
};
use crate::light_namespaces::AnimatedBakedLights;
use crate::lightmap_bake::{DEFAULT_AREA_SAMPLE_COUNT, soft_visibility_early_out};
use crate::map_data::MapLight;
use crate::portals::Portal;
use crate::probe_grid::ProbeGrid;
use crate::probe_light_memo::{
    ProbeLightMemo, ProbeLightStage, bake_or_load_light_blocks, f32_from_halves, push_f32_halves,
};
use crate::ray_traversal::AtSky;
use crate::sh_bake::{
    ProbeGridLayout, RaytracingCtx, ShBakeCtx, ShConfig, incident_radiance_at_point,
    static_light_refs, vec3_from,
};
use crate::texel_footprint::{EmbeddedEmitters, ProbeEarlyOut};

mod animated;

pub use animated::bake_animated_billboard_direct_scatter_delta_volumes_cached_controlled;
pub(crate) use animated::bake_animated_billboard_direct_scatter_delta_volumes_with_tally;
#[cfg(test)]
use animated::{animated_layout_matches, animated_scatter_layout_fits_pack_cap_with_limit};
pub(crate) use animated::{
    animated_scatter_layout_fits_pack_cap, has_animated_static_light_map_entries,
};

/// Cache stage for normal-free static billboard scatter, per light.
pub const BILLBOARD_DIRECT_SCATTER_STAGE_ID: &str = "billboard_direct_scatter";
/// Bump only when the static scatter calculation or its cached payload changes.
/// 5: the probe grid anchors to the world lattice. 6: one entry per light
/// holding its radiance per probe, keyed on its reach geometry and its cells
/// by world-lattice identity; probes seed from their lattice coordinate.
/// 7: each light seeds on its content, never its list position.
/// 8: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
pub const BILLBOARD_DIRECT_SCATTER_STAGE_VERSION: u32 = 8;

/// The static scatter's per-light memo.
pub(crate) const STATIC_SCATTER_STAGE: ProbeLightStage = ProbeLightStage {
    id: BILLBOARD_DIRECT_SCATTER_STAGE_ID,
    version: BILLBOARD_DIRECT_SCATTER_STAGE_VERSION,
};

/// Cache stage for normal-free animated billboard scatter deltas, per light.
pub const ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_ID: &str = "animated_billboard_direct_scatter";
/// Bump only when the animated scatter calculation or its cached payload changes.
/// 4: the probe and affinity grids anchor to the world lattice. 5: one entry
/// per animated light over its id-45 cells, keyed on its reach geometry and
/// its cells by world-lattice identity; probes seed from their lattice
/// coordinate. 6: each light seeds on its content, never its list position.
/// 7: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
pub const ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_VERSION: u32 = 7;

// Matches `sh_bake`'s direct-light seed with its ray axis fixed at zero, so a
// soft penumbra samples the same emitter lattice in normal-free scatter and
// direct-SH transport.
const SCATTER_SEED_OFFSET: u64 = 0x5048_4542_414B_4552; // "PHBAKER"

/// Shared geometry, light namespaces, and portal graph for both scatter bakes.
pub struct BillboardDirectScatterBakeInputs<'a, 'b> {
    pub sh_ctx: &'a ShBakeCtx<'b>,
    pub portals: &'a [Portal],
    pub animated_lights: &'a AnimatedBakedLights<'b>,
    /// Static lights whose emitter sphere reaches into geometry, keyed by
    /// global static index ([`crate::direct_sh_bake::probe_point_emitters`]).
    pub(crate) static_embedded_emitters: &'a EmbeddedEmitters,
    /// Animated lights whose emitter sphere reaches into geometry, keyed by
    /// position in `animated_lights`
    /// ([`crate::animated_direct_sh_bake::embedded_emitters`]).
    pub(crate) animated_embedded_emitters: &'a EmbeddedEmitters,
}

impl<'b> BillboardDirectScatterBakeInputs<'_, 'b> {
    /// The probe grid a bake run outside a build lays out for itself.
    pub(crate) fn own_grid(&self, config: &ShConfig) -> ProbeGrid<'b> {
        ProbeGrid::of_ctx(self.sh_ctx, self.portals, config)
    }
}

/// Bake the normal-free direct-scatter base. A zero-RGB base is emitted only
/// when an animated scatter section with entries needs section 47 as its grid
/// and validity anchor. Static-only maps with no contributing
/// `static_light_map` source still omit section 47.
pub fn bake_billboard_direct_scatter_volume_cached_controlled(
    inputs: &BillboardDirectScatterBakeInputs<'_, '_>,
    config: &ShConfig,
    animated_anchor_required: bool,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> Option<BillboardDirectScatterVolumeSection> {
    bake_billboard_direct_scatter_volume_with_tally(
        inputs,
        &inputs.own_grid(config),
        config,
        animated_anchor_required,
        cache,
        control,
    )
    .map(|(section, _)| section)
}

/// [`bake_billboard_direct_scatter_volume_cached_controlled`] and its
/// per-entry tally. Each static-direct light's visible radiance per probe is
/// one memo entry over its reach ([`STATIC_SCATTER_STAGE`]); a probe sums its
/// lights' radiance in light order, which reproduces the multi-light sum bit
/// for bit.
pub(crate) fn bake_billboard_direct_scatter_volume_with_tally(
    inputs: &BillboardDirectScatterBakeInputs<'_, '_>,
    grid: &ProbeGrid<'_>,
    config: &ShConfig,
    animated_anchor_required: bool,
    cache: Option<&StageCache>,
    control: &BakeControl,
) -> Option<(BillboardDirectScatterVolumeSection, ProbeEntryTally)> {
    let static_lights = static_light_refs(inputs.sh_ctx);
    let (direct_lights, global_indices) = static_direct_lights(&static_lights);
    if !scatter_base_required(!direct_lights.is_empty(), animated_anchor_required) {
        return None;
    }

    debug_assert!(
        grid.fits(config),
        "the build's grid is laid out at this spacing"
    );
    let layout = &grid.layout;
    if layout.is_empty() {
        return None;
    }

    let direct_inputs = DirectBakeInputs {
        sh_ctx: inputs.sh_ctx,
        portals: inputs.portals,
        embedded_emitters: inputs.static_embedded_emitters,
    };
    let early_outs = direct_early_outs(inputs.static_embedded_emitters, &global_indices);
    let csr = direct_reach_csr(&grid.flood, &direct_lights);
    control.publish_total(csr.lights.len());
    let lights = static_probe_lights(
        &direct_inputs,
        layout,
        &csr,
        &direct_lights,
        &early_outs,
        cache.is_some(),
    );
    let memo = cache.map(|cache| {
        ProbeLightMemo::new(cache, STATIC_SCATTER_STAGE, layout, csr.affinity_dims, &[])
    });
    let ray_ctx = RaytracingCtx {
        // Direct-light visibility rays never bounce, so they stay colour-blind.
        bounce_materials: None,
        bvh: inputs.sh_ctx.bvh,
        primitives: inputs.sh_ctx.primitives,
        geometry: inputs.sh_ctx.geometry,
    };
    let blocks = bake_or_load_light_blocks(
        memo.as_ref(),
        &lights,
        &csr.lights,
        &csr.cells,
        SLOTS * RADIANCE_HALVES,
        control,
        |light, cell| {
            let light = light as usize;
            let at_sky = AtSky::for_light(direct_lights[light]);
            let mut block = Vec::with_capacity(SLOTS * RADIANCE_HALVES);
            for_each_cell_slot(layout, csr.affinity_dims, cell, |probe| {
                let radiance = probe
                    .filter(|&probe| layout.validity[probe] != 0)
                    .and_then(|probe| {
                        visible_radiance(
                            vec3_from(layout.probe_positions[probe]),
                            direct_lights[light],
                            lights[light].seed_axis,
                            early_outs[light],
                            layout.probe_seed(probe),
                            |from, to| segment_clear(&ray_ctx, from, to, at_sky),
                        )
                    })
                    .unwrap_or(Vec3::ZERO);
                push_f32_halves(&mut block, &radiance.to_array());
            });
            block
        },
    );

    // Each cell's probes sum their lights' radiance in CSR (ascending light)
    // order; a valid probe no light reaches stores zero radiance.
    let cell_probes = blocks.map_cells(&csr.offsets, &csr.lights, |cell, radiance| {
        let mut probes = Vec::new();
        let mut slot = 0;
        for_each_cell_slot(layout, csr.affinity_dims, cell, |probe| {
            if let Some(probe) = probe {
                probes.push((probe, probe_scatter(layout, probe, slot, radiance)));
            }
            slot += 1;
        });
        probes
    });
    let mut scatter_rgba = vec![0u16; layout.total_probes() * 4];
    for (probe, rgba) in cell_probes.into_iter().flatten() {
        scatter_rgba[probe * 4..probe * 4 + 4].copy_from_slice(&rgba);
    }
    let section = BillboardDirectScatterVolumeSection {
        grid_origin: [
            layout.origin.x as f32,
            layout.origin.y as f32,
            layout.origin.z as f32,
        ],
        cell_size: layout.cell_size,
        grid_dimensions: layout.dims,
        scatter_rgba,
    };
    Some((section, blocks.tally))
}

fn scatter_base_required(has_static_direct: bool, has_animated_entries: bool) -> bool {
    has_static_direct || has_animated_entries
}

/// Halves per probe in a static light's block: its RGB radiance as exact
/// `f32`s.
const RADIANCE_HALVES: usize = 3 * 2;
/// Probe slots per affinity cell.
const SLOTS: usize = 64;

/// Probe `probe`'s base texel: its lights' radiance at block slot `slot`
/// summed in order, with validity alpha. An invalid probe stores zeros.
fn probe_scatter(
    layout: &ProbeGridLayout,
    probe: usize,
    slot: usize,
    radiance: &[Vec<u16>],
) -> [u16; 4] {
    if layout.validity[probe] == 0 {
        return [0; 4];
    }
    let mut sum = Vec3::ZERO;
    for block in radiance {
        let term = &block[slot * RADIANCE_HALVES..(slot + 1) * RADIANCE_HALVES];
        sum += Vec3::new(
            f32_from_halves(&[term[0], term[1]]),
            f32_from_halves(&[term[2], term[3]]),
            f32_from_halves(&[term[4], term[5]]),
        );
    }
    [
        f32_to_f16_bits(sum.x),
        f32_to_f16_bits(sum.y),
        f32_to_f16_bits(sum.z),
        BILLBOARD_DIRECT_SCATTER_VALIDITY_ONE_F16,
    ]
}

/// Direct radiance without a surface cosine or SH projection. `light` remains
/// the only authority for point falloff, spotlight cones, and directional
/// intensity; soft visibility (`soft_visibility_early_out`) remains the shadow
/// authority. Each light's early-out is [`ProbeEarlyOut::for_probe_point`] of
/// its embedded-emitter flag: a flagged light traces its full set, as in direct
/// SH.
pub(crate) fn visible_radiance_sum<'a>(
    probe: Vec3,
    lights: impl IntoIterator<Item = (&'a MapLight, u64, ProbeEarlyOut)>,
    probe_seed: u64,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for (light, global_index, early_out) in lights {
        if let Some(radiance) =
            visible_radiance(probe, light, global_index, early_out, probe_seed, &trace)
        {
            sum += radiance;
        }
    }
    sum
}

/// One light's term of [`visible_radiance_sum`], or `None` where the light
/// has no incident direction at `probe`.
fn visible_radiance(
    probe: Vec3,
    light: &MapLight,
    global_index: u64,
    early_out: ProbeEarlyOut,
    probe_seed: u64,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> Option<Vec3> {
    let (radiance, direction) = incident_radiance_at_point(light, probe)?;
    let visibility = soft_visibility_early_out(
        probe,
        direction,
        light,
        scatter_visibility_seed(probe_seed, global_index),
        DEFAULT_AREA_SAMPLE_COUNT,
        early_out,
        &trace,
    );
    Some(radiance * visibility)
}

fn scatter_visibility_seed(probe_index: u64, light_index: u64) -> u64 {
    let mut value = SCATTER_SEED_OFFSET
        ^ probe_index.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ light_index.wrapping_mul(0x94D0_49BB_1331_11EB);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

pub(crate) fn segment_clear(ctx: &RaytracingCtx<'_>, from: Vec3, to: Vec3, at_sky: AtSky) -> bool {
    crate::ray_traversal::segment_clear(ctx.bvh, ctx.primitives, ctx.geometry, from, to, at_sky)
}

#[cfg(test)]
mod tests;
