// Reflection-probe SH reads: CPU mirror of the forward pass's indirect SH sample.
// See: context/lib/rendering_pipeline.md §4 (Indirect) · shaders sh_sample.wgsl, sh_indirection.wgsl

use glam::{UVec3, Vec3, Vec4};
use postretro_level_format::delta_sh_volumes::AFFINITY_FACTOR;
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::octahedral::{encode_unquantized_uv, irradiance_array_tile_location};
use postretro_level_format::probe_depth_tiles::{
    MomentSecondChannel, ProbeDepthTilesSection, decode_moment_second_channel, moment_sign_bit_set,
    sample_tile_moments, tile_reference_bits,
};
use postretro_level_format::sh_reconstruct::{Level, stored_node_prefix_sum};
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use crate::bc6h::f16_bits_to_f32;
use crate::sh_bake::{chebyshev_visibility, probe_depth_bias};

/// The renderer's production probe-occlusion default
/// (`render_cpu::sh_volume::DEFAULT_PROBE_OCCLUSION`): Chebyshev depth
/// visibility weights each probe. `POSTRETRO_SH_FAST=1` turns it off at
/// runtime, a diagnostic the capture does not follow.
pub(crate) const PRODUCTION_PROBE_OCCLUSION: bool = true;

// `sh_sample.wgsl` / `forward.wgsl` constants, mirrored. The depth-visibility
// constants live with the bake's mirror, `sh_bake::chebyshev_visibility`.
const SH_NORMAL_OFFSET_M: f32 = 0.1;
const SH_WEIGHT_EPSILON: f32 = 1.0e-5;

/// One stored slot an SH sample read: its final linear weight in the sample
/// and its own bilinear sample toward the normal, unclamped. The runtime
/// clamps a slot at zero only after the compose pass has added every animated
/// light's delta into it, so the delta sampler applies that clamp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SlotRead {
    pub slot: u32,
    pub weight: f32,
    pub base: Vec3,
}

/// Which forward-family sampler the mirror follows: a surface (normal offset
/// and backface rejection, the capture's case) or a camera-facing sprite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Receiver {
    Surface,
    /// Mirrors `billboard.wgsl` `sample_sh_indirect` so a test can read a
    /// sprite's indirect: capture draws no billboards.
    #[cfg_attr(not(test), allow(dead_code))]
    Billboard,
}

/// A probe's load-derived indirection: storage level, node scale and the
/// stored-atlas slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ProbeIndirection {
    level: Level,
    scale: u8,
    slot: u32,
}

/// Indirect SH as the forward pass samples it (`sample_sh_indirect` with
/// backface rejection), over the packed pre-BC6H base volume: the same stored
/// set, levels and slots the runtime samples, minus block compression. The
/// whole-cell fast paths in the shader are shortcuts of this per-corner sum
/// and agree with it to rounding.
pub(crate) struct ShVolumeSampler<'a> {
    section: &'a OctahedralShVolumeSection,
    /// Per probe; `None` for an invalid probe.
    indirection: Vec<Option<ProbeIndirection>>,
    probe_occlusion: bool,
    /// Id 59, when it holds a tile.
    depth_tiles: Option<DepthTiles<'a>>,
}

/// Id 59 as the runtime reads it: each probe's moment-texel second channel,
/// `E[d²]` bits for an untiled probe or a reference to its tile, decoded
/// through the same raw-bit test.
struct DepthTiles<'a> {
    tiles: &'a ProbeDepthTilesSection,
    second_channel: Vec<u16>,
}

impl<'a> ShVolumeSampler<'a> {
    /// Fails when a volume with probes is not the uncompressed packed volume
    /// this sampler reads, or its stored-set metadata does not add up.
    pub(crate) fn new(
        section: &'a OctahedralShVolumeSection,
        probe_occlusion: bool,
    ) -> anyhow::Result<Self> {
        let indirection = if section.total_probes() == 0 {
            Vec::new()
        } else {
            anyhow::ensure!(
                section.irradiance_format == IRRADIANCE_FORMAT_RGBA16F,
                "reflection probes sample the packed RGBA16F SH volume, found format {}",
                section.irradiance_format
            );
            probe_indirection(section)?
        };
        Ok(Self {
            section,
            indirection,
            probe_occlusion,
            depth_tiles: None,
        })
    }

    /// This sampler weighing each tiled probe by its tile's moments toward
    /// the sample, as the runtime does; an untiled probe weighs as before,
    /// bit for bit. Fails, as the loader does, when a tile names a probe
    /// outside the lattice or an invalid one, or a valid probe's averaged
    /// moment has its sign bit set, which would decode as a tile reference.
    pub(crate) fn with_depth_tiles(
        mut self,
        tiles: &'a ProbeDepthTilesSection,
    ) -> anyhow::Result<Self> {
        if tiles.tile_count() == 0 {
            return Ok(self);
        }
        let probes = &self.section.probes;
        tiles
            .validate_against_lattice(self.section.grid_dimensions, |probe| {
                probes
                    .get(probe as usize)
                    .is_some_and(|record| record.validity != 0)
            })
            .map_err(|e| anyhow::anyhow!("ProbeDepthTiles does not fit id 34: {e}"))?;
        if let Some(index) = probes.iter().position(|record| {
            record.validity != 0
                && moment_sign_bit_set(record.mean_distance, record.mean_sq_distance)
        }) {
            anyhow::bail!(
                "OctahedralShVolume valid probe {index} carries a negative depth moment; \
                 its moment texel would read as a tile reference"
            );
        }
        let mut second_channel: Vec<u16> = probes
            .iter()
            .map(|record| record.mean_sq_distance)
            .collect();
        for (tile, &probe) in tiles.probe_indices.iter().enumerate() {
            second_channel[probe as usize] = tile_reference_bits(tile as u16);
        }
        self.depth_tiles = Some(DepthTiles {
            tiles,
            second_channel,
        });
        Ok(self)
    }

    /// Irradiance for a surface at `position` with unit `normal` (shading,
    /// offset and geometric normal alike: the capture reads no normal map).
    #[cfg(test)]
    pub(crate) fn indirect(&self, position: Vec3, normal: Vec3) -> Vec3 {
        self.indirect_and_slots(position, normal, None)
    }

    /// [`Self::indirect`], also listing every stored slot the sample read with
    /// its final linear weight (corner weight over the corner sum, times an L1
    /// node corner's share) and its unclamped sample. The returned value is
    /// the weighted sum of those samples each clamped at zero: the runtime's
    /// value with no animated light composed in. The composed atlas the
    /// runtime samples adds each animated light's delta into these same
    /// slots before that clamp, so with deltas the indirect comes from
    /// `DeltaShSampler::accumulate` over the listed slots instead.
    pub(crate) fn indirect_and_slots(
        &self,
        position: Vec3,
        normal: Vec3,
        slots: Option<&mut Vec<SlotRead>>,
    ) -> Vec3 {
        self.sample(position, normal, slots, Receiver::Surface)
    }

    /// Irradiance as the billboard pass samples it at a sprite's `position`
    /// (`billboard.wgsl` `sample_sh_indirect`): no normal offset and no
    /// backface rejection, `normal` choosing only the SH direction.
    #[cfg(test)]
    pub(crate) fn indirect_as_billboard(&self, position: Vec3, normal: Vec3) -> Vec3 {
        self.sample(position, normal, None, Receiver::Billboard)
    }

    fn sample(
        &self,
        position: Vec3,
        normal: Vec3,
        mut slots: Option<&mut Vec<SlotRead>>,
        receiver: Receiver,
    ) -> Vec3 {
        if let Some(slots) = slots.as_deref_mut() {
            slots.clear();
        }
        if self.indirection.is_empty() {
            return Vec3::ZERO;
        }
        let s = self.section;
        let cell = Vec3::from(s.cell_size);
        let origin = Vec3::from(s.grid_origin);
        let dims = UVec3::from(s.grid_dimensions);
        let offset_world = match receiver {
            Receiver::Surface => position + normal * SH_NORMAL_OFFSET_M * cell,
            Receiver::Billboard => position,
        };
        let gdims_f = (dims.as_vec3() - Vec3::ONE).max(Vec3::ZERO);
        let cell_coord = (offset_world - origin) / cell.max(Vec3::splat(1.0e-6));
        let gf = cell_coord.clamp(Vec3::ZERO, gdims_f);
        let gi = gf.floor().as_uvec3();
        let gfrac = gf - gf.floor();

        let mut sum = Vec3::ZERO;
        let mut weight_sum = 0.0;
        // Each corner's weight and the slots its sample read, for `slots`.
        let mut corners = [CornerRead::default(); 8];
        for (corner, read) in corners.iter_mut().enumerate() {
            let corner = corner as u32;
            let offset = UVec3::new(corner & 1, (corner >> 1) & 1, (corner >> 2) & 1);
            let idx = (gi + offset).min(dims - UVec3::ONE);
            let probe = (idx.x + idx.y * dims.x + idx.z * dims.x * dims.y) as usize;
            let indirection = self.indirection[probe];
            let sample = match indirection {
                Some(ind) => self.sample_resolved(idx, ind, normal, read),
                None => Vec3::ZERO,
            };
            let weight = self.probe_weight(
                probe,
                idx,
                offset,
                gfrac,
                offset_world,
                normal,
                indirection.is_some(),
                receiver,
            );
            read.weight = weight;
            sum += weight * sample.max(Vec3::ZERO);
            weight_sum += weight;
        }
        if weight_sum < SH_WEIGHT_EPSILON {
            return Vec3::ZERO;
        }
        if let Some(slots) = slots {
            for read in &corners {
                for &(slot, share, base) in &read.slots[..read.count] {
                    let weight = read.weight / weight_sum * share;
                    if weight > 0.0 {
                        slots.push(SlotRead { slot, weight, base });
                    }
                }
            }
        }
        sum / weight_sum
    }

    #[allow(clippy::too_many_arguments)]
    fn probe_weight(
        &self,
        probe: usize,
        idx: UVec3,
        offset: UVec3,
        gfrac: Vec3,
        sample_world: Vec3,
        geo_normal: Vec3,
        valid: bool,
        receiver: Receiver,
    ) -> f32 {
        if !valid {
            return 0.0;
        }
        let high = offset.cmpgt(UVec3::ZERO);
        let axis = Vec3::select(high, gfrac, Vec3::ONE - gfrac);
        let trilinear = axis.x * axis.y * axis.z;
        let cell = Vec3::from(self.section.cell_size);
        let dir_to_probe = (offset.as_vec3() - gfrac) * cell;
        let backface = match receiver {
            Receiver::Surface => dir_to_probe.dot(geo_normal).max(0.0),
            Receiver::Billboard => 1.0,
        };
        let visibility = if self.probe_occlusion {
            self.depth_visibility(probe, idx, sample_world)
        } else {
            1.0
        };
        trilinear * backface * visibility
    }

    /// Chebyshev visibility from the probe's baked depth moments: its
    /// tile's toward the sample when it has one, else its averaged pair.
    fn depth_visibility(&self, probe: usize, idx: UVec3, sample_world: Vec3) -> f32 {
        let s = self.section;
        let record = &s.probes[probe];
        let cell = Vec3::from(s.cell_size);
        let probe_world = Vec3::from(s.grid_origin) + idx.as_vec3() * cell;
        let to_sample = sample_world - probe_world;
        let averaged = |mean_sq: u16| {
            [
                f16_bits_to_f32(record.mean_distance),
                f16_bits_to_f32(mean_sq),
            ]
        };
        let moments = match &self.depth_tiles {
            Some(depth) => match decode_moment_second_channel(depth.second_channel[probe]) {
                MomentSecondChannel::Tile(tile) => {
                    sample_tile_moments(depth.tiles.tile(usize::from(tile)), to_sample.to_array())
                }
                MomentSecondChannel::Averaged(mean_sq) => averaged(mean_sq),
            },
            None => averaged(record.mean_sq_distance),
        };
        chebyshev_visibility(moments, to_sample.length(), probe_depth_bias(s.cell_size))
    }

    /// One corner's sample, recording each stored slot it read with its
    /// share of the corner.
    fn sample_resolved(
        &self,
        idx: UVec3,
        ind: ProbeIndirection,
        dir: Vec3,
        read: &mut CornerRead,
    ) -> Vec3 {
        match ind.level {
            Level::L1 => self.sample_l1(idx, ind, dir, read),
            Level::L0 | Level::L2 => {
                let sample = self.sample_slot(ind.slot, dir).truncate();
                read.slots[0] = (ind.slot, 1.0, sample);
                read.count = 1;
                sample
            }
        }
    }

    /// `sample_l1_probe_atlas`: the probe's value reconstructed from its
    /// node's eight stored corners, present corners only.
    fn sample_l1(
        &self,
        idx: UVec3,
        ind: ProbeIndirection,
        dir: Vec3,
        read: &mut CornerRead,
    ) -> Vec3 {
        let edge = u32::from(AFFINITY_FACTOR) << ind.scale;
        let local = idx - (idx / edge) * edge;
        let fraction = local.as_vec3() / (edge - 1) as f32;
        let mut sum = Vec3::ZERO;
        let mut weight_sum = 0.0;
        read.count = 0;
        for corner in 0..8u32 {
            let high =
                UVec3::new(corner & 1, (corner >> 1) & 1, (corner >> 2) & 1).cmpne(UVec3::ZERO);
            let axis = Vec3::select(high, fraction, Vec3::ONE - fraction);
            let weight = axis.x * axis.y * axis.z;
            if weight <= 0.0 {
                continue;
            }
            let sample = self.sample_slot(ind.slot + corner, dir);
            let present = weight * sample.w;
            sum += present * sample.truncate().max(Vec3::ZERO);
            weight_sum += present;
            if present > 0.0 {
                read.slots[read.count] = (ind.slot + corner, present, sample.truncate());
                read.count += 1;
            }
        }
        if weight_sum < SH_WEIGHT_EPSILON {
            read.count = 0;
            return Vec3::ZERO;
        }
        for entry in &mut read.slots[..read.count] {
            entry.1 /= weight_sum;
        }
        sum / weight_sum
    }

    /// `sample_probe_atlas_slot`: one bilinear tap at the direction's
    /// octahedral coordinate inside the slot's tile.
    fn sample_slot(&self, slot: u32, dir: Vec3) -> Vec4 {
        let s = self.section;
        let tile = s.tile_dimension as usize;
        let [layer, tile_x, tile_y] =
            irradiance_array_tile_location(slot as usize, s.tiles_per_layer, s.atlas_tiles_per_row);
        let width = s.atlas_dimensions[0] as usize;
        let layer_texels = width * s.atlas_dimensions[1] as usize;
        let fetch = |x: usize, y: usize| {
            let texel = layer as usize * layer_texels
                + (tile_y as usize * tile + y) * width
                + tile_x as usize * tile
                + x;
            let at = texel * 8;
            let channel = |c: usize| {
                f16_bits_to_f32(u16::from_le_bytes([
                    s.compact_atlas[at + c * 2],
                    s.compact_atlas[at + c * 2 + 1],
                ]))
            };
            Vec4::new(channel(0), channel(1), channel(2), channel(3))
        };
        let ([x0, x1], [y0, y1], [fx, fy]) = self.bilinear(dir);
        let top = fetch(x0, y0).lerp(fetch(x1, y0), fx);
        let bottom = fetch(x0, y1).lerp(fetch(x1, y1), fx);
        top.lerp(bottom, fy)
    }

    /// The bilinear footprint of direction `dir` inside any tile: the two
    /// columns, the two rows and the fractions between them. Every slot's
    /// tile has one layout, so one footprint serves every slot of a sample.
    fn bilinear(&self, dir: Vec3) -> ([usize; 2], [usize; 2], [f32; 2]) {
        let s = self.section;
        let tile = s.tile_dimension as usize;
        let interior = s.tile_dimension.saturating_sub(2 * s.tile_border).max(1) as f32;
        let dir = dir.normalize_or_zero();
        let oct = encode_unquantized_uv(dir.x, dir.y, dir.z);
        let border = s.tile_border as f32;
        let texel = [border + oct[0] * interior, border + oct[1] * interior];
        let mut taps = [[0usize; 2]; 2];
        let mut fraction = [0.0f32; 2];
        for axis in 0..2 {
            let p = texel[axis] - 0.5;
            let lo = p.floor();
            let lo_i = (lo.max(0.0) as usize).min(tile - 1);
            taps[axis] = [lo_i, (lo_i + 1).min(tile - 1)];
            fraction[axis] = p - lo;
        }
        (taps[0], taps[1], fraction)
    }

    /// [`Self::bilinear`] as four tile-local `(x, y, weight)` taps.
    pub(crate) fn tile_taps(&self, dir: Vec3) -> [(usize, usize, f32); 4] {
        let ([x0, x1], [y0, y1], [fx, fy]) = self.bilinear(dir);
        [
            (x0, y0, (1.0 - fx) * (1.0 - fy)),
            (x1, y0, fx * (1.0 - fy)),
            (x0, y1, (1.0 - fx) * fy),
            (x1, y1, fx * fy),
        ]
    }

    /// Who writes each stored slot of the composed atlas, as `sh_compose.wgsl`
    /// assigns them: the affinity cell (4³ brick) and local probe whose
    /// invocation adds every animated delta into that slot. An L0 brick's valid
    /// probes write their own slots; an L1 node's origin brick writes its eight
    /// corner slots from its own corner locals; an L2 node's origin brick
    /// writes its one slot from local 0. Indexed by slot.
    pub(crate) fn slot_writers(&self) -> Vec<Option<(u32, u8)>> {
        let mut writers: Vec<Option<(u32, u8)>> = Vec::new();
        if self.indirection.is_empty() {
            return writers;
        }
        let grid = UVec3::from(self.section.grid_dimensions);
        let factor = u32::from(AFFINITY_FACTOR);
        let affinity = (grid + UVec3::splat(factor - 1)) / factor;
        let probe_index = |p: UVec3| (p.x + p.y * grid.x + p.z * grid.x * grid.y) as usize;
        let local_coord =
            |l: u32| UVec3::new(l % factor, (l / factor) % factor, l / (factor * factor));
        let mut write = |slot: u32, cell: u32, local: u32| {
            let slot = slot as usize;
            if writers.len() <= slot {
                writers.resize(slot + 1, None);
            }
            writers[slot] = Some((cell, local as u8));
        };
        let locals = factor * factor * factor;
        for bz in 0..affinity.z {
            for by in 0..affinity.y {
                for bx in 0..affinity.x {
                    let brick = UVec3::new(bx, by, bz);
                    let cell = bx + by * affinity.x + bz * affinity.x * affinity.y;
                    let in_grid = |l: u32| {
                        let p = brick * factor + local_coord(l);
                        p.cmplt(grid).all().then_some(p)
                    };
                    // The brick's indirection is its first valid probe's.
                    let Some(brick_ind) = (0..locals)
                        .filter_map(in_grid)
                        .find_map(|p| self.indirection[probe_index(p)])
                    else {
                        continue;
                    };
                    let node_edge = 1u32 << brick_ind.scale;
                    let origin_writer = brick == (brick / node_edge) * node_edge;
                    for local in 0..locals {
                        let Some(p) = in_grid(local) else { continue };
                        let c = local_coord(local);
                        match brick_ind.level {
                            Level::L0 => {
                                if let Some(ind) = self.indirection[probe_index(p)] {
                                    write(ind.slot, cell, local);
                                }
                            }
                            Level::L1 => {
                                let corner =
                                    c.cmpeq(UVec3::ZERO) | c.cmpeq(UVec3::splat(factor - 1));
                                if corner.all() && origin_writer {
                                    let shared = c / (factor - 1);
                                    let slot =
                                        brick_ind.slot + shared.x + shared.y * 2 + shared.z * 4;
                                    write(slot, cell, local);
                                }
                            }
                            Level::L2 => {
                                if local == 0 && origin_writer {
                                    write(brick_ind.slot, cell, local);
                                }
                            }
                        }
                    }
                }
            }
        }
        writers
    }
}

/// One SH corner's sample: its probe weight and the stored slots it read,
/// each with its share of the corner and its unclamped sample.
#[derive(Debug, Clone, Copy, Default)]
struct CornerRead {
    weight: f32,
    slots: [(u32, f32, Vec3); 8],
    count: usize,
}

/// Per-probe indirection from id-34 metadata and its brick-major stored-tile
/// prefix sum, as the renderer's `build_probe_indirection_words` derives it at
/// load: an L0 brick's valid probes take consecutive slots, an L1 or L2 node's
/// probes share the node's base slot.
fn probe_indirection(
    section: &OctahedralShVolumeSection,
) -> anyhow::Result<Vec<Option<ProbeIndirection>>> {
    let grid = section.grid_dimensions;
    let factor = usize::from(AFFINITY_FACTOR);
    let affinity = grid.map(|axis| axis.div_ceil(u32::from(AFFINITY_FACTOR)) as usize);
    let (gx, gy) = (grid[0] as usize, grid[1] as usize);
    let mut brick_levels = Vec::with_capacity(affinity[0] * affinity[1] * affinity[2]);
    let mut brick_scales = Vec::with_capacity(brick_levels.capacity());
    for bz in 0..affinity[2] {
        for by in 0..affinity[1] {
            for bx in 0..affinity[0] {
                let probe = &section.probes[bx * factor + by * factor * gx + bz * factor * gx * gy];
                brick_levels
                    .push(Level::from_u8(probe.density_level).ok_or_else(|| {
                        anyhow::anyhow!("SH probe density level is out of range")
                    })?);
                brick_scales.push(probe.node_scale);
            }
        }
    }
    let validity: Vec<bool> = section.probes.iter().map(|p| p.validity != 0).collect();
    let prefix = stored_node_prefix_sum(grid, &brick_levels, &brick_scales, &validity)
        .ok_or_else(|| anyhow::anyhow!("SH stored-tile prefix sum rejects the packed volume"))?;

    let mut out = vec![None; section.probes.len()];
    for bz in 0..affinity[2] {
        for by in 0..affinity[1] {
            for bx in 0..affinity[0] {
                let brick = bx + by * affinity[0] + bz * affinity[0] * affinity[1];
                let level = brick_levels[brick];
                let scale = brick_scales[brick];
                let edge = 1usize << scale;
                let node = (bx / edge * edge)
                    + (by / edge * edge) * affinity[0]
                    + (bz / edge * edge) * affinity[0] * affinity[1];
                let base_slot = prefix.bricks[node].base_slot;
                let mut l0_offset = 0u32;
                for lz in 0..factor {
                    for ly in 0..factor {
                        for lx in 0..factor {
                            let (x, y, z) = (bx * factor + lx, by * factor + ly, bz * factor + lz);
                            if x >= gx || y >= gy || z >= grid[2] as usize {
                                continue;
                            }
                            let probe = x + y * gx + z * gx * gy;
                            if !validity[probe] {
                                continue;
                            }
                            let slot = match level {
                                Level::L0 => {
                                    l0_offset += 1;
                                    base_slot + l0_offset - 1
                                }
                                Level::L1 | Level::L2 => base_slot,
                            };
                            out[probe] = Some(ProbeIndirection { level, scale, slot });
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}

// Probe cache keys read the sampler's private state, so they are a child.
#[path = "sh_sample_reads.rs"]
mod reads;

#[cfg(test)]
#[path = "sh_sample_tiles_tests.rs"]
mod tiles_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reflection_probes::reflection_probes_test_fixtures::dense_sh_volume;
    use crate::sh_density::pack_indirect_section;

    /// Uniform-tile probes carrying a linear field, so trilinear blending and
    /// an L1 node's corner reconstruction both reproduce it exactly.
    fn field(x: u32, y: u32, z: u32) -> f32 {
        x as f32 + 10.0 * y as f32 + 100.0 * z as f32
    }

    #[test]
    fn sh_sampler_blends_the_packed_volume_as_the_forward_pass_does() {
        let dense = dense_sh_volume([4, 4, 4], |x, y, z| [field(x, y, z), 1.0, 0.0]);
        let (packed, _) = pack_indirect_section(dense, Some(Level::L0)).unwrap();
        let sampler = ShVolumeSampler::new(&packed, false).unwrap();

        // On the probe plane y = 1.4 the 0.1-cell normal offset lifts the read
        // to y = 1.5; an up normal rejects the four probes below, leaving the
        // bilinear blend of the upper layer (y = 2) at x frac 0.25, z frac 0.5.
        let value = sampler.indirect(Vec3::new(1.25, 1.4, 2.5), Vec3::Y);
        let expected = 1.25 + 20.0 + 250.0;
        assert!((value.x - expected).abs() < 0.01, "{value}");
        assert!((value.y - 1.0).abs() < 1e-3, "{value}");

        // A down normal keeps the lower layer instead (offset read at y 1.3).
        let below = sampler.indirect(Vec3::new(1.25, 1.4, 2.5), Vec3::NEG_Y);
        assert!((below.x - (1.25 + 10.0 + 250.0)).abs() < 0.01, "{below}");
    }

    #[test]
    fn sh_sampler_reads_l1_and_l2_nodes_through_their_shared_slots() {
        let dense = || dense_sh_volume([4, 4, 4], |x, y, z| [field(x, y, z), 1.0, 0.0]);
        let (l0, _) = pack_indirect_section(dense(), Some(Level::L0)).unwrap();
        let (l1, _) = pack_indirect_section(dense(), Some(Level::L1)).unwrap();
        let l0 = ShVolumeSampler::new(&l0, false).unwrap();
        let l1 = ShVolumeSampler::new(&l1, false).unwrap();
        for point in [
            Vec3::new(1.25, 1.4, 2.5),
            Vec3::new(0.3, 2.2, 0.9),
            Vec3::new(2.9, 0.1, 1.6),
        ] {
            let (a, b) = (l0.indirect(point, Vec3::Y), l1.indirect(point, Vec3::Y));
            assert!((a - b).length() < 0.05, "{point}: L0 {a} vs L1 {b}");
        }

        // L2 stores one tile for the brick: every read returns it.
        let (l2, _) = pack_indirect_section(dense(), Some(Level::L2)).unwrap();
        let l2 = ShVolumeSampler::new(&l2, false).unwrap();
        let a = l2.indirect(Vec3::new(0.3, 2.2, 0.9), Vec3::Y);
        let b = l2.indirect(Vec3::new(2.9, 0.1, 1.6), Vec3::Y);
        assert!((a - b).length() < 1e-3, "{a} vs {b}");
    }

    #[test]
    fn sh_sampler_drops_invalid_probes_and_reads_zero_with_none_left() {
        let dense = dense_sh_volume([4, 4, 4], |_, y, _| {
            if y >= 2 {
                [f32::NAN; 3]
            } else {
                [2.0, 2.0, 2.0]
            }
        });
        let (packed, _) = pack_indirect_section(dense, Some(Level::L0)).unwrap();
        let sampler = ShVolumeSampler::new(&packed, false).unwrap();
        // Only the lower layer is valid; an up normal rejects it entirely.
        assert_eq!(
            sampler.indirect(Vec3::new(1.5, 1.4, 1.5), Vec3::Y),
            Vec3::ZERO
        );
        let down = sampler.indirect(Vec3::new(1.5, 1.4, 1.5), Vec3::NEG_Y);
        assert!((down - Vec3::splat(2.0)).length() < 1e-3, "{down}");
    }

    #[test]
    fn probe_occlusion_mirrors_the_renderer_default() {
        assert_eq!(
            PRODUCTION_PROBE_OCCLUSION,
            postretro_render_cpu::sh_volume::DEFAULT_PROBE_OCCLUSION
        );
    }
}
