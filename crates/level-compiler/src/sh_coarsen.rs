//! Delta-SH probe coarsening classifier (slices G3-α + G3-δ).
//!
//! **α — the gate (`classify_levels`).** Pure numeric logic: given
//! already-computed per-brick reconstruction-error and magnitude statistics for
//! the affinity grid, decide each 4×4×4 affinity brick's probe-density
//! [`Level`] (L0 dense / L1 corners / L2 brick-mean), force protected bricks
//! back to L0, then run a fixpoint seam-smoothing sweep so no two face-adjacent
//! bricks differ by more than one level. This part is std-only apart from the
//! shared [`Level`] type and is unit-testable with hand-built inputs.
//!
//! **δ — the provider (`classify_direct_levels`).** Turns pre-BC6H SH sections
//! into the α gate's [`BrickClass`] inputs and runs the gate for id 41. This
//! part depends on `postretro_level_format` section types and reuses
//! `sh_analyze`'s `pub(crate)` decode/accumulate helpers (`build_brick_tiles`,
//! `level_errors`, `tile_magnitude`, …), so — unlike α — it is not std-only.

use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::mover_probe_channel::MoverProbeChannelSection;
use postretro_level_format::sh_reconstruct::{Level, Tile, local_xyz, zero_tile};
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use crate::affinity_grid::AFFINITY_FACTOR;
use crate::sh_analyze::{
    AnalyzeInputs, DeltaView, LevelKind, accumulate_delta_for_cell, brick_world_aabb,
    build_brick_tiles, level_errors, level_errors_with_l1_zero_fallback, tile_magnitude,
};

const AF: usize = AFFINITY_FACTOR as usize; // 4
const PROBES_PER_CELL: usize = AF * AF * AF; // 64

/// Tunable gate parameters — the precommitted operating point.
pub(crate) struct CoarsenParams {
    /// Maximum allowed relative p95 reconstruction error for a level to pass.
    pub rel_p95_max: f32,
    /// Maximum allowed relative max reconstruction error for a level to pass.
    pub rel_max_max: f32,
    /// Fraction of the map-wide p95 magnitude below which a brick is treated as
    /// near-black and bypasses the relative-error comparison.
    pub darkness_frac: f32,
}

impl Default for CoarsenParams {
    fn default() -> Self {
        CoarsenParams {
            rel_p95_max: 0.10,
            rel_max_max: 0.25,
            darkness_frac: 0.02,
        }
    }
}

/// One brick's precomputed classification inputs (all pure numbers).
///
/// `*_evaluable` is false when that level's reconstruction had zero scored
/// texel-samples (e.g. L1 with no valid corner) — an unevaluable level is never
/// chosen and scores +inf.
pub(crate) struct BrickClass {
    /// This brick's p95 reconstruction-target magnitude.
    pub mag_p95: f32,
    /// This brick's max reconstruction-target magnitude.
    pub mag_max: f32,
    /// L1 (corners) p95 reconstruction error.
    pub l1_p95: f32,
    /// L1 (corners) max reconstruction error.
    pub l1_max: f32,
    /// Whether the L1 reconstruction had any scored samples.
    pub l1_evaluable: bool,
    /// L2 (brick-mean) p95 reconstruction error.
    pub l2_p95: f32,
    /// L2 (brick-mean) max reconstruction error.
    pub l2_max: f32,
    /// Whether the L2 reconstruction had any scored samples.
    pub l2_evaluable: bool,
    /// Zero-valid bricks are excluded from coarsening and non-participating in
    /// seam-smoothing adjacency (they neither demote nor are demoted).
    pub has_any_valid: bool,
    /// World-space minimum corner of the brick's AABB.
    pub world_min: [f32; 3],
    /// World-space maximum corner of the brick's AABB.
    pub world_max: [f32; 3],
}

/// Classify every brick to a level. `protect_aabbs` are world AABBs as
/// `[minx,miny,minz,maxx,maxy,maxz]`. Returns per-cell [`Level`]-as-u8,
/// x-fastest, length == `bricks.len()` == product(`affinity_dims`).
pub(crate) fn classify_levels(
    bricks: &[BrickClass],
    affinity_dims: [u32; 3],
    protect_aabbs: &[[f32; 6]],
    params: &CoarsenParams,
) -> Vec<u8> {
    let unconstrained = vec![Level::L2.to_u8(); bricks.len()];
    classify_levels_with_ceiling(bricks, affinity_dims, protect_aabbs, &unconstrained, params)
}

/// Classify every brick with a maximum allowed level per brick. A ceiling of
/// L0/L1/L2 means the classifier may only retain that level or something
/// finer. The ceiling is applied alongside protection *before* the smoothing
/// fixpoint, so a pinned L0 can demote an L2 neighbor to L1 and the structural
/// face-adjacency invariant still holds.
pub(crate) fn classify_levels_with_ceiling(
    bricks: &[BrickClass],
    affinity_dims: [u32; 3],
    protect_aabbs: &[[f32; 6]],
    ceilings: &[u8],
    params: &CoarsenParams,
) -> Vec<u8> {
    debug_assert_eq!(
        bricks.len(),
        affinity_dims.iter().map(|&d| d as usize).product::<usize>(),
        "bricks.len() must equal product(affinity_dims); seam-smoothing indexes by affinity coords",
    );
    debug_assert_eq!(
        ceilings.len(),
        bricks.len(),
        "every classified brick needs a ceiling before seam smoothing"
    );
    // --- Phase A — map-wide magnitude. ---
    let mut valid_mags: Vec<f32> = bricks
        .iter()
        .filter(|b| b.has_any_valid)
        .map(|b| b.mag_p95)
        .collect();
    let map_p95 = if valid_mags.is_empty() {
        0.0
    } else {
        valid_mags.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let n = valid_mags.len();
        // Truncated p95 index, matching the operating-point selector
        // `relerr_opmap.py` (`int(0.95 * (len - 1))`) exactly — `round()` would
        // pick a different order statistic for most small/medium n and shift
        // the darkness floor.
        let idx = ((n - 1) as f32 * 0.95).floor() as usize;
        valid_mags[idx]
    };
    let floor = f32::max(params.darkness_frac * map_p95, 1e-6);

    // --- Phase B — per-brick gate. ---
    let mut levels: Vec<Level> = Vec::with_capacity(bricks.len());
    // Whether the brick may be represented as L1 after the gate. Seam
    // smoothing can turn an initially selected L2 into L1, so reconstructable
    // is insufficient: L1 must independently satisfy the same error contract.
    let mut l1_eligible: Vec<bool> = Vec::with_capacity(bricks.len());
    // Parallel participation flags: zero-valid bricks do not participate in
    // coarsening or seam-smoothing adjacency.
    let mut participating: Vec<bool> = Vec::with_capacity(bricks.len());

    for b in bricks {
        if !b.has_any_valid {
            levels.push(Level::L0);
            l1_eligible.push(false);
            participating.push(false);
            continue;
        }
        participating.push(true);

        let (level, l1_ok) = if b.mag_p95 < floor {
            // Darkness bypass (spec AC5 / pin P8): a sub-floor brick takes the
            // coarsest evaluable level, skipping the relative comparison
            // entirely. This is stronger than the operating-point selector
            // `relerr_opmap.py`, which clamps the denominator (`err/max(mag,
            // floor)`) but still gates. The two agree on physical data: a
            // brick below the floor has near-zero-magnitude probes, so its
            // reconstruction error is bounded near zero and thus imperceptible
            // — dense storage there buys nothing. The bypass is the deliberate
            // spec choice; the clamp only diverges for non-physical dark
            // bricks with large absolute error.
            if b.l2_evaluable {
                (Level::L2, b.l1_evaluable)
            } else if b.l1_evaluable {
                (Level::L1, true)
            } else {
                (Level::L0, false)
            }
        } else {
            // Bright brick: choose the coarsest level passing BOTH thresholds.
            // An unevaluable level is treated as failing (score +inf).
            let l2_ok = b.l2_evaluable
                && b.l2_p95 / f32::max(b.mag_p95, floor) <= params.rel_p95_max
                && b.l2_max / f32::max(b.mag_max, floor) <= params.rel_max_max;
            let l1_ok = b.l1_evaluable
                && b.l1_p95 / f32::max(b.mag_p95, floor) <= params.rel_p95_max
                && b.l1_max / f32::max(b.mag_max, floor) <= params.rel_max_max;
            if l2_ok {
                (Level::L2, l1_ok)
            } else if l1_ok {
                (Level::L1, true)
            } else {
                (Level::L0, false)
            }
        };
        levels.push(level);
        l1_eligible.push(l1_ok);
    }

    // --- Phase C — protection + storage ceilings (after the gate, before
    // smoothing). Protected bricks are forced to the finest level. A ceiling
    // similarly only demotes, so either source can force coarser neighbors to
    // refine without ever being undone by the smoothing pass.
    for (i, b) in bricks.iter().enumerate() {
        let ceiling = Level::from_u8(ceilings[i]).unwrap_or(Level::L0);
        if levels[i].to_u8() > ceiling.to_u8() {
            levels[i] = ceiling;
        }
        if protect_aabbs
            .iter()
            .any(|a| aabb_overlap(&b.world_min, &b.world_max, a))
        {
            levels[i] = Level::L0;
        }
    }

    // --- Phase D — fixpoint seam-smoothing. ---
    // Face-adjacency over the x-fastest affinity grid. Repeat sweeps until a
    // full sweep performs zero demotions. Monotone (levels only decrease) so it
    // terminates.
    // A brick whose L1 failed its own gate must never be assigned L1 by
    // demotion. L1 is not assumed to be more accurate than L2 for sparse
    // corner lattices.
    let [dx, dy, dz] = affinity_dims;
    let (dxu, dyu, dzu) = (dx as usize, dy as usize, dz as usize);
    loop {
        let mut demoted = false;
        for z in 0..dzu {
            for y in 0..dyu {
                for x in 0..dxu {
                    let i = x + y * dxu + z * dxu * dyu;
                    if !participating[i] {
                        continue;
                    }
                    // Only inspect the positive-direction neighbors so each
                    // face-adjacent pair is visited once per sweep.
                    if x + 1 < dxu {
                        demoted |= smooth_pair(&mut levels, &participating, &l1_eligible, i, i + 1);
                    }
                    if y + 1 < dyu {
                        demoted |=
                            smooth_pair(&mut levels, &participating, &l1_eligible, i, i + dxu);
                    }
                    if z + 1 < dzu {
                        demoted |= smooth_pair(
                            &mut levels,
                            &participating,
                            &l1_eligible,
                            i,
                            i + dxu * dyu,
                        );
                    }
                }
            }
        }
        if !demoted {
            break;
        }
    }

    levels.iter().map(|l| l.to_u8()).collect()
}

/// Standard 3-axis AABB overlap: overlap iff for every axis
/// `min[a] <= aabb_max[a] && max[a] >= aabb_min[a]`.
fn aabb_overlap(world_min: &[f32; 3], world_max: &[f32; 3], aabb: &[f32; 6]) -> bool {
    for a in 0..3 {
        if !(world_min[a] <= aabb[3 + a] && world_max[a] >= aabb[a]) {
            return false;
        }
    }
    true
}

/// If two participating face-adjacent bricks differ by ≥ 2 levels (an L2/L0
/// pair), demote the coarser endpoint one step. Returns whether a demotion
/// occurred.
fn smooth_pair(
    levels: &mut [Level],
    participating: &[bool],
    l1_eligible: &[bool],
    a: usize,
    b: usize,
) -> bool {
    if !participating[a] || !participating[b] {
        return false;
    }
    let (la, lb) = (levels[a].to_u8(), levels[b].to_u8());
    if la.abs_diff(lb) < 2 {
        return false;
    }
    // Demote the coarser (numerically higher) endpoint.
    if la > lb {
        levels[a] = demote_one(levels[a], l1_eligible[a]);
    } else {
        levels[b] = demote_one(levels[b], l1_eligible[b]);
    }
    true
}

/// Demote a level by one step: L2→L1, L1→L0, L0 stays. **Exception:** when the
/// brick's L1 failed its independent gate (including unevaluable sparse
/// lattices), skip L1 and demote L2 straight to L0. Demoting to the
/// finest level still satisfies the ≤1-level seam bound (L0 is never the coarser
/// endpoint of any pair) and keeps the brick reconstructable.
fn demote_one(level: Level, l1_eligible: bool) -> Level {
    match level {
        Level::L2 => {
            if l1_eligible {
                Level::L1
            } else {
                Level::L0
            }
        }
        Level::L1 => Level::L0,
        Level::L0 => Level::L0,
    }
}

// ---------------------------------------------------------------------------
// Composed-tile → classification provider (slice G3-δ)
// ---------------------------------------------------------------------------
//
// Turns raw pre-BC6H SH sections into the pure [`BrickClass`] inputs the α gate
// consumes, then runs the gate for id 41. The magnitude denominator and the
// map-wide darkness floor are the COMPOSED brightness (base indirect + base
// direct + Σ all three delta sections). Ids 27/45 stay uniform L0 until their
// runtime amplitudes have finite bake-known bounds. All tile-decode / accumulate
// / reconstruction math is reused verbatim from `sh_analyze` so the numbers
// match the measurement pass exactly.

/// Borrowed handles to the three delta sections and the mover probe channel.
/// All present delta sections feed the shared composed magnitude; id 41
/// supplies the reconstruction-error numerator. The channel (id 57) feeds no
/// magnitude: it only caps storage, as a grid-matched delta entry does, so
/// every level away from its cells stays what the classifiers pick without
/// it.
#[derive(Clone, Copy, Default)]
pub(crate) struct DeltaSectionsRef<'a> {
    pub indirect: Option<&'a DeltaShVolumesSection>,
    pub direct: Option<&'a DirectShDeltaVolumesSection>,
    pub anim_direct: Option<&'a AnimatedDirectShDeltaVolumesSection>,
    pub mover_channel: Option<&'a MoverProbeChannelSection>,
}

/// Probe-grid geometry: enough to place bricks in the world (AABB) and map
/// probes to affinity cells. `validity` is per base probe (len ==
/// product(`grid_dims`)), x-fastest, non-zero ⇒ valid.
#[derive(Clone, Copy)]
pub(crate) struct SectionGrid<'a> {
    pub grid_origin: [f32; 3],
    pub cell_size: [f32; 3],
    pub grid_dims: [u32; 3],
    pub validity: &'a [u8],
}

/// Classify id 41's per-cell coarsening levels from the composed receiver.
/// `magnitude` is the composed brightness shared across sections; `error` is
/// id 41's own reconstruction error. A cell holding a mover probe channel
/// direct entry is capped at L0, so a gated light's id-41 tile stays per
/// probe there. Returns per-cell Level-as-u8, x-fastest, length ==
/// affinity_cell_count.
pub(crate) fn classify_direct_levels(
    base_indirect: &OctahedralShVolumeSection, // pre-BC6H RGBA16F id34
    base_direct: Option<&DirectShVolumeSection>, // pre-BC6H id35 (may be absent)
    all_deltas: DeltaSectionsRef<'_>,          // the three sections (for composed magnitude)
    grid: SectionGrid<'_>,                     // affinity dims + origin + spacing + validity
    protect_aabbs: &[[f32; 6]],
    params: &CoarsenParams,
) -> Vec<u8> {
    let base = base_indirect;
    let tile_dim = base.tile_dimension as usize;
    let border = base.tile_border as usize;
    let interior = tile_dim.saturating_sub(2 * border);
    let texels = interior * interior;

    let dims = grid.grid_dims;
    let (nx, ny, nz) = (dims[0] as usize, dims[1] as usize, dims[2] as usize);
    let total_probes = nx * ny * nz;

    // Affinity grid = ceil(dims / AF), x-fastest — the same derivation
    // `run_analysis` uses, and the layout `classify_levels` expects.
    let ax = nx.div_ceil(AF);
    let ay = ny.div_ceil(AF);
    let az = nz.div_ceil(AF);
    let brick_count = ax * ay * az;
    let affinity_dims = [ax as u32, ay as u32, az as u32];

    // Degenerate geometry: nothing to classify (mirrors run_analysis' guard).
    if total_probes == 0 || interior == 0 || brick_count == 0 {
        return vec![Level::L0.to_u8(); brick_count];
    }

    // Per-probe compact-atlas rank (x-fastest), identical to run_analysis so the
    // reused base-indirect decoder resolves the right compact slot.
    let mut valid_rank = vec![-1i64; total_probes];
    let mut rank = 0i64;
    for (i, r) in valid_rank.iter_mut().enumerate() {
        if grid.validity.get(i).copied().unwrap_or(0) != 0 {
            *r = rank;
            rank += 1;
        }
    }

    // Unweighted metric (cosine weighting dropped — operating-point.md): pass an
    // all-ones weight vector so `level_errors` / the magnitude take the
    // unweighted path, matching how `run_analysis` reports the unweighted stats.
    let weights = vec![1.0f32; texels];

    // CSR views over every PRESENT delta section, dropping any whose affinity
    // grid disagrees with this probe grid (same guard as run_analysis'
    // `check_delta`) — a misaligned section cannot be indexed by this grid's
    // linear cell id, so it is excluded from the composed sum here too.
    fn guard<'a>(view: Option<DeltaView<'a>>, expected: [u32; 3]) -> Option<DeltaView<'a>> {
        view.filter(|v| v.affinity_dims == expected)
    }
    let dv_ind = guard(
        all_deltas.indirect.map(DeltaView::from_indirect),
        affinity_dims,
    );
    let dv_dir = guard(all_deltas.direct.map(DeltaView::from_direct), affinity_dims);
    let dv_anim = guard(
        all_deltas.anim_direct.map(DeltaView::from_anim_direct),
        affinity_dims,
    );

    // Absent or affinity-mismatched id 41 means there is nothing to classify.
    let Some(target_view) = dv_dir.as_ref() else {
        return vec![Level::L0.to_u8(); brick_count];
    };

    // Inputs for the reused brick assembly / world-AABB helpers. `build_brick_tiles`
    // reads only `base_direct`; `brick_world_aabb` reads only origin/cell_size;
    // neither touches `protect_aabbs`/`thresholds`, so empty slices suffice. The
    // provider applies its own `protect_aabbs` downstream via `classify_levels`.
    let inputs = AnalyzeInputs {
        grid_origin: grid.grid_origin,
        cell_size: grid.cell_size,
        grid_dims: dims,
        validity: grid.validity,
        base_indirect: base,
        base_direct,
        delta_indirect: all_deltas.indirect,
        delta_direct: all_deltas.direct,
        delta_anim_direct: all_deltas.anim_direct,
        mover_channel: all_deltas.mover_channel,
        protect_aabbs: &[],
        thresholds: &[],
    };

    let mut bricks: Vec<BrickClass> = Vec::with_capacity(brick_count);
    for cz in 0..az {
        for cy in 0..ay {
            for cx in 0..ax {
                let cell_lin = cx + cy * ax + cz * ax * ay;

                // COMPOSED receiver tiles (shared across sections) = base
                // indirect + base direct + Σ all three delta sections. This is
                // exactly `build_brick_tiles`' `composed` output, so the
                // magnitude denominator + darkness floor are identical no matter
                // which section is the target.
                let bt = build_brick_tiles(
                    &inputs,
                    base,
                    tile_dim,
                    interior,
                    border,
                    &valid_rank,
                    dims,
                    cell_lin,
                    cx,
                    cy,
                    cz,
                    ax,
                    ay,
                    &dv_ind,
                    &dv_dir,
                    &dv_anim,
                );
                let mag = tile_magnitude(&bt.composed, texels);

                // THE TARGET SECTION'S OWN delta tiles for this brick: seed an
                // all-zero accumulator, fold in ONLY the target section, then
                // expose Some(tile) exactly at the target's in-bounds valid
                // probes (its `valid_probe_mask`). Reconstruction error over
                // these dense tiles is, by linearity, the composed error that
                // coarsening THIS section would induce.
                let mut acc: [Tile; PROBES_PER_CELL] = std::array::from_fn(|_| zero_tile(texels));
                accumulate_delta_for_cell(target_view, cell_lin, interior, border, &mut acc);

                // Scored valid set = BASE validity (the sole validity authority,
                // and exactly the mask valid-probe compaction will emit for this
                // section). The dense, pre-compaction section carries an all-ones
                // `valid_probe_mask`, so scoring from the section mask would wrongly
                // include in-solid probes. Base validity is section-agnostic, so all
                // three sections share the same valid set — hence α computes one
                // consistent map-wide darkness floor across sections.
                const NONE_TILE: Option<Tile> = None;
                let mut s_tiles: [Option<Tile>; PROBES_PER_CELL] = [NONE_TILE; PROBES_PER_CELL];
                let mut any_valid = false;
                for local in 0..PROBES_PER_CELL {
                    let (lx, ly, lz) = local_xyz(local);
                    let (px, py, pz) = (cx * AF + lx, cy * AF + ly, cz * AF + lz);
                    if px >= nx || py >= ny || pz >= nz {
                        continue;
                    }
                    let probe_index = px + py * nx + pz * nx * ny;
                    if grid.validity.get(probe_index).copied().unwrap_or(0) == 0 {
                        continue;
                    }
                    any_valid = true;
                    s_tiles[local] = Some(std::mem::take(&mut acc[local]));
                }

                let l1 = level_errors_with_l1_zero_fallback(&s_tiles, texels, interior, &weights);
                let l2 = level_errors(&s_tiles, LevelKind::L2, texels, interior, &weights);

                let (wmin, wmax) = brick_world_aabb(&inputs, dims, cx, cy, cz);

                bricks.push(BrickClass {
                    // Shared composed brightness.
                    mag_p95: mag.p95,
                    mag_max: mag.max,
                    // Per-section (target-only) reconstruction error.
                    l1_p95: l1.p95,
                    l1_max: l1.max,
                    l1_evaluable: l1.texel_samples > 0,
                    l2_p95: l2.p95,
                    l2_max: l2.max,
                    l2_evaluable: l2.texel_samples > 0,
                    // ≥1 base-valid probe in this brick (section-agnostic).
                    has_any_valid: any_valid,
                    // Shared world AABB.
                    world_min: [wmin.x, wmin.y, wmin.z],
                    world_max: [wmax.x, wmax.y, wmax.z],
                });
            }
        }
    }

    match all_deltas.mover_channel {
        None => classify_levels(&bricks, affinity_dims, protect_aabbs, params),
        Some(channel) => {
            let ceilings: Vec<u8> = (0..brick_count)
                .map(|cell| {
                    let gated = channel.cell_has_direct_records(cell);
                    if gated { Level::L0 } else { Level::L2 }.to_u8()
                })
                .collect();
            classify_levels_with_ceiling(&bricks, affinity_dims, protect_aabbs, &ceilings, params)
        }
    }
}

#[cfg(test)]
mod tests;
