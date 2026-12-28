//! The turns' asks, as the renderer takes them: one for all the SH pools, one
//! for each of the lightmap's two.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows)

use postretro_level_format::lightmap_pool::{PerPool, PoolKind};
use postretro_level_format::sh_pool_size::ShPoolBound;

use super::policy::NeedReached;
use super::turns::{Ask, AskEnd, Family, PoolAsks, Withdrawal};
use crate::render::{
    LevelSetId, LevelSetMiss, LightmapPoolResize, LightmapPoolResizeEnd, Renderer, ShPoolResize,
    ShPoolResizeEnd, ShPoolStepKind, ShPoolStepStage,
};

/// What the renderer tells once, kept until a family's ask is over.
#[derive(Debug, Default)]
pub(super) struct AskedPools {
    lightmap: PerPool<Part>,
    /// Why the lightmap's last ask came up short: `true` for blocks that did
    /// not fit.
    lightmap_misfit: PerPool<bool>,
    /// What the SH pools held as their last ask did not fit.
    sh_misfit: Option<ShPoolBound>,
}

/// One lightmap pool's share of its family's ask.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Part {
    /// The level has no such pool, or none is asked.
    #[default]
    None,
    Open,
    Done,
    /// Taken back before it began.
    Withdrawn,
    Short,
}

impl AskedPools {
    /// The lightmap's pools that stand at the size last asked of them.
    pub(super) fn lightmap_changed(&self) -> PerPool<bool> {
        PerPool::from_fn(|kind| self.lightmap[kind] == Part::Done)
    }
}

/// `set`'s pools, asked through the renderer.
pub(super) struct RendererPools<'a> {
    pub(super) renderer: &'a mut Renderer,
    pub(super) set: LevelSetId,
    pub(super) asked: &'a mut AskedPools,
}

impl PoolAsks for RendererPools<'_> {
    fn ask(&mut self, family: Family, ask: &Ask) -> bool {
        match family {
            Family::Lightmap => self.ask_lightmap(ask).is_ok(),
            Family::Sh => self.ask_sh(ask),
        }
    }

    fn withdraw(&mut self, family: Family) -> Withdrawal {
        match family {
            Family::Lightmap => self.withdraw_lightmap(),
            Family::Sh => self.withdraw_sh(),
        }
    }

    fn take_end(&mut self, family: Family) -> Option<AskEnd> {
        match family {
            Family::Lightmap => self.lightmap_end(),
            Family::Sh => self.sh_end(),
        }
    }

    fn worth_retrying(&self, family: Family, moved: bool) -> bool {
        match family {
            Family::Lightmap => PoolKind::ALL.into_iter().all(|kind| {
                if self.asked.lightmap_misfit[kind] {
                    // One that stopped streaming answers so when asked.
                    self.renderer
                        .lightmap_shrink_may_fit(self.set, kind)
                        .unwrap_or(true)
                } else {
                    moved || self.asked.lightmap[kind] != Part::Short
                }
            }),
            Family::Sh => match &self.asked.sh_misfit {
                Some(misfit) => self
                    .renderer
                    .sh_pool_held(self.set)
                    .map_or(true, |held| holds_less(&held, misfit)),
                None => moved,
            },
        }
    }
}

impl RendererPools<'_> {
    fn ask_lightmap(&mut self, ask: &Ask) -> Result<(), LevelSetMiss> {
        let bound = match ask {
            Ask::Shrink(size) => {
                self.renderer
                    .keep_lightmap_layers(self.set, size.least.lightmap)?;
                size.window.pools.lightmap
            }
            Ask::RegrowToWindow(window) => window.pools.lightmap,
            Ask::RegrowToWhole => self.renderer.lightmap_whole_map_bound(self.set)?,
        };
        self.asked.lightmap = PerPool::default();
        self.asked.lightmap_misfit = PerPool::default();
        for kind in PoolKind::ALL {
            let resize = match ask {
                Ask::Shrink(_) => LightmapPoolResize::Shrink(bound[kind]),
                Ask::RegrowToWindow(_) | Ask::RegrowToWhole => {
                    LightmapPoolResize::Regrow(bound[kind])
                }
            };
            if self
                .renderer
                .ask_lightmap_pool_resize(self.set, kind, resize)?
            {
                self.asked.lightmap[kind] = Part::Open;
            }
        }
        Ok(())
    }

    /// Each pool's end, taken as it comes. One that came up short still
    /// stands in the renderer, which would begin it out of turn.
    fn lightmap_end(&mut self) -> Option<AskEnd> {
        for kind in PoolKind::ALL {
            let end = self.renderer.take_lightmap_pool_resize_end(self.set, kind);
            let Ok(end) = end else {
                // It stopped streaming: the next ask finds it gone.
                return Some(AskEnd::Partly);
            };
            let Some(end) = end else {
                continue;
            };
            self.asked.lightmap[kind] = match end {
                LightmapPoolResizeEnd::Done => Part::Done,
                LightmapPoolResizeEnd::DoesNotFit | LightmapPoolResizeEnd::Abandoned => {
                    self.asked.lightmap_misfit[kind] = end == LightmapPoolResizeEnd::DoesNotFit;
                    let withdrawn = self.renderer.withdraw_lightmap_pool_resize(self.set, kind);
                    if withdrawn == Ok(true) {
                        Part::Short
                    } else {
                        Part::Open
                    }
                }
            };
        }
        let parts = PoolKind::ALL.map(|kind| self.asked.lightmap[kind]);
        if parts.contains(&Part::Open) {
            return None;
        }
        Some(if parts.contains(&Part::Short) {
            AskEnd::Short
        } else if parts.contains(&Part::Withdrawn) {
            AskEnd::Partly
        } else {
            AskEnd::Done
        })
    }

    fn withdraw_lightmap(&mut self) -> Withdrawal {
        for kind in PoolKind::ALL {
            if self.asked.lightmap[kind] == Part::Open
                && self.renderer.withdraw_lightmap_pool_resize(self.set, kind) != Ok(false)
            {
                self.asked.lightmap[kind] = Part::Withdrawn;
            }
        }
        let parts = PoolKind::ALL.map(|kind| self.asked.lightmap[kind]);
        if parts.contains(&Part::Open) {
            Withdrawal::Begun
        } else if parts.contains(&Part::Done) {
            Withdrawal::Partly
        } else {
            Withdrawal::Untouched
        }
    }

    fn ask_sh(&mut self, ask: &Ask) -> bool {
        let asked = match ask {
            Ask::Shrink(size) => self
                .renderer
                .keep_sh_capacity(self.set, size.least.sh.clone())
                .map(|()| ShPoolResize::Shrink(size.window.pools.sh.clone())),
            Ask::RegrowToWindow(window) => Ok(ShPoolResize::Regrow(window.pools.sh.clone())),
            Ask::RegrowToWhole => self
                .renderer
                .sh_whole_map_bound(self.set)
                .map(ShPoolResize::Regrow),
        };
        self.asked.sh_misfit = None;
        let Ok(resize) = asked else {
            return false;
        };
        match self.renderer.ask_sh_pool_resize(self.set, resize) {
            Ok(()) => true,
            Err(error) => {
                log::error!(
                    "[SH streaming] a level's pools keep their size, which its seam window or \
                     whole map was compiled for: {error}"
                );
                false
            }
        }
    }

    fn sh_end(&mut self) -> Option<AskEnd> {
        let Ok(end) = self.renderer.take_sh_pool_resize_end(self.set) else {
            return Some(AskEnd::Partly);
        };
        match end? {
            ShPoolResizeEnd::Done => Some(AskEnd::Done),
            ShPoolResizeEnd::DoesNotFit => {
                self.asked.sh_misfit = self.renderer.sh_pool_held(self.set).ok();
                Some(AskEnd::Short)
            }
            ShPoolResizeEnd::Abandoned => Some(AskEnd::Short),
        }
    }

    fn withdraw_sh(&mut self) -> Withdrawal {
        let step = self.renderer.sh_pool_step(self.set).ok().flatten();
        // Swapped in, it is nothing the renderer could take back.
        let retiring = step.is_some_and(|step| {
            step.kind != ShPoolStepKind::Need && step.stage == ShPoolStepStage::Retiring
        });
        if retiring || self.renderer.withdraw_sh_pool_resize(self.set) == Ok(false) {
            Withdrawal::Begun
        } else {
            Withdrawal::Untouched
        }
    }
}

/// Whether any pool holds less than it did.
fn holds_less(held: &ShPoolBound, before: &ShPoolBound) -> bool {
    held.dense_slots < before.dense_slots
        || held.sparse.iter().any(|(family, held)| {
            before
                .sparse
                .get(family)
                .is_some_and(|before| held.0 < before.0 || held.1 < before.1)
        })
}

/// What needed growths left `set`'s pools at since the last frame. A family
/// that does not stream has none.
pub(super) fn take_need_growth(renderer: &mut Renderer, set: LevelSetId) -> NeedReached {
    let lightmap = renderer.take_lightmap_need_growth(set).unwrap_or_default();
    NeedReached {
        lightmap: PerPool::from_fn(|kind| lightmap[kind].unwrap_or(0)),
        sh: renderer.take_sh_need_growth(set).ok().flatten(),
    }
}
