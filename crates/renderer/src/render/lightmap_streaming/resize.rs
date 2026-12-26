// Renderer entry points for planned resizes of a level set's lightmap pools: ask, weigh, permit, withdraw, and hear how each ended.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_render_cpu::lightmap_pool::{PerPool, PoolKind};

use crate::lighting::lightmap::{LightmapPoolResize, LightmapPoolResizeEnd, LightmapPoolStep};
use crate::render::{GuardedChange, LevelSetId, LevelSetMiss, Renderer};

/// Each of these answers [`LevelSetMiss::NotStreaming`] for a set that does
/// not stream its lightmap, and for one whose streaming declined
/// ([`Renderer::drop_lightmap_batches`]): neither ever resizes.
impl Renderer {
    /// Ask for a planned resize of one of `set`'s lightmap pools, in place of
    /// any asked before; one already begun finishes first. It begins in a
    /// drain that leaves nothing else open in either pool, holds the level
    /// from there to its swap, and never overtakes a growth the level needs.
    /// Until then it holds and creates nothing. `Ok(false)`, with nothing
    /// asked, for a pool the level lacks: one with no stored mask has no mask
    /// pool.
    pub fn ask_lightmap_pool_resize(
        &mut self,
        set: LevelSetId,
        kind: PoolKind,
        resize: LightmapPoolResize,
    ) -> Result<bool, LevelSetMiss> {
        self.forget_resize_permit(GuardedChange::lightmap(set));
        let lightmap = &mut self.level_set_mut(set)?.lightmap_resources;
        let stream = lightmap.resizable_stream_mut();
        let stream = stream.ok_or(LevelSetMiss::NotStreaming(set))?;
        Ok(stream.ask_resize(kind, resize))
    }

    /// The resize asked of the pool and still open, begun or not. One that did
    /// not fit, or was abandoned, stays open.
    pub fn asked_lightmap_pool_resize(
        &self,
        set: LevelSetId,
        kind: PoolKind,
    ) -> Result<Option<LightmapPoolResize>, LevelSetMiss> {
        let lightmap = &self.level_set(set)?.lightmap_resources;
        let stream = lightmap.resizable_stream();
        let stream = stream.ok_or(LevelSetMiss::NotStreaming(set))?;
        Ok(stream.asked_resize(kind))
    }

    /// Take back what was asked of the pool. `Ok(false)`, with nothing
    /// changed, once it has begun: it finishes.
    pub fn withdraw_lightmap_pool_resize(
        &mut self,
        set: LevelSetId,
        kind: PoolKind,
    ) -> Result<bool, LevelSetMiss> {
        let lightmap = &mut self.level_set_mut(set)?.lightmap_resources;
        let stream = lightmap.resizable_stream_mut();
        let stream = stream.ok_or(LevelSetMiss::NotStreaming(set))?;
        Ok(stream.withdraw_resize(kind))
    }

    /// Whether a planned resize of `set`'s lightmap pools may begin, from now
    /// on until said otherwise: permitted by default, and apart from
    /// [`permit_lightmap_growth`](Self::permit_lightmap_growth). A caller that
    /// weighs each one refuses standing, asks, reads
    /// [`lightmap_pool_step`](Self::lightmap_pool_step), then permits.
    pub fn permit_lightmap_pool_resize(
        &mut self,
        set: LevelSetId,
        permitted: bool,
    ) -> Result<(), LevelSetMiss> {
        let lightmap = &mut self.level_set_mut(set)?.lightmap_resources;
        let stream = lightmap.resizable_stream_mut();
        stream
            .ok_or(LevelSetMiss::NotStreaming(set))?
            .permit_resize(permitted);
        Ok(())
    }

    /// What the pool's next change of size would allocate, before it creates
    /// or copies anything: a growth the level needs, sized and waiting, else
    /// the resize asked. `None` with neither, once either has begun, and for a
    /// pool already at the size asked. One permit begins every growth sized,
    /// so a caller weighs both pools' together.
    pub fn lightmap_pool_step(
        &self,
        set: LevelSetId,
        kind: PoolKind,
    ) -> Result<Option<LightmapPoolStep>, LevelSetMiss> {
        let lightmap = &self.level_set(set)?.lightmap_resources;
        let stream = lightmap.resizable_stream();
        Ok(stream
            .ok_or(LevelSetMiss::NotStreaming(set))?
            .next_step(kind))
    }

    /// How the pool's last resize ended, once each: `None` while it is open
    /// and untried. Read after a drain that succeeded.
    pub fn take_lightmap_pool_resize_end(
        &mut self,
        set: LevelSetId,
        kind: PoolKind,
    ) -> Result<Option<LightmapPoolResizeEnd>, LevelSetMiss> {
        let lightmap = &mut self.level_set_mut(set)?.lightmap_resources;
        let stream = lightmap.resizable_stream_mut();
        Ok(stream
            .ok_or(LevelSetMiss::NotStreaming(set))?
            .take_resize_end(kind))
    }

    /// The layers the last growth `set`'s pairs needed left each pool at, once.
    pub fn take_lightmap_need_growth(
        &mut self,
        set: LevelSetId,
    ) -> Result<PerPool<Option<u32>>, LevelSetMiss> {
        let lightmap = &mut self.level_set_mut(set)?.lightmap_resources;
        let stream = lightmap.resizable_stream_mut();
        Ok(stream
            .ok_or(LevelSetMiss::NotStreaming(set))?
            .take_need_growth())
    }

    /// The layers no shrink of `set`'s pools asked from now on goes below:
    /// what [`Self::take_lightmap_need_growth`] read.
    pub fn keep_lightmap_layers(
        &mut self,
        set: LevelSetId,
        least: PerPool<u32>,
    ) -> Result<(), LevelSetMiss> {
        let lightmap = &mut self.level_set_mut(set)?.lightmap_resources;
        lightmap
            .resizable_stream_mut()
            .ok_or(LevelSetMiss::NotStreaming(set))?
            .shrink_no_lower_than(least);
        Ok(())
    }

    /// The bound compiled for the level's whole map, per pool: what a pool
    /// regrows to, whatever its first generation was sized from.
    pub fn lightmap_whole_map_bound(&self, set: LevelSetId) -> Result<PerPool<u32>, LevelSetMiss> {
        let lightmap = &self.level_set(set)?.lightmap_resources;
        let stream = lightmap.resizable_stream();
        Ok(stream
            .ok_or(LevelSetMiss::NotStreaming(set))?
            .whole_map_bound())
    }

    /// The layers a regrow to [`Self::lightmap_whole_map_bound`] leaves each
    /// pool at.
    pub fn lightmap_whole_map_layers(&self, set: LevelSetId) -> Result<PerPool<u32>, LevelSetMiss> {
        let lightmap = &self.level_set(set)?.lightmap_resources;
        let stream = lightmap.resizable_stream();
        Ok(stream
            .ok_or(LevelSetMiss::NotStreaming(set))?
            .whole_map_layers())
    }

    /// False while the blocks a shrink of the pool had no room for are still as
    /// many: asked again, it would wait for them.
    pub fn lightmap_shrink_may_fit(
        &self,
        set: LevelSetId,
        kind: PoolKind,
    ) -> Result<bool, LevelSetMiss> {
        let lightmap = &self.level_set(set)?.lightmap_resources;
        let stream = lightmap.resizable_stream();
        Ok(stream
            .ok_or(LevelSetMiss::NotStreaming(set))?
            .shrink_may_fit(kind))
    }

    /// Whether either pool's size change is begun and not over, a replaced
    /// generation still retiring included: a resize ends
    /// [`LightmapPoolResizeEnd::Done`] before that has left.
    pub fn lightmap_pools_change(&self, set: LevelSetId) -> Result<bool, LevelSetMiss> {
        let lightmap = &self.level_set(set)?.lightmap_resources;
        let stream = lightmap.resizable_stream();
        Ok(stream
            .ok_or(LevelSetMiss::NotStreaming(set))?
            .size_change_begun())
    }
}
