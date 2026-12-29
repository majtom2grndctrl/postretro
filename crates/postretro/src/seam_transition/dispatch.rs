//! Starting the load a frame picked, and why one ends.
//! See: context/lib/entity_model.md §7e

use std::sync::Arc;

use super::{Prefetch, SeamTransition};
use crate::App;
use crate::startup::LevelSource;
use crate::startup::level_loads::SetBuild;

/// Why the load for a seam stopped being one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrefetchEnd {
    /// No player's eye is in the seam's window.
    WindowEmpty,
    /// The level has no window at the seam.
    NoEntryWindow,
    /// Another seam is loaded for.
    Superseded,
    /// The running level's pools need its room.
    NeedGrowth,
    Failed,
    /// The running level is leaving, or its load was cancelled for no other
    /// reason here.
    LevelGone,
    /// It is the level being committed.
    Swapped,
}

impl PrefetchEnd {
    /// The same load would only fail again.
    fn is_failure(self) -> bool {
        matches!(self, Self::NoEntryWindow | Self::Failed)
    }
}

impl SeamTransition {
    /// The load of `generation` ends. Does nothing for one that is no
    /// prefetch, or whose end is already told.
    pub(crate) fn end_load(&mut self, generation: u64, why: PrefetchEnd) {
        let ended = self.prefetch.take_if(|held| held.generation == generation);
        let Some(Prefetch { seam, .. }) = ended else {
            return;
        };
        self.target = None;
        if why.is_failure() {
            self.fail(seam);
        }
    }

    fn fail(&mut self, seam: u16) {
        if !self.failed.contains(&seam) {
            self.failed.push(seam);
        }
    }
}

impl App {
    /// At the redraw boundary, once its requests are drained: start loading for
    /// the seam the last frame picked, beside the running level. At most one
    /// load starts a frame, and a level change drained first leaves no target.
    pub(crate) fn dispatch_prefetch_target(&mut self) {
        let transition = &self.seam_transition;
        let Some(seam) = transition.target else {
            return;
        };
        let loads = transition.prefetch.is_some_and(|held| held.seam == seam);
        if loads || transition.failed.contains(&seam) {
            return;
        }
        let record = self
            .level
            .as_ref()
            .and_then(|level| level.seams.seams.get(usize::from(seam)));
        let Some((name, target)) =
            record.map(|record| (Arc::<str>::from(&*record.name), record.target.clone()))
        else {
            return;
        };
        let Some(load) = self.resolve_level_source(LevelSource::Catalog(target)) else {
            self.refuse_target(seam);
            return;
        };
        self.end_prefetch(PrefetchEnd::Superseded);
        let begun = self.begin_level_load_beside(load, SetBuild::ThroughSeam(Arc::clone(&name)));
        let generation = self.level_loads.active().map(|active| active.generation);
        let Some(generation) = generation.filter(|_| begun) else {
            self.refuse_target(seam);
            return;
        };
        log::info!("[Loader] loading ahead through seam `{name}`");
        self.seam_transition.target = Some(seam);
        self.seam_transition.prefetch = Some(Prefetch { seam, generation });
    }

    /// `seam`'s load could not start. It warned of why, and would again on
    /// every frame.
    fn refuse_target(&mut self, seam: u16) {
        self.seam_transition.target = None;
        self.seam_transition.fail(seam);
    }

    /// Stop the load beside the running level, for `why`. Returns whether there
    /// was one.
    pub(crate) fn end_prefetch(&mut self, why: PrefetchEnd) -> bool {
        let beside = self.level_loads.active().filter(|load| load.is_beside());
        let Some(generation) = beside.map(|load| load.generation) else {
            return false;
        };
        self.seam_transition.end_load(generation, why);
        self.cancel_beside_level_load()
    }
}
