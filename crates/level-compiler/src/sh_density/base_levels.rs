// Production base-SH density classification: per-brick composed-error scores, delta and protection ceilings, and the hierarchy projection.
// See: context/lib/build_pipeline.md §PRL Compilation

use glam::Vec3;
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::sh_reconstruct::{Level, Tile, corner_locals, local_xyz};
use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use super::{
    DensityClassification, checked_probe_count, delta_pin_counts, protection_pin_count,
    storage_level_ceilings,
};
use crate::governor::Governor;
use crate::sh_analyze::{
    AnalyzeInputs, DeltaView, HierarchyTruth, LevelKind, brick_world_aabb, build_brick_tiles,
    classifier_darkness_floor, evaluate_hierarchy_node, level_errors,
    level_errors_with_l1_zero_fallback, tile_magnitude,
};
use crate::sh_coarsen::{
    BRICK_BAND, BrickClass, CoarsenParams, DeltaSectionsRef, classify_levels,
    classify_levels_with_ceiling,
};

pub(super) struct CompactHierarchyTruth {
    pub(super) valid_rank: Vec<i64>,
    pub(super) texels: usize,
    pub(super) values: Vec<Vec3>,
}

impl HierarchyTruth for CompactHierarchyTruth {
    fn tile(&self, probe: usize) -> Option<&[Vec3]> {
        let rank = usize::try_from(*self.valid_rank.get(probe)?).ok()?;
        let start = rank.checked_mul(self.texels)?;
        let end = start.checked_add(self.texels)?;
        self.values.get(start..end)
    }
}

/// Build the base-SH classifier inputs from the dense composed receiver field
/// and apply mapper protection plus every present delta ceiling before the
/// shared smoothing fixpoint. This must run before delta valid-probe
/// compaction: [`DeltaView`] strides payloads by their dense validity masks.
pub(crate) fn classify_base_levels(
    base_indirect: &OctahedralShVolumeSection,
    base_direct: Option<&DirectShVolumeSection>,
    deltas: DeltaSectionsRef<'_>,
    protect_aabbs: &[[f32; 6]],
    params: &CoarsenParams,
    governor: &Governor,
) -> Result<DensityClassification, String> {
    let dimensions = base_indirect.grid_dimensions;
    let affinity_dimensions = dimensions.map(|dimension| dimension.div_ceil(4));
    let brick_count = checked_probe_count(affinity_dimensions)?;
    let (nx, ny, nz) = (
        dimensions[0] as usize,
        dimensions[1] as usize,
        dimensions[2] as usize,
    );
    let total_probes = nx
        .checked_mul(ny)
        .and_then(|count| count.checked_mul(nz))
        .ok_or_else(|| "SH density grid dimensions overflow usize".to_string())?;
    let tile_dimension = base_indirect.tile_dimension as usize;
    let border = base_indirect.tile_border as usize;
    let interior = tile_dimension.saturating_sub(2 * border);
    if total_probes == 0 || interior == 0 || brick_count == 0 {
        return Ok(DensityClassification {
            levels: vec![Level::L0; brick_count],
            scales: vec![0; brick_count],
            ..Default::default()
        });
    }

    let validity: Vec<u8> = base_indirect
        .probes
        .iter()
        .map(|probe| probe.validity)
        .collect();
    if validity.len() != total_probes {
        return Err(format!(
            "SH density base metadata has {} probes for grid {dimensions:?}, expected {total_probes}",
            validity.len()
        ));
    }
    let mut valid_rank = vec![-1i64; total_probes];
    let mut rank = 0i64;
    for (probe, rank_slot) in valid_rank.iter_mut().enumerate() {
        if validity[probe] != 0 {
            *rank_slot = rank;
            rank += 1;
        }
    }

    let delta_indirect = deltas
        .indirect
        .map(DeltaView::from_indirect)
        .filter(|section| section.affinity_dims == affinity_dimensions);
    let delta_direct = deltas
        .direct
        .map(DeltaView::from_direct)
        .filter(|section| section.affinity_dims == affinity_dimensions);
    let delta_animated = deltas
        .anim_direct
        .map(DeltaView::from_anim_direct)
        .filter(|section| section.affinity_dims == affinity_dimensions);
    let inputs = AnalyzeInputs {
        grid_origin: base_indirect.grid_origin,
        cell_size: base_indirect.cell_size,
        grid_dims: dimensions,
        validity: &validity,
        base_indirect,
        base_direct,
        delta_indirect: deltas.indirect,
        delta_direct: deltas.direct,
        delta_anim_direct: deltas.anim_direct,
        mover_channel: deltas.mover_channel,
        protect_aabbs: &[],
        thresholds: &[],
    };
    let texels = interior * interior;
    let weights = vec![1.0; texels];
    let (ax, ay) = (
        affinity_dimensions[0] as usize,
        affinity_dimensions[1] as usize,
    );
    let mut bricks = Vec::with_capacity(brick_count);
    // Production emits at most scale 1, so hierarchy evaluation only needs a
    // compact valid-probe tile field spanning adjacent 2x2x2 bricks. Keep the
    // exact composed values in one allocation instead of one heap `Tile` per
    // valid probe.
    let hierarchy_value_count = (rank as usize)
        .checked_mul(texels)
        .ok_or_else(|| "SH density hierarchy truth size overflows usize".to_string())?;
    let mut hierarchy_values = vec![Vec3::ZERO; hierarchy_value_count];
    let mut valid_masks = Vec::with_capacity(brick_count);
    let mut brick_in_bounds = Vec::with_capacity(brick_count);
    let mut brick_protected = Vec::with_capacity(brick_count);
    // Bricks score independently, in parallel on `governor`, a bounded batch
    // at a time so a batch's composed tiles are all that is held beside the
    // truth field; each batch lands in brick order, so the classification
    // never depends on the worker count, and the first error in brick order
    // is the one reported.
    let scene = BrickScene {
        inputs: &inputs,
        base_indirect,
        tile_dimension,
        interior,
        border,
        valid_rank: &valid_rank,
        dimensions,
        validity: &validity,
        texels,
        weights: &weights,
        protect_aabbs,
        affinity: (ax, ay),
        deltas: (&delta_indirect, &delta_direct, &delta_animated),
    };
    for batch in (0..brick_count).step_by(BRICK_BATCH) {
        let scored = governor.ordered_map(
            batch..(batch + BRICK_BATCH).min(brick_count),
            BRICK_BAND,
            |cell| {
                let (cell_x, cell_y, cell_z) = (cell % ax, (cell / ax) % ay, cell / (ax * ay));
                score_brick(&scene, cell, cell_x, cell_y, cell_z)
            },
        );
        for brick in scored {
            let brick = brick?;
            for (probe, truth) in brick.truths {
                let start = valid_rank[probe] as usize * texels;
                hierarchy_values[start..start + texels].copy_from_slice(&truth);
            }
            valid_masks.push(brick.valid_mask);
            brick_in_bounds.push(brick.in_bounds);
            brick_protected.push(brick.protected);
            bricks.push(brick.class);
        }
    }

    let candidate = classify_levels(&bricks, affinity_dimensions, &[], params);
    let candidate_levels: Vec<Level> = candidate
        .iter()
        .map(|&level| Level::from_u8(level).expect("classifier only produces supported levels"))
        .collect();
    let ceilings = storage_level_ceilings(dimensions, deltas)?;
    let delta_pins = delta_pin_counts(&candidate_levels, dimensions, deltas)?;
    let protection_pins = protection_pin_count(&candidate_levels, base_indirect, protect_aabbs)?;
    let ceiling_bytes: Vec<u8> = ceilings.iter().map(|level| level.to_u8()).collect();
    let levels: Vec<Level> = classify_levels_with_ceiling(
        &bricks,
        affinity_dimensions,
        protect_aabbs,
        &ceiling_bytes,
        params,
    )
    .into_iter()
    .map(|level| Level::from_u8(level).expect("classifier only produces supported levels"))
    .collect();
    let has_delta_entry = |cell: usize| {
        [&delta_indirect, &delta_direct, &delta_animated]
            .into_iter()
            .flatten()
            .any(|view| {
                view.offsets
                    .get(cell..=cell + 1)
                    .is_some_and(|offsets| offsets[0] != offsets[1])
            })
            || deltas
                .mover_channel
                .is_some_and(|channel| channel.cell_has_entries(cell))
    };
    let hierarchy_bricks: Vec<crate::sh_hierarchy::BrickInput> = levels
        .iter()
        .copied()
        .enumerate()
        .map(|(cell, level)| crate::sh_hierarchy::BrickInput {
            level,
            participates: bricks[cell].has_any_valid,
            partial: brick_in_bounds[cell] != 64,
            protected: brick_protected[cell],
            has_delta_entry: has_delta_entry(cell),
            stored_tiles: [
                postretro_level_format::sh_reconstruct::stored_tiles(Level::L0, &valid_masks[cell])
                    as u32,
                postretro_level_format::sh_reconstruct::stored_tiles(Level::L1, &valid_masks[cell])
                    as u32,
                postretro_level_format::sh_reconstruct::stored_tiles(Level::L2, &valid_masks[cell])
                    as u32,
            ],
        })
        .collect();
    let magnitudes: Vec<f32> = bricks
        .iter()
        .filter(|brick| brick.has_any_valid)
        .map(|brick| brick.mag_p95)
        .collect();
    let (_, darkness_floor) = classifier_darkness_floor(&magnitudes, params.darkness_frac);
    let hierarchy_truth = CompactHierarchyTruth {
        valid_rank,
        texels,
        values: hierarchy_values,
    };
    // The scale study selected one production hierarchy level. Larger scales
    // remain wire-supported and are exercised only through the force flag.
    let projection = crate::sh_hierarchy::project(
        affinity_dimensions,
        &hierarchy_bricks,
        1,
        |origin, scale, level| {
            evaluate_hierarchy_node(
                &hierarchy_truth,
                dimensions,
                origin,
                scale,
                level,
                texels,
                darkness_floor,
                params,
            )
        },
    )?;
    let levels = projection
        .assignments
        .iter()
        .map(|assignment| assignment.level)
        .collect();
    let scales = projection
        .assignments
        .iter()
        .map(|assignment| assignment.scale)
        .collect();
    Ok(DensityClassification {
        levels,
        scales,
        delta_pins,
        protection_pins,
        hierarchy_blocks: projection.blocks,
    })
}

/// Bricks each batch scores before its results land: bounds the composed
/// tiles held beside the truth field (12 KiB a brick at the default 6-texel
/// tile, so about 12 MiB a batch).
const BRICK_BATCH: usize = 1024;

/// What scoring one brick reads, shared by every brick.
struct BrickScene<'a> {
    inputs: &'a AnalyzeInputs<'a>,
    base_indirect: &'a OctahedralShVolumeSection,
    tile_dimension: usize,
    interior: usize,
    border: usize,
    valid_rank: &'a [i64],
    dimensions: [u32; 3],
    validity: &'a [u8],
    texels: usize,
    weights: &'a [f32],
    protect_aabbs: &'a [[f32; 6]],
    /// Affinity bricks along x and y.
    affinity: (usize, usize),
    deltas: (
        &'a Option<DeltaView<'a>>,
        &'a Option<DeltaView<'a>>,
        &'a Option<DeltaView<'a>>,
    ),
}

/// One brick's classifier inputs, and each valid probe's composed truth tile
/// for the hierarchy field.
struct ScoredBrick {
    class: BrickClass,
    valid_mask: [bool; 64],
    in_bounds: u32,
    protected: bool,
    truths: Vec<(usize, Tile)>,
}

fn score_brick(
    scene: &BrickScene<'_>,
    cell: usize,
    cell_x: usize,
    cell_y: usize,
    cell_z: usize,
) -> Result<ScoredBrick, String> {
    let BrickScene {
        inputs,
        base_indirect,
        tile_dimension,
        interior,
        border,
        valid_rank,
        dimensions,
        validity,
        texels,
        weights,
        protect_aabbs,
        affinity: (ax, ay),
        deltas: (delta_indirect, delta_direct, delta_animated),
    } = *scene;
    let (nx, ny, nz) = (
        dimensions[0] as usize,
        dimensions[1] as usize,
        dimensions[2] as usize,
    );
    let mut tiles = build_brick_tiles(
        inputs,
        base_indirect,
        tile_dimension,
        interior,
        border,
        valid_rank,
        dimensions,
        cell,
        cell_x,
        cell_y,
        cell_z,
        ax,
        ay,
        delta_indirect,
        delta_direct,
        delta_animated,
    );
    let mut valid_mask = [false; 64];
    let mut in_bounds = 0u32;
    let mut truth_locals = Vec::new();
    for (local, valid) in valid_mask.iter_mut().enumerate() {
        let (local_x, local_y, local_z) = local_xyz(local);
        let probe_x = cell_x * 4 + local_x;
        let probe_y = cell_y * 4 + local_y;
        let probe_z = cell_z * 4 + local_z;
        if probe_x >= nx || probe_y >= ny || probe_z >= nz {
            continue;
        }
        in_bounds += 1;
        let probe = probe_x + probe_y * nx + probe_z * nx * ny;
        *valid = validity[probe] != 0;
        if *valid {
            let truth = tiles.composed[local].as_deref().ok_or_else(|| {
                format!("SH density composed truth is missing for valid probe {probe}")
            })?;
            if truth.len() != texels {
                return Err(format!(
                    "SH density composed truth for probe {probe} has {} texels, expected {texels}",
                    truth.len()
                ));
            }
            truth_locals.push((probe, local));
        }
    }
    let magnitude = tile_magnitude(&tiles.composed, texels);
    let l1 = level_errors_with_l1_zero_fallback(&tiles.composed, texels, interior, weights);
    let l2 = level_errors(&tiles.composed, LevelKind::L2, texels, interior, weights);
    // The zero fallback faithfully scores what reconstruction would
    // produce for a missing L1 corner lattice, but a v11 base
    // brick with no valid corner is not allowed to carry an L1
    // stamp. Reserve L1 for bricks with an actual valid corner;
    // otherwise the classifier can still use its always-
    // representable L2 mean or L0.
    let local_is_valid = |local: usize| {
        let (local_x, local_y, local_z) = local_xyz(local);
        let probe_x = cell_x * 4 + local_x;
        let probe_y = cell_y * 4 + local_y;
        let probe_z = cell_z * 4 + local_z;
        probe_x < nx
            && probe_y < ny
            && probe_z < nz
            && validity[probe_x + probe_y * nx + probe_z * nx * ny] != 0
    };
    let l1_has_stored_corner = corner_locals().into_iter().any(local_is_valid);
    let (world_min, world_max) = brick_world_aabb(inputs, dimensions, cell_x, cell_y, cell_z);
    let protected = protect_aabbs.iter().any(|aabb| {
        (0..3).all(|axis| world_min[axis] <= aabb[axis + 3] && world_max[axis] >= aabb[axis])
    });
    let class = BrickClass {
        mag_p95: magnitude.p95,
        mag_max: magnitude.max,
        l1_p95: l1.p95,
        l1_max: l1.max,
        l1_evaluable: l1.texel_samples > 0 && l1_has_stored_corner,
        l2_p95: l2.p95,
        l2_max: l2.max,
        l2_evaluable: l2.texel_samples > 0,
        has_any_valid: (0..64).any(local_is_valid),
        world_min: world_min.to_array(),
        world_max: world_max.to_array(),
    };
    let truths = truth_locals
        .into_iter()
        .map(|(probe, local)| {
            let tile = tiles.composed[local]
                .take()
                .expect("a valid probe's truth was checked above");
            (probe, tile)
        })
        .collect();
    Ok(ScoredBrick {
        class,
        valid_mask,
        in_bounds,
        protected,
        truths,
    })
}
