//! What two levels' pools stand in, read for the fit guard: which changes wait,
//! which one is under way.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use postretro_render_cpu::fit_guard::{ChangeCause, WaitingChange};
use postretro_render_cpu::lightmap_pool::{GrowthHold, PoolKind};

use super::super::level_resource_set::{LevelResourceSet, LevelSetId};
use super::super::upload_writes::ZERO_SOURCE_BYTES;
use super::super::{
    LightmapPoolResize, LightmapPoolStepCause, Renderer, ShPoolStepKind, ShPoolStepStage,
};
use super::{GuardedChange, GuardedPools};

/// Where one level's streamed pools of one kind stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PoolsState {
    Settled,
    Waits { cause: ChangeCause, bytes: u64 },
    Changes,
}

/// What the guard lets one level's streamed pools do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render) enum Permit {
    None,
    Growth,
    Resize,
}

impl Renderer {
    /// Where `change`'s pools stand. `granted`: the guard let it start.
    /// `needed` marks a clearing that waits on what only a drain can do, with
    /// the running level's growth behind it, as not begun: it made nothing.
    pub(super) fn guarded_pools(
        &self,
        change: GuardedChange,
        runs: bool,
        granted: bool,
        needed: bool,
    ) -> PoolsState {
        let Ok(level) = self.level_set(change.set) else {
            return PoolsState::Settled;
        };
        let need = match runs {
            true => ChangeCause::RunningNeed,
            false => ChangeCause::BesideNeed,
        };
        match change.pools {
            GuardedPools::Lightmap => lightmap_state(level, need),
            GuardedPools::Sh => sh_state(level, need, granted, needed && !runs),
            GuardedPools::First => PoolsState::Settled,
        }
    }

    /// Whether `change` is begun and not over.
    #[cfg(test)]
    pub(in crate::render) fn changes_size(&self, change: GuardedChange, runs: bool) -> bool {
        self.guarded_pools(change, runs, false, false) == PoolsState::Changes
    }

    /// What `change` waits to start for, and the bytes it adds.
    #[cfg(test)]
    pub(in crate::render) fn waiting_change(
        &self,
        change: GuardedChange,
        runs: bool,
    ) -> Option<(ChangeCause, u64)> {
        let state = self.guarded_pools(change, runs, false, false);
        let waiting = state.waiting(change)?;
        Some((waiting.cause, waiting.transient_bytes))
    }

    /// Every built set, the running one first.
    pub(in crate::render) fn guarded_sets(&self) -> Vec<LevelSetId> {
        self.active_level_set()
            .into_iter()
            .chain(self.resident_level_sets())
            .collect()
    }

    /// Let `change`'s pools do what `permit` says, and nothing else.
    pub(in crate::render) fn permit_guarded(&mut self, change: GuardedChange, permit: Permit) {
        let Ok(level) = self.level_set_mut(change.set) else {
            return;
        };
        match change.pools {
            GuardedPools::Lightmap => {
                let Some(stream) = level.lightmap_resources.resizable_stream_mut() else {
                    return;
                };
                // Refused before the hold turns: under the new one a growth
                // sized in the next drain asks.
                match permit {
                    Permit::Growth => stream.permit_sized_growths(),
                    Permit::None | Permit::Resize => stream.permit_growth(false),
                }
                stream.permit_resize(permit == Permit::Resize);
                stream.hold_growth(GrowthHold::OnceBegun);
            }
            GuardedPools::Sh => {
                if let Some(sh) = level.sh_streaming.as_mut() {
                    sh.permit_pool_growth(permit == Permit::Growth);
                    sh.permit_pool_resize(permit == Permit::Resize);
                }
            }
            GuardedPools::First => {}
        }
    }

    /// Give `set`'s pools back what a level alone has. A growth that waited
    /// may begin before the hold turns, which it must to come into force.
    pub(super) fn free_guarded(&mut self, set: LevelSetId) {
        let Ok(level) = self.level_set_mut(set) else {
            return;
        };
        if let Some(stream) = level.lightmap_resources.resizable_stream_mut() {
            stream.permit_growth(true);
            stream.permit_resize(true);
            stream.hold_growth(GrowthHold::ThroughSwap);
        }
        if let Some(sh) = level.sh_streaming.as_mut() {
            sh.permit_pool_growth(true);
            sh.permit_pool_resize(true);
            sh.await_resize(false);
        }
    }
}

fn lightmap_state(level: &LevelResourceSet, need: ChangeCause) -> PoolsState {
    let Some(stream) = level.lightmap_resources.resizable_stream() else {
        return PoolsState::Settled;
    };
    if stream.size_change_begun() {
        return PoolsState::Changes;
    }
    // One permit begins every growth sized: both pools' weigh together.
    let mut needed = None::<u64>;
    let mut resize = None::<(ChangeCause, u64)>;
    for step in PoolKind::ALL
        .into_iter()
        .filter_map(|kind| stream.next_step(kind))
    {
        let bytes = step.transient_bytes();
        let cause = match step.cause {
            LightmapPoolStepCause::NeedGrowth => {
                *needed.get_or_insert_default() += bytes;
                continue;
            }
            LightmapPoolStepCause::Resize(LightmapPoolResize::Shrink(_)) => ChangeCause::Shrink,
            LightmapPoolStepCause::Resize(LightmapPoolResize::Regrow(_)) => ChangeCause::Regrow,
        };
        // Either pool's may be the one that begins.
        resize = Some(resize.map_or((cause, bytes), |(other, most)| {
            (other.min(cause), most.max(bytes))
        }));
    }
    match (needed, resize) {
        (Some(bytes), _) => PoolsState::Waits { cause: need, bytes },
        (None, Some((cause, bytes))) => PoolsState::Waits { cause, bytes },
        (None, None) => PoolsState::Settled,
    }
}

fn sh_state(
    level: &LevelResourceSet,
    need: ChangeCause,
    granted: bool,
    needed: bool,
) -> PoolsState {
    let Some(sh) = level.sh_streaming.as_ref() else {
        return PoolsState::Settled;
    };
    let Some(step) = sh.pool_step() else {
        return PoolsState::Settled;
    };
    let stuck = needed && sh.shrink_waits_on_victims();
    match step.stage {
        ShPoolStepStage::Copying | ShPoolStepStage::Retiring => return PoolsState::Changes,
        ShPoolStepStage::Clearing if granted && !stuck => return PoolsState::Changes,
        ShPoolStepStage::Clearing | ShPoolStepStage::Waiting => {}
    }
    PoolsState::Waits {
        cause: match step.kind {
            ShPoolStepKind::Need => need,
            ShPoolStepKind::Shrink => ChangeCause::Shrink,
            ShPoolStepKind::Regrow => ChangeCause::Regrow,
        },
        bytes: step.added_bytes,
    }
}

impl PoolsState {
    pub(super) fn waiting(self, key: GuardedChange) -> Option<WaitingChange<GuardedChange>> {
        let Self::Waits { cause, bytes } = self else {
            return None;
        };
        Some(WaitingChange {
            key,
            cause,
            // Its generation is zeroed from a buffer the upload thread may
            // have yet to make.
            transient_bytes: bytes + u64::from(ZERO_SOURCE_BYTES),
            passed_over: false,
        })
    }
}
