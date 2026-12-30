//! Starting the load a frame picked, and why one ends.
//! See: context/lib/entity_model.md §7e

use std::sync::Arc;
use std::time::Instant;

use super::report::CrossingNames;
use super::wait::WaitEnd;
use super::{FailedSeam, Prefetch, SeamTransition};
use crate::App;
use crate::startup::LevelSource;
use crate::startup::level_loads::SetBuild;

/// Why the load for a seam stopped being one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrefetchEnd<'a> {
    /// No player's eye is in the seam's window.
    WindowEmpty,
    /// The level has no window at the seam.
    NoEntryWindow,
    /// Another seam is loaded for.
    Superseded,
    /// The running level's pools need its room.
    NeedGrowth,
    /// The player's shadow tier changed: the seam loads again at the new one.
    TierRestart,
    /// The load failed, for this reason.
    Failed(&'a str),
    /// A level change or an unload was asked for.
    LevelRequest,
    Suspend,
    /// This machine left its host's session.
    SessionEnd,
    /// The running level is leaving, or its load was cancelled for no other
    /// reason here.
    LevelGone,
    /// It goes on behind a loading screen.
    Converted,
    /// It is the level being committed.
    Swapped,
}

impl PrefetchEnd<'_> {
    /// The same load would only fail again.
    fn is_failure(self) -> bool {
        matches!(self, Self::NoEntryWindow | Self::Failed(_))
    }
}

impl SeamTransition {
    /// The load of `generation` ends. Does nothing for one that is no
    /// prefetch, or whose end is already told.
    pub(crate) fn end_load(&mut self, generation: u64, why: PrefetchEnd<'_>) {
        let ended = self.prefetch.take_if(|held| held.generation == generation);
        let Some(ended) = ended else {
            return;
        };
        ended.tell_ended(why);
        self.target = None;
        if why.is_failure() {
            // Whoever ends one for want of a window warns of it.
            self.fail(ended.seam, why == PrefetchEnd::NoEntryWindow);
        }
        if why == PrefetchEnd::WindowEmpty {
            self.need_released.take_if(|seam| *seam == ended.seam);
        }
    }

    /// The load of `generation` holds its bundle, told of once.
    pub(crate) fn load_ready(&mut self, generation: u64) {
        let held = self.prefetch.as_mut();
        if let Some(held) = held.filter(|held| held.generation == generation && !held.ready) {
            held.ready = true;
            held.tell_ready();
        }
    }

    /// The load ahead gives way to a growth the running level needs. Whether
    /// that is worth a warning: the first time for its seam while an eye stays
    /// in its window.
    pub(crate) fn gives_way_to_a_need(&mut self) -> bool {
        let Some(seam) = self.prefetch.as_ref().map(|held| held.seam) else {
            return true;
        };
        self.need_released.replace(seam) != Some(seam)
    }

    fn fail(&mut self, seam: u16, warned: bool) {
        if !self.has_failed(seam) {
            self.failed.push(FailedSeam { seam, warned });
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
        if transition.has_failed(seam) {
            return;
        }
        let held = transition.prefetch.as_ref();
        let why = match held.is_some_and(|held| held.seam == seam) {
            true if self.load_ahead_is_at_the_players_tier() => return,
            true => PrefetchEnd::TierRestart,
            false => PrefetchEnd::Superseded,
        };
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
        self.end_prefetch(why);
        let names = CrossingNames {
            seam: name.to_string(),
            from: self.running_level_identity(),
            to: load.identity(),
        };
        let dispatched = Instant::now();
        let begun = self.begin_level_load_beside(load, SetBuild::ThroughSeam(Arc::clone(&name)));
        let generation = self.level_loads.active().map(|active| active.generation);
        let Some(generation) = generation.filter(|_| begun) else {
            self.refuse_target(seam);
            return;
        };
        let prefetch = Prefetch {
            seam,
            generation,
            dispatched,
            ready: false,
            names,
        };
        prefetch.tell_started();
        self.seam_transition.target = Some(seam);
        self.seam_transition.prefetch = Some(prefetch);
    }

    /// Whether the load beside the level draws its shadows at the tier the
    /// player wants now. True until it reads one.
    fn load_ahead_is_at_the_players_tier(&self) -> bool {
        let active = self.level_loads.active();
        let built_at = active.and_then(|active| active.tiers());
        let wanted = self.session.as_ref().map(|session| &session.player_options);
        built_at
            .zip(wanted)
            .is_none_or(|(built, wanted)| built.shadow_quality == wanted.shadow_quality)
    }

    /// `seam`'s load could not start. It warned of why, and would again on
    /// every frame.
    fn refuse_target(&mut self, seam: u16) {
        self.seam_transition.target = None;
        self.seam_transition.fail(seam, true);
    }

    /// Stop the load beside the running level, for `why`. Returns whether there
    /// was one. A wait stands at its door through every end but those that take
    /// the level or its players away.
    pub(crate) fn end_prefetch(&mut self, why: PrefetchEnd<'_>) -> bool {
        self.end_crossing(why);
        let beside = self.level_loads.active().filter(|load| load.is_beside());
        let Some(generation) = beside.map(|load| load.generation) else {
            return false;
        };
        self.seam_transition.end_load(generation, why);
        self.cancel_beside_level_load()
    }

    /// The level is to change, or stop: nobody waits at a door of it, and no swap
    /// leaves it.
    fn end_crossing(&mut self, why: PrefetchEnd<'_>) {
        let ended = match why {
            PrefetchEnd::LevelRequest => WaitEnd::LevelRequest,
            PrefetchEnd::Suspend => WaitEnd::Suspend,
            PrefetchEnd::SessionEnd => WaitEnd::SessionEnd,
            _ => return,
        };
        self.seam_transition.end_wait(ended, Instant::now());
        self.seam_transition.queued = None;
    }
}
