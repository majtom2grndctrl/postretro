// Reflection-probe SH reads by face bounds: which lattice probes and stored slots a sample over a box can read, for a probe cache key.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality) · rendering_pipeline.md §4 (Indirect)

use std::collections::BTreeSet;

use glam::{UVec3, Vec3};
use postretro_level_format::delta_sh_volumes::AFFINITY_FACTOR;
use postretro_level_format::octahedral::irradiance_array_tile_location;
use postretro_level_format::probe_depth_tiles::{
    MomentSecondChannel, decode_moment_second_channel,
};
use postretro_level_format::sh_reconstruct::Level;

use super::{SH_NORMAL_OFFSET_M, ShVolumeSampler};

impl ShVolumeSampler<'_> {
    /// Probes in the lattice.
    pub(crate) fn lattice_probe_count(&self) -> usize {
        self.section.probes.len()
    }

    /// The volume-wide values every sample reads: the lattice, the tile
    /// layout and whether depth weighs probes. A volume with no probe reads
    /// nothing, and says so.
    pub(crate) fn key_params(&self) -> Vec<u8> {
        let s = self.section;
        let mut out = vec![
            u8::from(self.indirection.is_empty()),
            u8::from(self.probe_occlusion),
        ];
        if self.indirection.is_empty() {
            return out;
        }
        for value in s.grid_origin.iter().chain(&s.cell_size) {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for value in s
            .grid_dimensions
            .iter()
            .chain([&s.tile_dimension, &s.tile_border])
        {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.push(u8::from(self.depth_tiles.is_some()));
        out
    }

    /// Add to `out` every lattice probe a surface sample at a point in
    /// `[lo, hi]` can weigh, whichever way its normal faces: the sample's
    /// normal offset widens the box, and each offset point reads its cell's
    /// eight corners, clamped to the lattice as [`Self::sample`] clamps
    /// them. The caller pads the box for the hit point's own rounding.
    pub(crate) fn probes_near(&self, lo: Vec3, hi: Vec3, out: &mut BTreeSet<u32>) {
        if self.indirection.is_empty() {
            return;
        }
        let s = self.section;
        let cell = Vec3::from(s.cell_size);
        let pad = (cell * SH_NORMAL_OFFSET_M).abs();
        let dims = UVec3::from(s.grid_dimensions);
        let origin = Vec3::from(s.grid_origin);
        let gdims_f = (dims.as_vec3() - Vec3::ONE).max(Vec3::ZERO);
        let lattice = |p: Vec3| {
            ((p - origin) / cell.max(Vec3::splat(1.0e-6)))
                .clamp(Vec3::ZERO, gdims_f)
                .floor()
                .as_uvec3()
        };
        let first = lattice(lo - pad);
        let last = (lattice(hi + pad) + UVec3::ONE).min(dims - UVec3::ONE);
        for z in first.z..=last.z {
            for y in first.y..=last.y {
                for x in first.x..=last.x {
                    out.insert(x + y * dims.x + z * dims.x * dims.y);
                }
            }
        }
    }

    /// What a sample weighing lattice probe `probe` reads of it: its validity
    /// and moments, its storage level and scale with its place in its node,
    /// and its depth moments (its tile's texels, or its averaged pair);
    /// beside them the stored slots it reads, an L1 node's eight corners
    /// included.
    pub(crate) fn probe_key(&self, probe: u32) -> (Vec<u8>, Vec<u32>) {
        let s = self.section;
        let record = &s.probes[probe as usize];
        let mut out = Vec::new();
        out.extend_from_slice(&probe.to_le_bytes());
        out.push(record.validity);
        out.extend_from_slice(&record.mean_distance.to_le_bytes());
        out.extend_from_slice(&record.mean_sq_distance.to_le_bytes());
        let slots = match self.indirection[probe as usize] {
            None => {
                out.push(0);
                Vec::new()
            }
            Some(ind) => {
                out.extend_from_slice(&[1, ind.level as u8, ind.scale]);
                match ind.level {
                    Level::L1 => {
                        let dims = UVec3::from(s.grid_dimensions);
                        let idx = UVec3::new(
                            probe % dims.x,
                            (probe / dims.x) % dims.y,
                            probe / (dims.x * dims.y),
                        );
                        let edge = u32::from(AFFINITY_FACTOR) << ind.scale;
                        let local = idx - (idx / edge) * edge;
                        for value in local.to_array() {
                            out.extend_from_slice(&value.to_le_bytes());
                        }
                        (ind.slot..ind.slot + 8).collect()
                    }
                    Level::L0 | Level::L2 => vec![ind.slot],
                }
            }
        };
        match &self.depth_tiles {
            Some(depth) => match decode_moment_second_channel(depth.second_channel[probe as usize])
            {
                MomentSecondChannel::Tile(tile) => {
                    out.push(2);
                    for texel in depth.tiles.tile(usize::from(tile)) {
                        for half in texel {
                            out.extend_from_slice(&half.to_le_bytes());
                        }
                    }
                }
                MomentSecondChannel::Averaged(mean_sq) => {
                    out.push(1);
                    out.extend_from_slice(&mean_sq.to_le_bytes());
                }
            },
            None => out.push(0),
        }
        (out, slots)
    }

    /// Stored slot `slot`'s tile texels, which [`Self::sample_slot`] taps.
    pub(crate) fn slot_key(&self, slot: u32) -> Vec<u8> {
        let s = self.section;
        let tile = s.tile_dimension as usize;
        let [layer, tile_x, tile_y] =
            irradiance_array_tile_location(slot as usize, s.tiles_per_layer, s.atlas_tiles_per_row);
        let width = s.atlas_dimensions[0] as usize;
        let layer_texels = width * s.atlas_dimensions[1] as usize;
        let mut out = Vec::with_capacity(tile * tile * 8);
        for y in 0..tile {
            let row = layer as usize * layer_texels
                + (tile_y as usize * tile + y) * width
                + tile_x as usize * tile;
            let bytes = s
                .compact_atlas
                .get(row * 8..(row + tile) * 8)
                .unwrap_or_default();
            out.extend_from_slice(bytes);
        }
        out
    }
}
