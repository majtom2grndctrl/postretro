//! Install placement: addresses, references, every refusal and the words an
//! install publishes, decided on the frame thread in records; its request
//! carries the payload to the stream thread.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Write stream)

use super::gpu::{WORD_SPAN_MAX_GAP, bridge_word_runs};
use super::install_journal::ComposeEffects;
use super::landing::{InstallLanding, LandingNote};
use super::requests::{InstallRequest, WordSpans, merge_word_runs};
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
    patches: ChunkPatches,
    referenced_nodes: Vec<StoredNode>,
    /// Every sparse row the chunk names; each one holds a reference.
    sparse_rows: Vec<(u32, u32)>,
    /// The sparse rows this install wrote first.
    pub(super) sparse_plan: Vec<SparseInstallPlan>,
    /// Their families, kept for the landing once the plan joins the request.
    sparse_sections: Vec<u32>,
    required_indirect_epoch: u64,
    required_direct_epoch: u64,
}

impl StagedInstall {
    /// Dense index of every probe the chunk names.
    pub(super) fn dense_probes(&self) -> impl Iterator<Item = u32> + '_ {
        self.patches.probes.iter().map(|probe| probe.dense)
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
    /// Place a ready cluster: take its addresses and references, make every
    /// check that can refuse it, and capture the words it publishes. Reads
    /// the payload's headers, offsets and counts, never a tile body: work in
    /// nodes, probe patches, rows and entries. A placed install cannot fail;
    /// its request goes to the stream at `send_install`.
    pub(super) fn place_ready(
        &mut self,
        gpu: Option<&mut InstallGpu<'_>>,
        prepared: &PreparedShCluster,
    ) -> Result<Placement, ShResidencyDrainError> {
        let cluster_id = prepared.chunk.cluster_id;
        if self.gpu.is_some() && gpu.is_none() {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed install requires device handles while GPU pools exist",
            });
        }
        // Canonical empty clusters legitimately have no id-50 bytes or block
        // table. They carry no addresses and need no compose work, but remain
        // generation/target checked lifecycle members so residency accounting
        // stays exact; they land in their turn, writing nothing.
        if prepared.chunk.blocks.is_empty() {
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
            return Ok(Placement {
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
            });
        }
        let has_dense_payload = self.validate_isolated_atlases(cluster_id, &prepared.chunk)?;
        // Every fallible step runs under this journal, so a failure anywhere
        // restores every mirror and reference count. A malformed sparse family
        // cannot strand an address or make a half cluster reachable on a later
        // drain, and rollback touches only what this cluster changed.
        let mut journal = InstallJournal::default();
        let mut staged = match self.stage_install(&mut journal, prepared, has_dense_payload) {
            Ok(staged) => staged,
            Err(error) => {
                self.roll_back(journal);
                return Err(error);
            }
        };
        let compose = match self.capture_install_compose(&staged) {
            Ok(compose) => compose,
            Err(error) => {
                self.roll_back(journal);
                return Err(error);
            }
        };
        let Some(gpu) = gpu else {
            let landing = self.place_install(cluster_id, staged, &mut journal, prepared);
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
                self.roll_back(journal);
                // A pool may have grown before the refusal: the snapshot
                // reports what the table holds now.
                self.observe_mover_pool(&gpu.sh.mover_channel);
                return Err(error);
            }
        };
        let local_slots = std::mem::take(&mut staged.local_slots);
        let sparse = std::mem::take(&mut staged.sparse_plan);
        let landing = self.place_install(cluster_id, staged, &mut journal, prepared);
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
    /// request publishes once its tiles and rows have landed.
    fn capture_install_compose(
        &self,
        staged: &StagedInstall,
    ) -> Result<WordSpans, ShResidencyDrainError> {
        let mut changed = staged.patches.first_written.clone();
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
            wrote_dense: !staged.patches.first_written.is_empty(),
            sparse_sections: staged.sparse_sections.clone(),
            effects: journal.take_compose_effects(),
            payload_bytes: prepared.chunk.bytes.len() as u64,
            empty: false,
        };
        self.installed.insert(
            cluster_id,
            InstalledCluster {
                probes: installed_probes::InstalledProbes::from_probes(staged.patches.probes),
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
    pub(super) fn stage_install(
        &mut self,
        journal: &mut InstallJournal,
        prepared: &PreparedShCluster,
        has_dense_payload: bool,
    ) -> Result<StagedInstall, ShResidencyDrainError> {
        let cluster_id = prepared.chunk.cluster_id;
        // Row headers and entry offsets only: the bodies parse on the stream
        // thread when the install's batch is built.
        let sparse_rows = self.collect_sparse_row_headers(cluster_id, &prepared.chunk)?;
        let referenced_sparse_rows: Vec<(u32, u32)> = sparse_rows
            .iter()
            .map(|(section_id, row)| (*section_id, row.row))
            .collect();
        let (nodes, local_slots, patches) = if has_dense_payload {
            let nodes = self.reference_chunk_nodes(journal, cluster_id, &prepared.chunk)?;
            let local_slots =
                self.local_to_live_slots(cluster_id, &prepared.chunk, &nodes.first_written)?;
            let patches = self.install_patches(journal, cluster_id, &prepared.chunk)?;
            (nodes, local_slots, patches)
        } else {
            Default::default()
        };
        // Row refs and dirty rows follow stored words, not references: a
        // shared word changes nothing compose reads.
        let dense_rows = patches
            .first_written
            .iter()
            .map(|&dense| self.affinity_row_for_dense(dense))
            .collect::<Result<Vec<_>, _>>()?;
        for (row, count) in row_counts(dense_rows) {
            self.journal_insert_row(journal, RowSet::IndirectDirty, row);
            self.journal_add_row_refs(journal, RowRefTable::IndirectBase, row, count)?;
            if self.direct_required {
                // An id-35 base without id-41/id-45 is sampled directly: no
                // direct pass will ever consume these dirty rows.
                if self.direct_compose_required {
                    self.journal_insert_row(journal, RowSet::DirectPromotionDirty, row);
                    self.journal_insert_row(journal, RowSet::DirectAnimatedDirty, row);
                }
                self.journal_add_row_refs(journal, RowRefTable::DirectBase, row, count)?;
            }
        }
        let sparse_plan = self.allocate_sparse_rows(journal, cluster_id, sparse_rows)?;
        self.validate_staged_on_gpu(
            prepared,
            has_dense_payload,
            &local_slots,
            &sparse_plan,
            self.dense_slots.capacity,
            Some(&self.sparse_pools),
        )?;
        // A write waits for the following compose epoch. A cluster that wrote
        // nothing can still be sharing storage an earlier install wrote, so
        // it also waits for every install not yet promoted.
        let (written_indirect_epoch, written_direct_epoch) = required_compose_epochs(
            self.indirect_compose_epoch,
            self.direct_compose_epoch,
            self.direct_compose_required,
            !patches.first_written.is_empty(),
            sparse_plan.iter().map(|row| row.section_id),
        )?;
        let (pending_indirect_epoch, pending_direct_epoch) = self.highest_pending_epochs();
        let required_indirect_epoch = written_indirect_epoch.max(pending_indirect_epoch);
        let required_direct_epoch = written_direct_epoch.max(pending_direct_epoch);
        // Fatal metadata, wire and address contracts must win over a
        // recoverable capacity verdict. All CPU reservations above roll back
        // together, and what happens next belongs to `pool_admission`.
        self.check_pool_room()?;
        self.validate_staged_on_gpu(
            prepared,
            has_dense_payload,
            &local_slots,
            &sparse_plan,
            self.gpu.as_ref().map_or(0, |pools| pools.shape.slots),
            None,
        )?;
        Ok(StagedInstall {
            local_slots,
            patches,
            referenced_nodes: nodes.referenced,
            sparse_rows: referenced_sparse_rows,
            sparse_sections: sparse_plan.iter().map(|row| row.section_id).collect(),
            sparse_plan,
            required_indirect_epoch,
            required_direct_epoch,
        })
    }

    /// Complete no-queue GPU validation after CPU allocation but before any
    /// backing bytes or CSR pairs are written.
    fn validate_staged_on_gpu(
        &self,
        prepared: &PreparedShCluster,
        has_dense_payload: bool,
        local_slots: &[SlotRun],
        sparse_plan: &[SparseInstallPlan],
        dense_capacity: u32,
        planned_sparse: Option<&BTreeMap<u32, SparsePool>>,
    ) -> Result<(), ShResidencyDrainError> {
        let Some(gpu) = self.gpu.as_ref() else {
            return Ok(());
        };
        let cluster_id = prepared.chunk.cluster_id;
        if has_dense_payload {
            let indirect = isolated_atlas(&prepared.chunk, INDIRECT_BASE_ID)
                .ok_or(malformed(cluster_id, "chunk has no id-34 isolated atlas"))?;
            gpu.validate_isolated_tiles_for_capacity(
                gpu.base_format,
                prepared.chunk.block_bytes(indirect),
                local_slots,
                dense_capacity.max(gpu.shape.slots),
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
                dense_capacity.max(gpu.shape.slots),
            )?;
        }
        for row in sparse_plan {
            let current = (
                gpu.sparse_entry_capacity(row.section_id),
                gpu.sparse_tile_f16_capacity(row.section_id),
            );
            let capacity = planned_sparse
                .and_then(|pools| pools.get(&row.section_id))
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
                    &row.payload,
                    capacity,
                )?;
            } else {
                gpu.validate_direct_sparse_rows_for_capacity(
                    row.section_id,
                    &[row.direct_upload()?],
                    capacity,
                )?;
            }
        }
        Ok(())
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
