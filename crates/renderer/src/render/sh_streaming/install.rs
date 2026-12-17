//! Install placement: addresses, references, every refusal and the words an
//! install publishes, decided on the frame thread in records; its request
//! carries the payload to the stream thread.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Write stream)

use super::gpu::WORD_SPAN_MAX_GAP;
#[cfg(test)]
use super::gpu::bridge_word_runs;
use super::install_journal::ComposeEffects;
use super::landing::{InstallLanding, LandingNote};
#[cfg(test)]
use super::requests::merge_word_runs;
use super::requests::{InstallRequest, WordSpans};
use super::*;
use crate::render::GpuDevice;

/// Device handles an install needs only while GPU pools exist: capacity
/// growth, no-queue validation, and queue uploads. CPU-only tests pass `None`
/// against a state that has no GPU pools.
pub(super) struct InstallGpu<'a> {
    pub(super) device: &'a GpuDevice,
    pub(super) queue: &'a crate::render::uploads::UploadQueue,
    pub(super) sh: &'a mut crate::render::sh_volume::ShVolumeResources,
    pub(super) selection_weights: &'a wgpu::Buffer,
}

/// Everything a staged install derived before its commit point. The CPU
/// mirrors already hold the new addresses; only queue uploads and the
/// installed record remain.
pub(super) struct StagedInstall {
    /// Tiles of the nodes this install wrote first.
    pub(super) local_slots: Vec<SlotRun>,
    pub(super) patches: ChunkPatches,
    /// Node ordinals, ascending.
    pub(super) referenced_nodes: Vec<u32>,
    /// Every sparse row the chunk names; each one holds a reference.
    pub(super) sparse_rows: Vec<(u32, u32)>,
    /// The sparse rows this install wrote first.
    pub(super) sparse_plan: Vec<SparseInstallPlan>,
    /// Their families, kept for the landing once the plan joins the request.
    pub(super) sparse_sections: Vec<u32>,
    pub(super) required_indirect_epoch: u64,
    pub(super) required_direct_epoch: u64,
}

impl StagedInstall {
    /// Dense index of every probe the chunk names.
    pub(super) fn dense_probes(&self) -> impl Iterator<Item = u32> + '_ {
        self.patches.probes.dense()
    }

    /// Hold one more storage reference with the installed record.
    pub(super) fn push_sparse_reference(&mut self, key: (u32, u32)) {
        self.sparse_rows.push(key);
    }
}

/// A completed placement: what its landing commits, and what its request
/// writes once the payload joins it (`send_install`). `writes` is `None` for
/// a state with no GPU pools or a cluster that writes nothing.
pub(super) struct Placement {
    landing: InstallLanding,
    writes: Option<PlacedWrites>,
}

/// Every write a placed install makes, decided at placement: an
/// [`InstallRequest`] without its payload.
struct PlacedWrites {
    local_slots: Vec<SlotRun>,
    sparse: Vec<SparseInstallPlan>,
    compose: WordSpans,
    mover_cells: crate::render::mover_channel::ChannelCellWrites,
}

impl ShResidencyState {
    /// Place a ready cluster whole: take its addresses and references, make
    /// every check that can refuse it, and capture the words it publishes.
    /// Reads the payload's headers, offsets and counts, never a tile body:
    /// work in nodes, probe patches, rows and entries. A placed install
    /// cannot fail; its request goes to the stream at `send_install`. A
    /// drain places through [`Self::install_admitted`], resumable under its
    /// limits; this runs on whatever budget the state has.
    #[cfg(test)]
    pub(super) fn place_ready(
        &mut self,
        gpu: Option<&mut InstallGpu<'_>>,
        prepared: &PreparedShCluster,
    ) -> Result<Placement, ShResidencyDrainError> {
        if self.gpu.is_some() && gpu.is_none() {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed install requires device handles while GPU pools exist",
            });
        }
        if let Some(placement) = self.place_if_empty(prepared) {
            return Ok(placement);
        }
        let has_dense_payload =
            self.validate_isolated_atlases(prepared.chunk.cluster_id, &prepared.chunk)?;
        let mut open = super::placement::OpenPlacement::new(prepared, has_dense_payload);
        // Every fallible step runs under the open placement's journal, so a
        // failure anywhere restores every mirror and reference count.
        match self.place_whole(&mut open, prepared) {
            Ok(staged) => self.commit_placement(gpu, prepared, staged, open.journal),
            Err(error) => {
                self.undo_journal(open.journal, gpu)?;
                Err(error)
            }
        }
    }

    /// A canonical empty cluster has no id-50 bytes or block table. It
    /// carries no addresses and needs no compose work, but remains a
    /// generation- and target-checked lifecycle member so residency
    /// accounting stays exact; it lands in its turn, writing nothing.
    pub(super) fn place_if_empty(&mut self, prepared: &PreparedShCluster) -> Option<Placement> {
        if !prepared.chunk.blocks.is_empty() {
            return None;
        }
        let cluster_id = prepared.chunk.cluster_id;
        let serial = self.next_install_serial();
        self.installed.insert(
            cluster_id,
            InstalledCluster {
                probes: Default::default(),
                referenced_nodes: Vec::new(),
                sparse_rows: Vec::new(),
                required_indirect_epoch: self.indirect_compose_epoch,
                required_direct_epoch: self.direct_compose_epoch,
                serial,
                landed: false,
            },
        );
        Some(Placement {
            landing: InstallLanding {
                cluster_id,
                serial,
                wrote_dense: false,
                sparse_sections: Vec::new(),
                effects: ComposeEffects::default(),
                payload_bytes: prepared.chunk.bytes.len() as u64,
                empty: true,
            },
            writes: None,
        })
    }

    /// A staged placement's commit: the words it publishes captured, its
    /// mover-channel cells checked and built, and the cluster installed but
    /// not yet in compose. A refusal here rolls `journal` back.
    pub(super) fn commit_placement(
        &mut self,
        gpu: Option<&mut InstallGpu<'_>>,
        prepared: &PreparedShCluster,
        mut staged: StagedInstall,
        mut journal: InstallJournal,
    ) -> Result<Placement, ShResidencyDrainError> {
        let cluster_id = prepared.chunk.cluster_id;
        let compose = match self.capture_install_compose(&staged) {
            Ok(compose) => compose,
            Err(error) => {
                self.undo_journal(journal, gpu)?;
                return Err(error);
            }
        };
        #[cfg(test)]
        self.log_placement(cluster_id, &staged, &compose);
        let Some(gpu) = gpu else {
            let landing = self.place_install(cluster_id, staged, &mut journal, prepared);
            #[cfg(test)]
            self.log_landing(&landing);
            return Ok(Placement {
                landing,
                writes: None,
            });
        };
        // Mover channel cells this cluster places or completes, checked
        // before its placement completes: a malformed id-57 row refuses the
        // cluster. Its words are built here (interim: id-57 payload work
        // still on the frame thread), charged as payload packing.
        let resume = self.meter.enter(ShDrainPhase::PayloadPack);
        let channel = self
            .stage_mover_channel(&mut journal, gpu, prepared, &mut staged)
            .and_then(|mut writes| {
                let cells = gpu.sh.mover_channel.take_cell_writes(&mut writes);
                match gpu.sh.mover_channel.check_cell_writes(&cells) {
                    Ok(()) => Ok((writes, cells)),
                    Err(_) => {
                        gpu.sh.mover_channel.undo_cluster(&writes);
                        Err(malformed(
                            cluster_id,
                            "mover channel cell write is out of bounds",
                        ))
                    }
                }
            });
        self.meter.enter(resume);
        let (channel_writes, mover_cells) = match channel {
            Ok(channel) => channel,
            Err(error) => {
                self.undo_journal(journal, Some(&mut *gpu))?;
                // A pool may have grown before the refusal: the snapshot
                // reports what the table holds now.
                self.observe_mover_pool(&gpu.sh.mover_channel);
                return Err(error);
            }
        };
        let local_slots = std::mem::take(&mut staged.local_slots);
        let sparse = std::mem::take(&mut staged.sparse_plan);
        let landing = self.place_install(cluster_id, staged, &mut journal, prepared);
        #[cfg(test)]
        self.log_landing(&landing);
        gpu.sh.mover_channel.commit_cluster(&channel_writes);
        self.observe_mover_pool(&gpu.sh.mover_channel);
        Ok(Placement {
            landing,
            writes: Some(PlacedWrites {
                local_slots,
                sparse,
                compose,
                mover_cells,
            }),
        })
    }

    /// Send a placed install's request, its payload moved in: it joins the
    /// stream behind every request before it, and is committed in the drain
    /// the last of its batch lands. The payload is parsed, packed and dropped
    /// on the stream thread.
    pub(super) fn send_install(
        &mut self,
        gpu: Option<&mut InstallGpu<'_>>,
        placement: Placement,
        chunk: DecodedClusterShPayload,
    ) -> Result<(), ShResidencyDrainError> {
        let Placement { landing, writes } = placement;
        let (Some(gpu), Some(writes)) = (gpu, writes) else {
            drop(chunk);
            #[cfg(test)]
            self.count_install_sent();
            return self.send_note(None, LandingNote::Install(landing));
        };
        let PlacedWrites {
            local_slots,
            sparse,
            compose,
            mover_cells,
        } = writes;
        let request = InstallRequest {
            chunk,
            local_slots,
            sparse,
            compose,
            mover_cells,
        };
        self.send_install_request(
            gpu.device,
            gpu.queue,
            &gpu.sh.mover_channel,
            request,
            landing,
        )
    }

    /// Place and send at once: tests that install by hand. The payload is
    /// cloned, as the caller keeps it.
    #[cfg(test)]
    pub(super) fn install(
        &mut self,
        mut gpu: Option<&mut InstallGpu<'_>>,
        prepared: &PreparedShCluster,
    ) -> Result<(), ShResidencyDrainError> {
        let placement = self.place_ready(gpu.as_deref_mut(), prepared)?;
        self.send_install(gpu, placement, prepared.chunk.clone())
    }

    /// The compose words an install first writes, bridged as a frame-packed
    /// install bridged them, with their values from the mirror: what its
    /// request publishes once its tiles and rows have landed. Its words come
    /// as runs, so bridging them is a pass over runs.
    fn capture_install_compose(
        &self,
        staged: &StagedInstall,
    ) -> Result<WordSpans, ShResidencyDrainError> {
        #[cfg(test)]
        if let Some(words) = &staged.patches.reference_words {
            return self.capture_install_compose_per_word(words);
        }
        let mut runs = staged.patches.first_written.clone();
        // Runs are disjoint, and ascending unless the chunk named its
        // probes out of order.
        if !runs.is_sorted() {
            runs.sort_unstable();
        }
        let mut bridged: Vec<(u32, u32)> = Vec::with_capacity(runs.len());
        for (start, end) in runs {
            if end as usize > self.compose_words.len() {
                return Err(ShResidencyDrainError::SlotOverflow);
            }
            match bridged.last_mut() {
                Some((_, last_end)) if start - *last_end <= WORD_SPAN_MAX_GAP => *last_end = end,
                _ => bridged.push((start, end)),
            }
        }
        let mut compose = WordSpans::default();
        compose.capture(&self.compose_words, &bridged)?;
        Ok(compose)
    }

    /// [`Self::capture_install_compose`] a word at a time, as before runs:
    /// the per-patch reference's commit.
    #[cfg(test)]
    fn capture_install_compose_per_word(
        &self,
        words: &[u32],
    ) -> Result<WordSpans, ShResidencyDrainError> {
        let mut changed = words.to_vec();
        let mut runs = Vec::new();
        bridge_word_runs(
            &mut changed,
            WORD_SPAN_MAX_GAP,
            self.compose_words.len(),
            &mut runs,
        )?;
        merge_word_runs(&mut runs, WORD_SPAN_MAX_GAP);
        let mut compose = WordSpans::default();
        compose.capture(&self.compose_words, &runs)?;
        Ok(compose)
    }

    /// Placement's commit: the provisional mirrors are now the live ones, and
    /// the cluster is installed but not yet in compose. Returns what its
    /// landing commits (`land_install`).
    pub(super) fn place_install(
        &mut self,
        cluster_id: u32,
        staged: StagedInstall,
        journal: &mut InstallJournal,
        prepared: &PreparedShCluster,
    ) -> InstallLanding {
        let serial = self.next_install_serial();
        let landing = InstallLanding {
            cluster_id,
            serial,
            wrote_dense: staged.patches.wrote_dense(),
            sparse_sections: staged.sparse_sections.clone(),
            effects: journal.take_compose_effects(),
            payload_bytes: prepared.chunk.bytes.len() as u64,
            empty: false,
        };
        self.installed.insert(
            cluster_id,
            InstalledCluster {
                probes: staged.patches.probes.into_installed(),
                referenced_nodes: staged.referenced_nodes,
                sparse_rows: staged.sparse_rows,
                required_indirect_epoch: staged.required_indirect_epoch,
                required_direct_epoch: staged.required_direct_epoch,
                serial,
                landed: false,
            },
        );
        landing
    }

    /// Place and land at once: a state with no stream (tests that commit
    /// a staged install by hand, `journal` the one that staged it).
    #[cfg(test)]
    pub(super) fn commit_install(
        &mut self,
        prepared: &PreparedShCluster,
        staged: StagedInstall,
        journal: &mut InstallJournal,
    ) {
        let landing = self.place_install(prepared.chunk.cluster_id, staged, journal, prepared);
        self.send_note(None, LandingNote::Install(landing))
            .expect("a note-only landing cannot fail");
    }

    pub(super) fn next_install_serial(&mut self) -> u64 {
        self.install_serial += 1;
        self.install_serial
    }

    /// The fallible half of an install: reference and allocate storage,
    /// rewrite compose words, mark rows, check the pools hold it, and validate
    /// every upload without queueing it. Every CPU mirror mutation goes
    /// through `journal`; the caller rolls it back on error.
    #[cfg(test)]
    pub(super) fn stage_install(
        &mut self,
        journal: &mut InstallJournal,
        prepared: &PreparedShCluster,
        has_dense_payload: bool,
    ) -> Result<StagedInstall, ShResidencyDrainError> {
        let mut open = super::placement::OpenPlacement::new(prepared, has_dense_payload);
        open.journal = std::mem::take(journal);
        let staged = self.place_whole(&mut open, prepared);
        *journal = std::mem::take(&mut open.journal);
        staged
    }

    /// The id-34 and id-35 tiles of the nodes an install writes first,
    /// checked against the dense pool as it will stand: no upload is queued.
    pub(super) fn validate_staged_tiles(
        &self,
        prepared: &PreparedShCluster,
        has_dense_payload: bool,
        local_slots: &[SlotRun],
    ) -> Result<(), ShResidencyDrainError> {
        let Some(gpu) = self.gpu.as_ref() else {
            return Ok(());
        };
        let cluster_id = prepared.chunk.cluster_id;
        let capacity = self.dense_slots.capacity.max(gpu.shape.slots);
        if has_dense_payload {
            let indirect = isolated_atlas(&prepared.chunk, INDIRECT_BASE_ID)
                .ok_or(malformed(cluster_id, "chunk has no id-34 isolated atlas"))?;
            gpu.validate_isolated_tiles_for_capacity(
                gpu.base_format,
                prepared.chunk.block_bytes(indirect),
                local_slots,
                capacity,
            )?;
        }
        if let Some(direct) = isolated_atlas(&prepared.chunk, DIRECT_BASE_ID) {
            let format = gpu.direct_format.ok_or(malformed(
                cluster_id,
                "streamed direct pool lacks a source format",
            ))?;
            gpu.validate_isolated_tiles_for_capacity(
                format,
                prepared.chunk.block_bytes(direct),
                local_slots,
                capacity,
            )?;
        }
        Ok(())
    }

    /// One sparse row an install writes first, checked against its family's
    /// pool as it will stand: the larger of the GPU pool and the planned
    /// high-water, so a capacity shortfall is left for the pool-room check.
    /// Its counts and ranges only: the header reader proved its entries'
    /// offsets, so nothing is allocated or rescanned per row.
    pub(super) fn validate_planned_row(
        &self,
        row: &SparseInstallPlan,
    ) -> Result<(), ShResidencyDrainError> {
        let Some(gpu) = self.gpu.as_ref() else {
            return Ok(());
        };
        let current = (
            gpu.sparse_entry_capacity(row.section_id),
            gpu.sparse_tile_f16_capacity(row.section_id),
        );
        let capacity = self
            .sparse_pools
            .get(&row.section_id)
            .map_or(current, |pool| {
                (
                    current.0.max(pool.entries.capacity),
                    current.1.max(pool.tiles.capacity),
                )
            });
        if row.section_id == INDIRECT_DELTA_ID {
            gpu.validate_indirect_sparse_row_for_capacity(
                row.entries.start,
                row.tiles.start,
                row.header,
                capacity,
            )
        } else {
            gpu.validate_direct_sparse_rows_for_capacity(
                row.section_id,
                &[row.direct_placement()?],
                capacity,
            )
        }
    }

    pub(super) fn validate_isolated_atlases(
        &self,
        cluster_id: u32,
        chunk: &DecodedClusterShPayload,
    ) -> Result<bool, ShResidencyDrainError> {
        let indirect = isolated_atlas(chunk, INDIRECT_BASE_ID);
        let direct_block = isolated_atlas(chunk, DIRECT_BASE_ID);
        let has_probe_patches = chunk
            .blocks
            .iter()
            .any(|block| block.kind == PROBE_PATCH_BLOCK);
        let Some(indirect) = indirect else {
            if direct_block.is_some() || has_probe_patches {
                return Err(malformed(
                    cluster_id,
                    "dense chunk omits its required id-34 isolated atlas",
                ));
            }
            // A cluster may name only sparse rows. It has no dense slots or
            // probe patches to upload, but its sparse family remains
            // independently installable under the same transaction.
            return Ok(false);
        };
        if !has_probe_patches {
            return Err(malformed(
                cluster_id,
                "id-34 isolated atlas has no probe-patch block",
            ));
        }
        validate_isolated_atlas_block(
            cluster_id,
            chunk.block_bytes(indirect),
            indirect.element_count,
        )?;
        // Id-35 is a coupled member when its header projection was present;
        // a one-sided manifest intentionally has no such requirement. Do not
        // accept a partial ready cluster in the paired case.
        if self.direct_required && direct_block.is_none() {
            return Err(malformed(
                cluster_id,
                "chunk omits required id-35 member of the shared dense pool",
            ));
        }
        if let Some(direct) = direct_block {
            validate_isolated_atlas_block(
                cluster_id,
                chunk.block_bytes(direct),
                direct.element_count,
            )?;
            if direct.element_count != indirect.element_count {
                return Err(malformed(
                    cluster_id,
                    "id-35 isolated atlas has a different shared-slot count",
                ));
            }
        }
        Ok(true)
    }

    /// Start a batch the frame thread packs, with room for about `reserve`
    /// bytes, its records cut at the landing bound (tests that stage by hand).
    #[cfg(test)]
    pub(super) fn begin_uploads(&mut self, reserve: usize) -> StagedUploads {
        let bound = self.landing_bound();
        self.gpu.as_mut().map_or_else(
            || StagedUploads::from_scratch(Vec::new(), 0),
            |pools| pools.begin_uploads(reserve, bound),
        )
    }

    pub(super) fn probe_occlusion_enabled(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(StreamingGpuPools::probe_occlusion_enabled)
    }

    pub(super) fn release_retired_generations(&mut self) {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.release_completed_retirement();
        }
    }
}

pub(super) fn isolated_atlas(
    chunk: &DecodedClusterShPayload,
    section_id: u32,
) -> Option<&postretro_level_format::cluster_sh_payloads::DecodedClusterShBlock> {
    chunk
        .blocks
        .iter()
        .find(|block| block.kind == ISOLATED_ATLAS_BLOCK && block.section_id == section_id)
}
