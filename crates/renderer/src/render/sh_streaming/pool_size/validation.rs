//! Device-limit checks on the storage a streamed level binds whatever size its
//! pools take.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use postretro_level_format::sh_pool_size::{ShPoolLimits, affinity_cell_count};
use postretro_level_loader::{ShStreamBaseMetadata, ShStreamSourceMetadata};

use super::ShResidencyDrainError;

pub(super) fn validate_fixed_storage_bindings(
    base: &ShStreamBaseMetadata,
    sources: &ShStreamSourceMetadata,
    limits: &ShPoolLimits,
) -> Result<(), ShResidencyDrainError> {
    let indirection_bytes = u64::try_from(base.probes.len())
        .map_err(|_| ShResidencyDrainError::SlotOverflow)?
        .checked_mul(4)
        .ok_or(ShResidencyDrainError::SlotOverflow)?
        .max(4);
    limits.check_storage(indirection_bytes, "streamed SH compose indirection")?;

    if sources.indirect_delta.is_none() {
        validate_absent_sparse_carrier(base, limits, true)?;
    }
    if sources.animated_direct_delta.is_some() && sources.direct_delta.is_none() {
        validate_absent_sparse_carrier(base, limits, false)?;
    }
    Ok(())
}

fn validate_absent_sparse_carrier(
    base: &ShStreamBaseMetadata,
    limits: &ShPoolLimits,
    has_descriptor_indices: bool,
) -> Result<(), ShResidencyDrainError> {
    let cells = u64::from(affinity_cell_count(
        base.grid_dimensions.map(|axis| axis.div_ceil(4)),
    )?);
    limits.check_storage(4, "streamed sparse absent entry pool")?;
    limits.check_storage(4, "streamed sparse absent delta tile pool")?;
    limits.check_storage(
        cells.max(1) * 8,
        "streamed sparse absent CSR row-pair table",
    )?;
    limits.check_storage(
        (cells * 3 + 1) * 4,
        "streamed sparse absent compaction table",
    )?;
    if has_descriptor_indices {
        limits.check_storage(4, "streamed sparse absent descriptor index table")?;
    }
    Ok(())
}
