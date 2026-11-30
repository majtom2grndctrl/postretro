use super::*;
use postretro_level_format::delta_sh_volumes::DELTA_TILE_TEXEL_F16_COUNT;

mod colour_reference_tests {
    include!("colour_reference_tests.rs");
}

const L0: u8 = 0;
const L1: u8 = 1;
const L2: u8 = 2;

/// Build a brick with no protection footprint (unit AABB placed by index so
/// distinct indices do not overlap by default) and both levels evaluable.
fn brick(mag_p95: f32, mag_max: f32, l1: (f32, f32), l2: (f32, f32)) -> BrickClass {
    BrickClass {
        mag_p95,
        mag_max,
        l1_p95: l1.0,
        l1_max: l1.1,
        l1_evaluable: true,
        l2_p95: l2.0,
        l2_max: l2.1,
        l2_evaluable: true,
        has_any_valid: true,
        world_min: [0.0, 0.0, 0.0],
        world_max: [0.0, 0.0, 0.0],
    }
}

/// Place a brick's AABB at grid index `i` along x so bricks never overlap
/// each other, one unit apart.
fn at_x(mut b: BrickClass, i: usize) -> BrickClass {
    let x = i as f32 * 10.0;
    b.world_min = [x, 0.0, 0.0];
    b.world_max = [x + 1.0, 1.0, 1.0];
    b
}

// ---- Gate, bright ----

#[test]
fn gate_bright_tiny_errors_pick_l2() {
    // Bright magnitude, tiny errors relative to it → coarsest (L2).
    let bricks = vec![brick(10.0, 12.0, (0.1, 0.2), (0.1, 0.2))];
    let out = classify_levels(&bricks, [1, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(out, vec![L2]);
}

#[test]
fn gate_bright_medium_errors_pick_l1() {
    // L2 fails p95 (0.2 rel > 0.10) but L1 passes both → L1.
    let bricks = vec![brick(
        10.0,
        10.0,
        (0.5, 1.0), // rel_p95 0.05, rel_max 0.10 → pass
        (2.0, 2.0), // rel_p95 0.20 > 0.10 → fail
    )];
    let out = classify_levels(&bricks, [1, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(out, vec![L1]);
}

#[test]
fn gate_bright_large_errors_pick_l0() {
    // Both levels fail p95 → L0.
    let bricks = vec![brick(10.0, 10.0, (2.0, 2.0), (3.0, 3.0))];
    let out = classify_levels(&bricks, [1, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(out, vec![L0]);
}

#[test]
fn gate_bright_and_of_both_thresholds() {
    // L2 passes p95 (0.05) but FAILS rel_max (0.30 > 0.25) → must not pick
    // L2. L1 also fails rel_max here → L0. Verifies the AND, not the OR.
    let bricks = vec![brick(
        10.0,
        10.0,
        (0.5, 3.0), // rel_p95 0.05 pass, rel_max 0.30 fail
        (0.5, 3.0), // rel_p95 0.05 pass, rel_max 0.30 fail
    )];
    let out = classify_levels(&bricks, [1, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(
        out,
        vec![L0],
        "passing p95 but failing rel_max must stay finer"
    );
}

// ---- P8 dark map ----

#[test]
fn p8_dark_map_still_coarsens() {
    // Entire map near-black (mag ≈ 1e-4). map_p95 ≈ 1e-4, floor = max(0.02 *
    // 1e-4, 1e-6) = 2e-6, so bricks are NOT sub-floor and take the bright
    // path — with tiny errors they coarsen rather than being forced dense.
    let bricks: Vec<BrickClass> = (0..4)
        .map(|_| brick(1e-4, 1e-4, (1e-7, 1e-7), (1e-7, 1e-7)))
        .collect();
    let out = classify_levels(&bricks, [4, 1, 1], &[], &CoarsenParams::default());
    assert!(
        out.iter().any(|&l| l != L0),
        "dark map must not be forced all-L0"
    );
}

#[test]
fn p8_single_subfloor_brick_bypasses_to_coarsest() {
    // Bright map sets map_p95 ≈ 100 → floor = 2.0. One brick with mag well
    // below floor bypasses the relative comparison to its coarsest evaluable
    // level (L2), regardless of its error magnitudes.
    let mut bricks: Vec<BrickClass> = (0..3)
        .map(|_| brick(100.0, 100.0, (1.0, 1.0), (1.0, 1.0)))
        .collect();
    // Sub-floor brick with huge nominal errors — bypass ignores them.
    bricks.push(brick(0.5, 0.5, (999.0, 999.0), (999.0, 999.0)));
    let out = classify_levels(&bricks, [4, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(
        out[3], L2,
        "sub-floor brick must bypass to coarsest evaluable level"
    );
}

// ---- P9 no valid corners ----

#[test]
fn p9_no_valid_corners_never_l1() {
    // l1 unevaluable, l2 evaluable and passing → L2, never L1.
    let mut b = brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1));
    b.l1_evaluable = false;
    let out = classify_levels(&[b], [1, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(out, vec![L2]);
}

#[test]
fn p9_no_valid_corners_l2_fails_gives_l0() {
    // l1 unevaluable and l2 fails → L0 (never L1).
    let mut b = brick(10.0, 10.0, (0.1, 0.1), (5.0, 5.0));
    b.l1_evaluable = false;
    let out = classify_levels(&[b], [1, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(out, vec![L0]);
}

// ---- P11 all-non-corner valids (same shape as P9) ----

#[test]
fn p11_all_non_corner_valids_l2_only() {
    // No valid corners anywhere → L1 unevaluable across the map; passing
    // bricks coarsen only to L2, never L1.
    let bricks: Vec<BrickClass> = (0..3)
        .map(|_| {
            let mut b = brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1));
            b.l1_evaluable = false;
            b
        })
        .collect();
    let out = classify_levels(&bricks, [3, 1, 1], &[], &CoarsenParams::default());
    assert!(
        out.iter().all(|&l| l == L2),
        "must be L2-only coarsening, never L1"
    );
}

// ---- P10 zero valid probes ----

#[test]
fn p10_zero_valid_is_l0_and_non_participating() {
    // Brick 0: zero-valid (L0, non-participating). Brick 1: would-be L2.
    // The zero-valid brick must NOT demote its L2 neighbor.
    let mut zero = brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1));
    zero.has_any_valid = false;
    let l2_neighbor = brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1));
    let bricks = vec![at_x(zero, 0), at_x(l2_neighbor, 1)];
    let out = classify_levels(&bricks, [2, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(out[0], L0, "zero-valid brick is L0");
    assert_eq!(
        out[1], L2,
        "L2 neighbor not demoted by a non-participating brick"
    );
}

// ---- P5 fixpoint chain ----

#[test]
fn p5_fixpoint_chain_resolves_invariant() {
    // An x-row that gates to L2,L2,L2,L0 must fully resolve so no adjacent
    // pair differs by ≥2. Bricks 0..2 gate L2 (tiny errors); brick 3 gates
    // L0 (large errors).
    let bricks = vec![
        at_x(brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1)), 0),
        at_x(brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1)), 1),
        at_x(brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1)), 2),
        at_x(brick(10.0, 10.0, (9.0, 9.0), (9.0, 9.0)), 3),
    ];
    let out = classify_levels(&bricks, [4, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(out[3], L0);
    for w in out.windows(2) {
        assert!(
            (w[0] as i32 - w[1] as i32).abs() <= 1,
            "adjacent levels must differ by at most 1, got {out:?}"
        );
    }
}

// ---- P7 demote-coarser ----

#[test]
fn p7_demotes_the_coarser_plus_x_neighbor() {
    // Brick 0 gates L0 (large errors), brick 1 gates L2 (tiny errors). The
    // coarser endpoint is the +x neighbor; it — not brick 0 — is demoted.
    let bricks = vec![
        at_x(brick(10.0, 10.0, (9.0, 9.0), (9.0, 9.0)), 0), // L0
        at_x(brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1)), 1), // L2
    ];
    let out = classify_levels(&bricks, [2, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(out[0], L0, "finer endpoint unchanged");
    assert_eq!(out[1], L1, "coarser +x neighbor demoted L2→L1");
}

#[test]
fn smoothing_demotes_l2_to_l0_when_l1_is_unevaluable() {
    // P9/P11 as a whole-classifier property, not just a gate property: a
    // brick that gates L2 but whose L1 is unevaluable (no valid corner ⇒
    // kept_mask(L1)==0) must, when the seam pass demotes it beside an L0
    // neighbor, go straight to L0 — NOT L1, which would store zero tiles and
    // leave every dropped-valid probe unreconstructable.
    let mut coarse = brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1)); // gates L2
    coarse.l1_evaluable = false; // no valid corner
    let bricks = vec![
        at_x(brick(10.0, 10.0, (9.0, 9.0), (9.0, 9.0)), 0), // L0
        at_x(coarse, 1),                                    // L2, L1 unevaluable
    ];
    let out = classify_levels(&bricks, [2, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(out[0], L0, "finer endpoint unchanged");
    assert_eq!(
        out[1], L0,
        "L2 brick with unevaluable L1 demotes straight to L0, skipping L1"
    );
}

#[test]
fn smoothing_skips_l1_when_l2_passes_but_l1_fails() {
    // Regression: L1 is not necessarily more accurate than L2 for a sparse
    // corner lattice. Brick 1 passes L2 but fails L1; the adjacent L0 brick
    // forces smoothing to refine it. The final post-smoothing level must be
    // a gate-valid L0, not an unchecked L1.
    let bricks = vec![
        at_x(brick(10.0, 10.0, (9.0, 9.0), (9.0, 9.0)), 0), // L0
        at_x(brick(10.0, 10.0, (5.0, 5.0), (0.1, 0.1)), 1), // L2; L1 fails
    ];
    let out = classify_levels(&bricks, [2, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(
        out,
        vec![L0, L0],
        "smoothing must skip an L1 representation that failed its own gate"
    );
}

// ---- P6/P14 protection ----

#[test]
fn p6_p14_protection_forces_l0_and_feeds_smoothing() {
    // Brick 0 would gate L2 but is covered by a protection AABB → forced L0.
    // Brick 1 gates L2; protection runs before smoothing, so the seam pass
    // sees L0 next to L2 and demotes brick 1 to within one level.
    let bricks = vec![
        at_x(brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1)), 0), // would be L2
        at_x(brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1)), 1), // L2
    ];
    // Protect covers brick 0's AABB (x in [0,1]).
    let protect = vec![[-1.0, -1.0, -1.0, 2.0, 2.0, 2.0]];
    let out = classify_levels(&bricks, [2, 1, 1], &protect, &CoarsenParams::default());
    assert_eq!(out[0], L0, "protected brick forced to L0");
    assert!(
        (out[0] as i32 - out[1] as i32).abs() <= 1,
        "protection feeds smoothing: neighbor demoted to ≤1 level diff, got {out:?}"
    );
    assert_eq!(out[1], L1, "would-be-L2 neighbor demoted to L1");
}

// ---- Adjacency / index sanity ----

#[test]
fn adjacency_x_fastest_2x2x2() {
    // 2×2×2 grid, x-fastest indexing. Corner cell 0 = L0 (large errors);
    // all others gate L2. Face neighbors of cell 0 are indices 1 (+x),
    // 2 (+y), 4 (+z) — each must demote to L1; the diagonal/farther cells
    // (3,5,6,7) are not face-adjacent to cell 0 and stay L2 (they sit next
    // to L1/L2 cells, never an L0).
    let mut bricks: Vec<BrickClass> = Vec::new();
    for i in 0..8usize {
        let b = if i == 0 {
            brick(10.0, 10.0, (9.0, 9.0), (9.0, 9.0)) // L0
        } else {
            brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1)) // L2
        };
        // Spread AABBs so none overlap and none is protected.
        let (x, y, z) = (i & 1, (i >> 1) & 1, (i >> 2) & 1);
        let mut b = b;
        b.world_min = [x as f32 * 10.0, y as f32 * 10.0, z as f32 * 10.0];
        b.world_max = [
            x as f32 * 10.0 + 1.0,
            y as f32 * 10.0 + 1.0,
            z as f32 * 10.0 + 1.0,
        ];
        bricks.push(b);
    }
    let out = classify_levels(&bricks, [2, 2, 2], &[], &CoarsenParams::default());
    assert_eq!(out[0], L0);
    // Face neighbors of cell 0 demoted to L1.
    assert_eq!(out[1], L1, "+x neighbor");
    assert_eq!(out[2], L1, "+y neighbor");
    assert_eq!(out[4], L1, "+z neighbor");
    // Non-face-adjacent cells stay coarse (all adjacent diffs ≤ 1).
    for &c in &[3usize, 5, 6, 7] {
        assert_eq!(out[c], L2, "cell {c} not face-adjacent to the L0 corner");
    }
}

#[test]
fn adjacency_3x1x1_row() {
    // A simple 3×1×1 row exercising x-fastest neighbor derivation with a
    // mid-row L0 forcing both sides.
    let bricks = vec![
        at_x(brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1)), 0), // L2
        at_x(brick(10.0, 10.0, (9.0, 9.0), (9.0, 9.0)), 1), // L0 (center)
        at_x(brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1)), 2), // L2
    ];
    let out = classify_levels(&bricks, [3, 1, 1], &[], &CoarsenParams::default());
    assert_eq!(out, vec![L1, L0, L1]);
}

// ---- Provider wiring (classify_direct_levels) ----
//
// These prove the PROVIDER wiring (composed magnitude vs per-section error),
// not α's gate (which is covered above). Fixtures use a single 4×4×4 brick
// (grid [4,4,4] → one affinity cell, all 64 probes valid) with 1×1 tiles
// (tile_dimension 1, border 0 → 1 interior texel).

use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_RGBA16F, f32_to_f16_bits};

/// Base indirect (id 34) whose every probe decodes to a uniform RGB
/// `value` — a bright, dense composed floor to test the coarsener against.
fn bright_base_indirect(dims: [u32; 3], value: f32) -> OctahedralShVolumeSection {
    let total = dims[0] as usize * dims[1] as usize * dims[2] as usize;
    let mut base = OctahedralShVolumeSection::placeholder();
    base.grid_origin = [0.0; 3];
    base.cell_size = [1.0; 3];
    base.grid_dimensions = dims;
    base.tile_dimension = 1;
    base.tile_border = 0;
    base.irradiance_format = IRRADIANCE_FORMAT_RGBA16F;
    base.atlas_dimensions = [total as u32, 1];
    base.atlas_tiles_per_row = total as u32;
    base.tiles_per_layer = total as u32;
    base.layer_count = 1;
    let [lo, hi] = f32_to_f16_bits(value).to_le_bytes();
    let mut atlas = vec![0u8; total * 8];
    for r in 0..total {
        let b = r * 8;
        // R, G, B channels; A left at 0.
        atlas[b] = lo;
        atlas[b + 1] = hi;
        atlas[b + 2] = lo;
        atlas[b + 3] = hi;
        atlas[b + 4] = lo;
        atlas[b + 5] = hi;
    }
    base.compact_atlas = atlas;
    base
}

/// Direct-delta section (id 41) for a single all-valid affinity cell whose
/// per-local-probe RGB delta is `f(local)`.
fn direct_delta_from(f: impl Fn(usize) -> f32) -> DirectShDeltaVolumesSection {
    let mut sub = vec![0u16; PROBES_PER_CELL * DELTA_TILE_TEXEL_F16_COUNT];
    for local in 0..PROBES_PER_CELL {
        let h = f32_to_f16_bits(f(local));
        sub[local * DELTA_TILE_TEXEL_F16_COUNT] = h; // R
        sub[local * DELTA_TILE_TEXEL_F16_COUNT + 1] = h; // G
        sub[local * DELTA_TILE_TEXEL_F16_COUNT + 2] = h; // B
    }
    DirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [1, 1, 1],
        tile_dimension: 1,
        tile_border: 0,
        valid_probe_masks: vec![u64::MAX],
        cell_levels: vec![0u8; 1],
        affinity_offsets: vec![0, 1],
        affinity_lights: vec![0],
        delta_subblocks: sub,
    }
}

/// Direct-delta section for one x-row of all-valid affinity cells, with a
/// spatially uniform RGB delta per cell.
fn direct_delta_row(values: &[f32]) -> DirectShDeltaVolumesSection {
    let mut sub = Vec::with_capacity(values.len() * PROBES_PER_CELL * DELTA_TILE_TEXEL_F16_COUNT);
    for &value in values {
        let h = f32_to_f16_bits(value);
        for _ in 0..PROBES_PER_CELL {
            sub.extend([h, h, h]);
        }
    }
    DirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [values.len() as u32, 1, 1],
        tile_dimension: 1,
        tile_border: 0,
        valid_probe_masks: vec![u64::MAX; values.len()],
        cell_levels: vec![0u8; values.len()],
        affinity_offsets: (0..=values.len() as u32).collect(),
        affinity_lights: vec![0; values.len()],
        delta_subblocks: sub,
    }
}

fn all_valid(dims: [u32; 3]) -> Vec<u8> {
    vec![1u8; dims[0] as usize * dims[1] as usize * dims[2] as usize]
}

fn only_valid(dims: [u32; 3], locals: &[usize]) -> Vec<u8> {
    let mut validity = vec![0u8; dims[0] as usize * dims[1] as usize * dims[2] as usize];
    for &local in locals {
        validity[local] = 1;
    }
    validity
}

fn grid_ref<'a>(dims: [u32; 3], validity: &'a [u8]) -> SectionGrid<'a> {
    SectionGrid {
        grid_origin: [0.0; 3],
        cell_size: [1.0; 3],
        grid_dims: dims,
        validity,
    }
}

/// High-frequency parity pattern: not reproducible by an L2 mean or an L1
/// trilinear-from-corners blend, so it forces high per-section error.
fn parity(local: usize, amp: f32) -> f32 {
    let (lx, ly, lz) = local_xyz(local);
    if (lx + ly + lz) % 2 == 0 { amp } else { -amp }
}

#[test]
fn provider_uniform_target_over_bright_composed_coarsens() {
    // Bright composed (base 10) + a spatially-uniform target delta (0.5) →
    // the target's own reconstruction error is ~0, so it coarsens to L2.
    let dims = [4, 4, 4];
    let validity = all_valid(dims);
    let base = bright_base_indirect(dims, 10.0);
    let delta = direct_delta_from(|_| 0.5);
    let deltas = DeltaSectionsRef {
        direct: Some(&delta),
        ..Default::default()
    };
    let out = classify_direct_levels(
        &base,
        None,
        deltas,
        grid_ref(dims, &validity),
        &[],
        &CoarsenParams::default(),
        &crate::governor::Governor::new(1, false),
    );
    assert_eq!(
        out,
        vec![L2],
        "uniform target vs bright composed must coarsen to L2"
    );
}

// A cell holding a mover probe channel direct entry keeps
// id 41 at L0, so a gated light's id-41 tile stays per probe; a bounce
// entry alone leaves id 41's level to the classifier.
#[test]
fn provider_caps_id41_at_l0_under_a_channel_direct_entry_only() {
    use postretro_level_format::mover_probe_channel::{
        BounceEntryParts, DirectRecordParts, MOVER_IRRADIANCE_TILE_F16_COUNT, MoverBounceEntry,
        MoverDirectRecord, MoverLightNamespace, MoverProbeChannelParts, MoverRecord,
    };
    let dims = [4, 4, 4];
    let validity = all_valid(dims);
    let base = bright_base_indirect(dims, 10.0);
    let delta = direct_delta_from(|_| 0.5);
    let channel = |direct: bool| {
        let parts = MoverProbeChannelParts {
            affinity_dims: [1, 1, 1],
            direct: direct
                .then(|| DirectRecordParts {
                    cell: 0,
                    record: MoverDirectRecord {
                        namespace: MoverLightNamespace::StaticLight,
                        carries_own_tile: false,
                        light_index: 0,
                        probe_mask: 1,
                    },
                    movers: vec![(0, vec![0, 255])],
                    own_tiles: Vec::new(),
                })
                .into_iter()
                .collect(),
            bounce: (!direct)
                .then(|| BounceEntryParts {
                    cell: 0,
                    entry: MoverBounceEntry::termini(0, [1, 1]),
                    tiles: vec![0; 2 * MOVER_IRRADIANCE_TILE_F16_COUNT],
                })
                .into_iter()
                .collect(),
            depth: Vec::new(),
        };
        MoverProbeChannelSection::assemble(
            parts,
            |_| u64::MAX,
            |mover_id| Ok::<_, ()>(MoverRecord::termini(mover_id, 0.0, 1.0)),
        )
        .unwrap()
        .expect("one entry")
    };
    for (direct, expected) in [(true, L0), (false, L2)] {
        let channel = channel(direct);
        let out = classify_direct_levels(
            &base,
            None,
            DeltaSectionsRef {
                direct: Some(&delta),
                mover_channel: Some(&channel),
                ..Default::default()
            },
            grid_ref(dims, &validity),
            &[],
            &CoarsenParams::default(),
            &crate::governor::Governor::new(1, false),
        );
        assert_eq!(out, vec![expected], "direct entry {direct}");
    }
}

#[test]
fn provider_high_variance_target_stays_l0() {
    // Same bright composed, but a high-variance target delta (±8): the
    // target's own L1/L2 reconstruction error is large relative to the
    // (bright) composed magnitude, so it must stay dense (L0).
    let dims = [4, 4, 4];
    let validity = all_valid(dims);
    let base = bright_base_indirect(dims, 10.0);
    let delta = direct_delta_from(|l| parity(l, 8.0));
    let deltas = DeltaSectionsRef {
        direct: Some(&delta),
        ..Default::default()
    };
    let out = classify_direct_levels(
        &base,
        None,
        deltas,
        grid_ref(dims, &validity),
        &[],
        &CoarsenParams::default(),
        &crate::governor::Governor::new(1, false),
    );
    assert_eq!(
        out,
        vec![L0],
        "high-variance target must stay L0 despite bright composed"
    );
}

#[test]
fn provider_sparse_l1_scores_shader_zero_fallback() {
    // Regression: Stress-Warren cell 5213 had a valid non-corner target
    // whose surviving L1 corner had zero trilinear weight. The old scorer
    // omitted that target, while the emitted shader path reconstructed it
    // as zero. The zero fallback's real error must reject L1 here.
    let dims = [4, 4, 4];
    let validity = only_valid(dims, &[0, 7]);
    let base = bright_base_indirect(dims, 10.0);
    let delta = direct_delta_from(|local| match local {
        0 => 0.5,
        7 => 50.0,
        _ => 0.0,
    });
    let deltas = DeltaSectionsRef {
        direct: Some(&delta),
        ..Default::default()
    };
    let out = classify_direct_levels(
        &base,
        None,
        deltas,
        grid_ref(dims, &validity),
        &[],
        &CoarsenParams::default(),
        &crate::governor::Governor::new(1, false),
    );
    assert_eq!(
        out,
        vec![L0],
        "a sparse L1 target represented as zero must contribute to the gate"
    );
}

#[test]
fn provider_magnitude_denominator_is_composed_not_target() {
    // The denominator (local brightness) must be the COMPOSED receiver, not
    // the target section alone. Bright base (100) + a small high-variance
    // target delta (±1, magnitude ~1): the L2 relative error is
    // 1/101 ≈ 0.01 against the composed receiver → coarsens (L2). Were the
    // magnitude taken from the target section alone (~1), the relative error
    // would be 1/1 = 1.0 and the gate would force L0. L2 proves the
    // denominator is base + all deltas, so a near-zero-vs-base target brick
    // is NOT mistaken for a dark brick.
    let dims = [4, 4, 4];
    let validity = all_valid(dims);
    let base = bright_base_indirect(dims, 100.0);
    let delta = direct_delta_from(|l| parity(l, 1.0));
    let deltas = DeltaSectionsRef {
        direct: Some(&delta),
        ..Default::default()
    };
    let out = classify_direct_levels(
        &base,
        None,
        deltas,
        grid_ref(dims, &validity),
        &[],
        &CoarsenParams::default(),
        &crate::governor::Governor::new(1, false),
    );
    assert_eq!(
        out,
        vec![L2],
        "coarsening must key off the bright composed magnitude, not the dim target section"
    );
}

#[test]
fn provider_absent_target_is_all_l0() {
    // No target section present → nothing to classify → every cell L0.
    // Grid [8,4,4] → 2 affinity cells along x, so the all-L0 vector length
    // is exercised too.
    let dims = [8, 4, 4];
    let validity = all_valid(dims);
    let base = bright_base_indirect(dims, 10.0);
    let out = classify_direct_levels(
        &base,
        None,
        DeltaSectionsRef::default(),
        grid_ref(dims, &validity),
        &[],
        &CoarsenParams::default(),
        &crate::governor::Governor::new(1, false),
    );
    assert_eq!(out, vec![L0, L0], "absent target section ⇒ all cells L0");
}

#[test]
fn provider_base_invalid_brick_is_l0_despite_dense_mask() {
    // A brick with NO base-valid probes must stay L0 (non-participating),
    // even though the dense pre-compaction section carries an all-ones
    // `valid_probe_mask` and a spatially-uniform delta that would otherwise
    // gate to L2. This pins the fix: scoring uses base validity, not the
    // section's dense mask.
    let dims = [4, 4, 4];
    let validity = vec![0u8; 4 * 4 * 4]; // every base probe in-solid
    let base = bright_base_indirect(dims, 10.0);
    let delta = direct_delta_from(|_| 0.5); // uniform ⇒ would be L2 if scored
    let deltas = DeltaSectionsRef {
        direct: Some(&delta),
        ..Default::default()
    };
    let out = classify_direct_levels(
        &base,
        None,
        deltas,
        grid_ref(dims, &validity),
        &[],
        &CoarsenParams::default(),
        &crate::governor::Governor::new(1, false),
    );
    assert_eq!(
        out,
        vec![L0],
        "a base-invalid brick must be L0 regardless of the dense section mask"
    );
}

#[test]
fn provider_protection_keeps_id41_l0_and_smooths_adjacent_l2_to_l1() {
    // P1/I2/I5: both direct bricks would normally coarsen to L2. The
    // mapper/CLI union reaches this provider as `protect_aabbs`; protection
    // runs before seam smoothing, so the protected first brick remains L0
    // and its participating face-adjacent neighbor is demoted to L1.
    let dims = [8, 4, 4];
    let validity = all_valid(dims);
    let base = bright_base_indirect(dims, 10.0);
    let delta = direct_delta_row(&[0.5, 0.5]);
    let deltas = DeltaSectionsRef {
        direct: Some(&delta),
        ..Default::default()
    };
    let protect = [[0.1, 0.1, 0.1, 0.2, 0.2, 0.2]];

    let out = classify_direct_levels(
        &base,
        None,
        deltas,
        grid_ref(dims, &validity),
        &protect,
        &CoarsenParams::default(),
        &crate::governor::Governor::new(1, false),
    );

    assert_eq!(out, vec![L0, L1]);
}

#[test]
fn base_delta_ceiling_pins_only_when_candidate_is_coarser() {
    // AC7's pin directions: an L2 candidate falls to a present L0 or L1
    // delta, while an L1 candidate remains L1 when the delta is L2.
    let l2 = brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1));
    let l1 = brick(10.0, 10.0, (0.1, 0.1), (2.0, 2.0));
    assert_eq!(
        classify_levels_with_ceiling(&[l2], [1, 1, 1], &[], &[L0], &CoarsenParams::default(),),
        vec![L0],
    );
    let l2 = brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1));
    assert_eq!(
        classify_levels_with_ceiling(&[l2], [1, 1, 1], &[], &[L1], &CoarsenParams::default(),),
        vec![L1],
    );
    assert_eq!(
        classify_levels_with_ceiling(&[l1], [1, 1, 1], &[], &[L2], &CoarsenParams::default(),),
        vec![L1],
    );
}

#[test]
fn base_no_delta_ceiling_keeps_candidate_level() {
    let candidate = brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1));
    assert_eq!(
        classify_levels_with_ceiling(
            &[candidate],
            [1, 1, 1],
            &[],
            &[L2],
            &CoarsenParams::default(),
        ),
        vec![L2],
        "a no-delta cell keeps its classifier candidate"
    );
}

#[test]
fn base_ceiling_runs_before_smoothing() {
    // Both candidates are L2, but the left cell is pinned to L0. Applying
    // the pin before smoothing refines the adjacent L2 to L1 rather than
    // leaving an L0/L2 seam.
    let bricks = vec![
        at_x(brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1)), 0),
        at_x(brick(10.0, 10.0, (0.1, 0.1), (0.1, 0.1)), 1),
    ];
    assert_eq!(
        classify_levels_with_ceiling(
            &bricks,
            [2, 1, 1],
            &[],
            &[L0, L2],
            &CoarsenParams::default(),
        ),
        vec![L0, L1],
    );
}

#[test]
fn fidelity_multiplier_is_monotone_for_every_candidate() {
    let bricks = vec![
        brick(10.0, 10.0, (0.05, 0.05), (0.5, 0.5)),
        brick(10.0, 10.0, (0.2, 0.2), (2.0, 2.0)),
    ];
    let mut tighter = CoarsenParams::default();
    tighter.rel_p95_max *= 0.1;
    tighter.rel_max_max *= 0.1;
    let mut looser = CoarsenParams::default();
    looser.rel_p95_max *= 2.0;
    looser.rel_max_max *= 2.0;
    let tight = classify_levels(&bricks, [2, 1, 1], &[], &tighter);
    let loose = classify_levels(&bricks, [2, 1, 1], &[], &looser);
    assert!(
        tight
            .iter()
            .zip(&loose)
            .all(|(tight, loose)| tight <= loose),
        "a tighter base-density fidelity multiplier must never choose a coarser level"
    );
}

// Bricks score in parallel and land in brick order: the levels are the same
// at one worker and at many, across several bands of bricks.
#[test]
fn direct_levels_are_identical_at_one_worker_and_at_many() {
    let values: Vec<f32> = (0..200)
        .map(|cell| [0.5, 8.0, 0.05, 3.0][cell % 4])
        .collect();
    let dims = [4 * values.len() as u32, 4, 4];
    let validity = all_valid(dims);
    let base = bright_base_indirect(dims, 10.0);
    let delta = direct_delta_row(&values);
    // Protects cells 40 to 79.
    let protect = [[160.0, 0.0, 0.0, 319.0, 3.0, 3.0]];
    let classify = |workers: usize| {
        let governor = crate::governor::Governor::new(workers, false);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .build()
            .unwrap();
        pool.install(|| {
            classify_direct_levels(
                &base,
                None,
                DeltaSectionsRef {
                    direct: Some(&delta),
                    ..Default::default()
                },
                grid_ref(dims, &validity),
                &protect,
                &CoarsenParams::default(),
                &governor,
            )
        })
    };
    let serial = classify(1);
    assert!(serial.contains(&L0) && serial.contains(&L2), "{serial:?}");
    assert_eq!(classify(6), serial);
}
