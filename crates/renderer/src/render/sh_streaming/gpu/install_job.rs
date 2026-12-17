//! An install's build on the stream thread: the targets its request names,
//! and its payload parsed, packed and staged into one batch.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Write stream)

use std::collections::BTreeMap;

use super::indirect::{IndirectSparseTargets, write_indirect_sparse_rows};
use super::upload::{pack_word_request, write_isolated_tiles};
use super::*;
use crate::render::mover_channel::{MoverChannelResources, stage_cell_writes};
use crate::render::sh_streaming::direct_compose::{DirectSparseTargets, write_direct_sparse_rows};
use crate::render::sh_streaming::install::isolated_atlas;
use crate::render::sh_streaming::requests::{InstallRequest, WordRequest};
use crate::render::sh_streaming::{
    ANIMATED_DIRECT_DELTA_ID, DIRECT_BASE_ID, DIRECT_DELTA_ID, INDIRECT_BASE_ID, INDIRECT_DELTA_ID,
    ParsedSparseRow, SPARSE_ROWS_BLOCK, parse_sparse_rows,
};

/// The handles an install request's writes resolve to, taken when it is
/// sent: the generation it was placed in.
pub(in crate::render::sh_streaming) struct ShInstallTargets {
    shape: AtlasShape,
    base: (GpuTexture, wgpu::TextureFormat),
    direct_base: Option<(GpuTexture, wgpu::TextureFormat)>,
    indirect_rows: IndirectSparseTargets,
    direct_rows: Vec<(u32, DirectSparseTargets)>,
    compose_indirection: GpuBuffer,
    mover_tables: [GpuBuffer; 2],
    grid: [u32; 3],
}

impl StreamingGpuPools {
    /// The current generation's targets for an install request.
    pub(in crate::render::sh_streaming) fn install_targets(
        &self,
        mover_channel: &MoverChannelResources,
        grid: [u32; 3],
    ) -> Result<std::sync::Arc<ShInstallTargets>, ShResidencyDrainError> {
        let direct_base = match (&self.direct_base, self.direct_format) {
            (Some(texture), Some(format)) => Some((texture.clone(), format)),
            _ => None,
        };
        Ok(std::sync::Arc::new(ShInstallTargets {
            shape: self.shape,
            base: (self.base.clone(), self.base_format),
            direct_base,
            indirect_rows: self.indirect_sparse_targets()?,
            direct_rows: [DIRECT_DELTA_SECTION, ANIMATED_DIRECT_DELTA_SECTION]
                .into_iter()
                .filter_map(|section| {
                    self.direct_sparse_targets(section)
                        .map(|targets| (section, targets))
                })
                .collect(),
            compose_indirection: self.compose_indirection.clone(),
            mover_tables: mover_channel.table_buffers(),
            grid,
        }))
    }
}

/// Stage `request` into `uploads`, in the order a frame-packed install
/// staged it: every node's tiles across both atlases, the sparse rows of each
/// family, the mover cells' payloads, then the naming writes (row pairs,
/// compose words, mover bases) in the last slice. Every check that can refuse
/// the cluster ran at its placement; a failure here is the build's, and fatal.
pub(in crate::render::sh_streaming) fn write_install(
    uploads: &mut StagedUploads,
    request: &InstallRequest,
    targets: &ShInstallTargets,
) -> Result<(), ShResidencyDrainError> {
    let chunk = &request.chunk;
    let cluster_id = chunk.cluster_id;
    if !request.local_slots.is_empty() {
        let mut atlases = Vec::with_capacity(2);
        let indirect = isolated_atlas(chunk, INDIRECT_BASE_ID).ok_or(
            ShResidencyDrainError::MalformedChunk {
                cluster_id,
                reason: "chunk has no id-34 isolated atlas",
            },
        )?;
        atlases.push((
            &*targets.base.0,
            targets.base.1,
            chunk.block_bytes(indirect),
        ));
        if let Some(direct) = isolated_atlas(chunk, DIRECT_BASE_ID) {
            let (texture, format) =
                targets
                    .direct_base
                    .as_ref()
                    .ok_or(ShResidencyDrainError::MalformedChunk {
                        cluster_id,
                        reason: "chunk carries id-35 but streamed direct pool is absent",
                    })?;
            atlases.push((&**texture, *format, chunk.block_bytes(direct)));
        }
        write_isolated_tiles(uploads, targets.shape, &atlases, &request.local_slots)?;
    }
    if !request.sparse.is_empty() {
        let bodies = parse_written_rows(request)?;
        let body = |section: u32, row: u32| {
            bodies
                .get(&(section, row))
                .ok_or(ShResidencyDrainError::MalformedChunk {
                    cluster_id,
                    reason: "a placed sparse row is missing from its block",
                })
        };
        let mut indirect = Vec::new();
        for plan in request
            .sparse
            .iter()
            .filter(|plan| plan.section_id == INDIRECT_DELTA_ID)
        {
            indirect.push((plan, body(plan.section_id, plan.payload.row)?));
        }
        if !indirect.is_empty() {
            write_indirect_sparse_rows(uploads, &targets.indirect_rows, &indirect)?;
        }
        for section in [DIRECT_DELTA_ID, ANIMATED_DIRECT_DELTA_ID] {
            let mut rows = Vec::new();
            for plan in request
                .sparse
                .iter()
                .filter(|plan| plan.section_id == section)
            {
                let parsed = body(section, plan.payload.row)?;
                let mut row = plan.direct_upload()?;
                row.lights = &parsed.lights;
                row.tile_f16 = &parsed.tile_f16;
                rows.push(row);
            }
            if rows.is_empty() {
                continue;
            }
            let family = targets
                .direct_rows
                .iter()
                .find(|(id, _)| *id == section)
                .map(|(_, family)| family)
                .ok_or(ShResidencyDrainError::GpuCapacity {
                    reason: "streamed direct sparse upload requested without a direct compose pool",
                })?;
            write_direct_sparse_rows(uploads, family, &rows)?;
        }
    }
    let compose = pack_word_request(
        &WordRequest {
            compose: request.compose.clone(),
            ..WordRequest::default()
        },
        targets.grid,
    )?;
    for span in compose.compose {
        uploads.naming().write_buffer(
            &targets.compose_indirection,
            u64::from(span.dense_start) * std::mem::size_of::<u32>() as u64,
            &span.bytes,
        )?;
        uploads.naming().end_record();
    }
    stage_cell_writes(uploads, &targets.mover_tables, &request.mover_cells).map_err(|_| {
        ShResidencyDrainError::MalformedChunk {
            cluster_id,
            reason: "mover channel cell write is out of bounds",
        }
    })
}

/// The parsed body of every sparse row the request writes first, by family
/// and row: each sparse block it names parsed whole, here on the stream
/// thread, where its bytes are copied.
fn parse_written_rows(
    request: &InstallRequest,
) -> Result<BTreeMap<(u32, u32), ParsedSparseRow>, ShResidencyDrainError> {
    let chunk = &request.chunk;
    let wanted: std::collections::BTreeSet<(u32, u32)> = request
        .sparse
        .iter()
        .map(|plan| (plan.section_id, plan.payload.row))
        .collect();
    let mut bodies = BTreeMap::new();
    for block in chunk
        .blocks
        .iter()
        .filter(|block| block.kind == SPARSE_ROWS_BLOCK)
    {
        if !wanted
            .iter()
            .any(|&(section, _)| section == block.section_id)
        {
            continue;
        }
        for row in parse_sparse_rows(chunk.cluster_id, chunk.block_bytes(block))? {
            let key = (block.section_id, row.row);
            if wanted.contains(&key) {
                bodies.insert(key, row);
            }
        }
    }
    Ok(bodies)
}
