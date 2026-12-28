//! What a level load's commit takes and reports: a checked bundle, and the set
//! it published with every GPU object it created on the main thread, by counted
//! fallback.
//! See: context/plans/done/level-load-pipeline/index.md (Commit holds only main-pinned work, Off the main thread, One pipeline, two commit orders)

use std::path::PathBuf;
use std::sync::Arc;

use postretro_level_loader::LevelWorld;

use super::{
    ArrivalCells, EntryPoints, LevelCollision, LevelTiers, PreparedPresentation, SeamLoad,
};
use crate::app::held_bundle_view::BundleView;
use crate::render::{LevelSetId, ModelCacheCommit};
use postretro_renderer::GpuCreationCounts;

/// A ready bundle whose commit checks passed: what the active load holds until
/// its commit, and nothing past the checks can fail. Its level's streaming
/// sessions fill `set` from then on.
pub(crate) struct CheckedLevelBundle {
    pub(crate) world: LevelWorld,
    pub(crate) collision: LevelCollision,
    pub(crate) presentation: PreparedPresentation,
    pub(crate) tiers: LevelTiers,
    pub(crate) prm_cache_root: PathBuf,
    /// The set to publish, resident and unpublished; `None` for a
    /// renderer-less commit.
    pub(crate) set: Option<LevelSetId>,
    /// What the level's entry resolves its presented pose from.
    pub(crate) entry: EntryPoints,
    /// What a load through a seam told of itself; `None` for any other.
    pub(crate) seam: Option<Arc<SeamLoad>>,
    /// What the bundle's held view kept: the commit takes its planar mirror.
    pub(crate) view: BundleView,
}

impl CheckedLevelBundle {
    /// Where a swap through the seam the level was loaded for places its
    /// players: the seam's own cells, by the list a settle lights. `None`
    /// without a window there, which only a loading screen can commit.
    pub(crate) fn arrival_cells(&self) -> Option<&ArrivalCells> {
        match self.seam.as_deref()? {
            SeamLoad::NoWindow => None,
            SeamLoad::Windowed(load) => Some(load.arrival()),
        }
    }
}

/// One commit's report. The commit creates no GPU object of its own; what
/// it creates belongs to one of the counted fallbacks here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LevelCommitReport {
    /// The set the commit published; `None` for a renderer-less commit.
    pub(crate) set: Option<LevelSetId>,
    /// Every GPU object created on the main thread across the commit.
    pub(crate) created: GpuCreationCounts,
    /// What the publish created: only an extent rebuild, a reflection tier
    /// reconcile or a glossy target build does, each counted below.
    pub(crate) publish_created: GpuCreationCounts,
    /// Publishes that rebuilt the set's extent-bound groups and fog target:
    /// the scene extent the renderer committed moved since the build.
    pub(crate) extent_rebuilds: u64,
    /// Publishes that re-keyed the set's reflection targets: the renderer's
    /// kept reflection tier moved since the build.
    pub(crate) reflection_tier_rebuilds: u64,
    /// Publishes that built the published set's glossy targets: a glossy
    /// level above reflection quality off builds them at its publish, never
    /// in its off-frame build, so a level change never holds two sets.
    pub(crate) glossy_target_builds: u64,
    /// Distinct models the commit's real sweep held that the prediction
    /// missed, each loaded synchronously.
    pub(crate) model_misses: usize,
    pub(crate) model_miss_created: GpuCreationCounts,
    /// Distinct models the load predicted and built that the real sweep
    /// does not draw, each released from the published set (creating
    /// nothing); the commit's one sweep below frees its entry once nothing
    /// else references it.
    pub(crate) model_over_predictions: usize,
    /// Sprite-collection registration: a named exception the commit keeps.
    pub(crate) sprite_created: GpuCreationCounts,
    /// The model cache step: the set's offers entered after the publish
    /// (`inserted`), then one sweep after the model install (`freed`, every
    /// entry nothing referenced: a released level's, an over-prediction's),
    /// and what the cache held after (`retained`).
    pub(crate) model_cache: Option<ModelCacheCommit>,
}

impl LevelCommitReport {
    /// What the commit created outside every counted fallback: zero by the
    /// commit's contract. A publish that created something without counting
    /// an extent rebuild, a tier reconcile or a glossy target build counts
    /// here.
    pub(crate) fn uncounted_creations(&self) -> GpuCreationCounts {
        let counted =
            self.extent_rebuilds + self.reflection_tier_rebuilds + self.glossy_target_builds;
        let publish = if counted > 0 {
            self.publish_created
        } else {
            GpuCreationCounts::default()
        };
        self.created.since(add_creation_counts(
            publish,
            add_creation_counts(self.model_miss_created, self.sprite_created),
        ))
    }

    /// Say so when the commit, all of it run, broke that contract.
    pub(crate) fn warn_of_uncounted_creations(&self) {
        let uncounted = self.uncounted_creations();
        if uncounted.total() > 0 {
            log::warn!(
                "[Loader] the level commit created GPU objects outside its counted fallbacks: {uncounted:?}"
            );
        }
    }
}

/// `a` plus `b`, kind by kind.
pub(crate) fn add_creation_counts(a: GpuCreationCounts, b: GpuCreationCounts) -> GpuCreationCounts {
    GpuCreationCounts {
        buffers: a.buffers + b.buffers,
        textures: a.textures + b.textures,
        bind_groups: a.bind_groups + b.bind_groups,
        pipelines: a.pipelines + b.pipelines,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A glossy level's publish builds its targets there, never in its build:
    // a counted glossy target build accounts for what the publish created,
    // and the same creations uncounted read as outside the contract.
    #[test]
    fn a_counted_glossy_target_build_accounts_for_the_publish_creations() {
        let publish = GpuCreationCounts {
            buffers: 1,
            textures: 5,
            bind_groups: 4,
            pipelines: 0,
        };
        let mut report = LevelCommitReport {
            created: publish,
            publish_created: publish,
            ..LevelCommitReport::default()
        };
        assert_eq!(report.uncounted_creations(), publish);
        report.glossy_target_builds = 1;
        assert_eq!(report.uncounted_creations(), GpuCreationCounts::default());
    }
}
