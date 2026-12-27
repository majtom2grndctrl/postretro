//! A growth's spread: its generation from arrival to swap. Compose writes
//! both generations, and each request sent meanwhile names both, so every
//! write to a family that grows lands in both.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::super::*;
use crate::render::GpuDevice;
use crate::render::sh_streaming::pool_demand::PoolCap;

/// The arrived generation's targets a request writes beside the live ones.
pub(in crate::render::sh_streaming) struct SpreadTargets {
    /// The dense atlases an install's tiles go to: base, then direct base.
    pub(in crate::render::sh_streaming) base: Option<(GpuTexture, wgpu::TextureFormat)>,
    pub(in crate::render::sh_streaming) direct_base: Option<(GpuTexture, wgpu::TextureFormat)>,
    /// Each sparse family it grows.
    pub(in crate::render::sh_streaming) sparse: Vec<(u32, SparseFamilyBuffers)>,
}

impl StreamingGpuPools {
    /// The generation has arrived, created and zeroed whole: from now until
    /// its swap, compose writes it as well (a second dispatch of each pass
    /// over the same rows), and every request sent names it. Rebinds only.
    pub(in crate::render::sh_streaming) fn arrive(
        &mut self,
        generation: ShGeneration,
        device: &GpuDevice,
        sh: &ShVolumeResources,
        selection_weights: &wgpu::Buffer,
    ) -> Result<(), ShResidencyDrainError> {
        debug_assert!(self.spread.is_none(), "one generation spreads at a time");
        if let Some(dense) = &generation.dense {
            self.indirect_compose.set_spread_dense(
                device,
                &dense.textures.base_view,
                &dense.textures.total_storage_view,
                &self.compose_indirection,
                sh,
            );
            if let Some(direct) = self.direct_compose.as_mut()
                && let Some(views) = dense.textures.direct_pools().views(selection_weights)?
            {
                direct.set_spread_dense(device, views, &self.compose_indirection, sh)?;
            }
        }
        self.spread = Some(generation);
        Ok(())
    }

    /// End the spread, handing its generation back: to swap in, or to drop
    /// off the frame thread. Compose writes the live generation alone.
    pub(in crate::render::sh_streaming) fn take_spread(&mut self) -> Option<ShGeneration> {
        self.indirect_compose.clear_spread();
        if let Some(direct) = self.direct_compose.as_mut() {
            direct.clear_spread();
        }
        self.spread.take()
    }

    /// The arrived generation's targets for a request sent now; `None`
    /// outside a spread.
    pub(in crate::render::sh_streaming) fn spread_targets(&self) -> Option<SpreadTargets> {
        let generation = self.spread.as_ref()?;
        let dense = generation.dense.as_ref();
        Some(SpreadTargets {
            base: dense.map(|dense| (dense.textures.base.clone(), dense.textures.base_format)),
            direct_base: dense.and_then(|dense| {
                dense
                    .textures
                    .direct_base
                    .clone()
                    .zip(dense.textures.direct_format)
            }),
            sparse: generation.sparse_families(),
        })
    }

    /// Where a record may end and lie in both generations: the smaller size of
    /// each family the arrived one replaces, and the live slots where it
    /// replaces no atlas. `None` outside a spread.
    pub(in crate::render::sh_streaming) fn spread_room(&self) -> Option<PoolCap> {
        let generation = self.spread.as_ref()?;
        let live = self.shape.slots;
        Some(PoolCap {
            dense_slots: generation
                .dense
                .as_ref()
                .map_or(live, |dense| dense.shape.slots.min(live)),
            sparse: generation
                .sparse_capacities()
                .into_iter()
                .map(|(section_id, (entries, tiles))| {
                    let room = (
                        entries.min(self.sparse_entry_capacity(section_id)),
                        tiles.min(self.sparse_tile_f16_capacity(section_id)),
                    );
                    (section_id, room)
                })
                .collect(),
        })
    }

    /// The live and arrived atlases a slice copies a node's slots between,
    /// in pairs; empty when the dense atlases do not grow.
    pub(in crate::render::sh_streaming) fn spread_dense_pairs(
        &self,
    ) -> Vec<(GpuTexture, GpuTexture)> {
        let Some(dense) = self
            .spread
            .as_ref()
            .and_then(|generation| generation.dense.as_ref())
        else {
            return Vec::new();
        };
        let next = &dense.textures;
        let mut pairs = vec![
            (self.base.clone(), next.base.clone()),
            (self.total.clone(), next.total.clone()),
        ];
        if let (Some(live), Some(next)) = (&self.direct_base, &next.direct_base) {
            pairs.push((live.clone(), next.clone()));
        }
        for (live, next) in [
            (&self.direct_atlas, &next.direct_atlas),
            (&self.direct_handoff, &next.direct_handoff),
            (&self.direct_intermediate, &next.direct_intermediate),
        ] {
            if let (Some(live), Some(next)) = (live, next) {
                pairs.push((live.texture.clone(), next.texture.clone()));
            }
        }
        pairs
    }

    /// How many dense atlas pairs a slice copies each node's slots between:
    /// [`Self::spread_dense_pairs`]' count, taken without its handles.
    pub(in crate::render::sh_streaming) fn spread_dense_pair_count(&self) -> u32 {
        let Some(dense) = self
            .spread
            .as_ref()
            .and_then(|generation| generation.dense.as_ref())
        else {
            return 0;
        };
        let next = &dense.textures;
        2 + u32::from(self.direct_base.is_some() && next.direct_base.is_some())
            + u32::from(self.direct_atlas.is_some() && next.direct_atlas.is_some())
            + u32::from(self.direct_handoff.is_some() && next.direct_handoff.is_some())
            + u32::from(self.direct_intermediate.is_some() && next.direct_intermediate.is_some())
    }

    /// The live and arrived backings of each sparse family the growth
    /// grows, for its slices.
    pub(in crate::render::sh_streaming) fn spread_sparse_pairs(
        &self,
    ) -> Vec<(u32, SparseFamilyBuffers, SparseFamilyBuffers)> {
        let Some(generation) = self.spread.as_ref() else {
            return Vec::new();
        };
        generation
            .sparse_families()
            .into_iter()
            .filter_map(|(section_id, next)| {
                self.live_sparse_family(section_id)
                    .map(|live| (section_id, live, next))
            })
            .collect()
    }

    /// `section_id`'s live backings as handles.
    pub(in crate::render::sh_streaming) fn live_sparse_family(
        &self,
        section_id: u32,
    ) -> Option<SparseFamilyBuffers> {
        match section_id {
            27 => Some(self.indirect_compose.sparse_family_buffers()),
            _ => self
                .direct_compose
                .as_ref()
                .and_then(|direct| direct.sparse_family_buffers(section_id)),
        }
    }
}

#[cfg(test)]
impl StreamingGpuPools {
    /// Each sparse family's retired generation beside its live one.
    pub(in crate::render::sh_streaming) fn retired_sparse_pairs(
        &self,
    ) -> Vec<(u32, SparseFamilyBuffers, SparseFamilyBuffers)> {
        let mut pairs = Vec::new();
        let live = |section_id| self.live_sparse_family(section_id).expect("a live family");
        if let Some(retiring) = &self.retiring_indirect {
            let live = live(27);
            pairs.push((
                27,
                retiring
                    .resources
                    .family(live.compaction_entry_offset_words),
                live,
            ));
        }
        for (section_id, retiring) in [
            (DIRECT_DELTA_SECTION, &self.retiring_direct_promotion),
            (
                ANIMATED_DIRECT_DELTA_SECTION,
                &self.retiring_direct_animated,
            ),
        ] {
            if let Some(retiring) = retiring {
                let live = live(section_id);
                pairs.push((
                    section_id,
                    retiring.pass.family(live.compaction_entry_offset_words),
                    live,
                ));
            }
        }
        pairs
    }
}
