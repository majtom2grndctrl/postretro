// Reflection-probe tile capture: trace a full-sphere octahedral colour and distance tile from a capture point.
// See: context/lib/resource_management.md §5.2 · build_pipeline.md §PRL section IDs (id 54)

use glam::Vec3;
use postretro_level_format::lightmap::f32_to_f16_bits;
use postretro_level_format::octahedral::irradiance_tile_source_texel;
use postretro_level_format::reflection_probes::REFLECTION_PROBE_TILE_BORDER;

use super::capture_exclusion::{ProbeExclusion, RayOutcome};
use super::shading::{CaptureScene, ShadeScratch};
use super::share::{ShareHemisphere, ShareSums, sample_solid_angle};
use crate::bc6h::encode_bc6h_rgb_from_f32_rgba;

/// Rotated-grid supersample offsets within an interior texel, in texels from
/// its centre, on the octahedral square. Four rays per texel resolve the
/// near-horizontal edges water reflects most (a wall's base, a pool's coping)
/// better than an axis-aligned 2×2 at the same cost; the pattern is fixed, so
/// the capture is deterministic.
pub(crate) const SUPERSAMPLE_OFFSETS: [[f32; 2]; 4] = [
    [-0.125, -0.375],
    [0.375, -0.125],
    [0.125, 0.375],
    [-0.375, 0.125],
];

/// Angular width one supersample stands for: the sphere's 4π sr over every
/// sample of an `interior`-texel tile, as a square's side. It sizes each
/// ray's texture footprint.
pub(crate) fn sample_angle(interior: u32) -> f32 {
    let samples = (interior * interior) as f32 * SUPERSAMPLE_OFFSETS.len() as f32;
    (4.0 * std::f32::consts::PI / samples).sqrt()
}

/// Largest finite f16. A stored inverse distance clamps to it, so a hit
/// within 1.5e-5 m of the capture point never encodes as infinity, which the
/// section decoder refuses.
const F16_MAX: f32 = 65504.0;
/// Smallest positive f16 (2⁻²⁴, subnormal). A texel whose mean inverse
/// distance is positive stores at least this, so no finite hit, however far
/// or however few of its supersamples hit, rounds to the 0 a miss stores: a
/// later sky term fills exactly the directions the capture saw nothing.
pub(crate) const F16_MIN_POSITIVE: f32 = 5.960_464_5e-8;

/// One interior row of a tile: each texel's mean captured radiance and mean
/// inverse L1 distance over its supersamples, and the row's light-share sums.
#[derive(Debug, Clone, Default)]
pub(crate) struct RowCapture {
    pub texels: Vec<Vec3>,
    /// Per texel, the mean over its supersamples of `1 / |hit − capture
    /// point|₁`, a miss counting 0.
    pub distances: Vec<f32>,
    pub shares: ShareSums,
    /// The faces the row's rays shaded, sorted and deduplicated: its share
    /// of the probe's hit-face summary. Never stored in the PRL.
    pub faces: Vec<u32>,
    /// Primary rays that clipped: read a miss at a clipped reach with a face
    /// past it ([`CaptureScene::clips_ray`]).
    pub clipped: u64,
    /// Primary rays the row traced; a ray its record answered counts none.
    #[cfg(test)]
    pub primary_rays: u64,
    /// Per texel, when the scene keeps them, its farthest read and clipped
    /// supersamples.
    #[cfg(test)]
    pub notes: Vec<super::probe_reach::TexelNote>,
}

/// Where a capture row's primary-ray outcomes come from: a trace, or a
/// probe's records with the rays an edit reaches traced again. Whatever the
/// source, the row shades each outcome through one path
/// ([`CaptureScene::radiance_of`]).
pub(crate) trait OutcomeSource {
    /// The outcome of the row's ray `ray` (column × supersamples, then
    /// supersample) from `origin` along unit `direction`, and whether it was
    /// traced.
    fn outcome(
        &mut self,
        scene: &CaptureScene<'_>,
        exclusion: &ProbeExclusion<'_>,
        ray: u32,
        origin: Vec3,
        direction: Vec3,
    ) -> anyhow::Result<(RayOutcome, bool)>;
}

/// Every outcome traced: a cold capture's row.
pub(crate) struct Traced;

impl OutcomeSource for Traced {
    fn outcome(
        &mut self,
        scene: &CaptureScene<'_>,
        exclusion: &ProbeExclusion<'_>,
        _: u32,
        origin: Vec3,
        direction: Vec3,
    ) -> anyhow::Result<(RayOutcome, bool)> {
        Ok((scene.trace(origin, direction, exclusion), true))
    }
}

/// One supersample's stored distance quantity: `1 / |hit − capture point|₁`
/// for a hit `distance` along unit `direction` (the L1 length of `t·d` is
/// `t·|d|₁`), 0 for a miss. Inverse L1 is affine across an octahedral octant
/// on a plane, so the mean over symmetric supersamples and the runtime's
/// bilinear filter both reproduce a wall exactly.
pub(crate) fn inverse_l1_distance(distance: Option<f32>, direction: Vec3) -> f32 {
    match distance {
        Some(t) => (1.0 / (t * direction.abs().element_sum())).min(F16_MAX),
        None => 0.0,
    }
}

/// Capture one interior row. Each supersample's radiance is the static
/// result plus every animated light's unit term at its reference value
/// (`references`, by roster index), and the same sample, weighted by the
/// solid angle it stands for, feeds the share sums, which keep only the
/// `hemisphere` the probe's faces read; the tile keeps every direction. The same ray's
/// hit distance feeds the distance tile, summed in the fixed supersample order
/// so the bytes never depend on the worker count. Primary rays skip the
/// probe's `exclusion`; with nothing excluded the row is the unfiltered one.
/// The scene's tile sets the row's width and its rays' directions.
#[cfg(test)]
pub(crate) fn capture_row(
    scene: &CaptureScene<'_>,
    capture_point: Vec3,
    hemisphere: ShareHemisphere,
    exclusion: &ProbeExclusion<'_>,
    row: u32,
    references: &[[f32; 3]],
) -> anyhow::Result<RowCapture> {
    capture_row_with(
        scene,
        capture_point,
        hemisphere,
        exclusion,
        row,
        references,
        &mut Traced,
    )
}

/// [`capture_row`]'s row with each primary ray's outcome from `source`.
pub(crate) fn capture_row_with(
    scene: &CaptureScene<'_>,
    capture_point: Vec3,
    hemisphere: ShareHemisphere,
    exclusion: &ProbeExclusion<'_>,
    row: u32,
    references: &[[f32; 3]],
    source: &mut impl OutcomeSource,
) -> anyhow::Result<RowCapture> {
    let texels = scene.tile.interior();
    let angle = sample_angle(texels);
    let samples = SUPERSAMPLE_OFFSETS.len();
    let mut scratch = ShadeScratch::default();
    let mut out = RowCapture {
        texels: Vec::with_capacity(texels as usize),
        distances: Vec::with_capacity(texels as usize),
        shares: ShareSums::default(),
        faces: Vec::new(),
        clipped: 0,
        #[cfg(test)]
        primary_rays: 0,
        #[cfg(test)]
        notes: Vec::new(),
    };
    let clips = exclusion.reach().clips();
    for column in 0..texels {
        let mut sum = Vec3::ZERO;
        let mut inverse_distance = 0.0;
        #[cfg(test)]
        let mut note = super::probe_reach::TexelNote::default();
        for sample in 0..samples {
            let (u, v) = sample_uv(texels, row, column, sample);
            let direction = octahedral_direction(u, v);
            let ray = column * samples as u32 + sample as u32;
            let (outcome, _traced) =
                source.outcome(scene, exclusion, ray, capture_point, direction)?;
            let (static_radiance, distance) =
                scene.radiance_of(&outcome, capture_point, direction, angle, &mut scratch)?;
            let clipped = clips
                && matches!(outcome, RayOutcome::Miss)
                && scene.clips_ray(capture_point, direction, exclusion);
            out.clipped += u64::from(clipped);
            #[cfg(test)]
            {
                out.primary_rays += u64::from(_traced);
                note.reads[sample] = distance.unwrap_or(0.0);
                note.clipped[sample] = clipped;
            }
            // Neighbouring rays mostly shade one face: push only a change.
            if let Some(face) = scratch.shaded_face
                && out.faces.last() != Some(&face)
            {
                out.faces.push(face);
            }
            inverse_distance += inverse_l1_distance(distance, direction);
            let animated = scratch.animated.lights();
            let capture = animated
                .iter()
                .fold(static_radiance, |acc, &(light, unit)| {
                    acc + unit
                        * Vec3::from(references.get(light as usize).copied().unwrap_or([0.0; 3]))
                });
            out.shares.add(
                hemisphere,
                direction,
                sample_solid_angle(u, v, texels, samples),
                capture,
                animated,
                references,
            );
            sum += capture;
        }
        out.texels.push(sum / samples as f32);
        out.distances.push(inverse_distance / samples as f32);
        #[cfg(test)]
        if scene.texel_notes {
            out.notes.push(note);
        }
    }
    out.faces.sort_unstable();
    out.faces.dedup();
    // A probe holds every row until it encodes: keep only the faces.
    out.faces.shrink_to_fit();
    Ok(out)
}

/// Octahedral `(u, v)` of supersample `sample` of texel (`column`, `row`)
/// of an `interior`-texel tile: where the capture aims that primary ray. A
/// record's judge aims it the same way.
pub(crate) fn sample_uv(interior: u32, row: u32, column: u32, sample: usize) -> (f32, f32) {
    let [dx, dy] = SUPERSAMPLE_OFFSETS[sample];
    let texels = interior as f32;
    (
        (column as f32 + 0.5 + dx) / texels,
        (row as f32 + 0.5 + dy) / texels,
    )
}

/// Assemble interior rows into the bordered tile and encode it BC6H. Border
/// texels copy their interior source by the SH atlas's wrap rule; the rows'
/// count sets the tile.
pub(crate) fn encode_tile(rows: &[&[Vec3]]) -> Vec<u8> {
    let dimension = bordered_dimension(rows);
    encode_bc6h_rgb_from_f32_rgba(&bordered_rgba_at(rows, dimension), dimension, dimension)
}

/// The bordered edge of the tile whose interior is `rows`.
fn bordered_dimension<T>(rows: &[&[T]]) -> u32 {
    rows.len() as u32 + 2 * REFLECTION_PROBE_TILE_BORDER
}

/// Assemble interior distance rows into the bordered distance tile as
/// little-endian f16, by the colour tile's wrap rule.
pub(crate) fn encode_distance_tile(rows: &[&[f32]]) -> Vec<u8> {
    bordered(rows)
        .into_iter()
        .flat_map(|w| distance_bits(w).to_le_bytes())
        .collect()
}

/// One texel's stored f16: 0 stays the miss, and any positive mean keeps a
/// non-zero encoding ([`F16_MIN_POSITIVE`]).
pub(crate) fn distance_bits(w: f32) -> u16 {
    if w > 0.0 {
        f32_to_f16_bits(w.max(F16_MIN_POSITIVE))
    } else {
        0
    }
}

/// A `dimension`² tile (a colour mip's) as row-major RGBA f32, border
/// included, from its `dimension − 2` interior rows.
pub(crate) fn bordered_rgba_at(rows: &[&[Vec3]], dimension: u32) -> Vec<f32> {
    bordered_at(rows, dimension)
        .into_iter()
        .flat_map(|texel| [texel.x, texel.y, texel.z, 1.0])
        .collect()
}

/// Every tile texel, row-major, border included: each copies its interior
/// source by the SH atlas's wrap rule.
fn bordered<T: Copy>(rows: &[&[T]]) -> Vec<T> {
    bordered_at(rows, bordered_dimension(rows))
}

/// [`bordered`] for a `dimension`² tile.
fn bordered_at<T: Copy>(rows: &[&[T]], dimension: u32) -> Vec<T> {
    let mut tile = Vec::with_capacity((dimension * dimension) as usize);
    for y in 0..dimension {
        for x in 0..dimension {
            let [ix, iy] =
                irradiance_tile_source_texel(x, y, dimension, REFLECTION_PROBE_TILE_BORDER);
            tile.push(rows[iy as usize][ix as usize]);
        }
    }
    tile
}

/// Unit direction at octahedral `(u, v)` in `[0, 1]²`: the inverse of
/// `octahedral::encode_unquantized_uv`, the SH atlas's mapping, evaluated off
/// texel centres so supersamples fall inside their texel.
pub(crate) fn octahedral_direction(u: f32, v: f32) -> Vec3 {
    let (ox, oy) = (u * 2.0 - 1.0, v * 2.0 - 1.0);
    let z = 1.0 - ox.abs() - oy.abs();
    let (x, y) = if z < 0.0 {
        (
            (1.0 - oy.abs()) * sign_not_zero(ox),
            (1.0 - ox.abs()) * sign_not_zero(oy),
        )
    } else {
        (ox, oy)
    };
    Vec3::new(x, y, z).normalize()
}

fn sign_not_zero(v: f32) -> f32 {
    if v >= 0.0 { 1.0 } else { -1.0 }
}

#[cfg(test)]
#[path = "capture_unit_tests.rs"]
mod tests;
