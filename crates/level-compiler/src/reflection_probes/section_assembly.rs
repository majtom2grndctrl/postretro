// Reflection-probe section assembly: each probe's captured chain and distance tile sliced into id 54's water and world-face classes, in record order.
// See: context/lib/resource_management.md §5.3 · build_pipeline.md §PRL section IDs (id 54)

use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::probe_depth_tiles::f16_bits_to_f32;
use postretro_level_format::reflection_probes::{
    REFLECTION_DISTANCE_METRES, REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, REFLECTION_PROBE_NO_TILE,
    REFLECTION_PROBE_TILE_BORDER, REFLECTION_PROBE_WORLD_FIRST_MIP, ReflectionProbeClassTiles,
    ReflectionProbeRecord, ReflectionProbeRelation, ReflectionProbesSection,
    reflection_probe_colour_chain_bytes, reflection_probe_distance_tile_bytes,
    reflection_probe_tile_bytes,
};

use super::capture::encode_distance_tile;
use super::placement::{PlacedProbe, fluid_bindings, world_bindings};
use super::share::ProbeShares;
use super::tile::ProbeTile;

/// Colour mips `probe` is captured with at `tile`: the full chain when it
/// binds a world face, whose class reads from the minimum blur down; mip 0
/// alone when it binds only water, even on a glossy level, since water reads
/// mip 0 and nothing else.
pub(super) fn probe_colour_mip_count(probe: &PlacedProbe, tile: ProbeTile) -> u32 {
    if probe.world_faces.is_empty() {
        1
    } else {
        tile.full_colour_mip_count()
    }
}

/// The section's two classes, filled probe by probe in record order. A probe
/// binding fluid faces takes the next water tile, one binding world faces
/// the next world tile, so each class's indices permute over its probes.
pub(super) struct SectionAssembly {
    tile: ProbeTile,
    water: ReflectionProbeClassTiles,
    world: ReflectionProbeClassTiles,
    /// Per probe pushed, its water and world tile index.
    tiles: Vec<[u32; 2]>,
    water_count: u32,
    world_count: u32,
}

impl SectionAssembly {
    /// An empty assembly for `probes` at `tile`, each class's regions sized
    /// exactly up front, so growing them never holds two copies.
    pub(super) fn new(probes: &[PlacedProbe], tile: ProbeTile) -> Self {
        let water_probes = probes.iter().filter(|p| !p.fluid_faces.is_empty()).count();
        let world_probes = probes.iter().filter(|p| !p.world_faces.is_empty()).count();
        let water = class_header(tile.dimension(), 1, water_probes);
        let world = if world_probes == 0 {
            ReflectionProbeClassTiles::EMPTY
        } else {
            class_header(
                tile.mip_dimension(REFLECTION_PROBE_WORLD_FIRST_MIP),
                tile.full_colour_mip_count() - REFLECTION_PROBE_WORLD_FIRST_MIP,
                world_probes,
            )
        };
        Self {
            tile,
            water,
            world,
            tiles: Vec::with_capacity(probes.len()),
            water_count: 0,
            world_count: 0,
        }
    }

    /// Slice the next probe's `colour` chain (at [`probe_colour_mip_count`])
    /// and authored-edge `distance` tile into its classes: water takes mip 0
    /// and the distance tile as captured; the world class takes the chain
    /// from the minimum blur down and the distance tile at that edge
    /// ([`world_distance_tile`]).
    pub(super) fn push(&mut self, probe: &PlacedProbe, colour: &[u8], distance: &[u8]) {
        let mip0 = reflection_probe_tile_bytes(IRRADIANCE_FORMAT_BC6H, self.tile.dimension())
            .expect("BC6H is a known format");
        let mut indices = [REFLECTION_PROBE_NO_TILE; 2];
        if !probe.fluid_faces.is_empty() {
            self.water.colour.extend_from_slice(&colour[..mip0]);
            self.water.distances.extend_from_slice(distance);
            indices[0] = self.water_count;
            self.water_count += 1;
        }
        if !probe.world_faces.is_empty() {
            debug_assert_eq!(
                Some(colour.len()),
                reflection_probe_colour_chain_bytes(
                    IRRADIANCE_FORMAT_BC6H,
                    self.tile.dimension(),
                    self.tile.full_colour_mip_count()
                ),
                "a probe binding world faces carries its full chain"
            );
            self.world.colour.extend_from_slice(&colour[mip0..]);
            self.world
                .distances
                .extend(world_distance_tile(distance, self.tile));
            indices[1] = self.world_count;
            self.world_count += 1;
        }
        self.tiles.push(indices);
    }

    /// The section: every pushed probe's record with its tile indices and
    /// `shares`, the bindings, an empty relation and zero pool bounds (the
    /// form a level without a usable id 51 writes), and the engine's
    /// reflection distance.
    pub(super) fn finish(
        self,
        probes: &[PlacedProbe],
        shares: &[ProbeShares],
    ) -> ReflectionProbesSection {
        assert_eq!(self.tiles.len(), probes.len(), "one push per probe");
        ReflectionProbesSection {
            tile_border: REFLECTION_PROBE_TILE_BORDER,
            atlas_format: IRRADIANCE_FORMAT_BC6H,
            distance_format: REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
            water: self.water,
            world: self.world,
            water_pool_bound: 0,
            world_pool_bound: 0,
            reflection_distance: REFLECTION_DISTANCE_METRES,
            probes: probes
                .iter()
                .zip(shares)
                .zip(&self.tiles)
                .map(
                    |((probe, share), &[water_tile, world_tile])| ReflectionProbeRecord {
                        source_entity: probe.source_entity,
                        box_min: probe.box_min,
                        box_max: probe.box_max,
                        capture_point: probe.capture_point,
                        water_tile,
                        world_tile,
                        lights: share.entries,
                    },
                )
                .collect(),
            fluid_bindings: fluid_bindings(probes),
            world_bindings: world_bindings(probes),
            relation: ReflectionProbeRelation::default(),
        }
    }
}

/// A class at `dimension` with `mips` colour mips, its regions reserved for
/// `count` tiles.
fn class_header(dimension: u32, mips: u32, count: usize) -> ReflectionProbeClassTiles {
    let chain = reflection_probe_colour_chain_bytes(IRRADIANCE_FORMAT_BC6H, dimension, mips)
        .expect("an authored tile carries its full chain");
    let distance =
        reflection_probe_distance_tile_bytes(REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, dimension)
            .expect("the f16 inverse-L1 format is known");
    ReflectionProbeClassTiles {
        tile_dimension: dimension,
        colour_mip_count: mips,
        colour: Vec::with_capacity(count * chain),
        distances: Vec::with_capacity(count * distance),
    }
}

/// A world-face distance tile from the authored one (`tile`'s edge, little
/// endian f16): each interior texel of the halved tile is the mean of the
/// authored interior texels it covers on the octahedral square, each weighted
/// by the share of it inside. Every authored texel is a mean of inverse L1
/// distance over the same number of rays, so this is that mean over the
/// texel's footprint. The interiors do not halve exactly (126 → 62 at 128²,
/// each mip keeping its own border), so a world texel spans a little over two
/// authored ones per axis; where the grids align it is the 2×2 mean. A
/// footprint the capture saw nothing across stays 0; any hit in it keeps a
/// non-zero value. The border wraps by the octahedral rule
/// ([`encode_distance_tile`]).
pub(super) fn world_distance_tile(authored: &[u8], tile: ProbeTile) -> Vec<u8> {
    let source = tile.interior() as usize;
    let target = tile.mip_interior(REFLECTION_PROBE_WORLD_FIRST_MIP) as usize;
    let edge = tile.dimension() as usize;
    let border = REFLECTION_PROBE_TILE_BORDER as usize;
    assert_eq!(authored.len(), edge * edge * 2, "an authored distance tile");
    let texel = |x: usize, y: usize| {
        let at = ((y + border) * edge + x + border) * 2;
        f64::from(f16_bits_to_f32(u16::from_le_bytes([
            authored[at],
            authored[at + 1],
        ])))
    };
    let weights: Vec<Vec<(usize, f64)>> =
        (0..target).map(|i| footprint(i, source, target)).collect();
    let rows: Vec<Vec<f32>> = (0..target)
        .map(|j| {
            (0..target)
                .map(|i| {
                    let mut sum = 0.0;
                    for &(y, wy) in &weights[j] {
                        for &(x, wx) in &weights[i] {
                            sum += wx * wy * texel(x, y);
                        }
                    }
                    sum as f32
                })
                .collect()
        })
        .collect();
    let rows: Vec<&[f32]> = rows.iter().map(Vec::as_slice).collect();
    encode_distance_tile(&rows)
}

/// The `source`-grid texels target texel `i` of a `target`-texel grid
/// covers over one axis, each with the share of the target texel it fills.
/// In units of 1/(source × target) of the axis, target `i` spans
/// `[i·source, (i+1)·source)` and source `k` spans `[k·target, (k+1)·target)`,
/// so every overlap is a whole count and the shares sum to exactly 1.
fn footprint(i: usize, source: usize, target: usize) -> Vec<(usize, f64)> {
    let (start, end) = (i * source, (i + 1) * source);
    (start / target..end.div_ceil(target))
        .filter_map(|k| {
            let overlap = end.min((k + 1) * target) - start.max(k * target);
            (overlap > 0).then_some((k, overlap as f64 / source as f64))
        })
        .collect()
}

#[cfg(test)]
#[path = "section_assembly_tests.rs"]
mod tests;
