//! Streamed-residency construction and stable renderer bindings.

use super::*;
use crate::render::GpuDevice;

/// A level whose MoverProbeChannel (id 57) gates direct terms runs the
/// streamed direct passes even without id 41 or id 45: the plan gains the
/// base-only direct carrier an animated-only level already uses, so the
/// dense direct atlases, their pricing and Pass A follow. Without id 35
/// there is no direct atlas to gate, and nothing changes.
pub(in crate::render) fn gate_direct_compose(
    plan: &mut ShResidencyPlan,
    base: &postretro_level_loader::ShStreamBaseMetadata,
    sources: &postretro_level_loader::ShStreamSourceMetadata,
) -> Result<(), ShResidencyDrainError> {
    if plan.sparse_compose.direct.is_none() && sources.direct.is_some() {
        plan.sparse_compose.direct = Some(
            postretro_render_cpu::sh_residency::sparse_compose_capacity(base, None)?,
        );
    }
    Ok(())
}

impl ShResidencyState {
    /// `cells` are the level's runtime cells; the sampled-row gate indexes
    /// their bounds here once, and frames name cells by id.
    #[cfg(test)]
    pub(in crate::render) fn from_manifest(
        manifest: &ShStreamManifest,
        cells: &[postretro_level_loader::CellData],
        baked_max_lead: Option<u32>,
    ) -> Result<Self, ShResidencyDrainError> {
        Ok(Self::from_plan(
            plan_sh_residency(manifest, cells, baked_max_lead)?,
            manifest.base(),
            manifest.sources(),
        ))
    }

    #[cfg(test)]
    pub(in crate::render) fn from_parts(
        content_tag: [u8; 32],
        directory: &ClusterDirectorySection,
        base: &postretro_level_loader::ShStreamBaseMetadata,
        sources: &postretro_level_loader::ShStreamSourceMetadata,
        cells: &[postretro_level_loader::CellData],
    ) -> Result<Self, ShResidencyDrainError> {
        Ok(Self::from_plan(
            plan_sh_residency_parts(content_tag, directory, base, sources, cells, None)?,
            base,
            sources,
        ))
    }

    /// The residency state over a plan prep built from this manifest's
    /// `base` and `sources`. Cannot fail: every level-data check ran in the
    /// plan.
    pub(in crate::render) fn from_plan(
        plan: ShResidencyPlan,
        base: &postretro_level_loader::ShStreamBaseMetadata,
        sources: &postretro_level_loader::ShStreamSourceMetadata,
    ) -> Self {
        let ShResidencyPlan {
            content_tag,
            cluster_count,
            dense_node,
            dense_node_local_slot,
            node_layouts,
            dense_spans,
            cluster_storage,
            pool_bound,
            first_pool_bound,
            sparse_pool_rows,
            row_capacity,
            sample_regions,
            sparse_compose,
            whole_dense_slots,
            first_generation_dense_slots,
        } = plan;
        let node_index = NodeIndex::new(&dense_node, &node_layouts, base.grid_dimensions);
        let sparse_pools = sparse_pool_rows
            .into_iter()
            .map(|(section_id, rows)| (section_id, SparsePool::new(rows)))
            .collect();
        Self {
            content_tag,
            base_metadata: base.clone(),
            source_metadata: std::sync::Arc::new(sources.clone()),
            cluster_count,
            grid_dimensions: base.grid_dimensions,
            generation: 0,
            #[cfg(feature = "dev-tools")]
            probe_readback: Default::default(),
            targets: BTreeSet::new(),
            compose_words: vec![0; base.probes.len()],
            sampled_words: vec![0; base.probes.len()],
            #[cfg(any(test, feature = "test-seams"))]
            dense_node,
            dense_node_local_slot,
            #[cfg(any(test, feature = "test-seams"))]
            node_layouts,
            node_slots: Held::new(NodeSlots::with_nodes(node_index.len())),
            walk_bases: WalkBases::with_nodes(node_index.len()),
            storage_refs: Held::new(StorageRefs::with_counts(
                base.probes.len(),
                node_index.len(),
            )),
            node_index: std::sync::Arc::new(node_index),
            dense_spans,
            cluster_storage: std::sync::Arc::new(cluster_storage),
            dense_slots: Held::new(FirstFitRanges::default()),
            sparse_pools: Held::new(sparse_pools),
            pool_high_water: ShPoolHighWater::default(),
            installed: BTreeMap::new(),
            sampleable: BTreeSet::new(),
            pending_promotion: BTreeSet::new(),
            pending_depth_tile_texels: BTreeSet::new(),
            word_changes: DrainWordChanges::default(),
            stream: landing::ShStream::default(),
            session_clear: Default::default(),
            install_serial: 0,
            dirty_rows: BTreeSet::new(),
            indirect_dirty_rows: BTreeSet::new(),
            indirect_resident_rows: RowBitSet::with_row_capacity(row_capacity),
            indirect_base_row_refs: RowRefCounts::default(),
            indirect_delta_row_refs: RowRefCounts::default(),
            direct_promotion_dirty_rows: BTreeSet::new(),
            direct_animated_dirty_rows: BTreeSet::new(),
            direct_promotion_resident_rows: RowBitSet::with_row_capacity(row_capacity),
            direct_animated_resident_rows: RowBitSet::with_row_capacity(row_capacity),
            direct_base_row_refs: RowRefCounts::default(),
            direct_promotion_row_refs: RowRefCounts::default(),
            direct_animated_row_refs: RowRefCounts::default(),
            direct_required: sources.direct.is_some(),
            // Ids 41 or 45, or id 57's gated records (`gate_direct_compose`).
            direct_compose_required: sparse_compose.direct.is_some(),
            animated_direct_compose_required: sources.animated_direct_delta.is_some(),
            direct_animation_descriptor_indices: sources
                .animated_direct_delta
                .as_ref()
                .map_or_else(Vec::new, |source| {
                    source.animation_descriptor_indices.clone()
                }),
            compose_planner: StreamedComposePlanner::with_row_capacity(row_capacity),
            mover_channel_rows: Default::default(),
            direct_light_rows: Default::default(),
            released_mover_cells: Vec::new(),
            mover_pool_bytes: (0, 0),
            compose_frame_plan: None,
            sample_region_index: SampleRegionIndex::from_tables(sample_regions),
            compose_input_regions: Vec::new(),
            compose_region_rows: Vec::new(),
            compose_residency_rows: Vec::new(),
            compose_membership_touched: RowQueue::with_row_capacity(row_capacity),
            compose_membership_changes: Vec::new(),
            compose_animated_weights: Vec::new(),
            indirect_compose_diagnostics: ShComposePassDiagnostics::default(),
            static_direct_compose_diagnostics: ShComposePassDiagnostics::default(),
            animated_direct_compose_diagnostics: ShComposePassDiagnostics::default(),
            compose_planning_cpu_micros: 0,
            generation_has_reset: false,
            indirect_compose_epoch: 0,
            direct_compose_epoch: 0,
            install_cpu: InstallCpuCounters::default(),
            meter: ShDrainMeter::default(),
            eviction_split: Default::default(),
            eviction_scratch: Default::default(),
            limits: Default::default(),
            limits_off: false,
            waiting_budget: Default::default(),
            earlier_spend: std::time::Duration::ZERO,
            budget: Default::default(),
            #[cfg(test)]
            last_drain_work: Default::default(),
            open_eviction: None,
            open_placement: None,
            open_undos: Default::default(),
            promotion_cursor: None,
            compose_pace: compose_pace::ComposePace::with_row_capacity(row_capacity),
            place_undo: Vec::new(),
            #[cfg(test)]
            place_items: 0,
            #[cfg(test)]
            placement_churn: Default::default(),
            #[cfg(test)]
            placement_reference: false,
            #[cfg(test)]
            placed_log: Vec::new(),
            pool_bound,
            first_pool_bound,
            whole_dense_slots,
            pool_map: None,
            whole_map_refusal_warned: false,
            sparse_compose: std::sync::Arc::new(sparse_compose),
            gpu: None,
            growth: Default::default(),
            first_generation_dense_slots,
        }
    }

    /// Every field the residency plan seeded, formatted in one fixed order,
    /// for the prep-equivalence tests and the set summary: equal to
    /// `residency_plan_summary` of the plan the state was built from.
    #[cfg(any(test, feature = "test-seams"))]
    pub(in crate::render) fn plan_summary(&self) -> String {
        let sparse_pool_rows: BTreeMap<u32, usize> = self
            .sparse_pools
            .iter()
            .map(|(&section, pool)| (section, pool.row_pairs.len()))
            .collect();
        format!(
            "{:?}",
            (
                (
                    self.content_tag,
                    self.cluster_count,
                    &self.dense_node,
                    &self.dense_node_local_slot,
                    &self.node_layouts,
                    &self.dense_spans,
                    &self.cluster_storage,
                ),
                (
                    &self.pool_bound,
                    sparse_pool_rows,
                    // The planner's row space, as the row sets it sized.
                    self.indirect_resident_rows.word_count(),
                    self.sample_region_index.tables(),
                    &*self.sparse_compose,
                    self.whole_dense_slots,
                ),
            )
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "GPU initialization keeps explicit GPU resources and streaming metadata at the renderer boundary."
    )]
    pub(in crate::render) fn initialize_gpu(
        &mut self,
        device: &GpuDevice,
        queue: &dyn crate::render::queue_writes::QueueWrites,
        manifest: &ShStreamManifest,
        probe_occlusion_enabled: bool,
        sh: &mut crate::render::sh_volume::ShVolumeResources,
        pipelines: &StreamingShPipelines,
        selection_weights: &wgpu::Buffer,
    ) -> Result<(), ShResidencyDrainError> {
        let limits = device.limits();
        self.initialize_gpu_with_limits(
            device,
            queue,
            manifest.base(),
            manifest.sources(),
            probe_occlusion_enabled,
            sh,
            pipelines,
            selection_weights,
            &limits,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn initialize_gpu_with_limits(
        &mut self,
        device: &GpuDevice,
        queue: &dyn crate::render::queue_writes::QueueWrites,
        base: &postretro_level_loader::ShStreamBaseMetadata,
        sources: &postretro_level_loader::ShStreamSourceMetadata,
        probe_occlusion_enabled: bool,
        sh: &mut crate::render::sh_volume::ShVolumeResources,
        pipelines: &StreamingShPipelines,
        selection_weights: &wgpu::Buffer,
        limits: &wgpu::Limits,
    ) -> Result<(), ShResidencyDrainError> {
        let mut initial_pool = plan_initial_pool(
            base,
            sources,
            self.direct_compose_required,
            self.first_pool_bound.as_ref().unwrap_or(&self.pool_bound),
            self.whole_dense_slots,
            limits,
        )?;
        // A growth test's seed: the first dense generation starts this small
        // and grows as play needs (`--sh-first-generation`, dev-tools).
        let seeded = self.first_generation_dense_slots.map(|seed| {
            let asked = seed.clamp(1, initial_pool.dense_slots);
            initial_pool.dense_slots = asked;
            asked
        });
        let bound_bytes = initial_pool.pool_bytes;
        let map = initial_pool.map.clone();
        // A streamed id-57 payload's tables hold the whole payload from their
        // creation: the pool's share the snapshot reports.
        self.observe_mover_pool(&sh.mover_channel);
        self.gpu = Some(StreamingGpuPools::new(
            device,
            limits,
            queue,
            base,
            sources,
            std::sync::Arc::clone(&self.sparse_compose),
            initial_pool,
            probe_occlusion_enabled,
            sh,
            pipelines,
            selection_weights,
        )?);
        // What the pool holds as created: the dense pool rounds its slots up
        // to whole layers, so a seed reads as the slots and bytes it got.
        let created = self.gpu.as_ref().expect("created above");
        match seeded {
            Some(asked) => log::info!(
                "[Renderer] streamed SH dense pool seeded at {asked} slot(s), created with {} \
                 slot(s) in {} layer(s), {} bytes: a growth test, not the level's own sizing \
                 ({bound_bytes} bytes from the mandatory bound)",
                created.shape.slots,
                created.shape.layers,
                created.active_capacity_bytes
            ),
            None => log::info!(
                "[Renderer] streamed SH pool from the mandatory bound of {}: {bound_bytes} bytes, \
                 created with {} dense slot(s), {} bytes",
                match self.first_pool_bound {
                    Some(_) => "its seam's window",
                    None => "the whole map",
                },
                created.shape.slots,
                created.active_capacity_bytes
            ),
        }
        self.pool_map = Some(map);
        self.set_planner_rows(&sh.mover_channel, selection_weights);
        Ok(())
    }

    /// The rows each mover and each light stales, fixed for the level.
    /// `selection_weights` holds one f32 per selection slot: the shader reads
    /// no light past it.
    pub(super) fn set_planner_rows(
        &mut self,
        channel: &crate::render::mover_channel::MoverChannelResources,
        selection_weights: &wgpu::Buffer,
    ) {
        self.mover_channel_rows = channel.rows().clone();
        self.direct_light_rows = light_rows::DirectLightRows::of_level(
            &self.source_metadata,
            (selection_weights.size() / size_of::<f32>() as u64) as usize,
            channel.gated_light_rows(),
        );
    }

    pub(in crate::render) fn bind_group(&self) -> Option<&wgpu::BindGroup> {
        self.gpu.as_ref().map(|gpu| &gpu.bind_group)
    }

    pub(in crate::render) fn mesh_bind_group(&self) -> Option<&wgpu::BindGroup> {
        self.gpu.as_ref().map(|gpu| &gpu.mesh_bind_group)
    }

    pub(in crate::render) fn depth_moment_view(&self) -> Option<wgpu::TextureView> {
        self.gpu.as_ref().map(StreamingGpuPools::depth_moment_view)
    }

    pub(in crate::render) fn indirect_has_active_animation(
        &self,
        animation: &crate::render::sh_volume::AnimatedLightBuffers,
    ) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|gpu| gpu.indirect_has_active_animation(animation))
    }

    pub(in crate::render) fn direct_has_active_animation(
        &self,
        animation: &crate::render::sh_volume::AnimatedLightBuffers,
    ) -> bool {
        animation.any_active_for_descriptor_indices(&self.direct_animation_descriptor_indices)
    }
}

/// A stored bound past any fixture's whole map, so the pools size to the map:
/// the shape a level with no usable id 51 stores.
#[cfg(test)]
pub(in crate::render) fn whole_map_bound_for_test()
-> Vec<postretro_level_format::cluster_directory::ShMandatoryBoundEntry> {
    vec![
        postretro_level_format::cluster_directory::ShMandatoryBoundEntry {
            lead: 0,
            worst_dense_slots: u32::MAX,
            worst_cell: postretro_level_format::cluster_directory::WHOLE_MAP_WORST_CELL,
            families: Vec::new(),
        },
    ]
}

/// [`ShResidencyState::plan_summary`]'s fields, read from a plan.
#[cfg(test)]
pub(in crate::render) fn residency_plan_summary(plan: &ShResidencyPlan) -> String {
    format!(
        "{:?}",
        (
            (
                plan.content_tag,
                plan.cluster_count,
                &plan.dense_node,
                &plan.dense_node_local_slot,
                &plan.node_layouts,
                &plan.dense_spans,
                &plan.cluster_storage,
            ),
            (
                &plan.pool_bound,
                &plan.sparse_pool_rows,
                plan.row_capacity.div_ceil(64),
                &plan.sample_regions,
                &plan.sparse_compose,
                plan.whole_dense_slots,
            ),
        )
    )
}
