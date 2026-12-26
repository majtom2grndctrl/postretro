//! The renderer's entry points into the planned resizes of a level set's
//! streamed SH pools: what whoever decides them asks, permits and reads.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use postretro_level_format::sh_pool_size::ShPoolBound;

use super::ShResidencyState;
use super::growth::{ShPoolResize, ShPoolResizeEnd, ShPoolStep};
use super::renderer_drain::ShSetDrainError;
use crate::render::level_resource_set::{LevelSetId, LevelSetMiss};
use crate::render::{GuardedChange, Renderer};

impl Renderer {
    /// Ask `set`'s streamed SH pools for a planned resize, in place of one
    /// asked before that has created nothing yet. It begins in a later drain,
    /// once no other size change is open and every old generation has dropped.
    /// One further along finishes first, and its end is what
    /// [`Self::take_sh_pool_resize_end`] then reads.
    /// An error leaves the resize asked before in place. A level whose SH does
    /// not stream has no pool to resize: [`LevelSetMiss::NotStreaming`].
    pub fn ask_sh_pool_resize(
        &mut self,
        set: LevelSetId,
        resize: ShPoolResize,
    ) -> Result<(), ShSetDrainError> {
        self.forget_resize_permit(GuardedChange::sh(set));
        self.sh_pools_mut(set)
            .map_err(missed)?
            .ask_pool_resize(resize)
            .map_err(ShSetDrainError::Residency)
    }

    /// The planned resize `set` was asked for and has not finished.
    pub fn asked_sh_pool_resize(
        &self,
        set: LevelSetId,
    ) -> Result<Option<&ShPoolResize>, LevelSetMiss> {
        Ok(self.sh_pools(set)?.asked_pool_resize())
    }

    /// Take back the resize asked of `set`. False when it has asked for its
    /// new generation already: that one finishes.
    pub fn withdraw_sh_pool_resize(&mut self, set: LevelSetId) -> Result<bool, LevelSetMiss> {
        Ok(self.sh_pools_mut(set)?.withdraw_pool_resize())
    }

    /// Whether `set`'s planned resizes may take their next step, until said
    /// otherwise: read before one begins, while it clears, and before it
    /// creates anything. Permitted by default.
    pub fn permit_sh_pool_resize(
        &mut self,
        set: LevelSetId,
        permitted: bool,
    ) -> Result<(), LevelSetMiss> {
        self.sh_pools_mut(set)?.permit_pool_resize(permitted);
        Ok(())
    }

    /// Whether a growth `set`'s mandatory work needs may create its
    /// generation, until said otherwise. Permitted by default; refused, what
    /// waits on it counts as a miss.
    pub fn permit_sh_pool_growth(
        &mut self,
        set: LevelSetId,
        permitted: bool,
    ) -> Result<(), LevelSetMiss> {
        self.sh_pools_mut(set)?.permit_pool_growth(permitted);
        Ok(())
    }

    /// The size a growth `set`'s mandatory work needs reaches with no warning:
    /// for a pool that stands below its level's own bound on purpose. `None`
    /// warns of every such growth.
    pub fn expect_sh_pool_growth_within(
        &mut self,
        set: LevelSetId,
        bound: Option<ShPoolBound>,
    ) -> Result<(), ShSetDrainError> {
        self.sh_pools_mut(set)
            .map_err(missed)?
            .expect_pool_growth_within(bound)
            .map_err(ShSetDrainError::Residency)
    }

    /// What the last growth `set`'s mandatory work needed left its pools at,
    /// once: their capacity in a bound's fields, headroom and all.
    pub fn take_sh_need_growth(
        &mut self,
        set: LevelSetId,
    ) -> Result<Option<ShPoolBound>, LevelSetMiss> {
        Ok(self.sh_pools_mut(set)?.take_need_growth())
    }

    /// The capacity no shrink of `set`'s pools goes below, until said
    /// otherwise: what [`Self::take_sh_need_growth`] read.
    pub fn keep_sh_capacity(
        &mut self,
        set: LevelSetId,
        least: Option<ShPoolBound>,
    ) -> Result<(), LevelSetMiss> {
        self.sh_pools_mut(set)?.shrink_no_lower_than(least);
        Ok(())
    }

    /// The bound compiled for the level's whole map: what its pools regrow to,
    /// whatever their first generation was sized from.
    pub fn sh_whole_map_bound(&self, set: LevelSetId) -> Result<ShPoolBound, LevelSetMiss> {
        Ok(self.sh_pools(set)?.whole_map_bound().clone())
    }

    /// The size change `set`'s streamed SH pools stand in, or the one that
    /// waits to begin, with the bytes it adds and frees.
    pub fn sh_pool_step(&self, set: LevelSetId) -> Result<Option<ShPoolStep>, LevelSetMiss> {
        Ok(self.sh_pools(set)?.pool_step())
    }

    /// What `set`'s streamed SH pools hold now, in a bound's units. Read as a
    /// shrink ends [`ShPoolResizeEnd::DoesNotFit`], it is the demand that did
    /// not fit: the ask is worth repeating once demand is less.
    pub fn sh_pool_held(&self, set: LevelSetId) -> Result<ShPoolBound, LevelSetMiss> {
        Ok(self.sh_pools(set)?.held_storage())
    }

    /// How `set`'s last planned resize ended, once.
    pub fn take_sh_pool_resize_end(
        &mut self,
        set: LevelSetId,
    ) -> Result<Option<ShPoolResizeEnd>, LevelSetMiss> {
        Ok(self.sh_pools_mut(set)?.take_pool_resize_end())
    }

    fn sh_pools(&self, set: LevelSetId) -> Result<&ShResidencyState, LevelSetMiss> {
        self.level_set(set)?
            .sh_streaming
            .as_ref()
            .ok_or(LevelSetMiss::NotStreaming(set))
    }

    fn sh_pools_mut(&mut self, set: LevelSetId) -> Result<&mut ShResidencyState, LevelSetMiss> {
        self.level_set_mut(set)?
            .sh_streaming
            .as_mut()
            .ok_or(LevelSetMiss::NotStreaming(set))
    }
}

/// A miss that carried no batch.
fn missed(miss: LevelSetMiss) -> ShSetDrainError {
    ShSetDrainError::Missed {
        miss,
        ready: Vec::new(),
    }
}
