// Stored-set packaging for the base indirect and direct SH volumes.
// See: context/lib/build_pipeline.md §PRL Compilation

#[cfg(test)]
use glam::Vec3;
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::lightmap::{IRRADIANCE_FORMAT_RGBA16F, f32_to_f16_bits};
use postretro_level_format::octahedral::{
    IrradianceAtlasArrayLayout, MAX_SH_ATLAS_DIMENSION, irradiance_array_tile_location,
    irradiance_atlas_array_layout,
};
use postretro_level_format::sh_reconstruct::{
    Level, StoredTile, corner_locals, local_xyz, node_corner_coord, node_probe_edge,
    reconstruct_l2_tile, stored_node_prefix_sum, stored_tile_set,
};
use postretro_level_format::sh_volume::{OctahedralAtlasTexel, OctahedralShVolumeSection};

#[cfg(test)]
use crate::sh_coarsen::CoarsenParams;
use crate::sh_coarsen::DeltaSectionsRef;

mod base_levels;
#[cfg(test)]
use crate::sh_analyze::evaluate_hierarchy_node;
#[cfg(test)]
use base_levels::CompactHierarchyTruth;
pub(crate) use base_levels::classify_base_levels;

/// Default multiplier for the inherited composed-error relative gates.
pub(crate) const DEFAULT_SH_DENSITY_FIDELITY: f32 = 1.0;

type PackedTile = Vec<OctahedralAtlasTexel>;

/// Final base-density selection plus the bake-summary attribution needed to
/// distinguish classifier choice from storage constraints.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DensityClassification {
    pub levels: Vec<Level>,
    pub scales: Vec<u8>,
    /// Bricks whose unconstrained candidate exceeded a present delta's level,
    /// in id 27 / id 41 / id 45 / id 57 order. A brick can deliberately appear
    /// in more than one bucket when multiple sections constrain it.
    pub delta_pins: [u64; 4],
    /// Bricks the mapper/CLI protection union lowered from a non-L0 candidate.
    pub protection_pins: u64,
    pub hierarchy_blocks: crate::sh_hierarchy::BlockCounts,
}

pub(crate) struct ForcedScaleClassification {
    pub scales: Vec<u8>,
    pub blocks: crate::sh_hierarchy::BlockCounts,
}

/// Build an explicit fixed-level array for the measurement override. Production
/// selection uses [`classify_base_levels`]; this path deliberately retains only
/// the representability checks that an override cannot bypass.
pub(crate) fn force_levels(
    grid_dimensions: [u32; 3],
    probe_validity: &[bool],
    forced_level: Option<Level>,
) -> Result<Vec<Level>, String> {
    let probe_count = checked_probe_count(grid_dimensions)?;
    if probe_validity.len() != probe_count {
        return Err(format!(
            "SH density force level received {} validity entries for grid {grid_dimensions:?}, expected {probe_count}",
            probe_validity.len()
        ));
    }

    let affinity_dimensions = grid_dimensions.map(|dimension| dimension.div_ceil(4));
    let mut levels = uniform_l0_levels(grid_dimensions)?;
    let Some(forced_level) = forced_level else {
        return Ok(levels);
    };

    for brick_z in 0..affinity_dimensions[2] as usize {
        for brick_y in 0..affinity_dimensions[1] as usize {
            for brick_x in 0..affinity_dimensions[0] as usize {
                let brick = brick_index(brick_x, brick_y, brick_z, affinity_dimensions);
                if brick_is_partial(brick_x, brick_y, brick_z, grid_dimensions) {
                    continue;
                }
                if !brick_has_any_valid(brick_x, brick_y, brick_z, grid_dimensions, probe_validity)
                {
                    continue;
                }
                if forced_level == Level::L1
                    && !brick_has_valid_corner(
                        brick_x,
                        brick_y,
                        brick_z,
                        grid_dimensions,
                        probe_validity,
                    )
                {
                    continue;
                }
                levels[brick] = forced_level;
            }
        }
    }
    Ok(levels)
}

/// Uniform L0 storage used for the map-level opt-out and degenerate fallback.
/// It is deliberately a level-array constructor, rather than a special packer
/// branch, so metadata stamps and stored-set payloads still share one path.
pub(crate) fn uniform_l0_levels(grid_dimensions: [u32; 3]) -> Result<Vec<Level>, String> {
    let affinity_dimensions = grid_dimensions.map(|dimension| dimension.div_ceil(4));
    Ok(vec![Level::L0; checked_probe_count(affinity_dimensions)?])
}

/// Compute the most-coarse representable base level for every brick. A base
/// stored slot must never be coarser than any present grid-matched delta entry:
/// id 27/41/45 deltas remain independent valid-only CSR payloads in kept-rank
/// order. L1 keeps valid corners only; L0 can include valid interior probes, and
/// L2's representative can be any valid probe. Compose reconstructs each and
/// writes/adds it at the corresponding base stored slot.
/// Edge bricks are always L0 because neither sparse stored set represents a
/// partial 4×4×4 lattice.
pub(crate) fn storage_level_ceilings(
    grid_dimensions: [u32; 3],
    deltas: DeltaSectionsRef<'_>,
) -> Result<Vec<Level>, String> {
    let affinity_dimensions = grid_dimensions.map(|dimension| dimension.div_ceil(4));
    let cells = checked_probe_count(affinity_dimensions)?;
    let mut ceilings = vec![Level::L2; cells];

    apply_delta_ceiling(
        &mut ceilings,
        affinity_dimensions,
        deltas.indirect.map(|section| {
            (
                section.affinity_dims,
                section.affinity_offsets.as_slice(),
                section.cell_levels.as_slice(),
            )
        }),
        "id 27",
    )?;
    apply_delta_ceiling(
        &mut ceilings,
        affinity_dimensions,
        deltas.direct.map(|section| {
            (
                section.affinity_dims,
                section.affinity_offsets.as_slice(),
                section.cell_levels.as_slice(),
            )
        }),
        "id 41",
    )?;
    apply_delta_ceiling(
        &mut ceilings,
        affinity_dimensions,
        deltas.anim_direct.map(|section| {
            (
                section.affinity_dims,
                section.affinity_offsets.as_slice(),
                section.cell_levels.as_slice(),
            )
        }),
        "id 45",
    )?;
    if let Some(channel) = deltas.mover_channel {
        if channel.affinity_dims != affinity_dimensions {
            return Err(format!(
                "id 57 affinity grid {:?} does not match base affinity grid {affinity_dimensions:?}",
                channel.affinity_dims
            ));
        }
        for cell in channel.listed_cells() {
            let ceiling = ceilings.get_mut(cell).ok_or_else(|| {
                format!("id 57 lists affinity cell {cell}, outside the base affinity grid")
            })?;
            *ceiling = Level::L0;
        }
    }

    for brick_z in 0..affinity_dimensions[2] as usize {
        for brick_y in 0..affinity_dimensions[1] as usize {
            for brick_x in 0..affinity_dimensions[0] as usize {
                if brick_is_partial(brick_x, brick_y, brick_z, grid_dimensions) {
                    ceilings[brick_index(brick_x, brick_y, brick_z, affinity_dimensions)] =
                        Level::L0;
                }
            }
        }
    }
    Ok(ceilings)
}

/// Apply a previously derived storage ceiling to any level source, including
/// the compiler-only force-level bypass. The final packer receives only this
/// already-clamped array, keeping metadata stamps and stored payload membership
/// in lockstep.
pub(crate) fn apply_storage_level_ceilings(levels: &mut [Level], ceilings: &[Level]) {
    debug_assert_eq!(levels.len(), ceilings.len());
    for (level, ceiling) in levels.iter_mut().zip(ceilings) {
        if level.to_u8() > ceiling.to_u8() {
            *level = *ceiling;
        }
    }
}

/// Apply the non-error-gate constraints to the force-level measurement path.
/// A force level intentionally bypasses classification, but it must not bypass
/// delta ceilings, mapper protection, or the post-constraint seam invariant.
pub(crate) fn apply_forced_level_constraints(
    levels: &mut [Level],
    base: &OctahedralShVolumeSection,
    ceilings: &[Level],
    protect_aabbs: &[[f32; 6]],
) -> Result<(), String> {
    let dimensions = base.grid_dimensions;
    let affinity_dimensions = dimensions.map(|dimension| dimension.div_ceil(4));
    if levels.len() != checked_probe_count(affinity_dimensions)? || levels.len() != ceilings.len() {
        return Err("base SH forced-level constraints do not match the affinity grid".to_string());
    }
    let validity: Vec<bool> = base
        .probes
        .iter()
        .map(|probe| probe.validity != 0)
        .collect();
    if validity.len() != checked_probe_count(dimensions)? {
        return Err("base SH forced-level validity does not match the probe grid".to_string());
    }
    apply_storage_level_ceilings(levels, ceilings);

    let (ax, ay, az) = (
        affinity_dimensions[0] as usize,
        affinity_dimensions[1] as usize,
        affinity_dimensions[2] as usize,
    );
    let mut participating = vec![false; levels.len()];
    let mut l1_eligible = vec![false; levels.len()];
    for z in 0..az {
        for y in 0..ay {
            for x in 0..ax {
                let brick = brick_index(x, y, z, affinity_dimensions);
                participating[brick] = brick_has_any_valid(x, y, z, dimensions, &validity);
                l1_eligible[brick] = brick_has_valid_corner(x, y, z, dimensions, &validity);
                if brick_intersects_protection(
                    x,
                    y,
                    z,
                    dimensions,
                    base.grid_origin,
                    base.cell_size,
                    protect_aabbs,
                ) {
                    levels[brick] = Level::L0;
                }
            }
        }
    }
    loop {
        let mut changed = false;
        for z in 0..az {
            for y in 0..ay {
                for x in 0..ax {
                    let brick = brick_index(x, y, z, affinity_dimensions);
                    if !participating[brick] {
                        continue;
                    }
                    if x + 1 < ax {
                        changed |= smooth_forced_pair(
                            levels,
                            &participating,
                            &l1_eligible,
                            brick,
                            brick + 1,
                        );
                    }
                    if y + 1 < ay {
                        changed |= smooth_forced_pair(
                            levels,
                            &participating,
                            &l1_eligible,
                            brick,
                            brick + ax,
                        );
                    }
                    if z + 1 < az {
                        changed |= smooth_forced_pair(
                            levels,
                            &participating,
                            &l1_eligible,
                            brick,
                            brick + ax * ay,
                        );
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    Ok(())
}

/// Apply the compiler debug override for hierarchy scale while retaining every
/// representability blocker. Only the composed-error gate is bypassed.
pub(crate) fn apply_forced_scale_constraints(
    levels: &mut [Level],
    base: &OctahedralShVolumeSection,
    deltas: DeltaSectionsRef<'_>,
    protect_aabbs: &[[f32; 6]],
    forced_scale: u8,
) -> Result<ForcedScaleClassification, String> {
    let dimensions = base.grid_dimensions;
    let affinity_dimensions = dimensions.map(|dimension| dimension.div_ceil(4));
    if levels.len() != checked_probe_count(affinity_dimensions)? {
        return Err("base SH forced-scale levels do not match the affinity grid".to_string());
    }
    let validity: Vec<bool> = base
        .probes
        .iter()
        .map(|probe| probe.validity != 0)
        .collect();
    let has_delta_entry = |cell: usize| {
        [
            deltas
                .indirect
                .map(|section| section.affinity_offsets.as_slice()),
            deltas
                .direct
                .map(|section| section.affinity_offsets.as_slice()),
            deltas
                .anim_direct
                .map(|section| section.affinity_offsets.as_slice()),
        ]
        .into_iter()
        .flatten()
        .any(|offsets| {
            offsets
                .get(cell..=cell + 1)
                .is_some_and(|pair| pair[0] != pair[1])
        }) || deltas
            .mover_channel
            .is_some_and(|channel| channel.cell_has_entries(cell))
    };
    let mut bricks = Vec::with_capacity(levels.len());
    for z in 0..affinity_dimensions[2] as usize {
        for y in 0..affinity_dimensions[1] as usize {
            for x in 0..affinity_dimensions[0] as usize {
                let cell = brick_index(x, y, z, affinity_dimensions);
                let mut mask = [false; 64];
                for (local, valid) in mask.iter_mut().enumerate() {
                    let (lx, ly, lz) = local_xyz(local);
                    let (px, py, pz) = (x * 4 + lx, y * 4 + ly, z * 4 + lz);
                    if px < dimensions[0] as usize
                        && py < dimensions[1] as usize
                        && pz < dimensions[2] as usize
                    {
                        *valid = validity[probe_index(px, py, pz, dimensions)];
                    }
                }
                bricks.push(crate::sh_hierarchy::BrickInput {
                    level: levels[cell],
                    participates: mask.iter().any(|&valid| valid),
                    partial: brick_is_partial(x, y, z, dimensions),
                    protected: brick_intersects_protection(
                        x,
                        y,
                        z,
                        dimensions,
                        base.grid_origin,
                        base.cell_size,
                        protect_aabbs,
                    ),
                    has_delta_entry: has_delta_entry(cell),
                    stored_tiles: [
                        postretro_level_format::sh_reconstruct::stored_tiles(Level::L0, &mask)
                            as u32,
                        postretro_level_format::sh_reconstruct::stored_tiles(Level::L1, &mask)
                            as u32,
                        postretro_level_format::sh_reconstruct::stored_tiles(Level::L2, &mask)
                            as u32,
                    ],
                });
            }
        }
    }
    let projection = crate::sh_hierarchy::project(
        affinity_dimensions,
        &bricks,
        forced_scale,
        |origin, scale, level| crate::sh_hierarchy::NodeEvaluation {
            passes: level != Level::L0
                && (level != Level::L1
                    || node_has_valid_corner(origin, scale, dimensions, &validity)),
            ..Default::default()
        },
    )?;
    for (level, assignment) in levels.iter_mut().zip(&projection.assignments) {
        *level = assignment.level;
    }
    Ok(ForcedScaleClassification {
        scales: projection
            .assignments
            .iter()
            .map(|assignment| assignment.scale)
            .collect(),
        blocks: projection.blocks,
    })
}

fn brick_intersects_protection(
    brick_x: usize,
    brick_y: usize,
    brick_z: usize,
    dimensions: [u32; 3],
    grid_origin: [f32; 3],
    cell_size: [f32; 3],
    protect_aabbs: &[[f32; 6]],
) -> bool {
    let max = [
        ((brick_x + 1) * 4 - 1).min(dimensions[0] as usize - 1),
        ((brick_y + 1) * 4 - 1).min(dimensions[1] as usize - 1),
        ((brick_z + 1) * 4 - 1).min(dimensions[2] as usize - 1),
    ];
    let min = [brick_x * 4, brick_y * 4, brick_z * 4];
    protect_aabbs.iter().any(|aabb| {
        (0..3).all(|axis| {
            grid_origin[axis] + min[axis] as f32 * cell_size[axis] <= aabb[axis + 3]
                && grid_origin[axis] + max[axis] as f32 * cell_size[axis] >= aabb[axis]
        })
    })
}

fn smooth_forced_pair(
    levels: &mut [Level],
    participating: &[bool],
    l1_eligible: &[bool],
    a: usize,
    b: usize,
) -> bool {
    if !participating[a] || !participating[b] {
        return false;
    }
    let (a_level, b_level) = (levels[a].to_u8(), levels[b].to_u8());
    if a_level.abs_diff(b_level) < 2 {
        return false;
    }
    let coarse = if a_level > b_level { a } else { b };
    levels[coarse] = match levels[coarse] {
        Level::L2 if l1_eligible[coarse] => Level::L1,
        Level::L2 | Level::L1 | Level::L0 => Level::L0,
    };
    true
}

/// Count direct ceiling constraints per section for the final bake summary.
/// `levels` must be the source's candidate array before its ceiling is applied;
/// this keeps the attribution meaningful for both the adaptive classifier and
/// the compiler-only forced-level path.
pub(crate) fn delta_pin_counts(
    levels: &[Level],
    grid_dimensions: [u32; 3],
    deltas: DeltaSectionsRef<'_>,
) -> Result<[u64; 4], String> {
    let affinity_dimensions = grid_dimensions.map(|dimension| dimension.div_ceil(4));
    if levels.len() != checked_probe_count(affinity_dimensions)? {
        return Err("base SH delta pin attribution does not match the affinity grid".to_string());
    }
    let candidates: Vec<u8> = levels.iter().map(|level| level.to_u8()).collect();
    Ok([
        count_delta_pins(
            &candidates,
            affinity_dimensions,
            deltas.indirect.map(|section| {
                (
                    section.affinity_dims,
                    section.affinity_offsets.as_slice(),
                    section.cell_levels.as_slice(),
                )
            }),
        ),
        count_delta_pins(
            &candidates,
            affinity_dimensions,
            deltas.direct.map(|section| {
                (
                    section.affinity_dims,
                    section.affinity_offsets.as_slice(),
                    section.cell_levels.as_slice(),
                )
            }),
        ),
        count_delta_pins(
            &candidates,
            affinity_dimensions,
            deltas.anim_direct.map(|section| {
                (
                    section.affinity_dims,
                    section.affinity_offsets.as_slice(),
                    section.cell_levels.as_slice(),
                )
            }),
        ),
        // Every listed id-57 cell composes at L0.
        deltas.mover_channel.map_or(0, |channel| {
            channel
                .listed_cells()
                .filter(|&cell| {
                    candidates
                        .get(cell)
                        .is_some_and(|&candidate| candidate > Level::L0.to_u8())
                })
                .count() as u64
        }),
    ])
}

/// Count mapper/CLI protection demotions for the bake summary before the
/// protection phase changes the level array.
pub(crate) fn protection_pin_count(
    levels: &[Level],
    base: &OctahedralShVolumeSection,
    protect_aabbs: &[[f32; 6]],
) -> Result<u64, String> {
    let dimensions = base.grid_dimensions;
    let affinity_dimensions = dimensions.map(|dimension| dimension.div_ceil(4));
    if levels.len() != checked_probe_count(affinity_dimensions)? {
        return Err("base SH protection attribution does not match the affinity grid".to_string());
    }
    let (ax, ay, az) = (
        affinity_dimensions[0] as usize,
        affinity_dimensions[1] as usize,
        affinity_dimensions[2] as usize,
    );
    let mut pins = 0u64;
    for z in 0..az {
        for y in 0..ay {
            for x in 0..ax {
                let brick = brick_index(x, y, z, affinity_dimensions);
                if levels[brick] != Level::L0
                    && brick_intersects_protection(
                        x,
                        y,
                        z,
                        dimensions,
                        base.grid_origin,
                        base.cell_size,
                        protect_aabbs,
                    )
                {
                    pins += 1;
                }
            }
        }
    }
    Ok(pins)
}

fn apply_delta_ceiling(
    ceilings: &mut [Level],
    expected_dimensions: [u32; 3],
    section: Option<([u32; 3], &[u32], &[u8])>,
    label: &str,
) -> Result<(), String> {
    let Some((dimensions, offsets, levels)) = section else {
        return Ok(());
    };
    if dimensions != expected_dimensions {
        return Ok(());
    }
    if offsets.len() != ceilings.len() + 1 || levels.len() != ceilings.len() {
        return Err(format!(
            "{label} delta metadata does not match base affinity grid {expected_dimensions:?}"
        ));
    }
    for cell in 0..ceilings.len() {
        if offsets[cell + 1] <= offsets[cell] {
            continue;
        }
        let level = Level::from_u8(levels[cell]).ok_or_else(|| {
            format!(
                "{label} delta has invalid cell level {} at cell {cell}",
                levels[cell]
            )
        })?;
        if level.to_u8() < ceilings[cell].to_u8() {
            ceilings[cell] = level;
        }
    }
    Ok(())
}

fn count_delta_pins(
    candidates: &[u8],
    expected_dimensions: [u32; 3],
    section: Option<([u32; 3], &[u32], &[u8])>,
) -> u64 {
    let Some((dimensions, offsets, levels)) = section else {
        return 0;
    };
    if dimensions != expected_dimensions
        || offsets.len() != candidates.len() + 1
        || levels.len() != candidates.len()
    {
        return 0;
    }
    candidates
        .iter()
        .enumerate()
        .filter(|&(cell, candidate)| offsets[cell + 1] > offsets[cell] && *candidate > levels[cell])
        .count() as u64
}

/// Repack the indirect bake's legacy valid-probe-order lossless intermediate
/// into the v11 node-aware stored set. The grouped bake cache remains upstream:
/// this is deliberately invoked only after cold and warm assembly converge.
#[cfg(test)]
pub(crate) fn pack_indirect_section(
    section: OctahedralShVolumeSection,
    forced_level: Option<Level>,
) -> Result<(OctahedralShVolumeSection, DensityPackStats), String> {
    let validity: Vec<bool> = section
        .probes
        .iter()
        .map(|probe| probe.validity != 0)
        .collect();
    let levels = force_levels(section.grid_dimensions, &validity, forced_level)?;
    let scales = vec![0; levels.len()];
    pack_indirect_section_with_levels(section, &levels, &scales)
}

/// Repack the dense RGBA16F base bake using a final, already-representable and
/// delta-clamped per-brick level array. This is deliberately separate from the
/// legacy force-level wrapper above: the pipeline selects these levels after all
/// delta classifiers and the runtime-safe envelope have settled.
pub(crate) fn pack_indirect_section_with_levels(
    mut section: OctahedralShVolumeSection,
    levels: &[Level],
    scales: &[u8],
) -> Result<(OctahedralShVolumeSection, DensityPackStats), String> {
    require_rgba16f(section.irradiance_format, "indirect")?;
    let validity: Vec<bool> = section
        .probes
        .iter()
        .map(|probe| probe.validity != 0)
        .collect();
    let affinity_dimensions = section
        .grid_dimensions
        .map(|dimension| dimension.div_ceil(4));
    if levels.len() != checked_probe_count(affinity_dimensions)? || scales.len() != levels.len() {
        return Err(
            "SH density final level/scale count does not match the affinity grid".to_string(),
        );
    }
    let source_tiles = decode_indirect_intermediate_tiles(&section, &validity)?;
    stamp_assignments(&mut section, levels, scales)?;
    let (tiles, prefix) = stored_tiles(
        section.grid_dimensions,
        &validity,
        levels,
        scales,
        &source_tiles,
    )?;
    let layout = stored_layout(prefix.total_stored_tiles, section.tile_dimension)?;
    section.atlas_dimensions = [layout.atlas_width, layout.atlas_height];
    section.layer_count = layout.layer_count;
    section.tiles_per_layer = layout.tiles_per_layer;
    section.atlas_tiles_per_row = layout.atlas_tiles_per_row;
    section.irradiance_format = IRRADIANCE_FORMAT_RGBA16F;
    section.compact_atlas = pack_tiles_into_atlas(&tiles, layout, section.tile_dimension);

    Ok((
        section,
        DensityPackStats::from_assignments(levels, scales, affinity_dimensions, &prefix),
    ))
}

/// Repack direct SH from its dense cacheable intermediate using the exact stored
/// slots and levels already emitted by id 34. Direct has no validity metadata of
/// its own, so id 34 remains the sole membership source.
pub(crate) fn pack_direct_section(
    mut section: DirectShVolumeSection,
    base: &OctahedralShVolumeSection,
) -> Result<DirectShVolumeSection, String> {
    require_rgba16f(section.irradiance_format, "direct")?;
    if section.grid_dimensions != base.grid_dimensions
        || section.tile_dimension != base.tile_dimension
        || section.tile_border != base.tile_border
    {
        return Err(format!(
            "direct SH dense intermediate does not match id 34 grid/tile geometry: direct grid {:?}, tile {}/{}; base grid {:?}, tile {}/{}",
            section.grid_dimensions,
            section.tile_dimension,
            section.tile_border,
            base.grid_dimensions,
            base.tile_dimension,
            base.tile_border,
        ));
    }

    let validity: Vec<bool> = base
        .probes
        .iter()
        .map(|probe| probe.validity != 0)
        .collect();
    let levels = levels_from_base(base)?;
    let scales = scales_from_base(base)?;
    let source_tiles = decode_dense_tiles(&section, &validity)?;
    let (tiles, prefix) = stored_tiles(
        section.grid_dimensions,
        &validity,
        &levels,
        &scales,
        &source_tiles,
    )?;
    let layout = stored_layout(prefix.total_stored_tiles, section.tile_dimension)?;
    section.atlas_dimensions = [layout.atlas_width, layout.atlas_height];
    section.layer_count = layout.layer_count;
    section.tiles_per_layer = layout.tiles_per_layer;
    section.atlas_tiles_per_row = layout.atlas_tiles_per_row;
    section.irradiance_format = IRRADIANCE_FORMAT_RGBA16F;
    section.atlas = pack_tiles_into_atlas(&tiles, layout, section.tile_dimension);
    Ok(section)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DensityPackStats {
    pub(crate) brick_levels: [u32; 3],
    pub(crate) node_histogram: [[u32; 3]; 4],
    pub(crate) stored_tiles: u32,
}

impl DensityPackStats {
    fn from_assignments(
        levels: &[Level],
        scales: &[u8],
        affinity_dimensions: [u32; 3],
        prefix: &postretro_level_format::sh_reconstruct::StoredBrickPrefixSum,
    ) -> Self {
        let mut brick_levels = [0; 3];
        let mut node_histogram = [[0; 3]; 4];
        for level in levels {
            brick_levels[level.to_u8() as usize] += 1;
        }
        for z in 0..affinity_dimensions[2] as usize {
            for y in 0..affinity_dimensions[1] as usize {
                for x in 0..affinity_dimensions[0] as usize {
                    let brick = brick_index(x, y, z, affinity_dimensions);
                    let scale = scales[brick];
                    let edge = 1usize << scale;
                    if x % edge == 0
                        && y % edge == 0
                        && z % edge == 0
                        && prefix.bricks[brick].stored_tile_count > 0
                    {
                        node_histogram[scale as usize][levels[brick].to_u8() as usize] += 1;
                    }
                }
            }
        }
        Self {
            brick_levels,
            node_histogram,
            stored_tiles: prefix.total_stored_tiles,
        }
    }
}

pub(crate) fn log_density_summary(
    stats: DensityPackStats,
    classification: &DensityClassification,
    indirect_section_bytes: usize,
    direct_section_bytes: Option<usize>,
    irradiance_format: u32,
) {
    log::info!(
        "[Compiler] SH base-density summary: L0/L1/L2 bricks {}/{}/{}, stored tiles {}, delta pins id27/id41/id45/id57 {}/{}/{}/{}, protection pins {}, id34 {} bytes, id35 {}, format tag {}",
        stats.brick_levels[0],
        stats.brick_levels[1],
        stats.brick_levels[2],
        stats.stored_tiles,
        classification.delta_pins[0],
        classification.delta_pins[1],
        classification.delta_pins[2],
        classification.delta_pins[3],
        classification.protection_pins,
        indirect_section_bytes,
        direct_section_bytes
            .map(|bytes| format!("{bytes} bytes"))
            .unwrap_or_else(|| "absent".to_owned()),
        irradiance_format,
    );
    for (scale, levels) in stats.node_histogram.iter().enumerate() {
        log::info!(
            "[Compiler] SH base-density nodes scale {scale}: L0/L1/L2 {}/{}/{}",
            levels[0],
            levels[1],
            levels[2]
        );
    }
    log::info!(
        "[Compiler] SH base-density hierarchy pins: delta {}, protection {}, partial {}, shape {}, gate {}",
        classification.hierarchy_blocks.delta,
        classification.hierarchy_blocks.protection,
        classification.hierarchy_blocks.partial,
        classification.hierarchy_blocks.member_shape,
        classification.hierarchy_blocks.gate,
    );
}

fn require_rgba16f(format: u32, label: &str) -> Result<(), String> {
    if format == IRRADIANCE_FORMAT_RGBA16F {
        Ok(())
    } else {
        Err(format!(
            "cannot density-pack {label} SH after its at-rest encoding (format tag {format})"
        ))
    }
}

fn checked_probe_count(dimensions: [u32; 3]) -> Result<usize, String> {
    dimensions
        .iter()
        .try_fold(1usize, |count, &dimension| {
            count.checked_mul(dimension as usize)
        })
        .ok_or_else(|| format!("SH density grid dimensions {dimensions:?} overflow usize"))
}

fn brick_index(x: usize, y: usize, z: usize, affinity_dimensions: [u32; 3]) -> usize {
    x + y * affinity_dimensions[0] as usize
        + z * affinity_dimensions[0] as usize * affinity_dimensions[1] as usize
}

fn brick_is_partial(x: usize, y: usize, z: usize, dimensions: [u32; 3]) -> bool {
    (x + 1) * 4 > dimensions[0] as usize
        || (y + 1) * 4 > dimensions[1] as usize
        || (z + 1) * 4 > dimensions[2] as usize
}

fn probe_index(x: usize, y: usize, z: usize, dimensions: [u32; 3]) -> usize {
    x + y * dimensions[0] as usize + z * dimensions[0] as usize * dimensions[1] as usize
}

fn brick_has_valid_corner(
    brick_x: usize,
    brick_y: usize,
    brick_z: usize,
    dimensions: [u32; 3],
    validity: &[bool],
) -> bool {
    corner_locals().into_iter().any(|local| {
        let local_x = local % 4;
        let local_y = (local / 4) % 4;
        let local_z = local / 16;
        let x = brick_x * 4 + local_x;
        let y = brick_y * 4 + local_y;
        let z = brick_z * 4 + local_z;
        if x >= dimensions[0] as usize || y >= dimensions[1] as usize || z >= dimensions[2] as usize
        {
            return false;
        }
        let index = probe_index(x, y, z, dimensions);
        validity[index]
    })
}

fn node_has_valid_corner(
    brick_origin: [u32; 3],
    scale: u8,
    dimensions: [u32; 3],
    validity: &[bool],
) -> bool {
    let probe_origin = brick_origin.map(|axis| axis * 4);
    (0..8).any(|corner| {
        let coord = node_corner_coord(probe_origin, scale, corner)
            .expect("forced hierarchy scale was range-checked")
            .map(|axis| axis as usize);
        coord
            .iter()
            .zip(dimensions)
            .all(|(&axis, dimension)| axis < dimension as usize)
            && validity[probe_index(coord[0], coord[1], coord[2], dimensions)]
    })
}

fn brick_has_any_valid(
    brick_x: usize,
    brick_y: usize,
    brick_z: usize,
    dimensions: [u32; 3],
    validity: &[bool],
) -> bool {
    for local_z in 0..4 {
        for local_y in 0..4 {
            for local_x in 0..4 {
                let (x, y, z) = (
                    brick_x * 4 + local_x,
                    brick_y * 4 + local_y,
                    brick_z * 4 + local_z,
                );
                if x < dimensions[0] as usize
                    && y < dimensions[1] as usize
                    && z < dimensions[2] as usize
                    && validity[probe_index(x, y, z, dimensions)]
                {
                    return true;
                }
            }
        }
    }
    false
}

fn stamp_assignments(
    section: &mut OctahedralShVolumeSection,
    levels: &[Level],
    scales: &[u8],
) -> Result<(), String> {
    let affinity_dimensions = section
        .grid_dimensions
        .map(|dimension| dimension.div_ceil(4));
    if levels.len() != checked_probe_count(affinity_dimensions)? || scales.len() != levels.len() {
        return Err("SH density level/scale count does not match the affinity grid".to_string());
    }
    for z in 0..section.grid_dimensions[2] as usize {
        for y in 0..section.grid_dimensions[1] as usize {
            for x in 0..section.grid_dimensions[0] as usize {
                let brick = brick_index(x / 4, y / 4, z / 4, affinity_dimensions);
                let probe = &mut section.probes[probe_index(x, y, z, section.grid_dimensions)];
                probe.density_level = levels[brick].to_u8();
                probe.node_scale = scales[brick];
            }
        }
    }
    Ok(())
}

fn scales_from_base(base: &OctahedralShVolumeSection) -> Result<Vec<u8>, String> {
    let affinity_dimensions = base.grid_dimensions.map(|dimension| dimension.div_ceil(4));
    let mut scales = Vec::with_capacity(checked_probe_count(affinity_dimensions)?);
    for brick_z in 0..affinity_dimensions[2] as usize {
        for brick_y in 0..affinity_dimensions[1] as usize {
            for brick_x in 0..affinity_dimensions[0] as usize {
                let index =
                    probe_index(brick_x * 4, brick_y * 4, brick_z * 4, base.grid_dimensions);
                scales.push(base.probes[index].node_scale);
            }
        }
    }
    Ok(scales)
}

fn levels_from_base(base: &OctahedralShVolumeSection) -> Result<Vec<Level>, String> {
    let affinity_dimensions = base.grid_dimensions.map(|dimension| dimension.div_ceil(4));
    let mut levels = Vec::with_capacity(checked_probe_count(affinity_dimensions)?);
    for brick_z in 0..affinity_dimensions[2] as usize {
        for brick_y in 0..affinity_dimensions[1] as usize {
            for brick_x in 0..affinity_dimensions[0] as usize {
                let index =
                    probe_index(brick_x * 4, brick_y * 4, brick_z * 4, base.grid_dimensions);
                let level = Level::from_u8(base.probes[index].density_level).ok_or_else(|| {
                    format!(
                        "id 34 base metadata has invalid density level {} in brick {brick_x},{brick_y},{brick_z}",
                        base.probes[index].density_level
                    )
                })?;
                levels.push(level);
            }
        }
    }
    Ok(levels)
}

fn decode_indirect_intermediate_tiles(
    section: &OctahedralShVolumeSection,
    validity: &[bool],
) -> Result<Vec<Option<PackedTile>>, String> {
    let mut tiles = vec![None; section.probes.len()];
    let mut valid_rank = 0usize;
    for (probe, &is_valid) in validity.iter().enumerate() {
        if !is_valid {
            continue;
        }
        tiles[probe] = Some(read_tile(
            &section.compact_atlas,
            section.atlas_dimensions,
            section.layer_count,
            section.tiles_per_layer,
            section.atlas_tiles_per_row,
            section.tile_dimension,
            valid_rank,
        )?);
        valid_rank += 1;
    }
    Ok(tiles)
}

fn decode_dense_tiles(
    section: &DirectShVolumeSection,
    validity: &[bool],
) -> Result<Vec<Option<PackedTile>>, String> {
    let mut tiles = vec![None; validity.len()];
    for (probe, &is_valid) in validity.iter().enumerate() {
        if is_valid {
            tiles[probe] = Some(read_tile(
                &section.atlas,
                section.atlas_dimensions,
                section.layer_count,
                section.tiles_per_layer,
                section.atlas_tiles_per_row,
                section.tile_dimension,
                probe,
            )?);
        }
    }
    Ok(tiles)
}

fn read_tile(
    bytes: &[u8],
    atlas_dimensions: [u32; 2],
    layer_count: u32,
    tiles_per_layer: u32,
    atlas_tiles_per_row: u32,
    tile_dimension: u32,
    slot: usize,
) -> Result<PackedTile, String> {
    let width = atlas_dimensions[0] as usize;
    let height = atlas_dimensions[1] as usize;
    let layer_texels = width
        .checked_mul(height)
        .ok_or_else(|| "SH density atlas dimensions overflow".to_string())?;
    let expected_len = layer_texels
        .checked_mul(layer_count as usize)
        .and_then(|texels| texels.checked_mul(8))
        .ok_or_else(|| "SH density atlas byte length overflows".to_string())?;
    if bytes.len() != expected_len {
        return Err(format!(
            "SH density source atlas has {} bytes, expected {expected_len} from its declared geometry",
            bytes.len()
        ));
    }
    let [layer, tile_x, tile_y] =
        irradiance_array_tile_location(slot, tiles_per_layer, atlas_tiles_per_row);
    if layer >= layer_count {
        return Err(format!(
            "SH density source slot {slot} is outside its atlas"
        ));
    }
    let mut tile = Vec::with_capacity((tile_dimension * tile_dimension) as usize);
    for y in 0..tile_dimension as usize {
        for x in 0..tile_dimension as usize {
            let texel = layer as usize * layer_texels
                + (tile_y as usize * tile_dimension as usize + y) * width
                + tile_x as usize * tile_dimension as usize
                + x;
            let byte = texel * 8;
            tile.push(OctahedralAtlasTexel {
                rgba: [
                    u16::from_le_bytes([bytes[byte], bytes[byte + 1]]),
                    u16::from_le_bytes([bytes[byte + 2], bytes[byte + 3]]),
                    u16::from_le_bytes([bytes[byte + 4], bytes[byte + 5]]),
                    u16::from_le_bytes([bytes[byte + 6], bytes[byte + 7]]),
                ],
            });
        }
    }
    Ok(tile)
}

fn stored_tiles(
    dimensions: [u32; 3],
    validity: &[bool],
    levels: &[Level],
    scales: &[u8],
    source_tiles: &[Option<PackedTile>],
) -> Result<
    (
        Vec<PackedTile>,
        postretro_level_format::sh_reconstruct::StoredBrickPrefixSum,
    ),
    String,
> {
    let prefix = stored_node_prefix_sum(dimensions, levels, scales, validity).ok_or_else(|| {
        "SH density stored-set prefix sum rejected its metadata shape".to_string()
    })?;
    if source_tiles.len() != validity.len() {
        return Err("SH density source tile count does not match validity metadata".to_string());
    }
    let tile_texels = source_tiles
        .iter()
        .flatten()
        .next()
        .map(Vec::len)
        .unwrap_or_else(|| (6 * 6) as usize);
    let mut output = Vec::with_capacity(prefix.total_stored_tiles as usize);
    for brick_z in 0..prefix.affinity_dimensions[2] as usize {
        for brick_y in 0..prefix.affinity_dimensions[1] as usize {
            for brick_x in 0..prefix.affinity_dimensions[0] as usize {
                let brick = brick_index(brick_x, brick_y, brick_z, prefix.affinity_dimensions);
                if scales[brick] > 0 {
                    if prefix.bricks[brick].stored_tile_count == 0 {
                        continue;
                    }
                    let probe_origin = [brick_x * 4, brick_y * 4, brick_z * 4];
                    let probe_edge = node_probe_edge(scales[brick])
                        .expect("stored-set prefix validated the node scale")
                        as usize;
                    match levels[brick] {
                        Level::L0 => {
                            return Err("SH density cannot pack a scaled L0 node".to_string());
                        }
                        Level::L1 => {
                            for corner in 0..8 {
                                let coord = node_corner_coord(
                                    probe_origin.map(|axis| axis as u32),
                                    scales[brick],
                                    corner,
                                )
                                .expect("stored-set prefix validated the L1 node corner")
                                .map(|axis| axis as usize);
                                let probe = probe_index(coord[0], coord[1], coord[2], dimensions);
                                output.push(source_tiles[probe].clone().unwrap_or_else(|| {
                                    vec![OctahedralAtlasTexel::default(); tile_texels]
                                }));
                            }
                        }
                        Level::L2 => output.push(node_mean_tile(
                            probe_origin,
                            probe_edge,
                            dimensions,
                            validity,
                            source_tiles,
                            tile_texels,
                        )?),
                    }
                    continue;
                }
                let (mask, brick_tiles) = brick_tiles(
                    brick_x,
                    brick_y,
                    brick_z,
                    dimensions,
                    validity,
                    source_tiles,
                );
                for stored in stored_tile_set(levels[brick], mask) {
                    match stored {
                        StoredTile::Probe(local) => {
                            output.push(brick_tiles[local].clone().unwrap_or_else(|| {
                                vec![OctahedralAtlasTexel::default(); tile_texels]
                            }));
                        }
                        StoredTile::BrickMean => {
                            output.push(l2_mean_tile(&brick_tiles, tile_texels)?)
                        }
                    }
                }
            }
        }
    }
    if output.len() != prefix.total_stored_tiles as usize {
        return Err("SH density packing disagreed with the stored-set prefix sum".to_string());
    }
    Ok((output, prefix))
}

fn node_mean_tile(
    origin: [usize; 3],
    edge: usize,
    dimensions: [u32; 3],
    validity: &[bool],
    source_tiles: &[Option<PackedTile>],
    tile_texels: usize,
) -> Result<PackedTile, String> {
    let mut sums = vec![[0.0f32; 3]; tile_texels];
    let mut count = 0u32;
    for z in origin[2]..origin[2] + edge {
        for y in origin[1]..origin[1] + edge {
            for x in origin[0]..origin[0] + edge {
                let probe = probe_index(x, y, z, dimensions);
                if !validity[probe] {
                    continue;
                }
                let tile = source_tiles[probe].as_ref().ok_or_else(|| {
                    "valid SH node probe is missing its dense source tile".to_string()
                })?;
                for (sum, texel) in sums.iter_mut().zip(tile) {
                    sum[0] += f16_bits_to_f32(texel.rgba[0]);
                    sum[1] += f16_bits_to_f32(texel.rgba[1]);
                    sum[2] += f16_bits_to_f32(texel.rgba[2]);
                }
                count += 1;
            }
        }
    }
    if count == 0 {
        return Err("L2 stored tile requested for an all-invalid node".to_string());
    }
    Ok(sums
        .into_iter()
        .map(|sum| OctahedralAtlasTexel {
            rgba: [
                f32_to_f16_bits(sum[0] / count as f32),
                f32_to_f16_bits(sum[1] / count as f32),
                f32_to_f16_bits(sum[2] / count as f32),
                f32_to_f16_bits(1.0),
            ],
        })
        .collect())
}

fn brick_tiles(
    brick_x: usize,
    brick_y: usize,
    brick_z: usize,
    dimensions: [u32; 3],
    validity: &[bool],
    source_tiles: &[Option<PackedTile>],
) -> (u64, [Option<PackedTile>; 64]) {
    let mut mask = 0u64;
    let tiles = std::array::from_fn(|local| {
        let local_x = local % 4;
        let local_y = (local / 4) % 4;
        let local_z = local / 16;
        let x = brick_x * 4 + local_x;
        let y = brick_y * 4 + local_y;
        let z = brick_z * 4 + local_z;
        if x >= dimensions[0] as usize || y >= dimensions[1] as usize || z >= dimensions[2] as usize
        {
            return None;
        }
        let probe = probe_index(x, y, z, dimensions);
        if validity[probe] {
            mask |= 1u64 << local;
            source_tiles[probe].clone()
        } else {
            None
        }
    });
    (mask, tiles)
}

fn l2_mean_tile(
    tiles: &[Option<PackedTile>; 64],
    tile_texels: usize,
) -> Result<PackedTile, String> {
    let rgb_tiles = std::array::from_fn(|local| {
        tiles[local].as_ref().map(|tile| {
            tile.iter()
                .map(|texel| {
                    glam::Vec3::new(
                        f16_bits_to_f32(texel.rgba[0]),
                        f16_bits_to_f32(texel.rgba[1]),
                        f16_bits_to_f32(texel.rgba[2]),
                    )
                })
                .collect()
        })
    });
    let mean = reconstruct_l2_tile(&rgb_tiles, tile_texels)
        .ok_or_else(|| "L2 stored tile requested for an all-invalid brick".to_string())?;
    Ok(mean
        .into_iter()
        .map(|rgb| OctahedralAtlasTexel {
            rgba: [
                f32_to_f16_bits(rgb.x),
                f32_to_f16_bits(rgb.y),
                f32_to_f16_bits(rgb.z),
                f32_to_f16_bits(1.0),
            ],
        })
        .collect())
}

fn f16_bits_to_f32(bits: u16) -> f32 {
    let sign = (bits >> 15) & 0x1;
    let exp = (bits >> 10) & 0x1f;
    let mantissa = bits & 0x3ff;
    let value = if exp == 0 {
        mantissa as f32 * 2.0f32.powi(-24)
    } else if exp == 0x1f {
        if mantissa == 0 {
            f32::INFINITY
        } else {
            f32::NAN
        }
    } else {
        (1.0 + mantissa as f32 / 1024.0) * 2.0f32.powi(exp as i32 - 15)
    };
    if sign == 1 { -value } else { value }
}

fn stored_layout(
    tile_count: u32,
    tile_dimension: u32,
) -> Result<IrradianceAtlasArrayLayout, String> {
    irradiance_atlas_array_layout([tile_count, 1, 1], tile_dimension, MAX_SH_ATLAS_DIMENSION)
        .ok_or_else(|| format!("SH density stored atlas cannot fit {tile_count} tile(s)"))
}

fn pack_tiles_into_atlas(
    tiles: &[PackedTile],
    layout: IrradianceAtlasArrayLayout,
    tile_dimension: u32,
) -> Vec<u8> {
    let width = layout.atlas_width as usize;
    let layer_texels = width * layout.atlas_height as usize;
    let mut atlas =
        vec![OctahedralAtlasTexel::default(); layer_texels * layout.layer_count as usize];
    for (slot, tile) in tiles.iter().enumerate() {
        let [layer, tile_x, tile_y] = irradiance_array_tile_location(
            slot,
            layout.tiles_per_layer,
            layout.atlas_tiles_per_row,
        );
        for y in 0..tile_dimension as usize {
            for x in 0..tile_dimension as usize {
                let destination = layer as usize * layer_texels
                    + (tile_y as usize * tile_dimension as usize + y) * width
                    + tile_x as usize * tile_dimension as usize
                    + x;
                atlas[destination] = tile[y * tile_dimension as usize + x];
            }
        }
    }
    let mut bytes = Vec::with_capacity(atlas.len() * 8);
    for texel in atlas {
        for channel in texel.rgba {
            bytes.extend_from_slice(&channel.to_le_bytes());
        }
    }
    bytes
}

#[cfg(test)]
mod tests;
