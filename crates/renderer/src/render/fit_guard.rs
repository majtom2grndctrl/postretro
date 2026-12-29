//! While two levels' pools share the GPU memory target: grants one change of
//! residency at a time, and only one whose projected peak fits.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)
//!
//! `postretro_render_cpu::fit_guard` decides. Here the renderer reads where
//! both levels' pools stand, applies the answer as permits on them, and follows
//! the one change let start to its end. Every pool stands refused meanwhile. A
//! level alone is never weighed: its pools grow as they need.

use postretro_level_format::memory_target::GPU_MEMORY_TARGET_BYTES;
use postretro_memory::{Family, Lifetime, StepPeak};
use postretro_render_cpu::fit_guard::{
    ChangeCause, FitDecision, FitFacts, FitWait, PassedOver, WaitingChange, decide,
};

mod awaited;
mod facts;
mod price;

use super::Renderer;
use super::level_build::{BuildProgress, LevelSetBuilder, LevelSetBuilderProbe};
use super::level_resource_set::LevelSetId;
use super::shadow_tier::ShadowTier;
pub(super) use facts::Permit;
use facts::PoolsState;
pub use price::{LoadBytes, LoadPrice};

/// Weighings a change let start has to begin in. A regrow takes two drains; a
/// level whose drains find no room takes more.
const GRANT_WEIGHINGS: u32 = 8;

/// The pools of a level that change size together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardedPools {
    /// Every pool of a level that holds none yet.
    First,
    Lightmap,
    Sh,
}

/// One change of residency the guard weighs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuardedChange {
    pub set: LevelSetId,
    pub pools: GuardedPools,
}

impl GuardedChange {
    pub(super) fn first(set: LevelSetId) -> Self {
        let pools = GuardedPools::First;
        Self { set, pools }
    }

    pub(super) fn lightmap(set: LevelSetId) -> Self {
        let pools = GuardedPools::Lightmap;
        Self { set, pools }
    }

    pub(super) fn sh(set: LevelSetId) -> Self {
        let pools = GuardedPools::Sh;
        Self { set, pools }
    }
}

/// The running level needs `growth`, which does not fit beside the other level:
/// release that one, and warn of it. The growth starts once its pools left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use = "the growth waits until the level beside is released"]
pub struct BesideRelease {
    pub growth: GuardedChange,
    /// What the ledger would hold at the growth's peak.
    pub projected_bytes: u64,
}

/// A change the guard let start, once it is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeighedChange {
    pub change: GuardedChange,
    pub cause: ChangeCause,
    pub projected_bytes: u64,
    /// The most the ledger held from its grant to its end.
    pub peak_bytes: u64,
}

/// The renderer's fit guard: idle but for its target until a load beside the
/// running level is guarded.
pub(super) struct FitGuard {
    target_bytes: u64,
    scope: Option<Scope>,
    ended: Option<WeighedChange>,
}

impl Default for FitGuard {
    fn default() -> Self {
        Self {
            target_bytes: GPU_MEMORY_TARGET_BYTES,
            scope: None,
            ended: None,
        }
    }
}

impl FitGuard {
    /// The change of the level beside that the running level's growth waits
    /// behind.
    fn awaited(&self) -> Option<GuardedChange> {
        self.scope.as_ref()?.awaited
    }
}

/// From a second level's guarding until one level's bytes are left.
#[derive(Default)]
struct Scope {
    /// Every level that may hold bytes.
    levels: Vec<LevelSetId>,
    first: Option<FirstAllocation>,
    granted: Option<Granted>,
    passed: PassedOver<GuardedChange>,
    awaited: Option<GuardedChange>,
    /// The running level's needed growth was answered with a release, or
    /// refused before a queued swap: each once while it waits.
    release_told: bool,
    refusal_logged: bool,
}

/// The pools a load beside has yet to make.
struct FirstAllocation {
    set: LevelSetId,
    /// `None` until the caller knows: the pools wait for it.
    price: Option<LoadBytes>,
    /// Its textures and models were let go to upload.
    assets_released: bool,
}

struct Granted {
    waited: WaitingChange<GuardedChange>,
    projected_bytes: u64,
    peak: StepPeak,
    begun: bool,
    weighings: u32,
}

/// What one weighing read.
#[derive(Default)]
struct Reading {
    waiting: Vec<WaitingChange<GuardedChange>>,
    /// What each change begun and not over belongs to.
    changing: Vec<GuardedChange>,
}

impl Renderer {
    /// The bytes two levels' pools may peak at together, both levels' other
    /// bytes and the device's own included. [`GPU_MEMORY_TARGET_BYTES`] unless
    /// a test sets a smaller one.
    pub fn set_fit_guard_target(&mut self, target_bytes: u64) {
        self.fit_guard.target_bytes = target_bytes;
    }

    /// Guard the load whose set will be `set`, built beside the running level:
    /// from here until one level's bytes are left, each change of either
    /// level's pools waits for [`Self::weigh_residency_changes`]. Call once its
    /// build has begun with its assets and its geometry parked
    /// ([`LevelSetBuilder::park_assets`](super::LevelSetBuilder::park_assets),
    /// [`park_geometry`](super::LevelSetBuilder::park_geometry)), which the
    /// guard then releases. A growth already begun finishes as it began. For a
    /// load ahead of a swap only: one that replaces a level at once is not
    /// guarded.
    pub fn guard_load_beside(&mut self, set: LevelSetId) {
        let scope = self.fit_guard.scope.get_or_insert_default();
        if !scope.levels.contains(&set) {
            scope.levels.push(set);
        }
        scope.first = Some(FirstAllocation {
            set,
            price: None,
            assets_released: false,
        });
        // A growth that still waits must be answered beside this load too.
        scope.release_told = false;
        // For drains of this frame, which may come before a weighing.
        for level in self.guarded_sets() {
            self.permit_guarded(GuardedChange::lightmap(level), Permit::None);
            self.permit_guarded(GuardedChange::sh(level), Permit::None);
        }
    }

    /// Say what the guarded load `set` will hold
    /// ([`load_bytes`](Self::load_bytes)). Its textures and models upload from
    /// the next weighing with no change in flight, and none waiting that the
    /// running level needs: every later change is weighed with them, and one
    /// let start before is over. Its pools wait until this is said and its
    /// build is finished but for them. A shadow tier it makes for itself counts
    /// with them, whole: which caches its lights ask for is not known yet.
    /// Nothing for any other load.
    pub fn price_load_beside(&mut self, set: LevelSetId, bytes: LoadBytes) {
        let own_tier = self
            .level_build(set)
            .and_then(LevelSetBuilderProbe::own_shadow_tier);
        let shadows = own_tier.map_or(0, ShadowTier::most_bytes);
        let first = self.fit_guard.scope.as_mut().and_then(|s| s.first.as_mut());
        if let Some(first) = first.filter(|first| first.set == set) {
            first.price = Some(LoadBytes {
                total: bytes.total.saturating_add(shadows),
                ..bytes
            });
        }
    }

    /// Whether two levels' changes are being weighed.
    pub fn guards_residency(&self) -> bool {
        self.fit_guard.scope.is_some()
    }

    /// Let at most one waiting change start. Call once a frame, after the
    /// frame receives, releases and publishes levels and before its first
    /// streaming drain.
    /// `swap_queued`: the level beside is about to replace the running one, so
    /// nothing releases it; a growth the running level needs that does not fit
    /// is refused instead, with one log line.
    ///
    /// Answers with a release at most once while such a growth waits, and never
    /// for a planned resize or for the level beside's own changes: those wait.
    /// Beside a load that holds nothing yet no release is asked: the growth
    /// starts, past the target too, as it would alone.
    /// Does nothing with no guarded load.
    pub fn weigh_residency_changes(&mut self, swap_queued: bool) -> Option<BesideRelease> {
        let mut scope = self.fit_guard.scope.take()?;
        let leaving = self.follow_levels(&mut scope);
        if scope.levels.len() <= 1 {
            self.end_scope(scope);
            return None;
        }
        let mut reading = self.read_changes(&scope);
        self.follow_grant(&mut scope, &reading);
        scope.passed.mark(&mut reading.waiting);
        let needed = reading.needed();
        if !needed {
            scope.release_told = false;
            scope.refusal_logged = false;
        }
        let in_flight = scope.granted.is_some() || !reading.changing.is_empty();
        // A growth the running level needs goes ahead of them, or a load begun
        // in place of one let go for that growth would be let go for it too.
        if !in_flight && !needed {
            self.release_priced_assets(&mut scope);
        }
        let (held_bytes, owed_bytes) = self.bytes_held_and_owed(&scope);
        let facts = FitFacts {
            target_bytes: self.fit_guard.target_bytes,
            held_bytes,
            owed_bytes,
            in_flight,
            leaving,
            swap_queued,
            beside_empty: self.beside_holds_nothing(&scope),
            waiting: &reading.waiting,
        };
        let mut release = None;
        match decide(&facts) {
            FitDecision::Grant {
                key,
                projected_bytes,
            } => self.grant(&mut scope, &reading, key, projected_bytes),
            FitDecision::ReleaseBeside { projected_bytes } if !scope.release_told => {
                scope.release_told = true;
                release = reading.need().map(|growth| BesideRelease {
                    growth,
                    projected_bytes,
                });
            }
            FitDecision::Wait(FitWait::SwapQueued { projected_bytes }) if !scope.refusal_logged => {
                scope.refusal_logged = true;
                log::info!(
                    "[Renderer] Fit guard: a pool growth the running level needs would hold \
                     {projected_bytes} of {} bytes with a swap queued; refused, and what waits \
                     on it stays missing until the swap",
                    facts.target_bytes,
                );
            }
            FitDecision::ReleaseBeside { .. } | FitDecision::Wait(_) => {}
        }
        let running = self.active_level_set();
        scope.awaited = reading
            .changing
            .iter()
            .copied()
            .find(|change| needed && Some(change.set) != running);
        self.await_change(scope.awaited);
        self.apply_permits(&scope);
        self.fit_guard.scope = Some(scope);
        release
    }

    /// The last change let start that is over, once.
    pub fn take_weighed_change(&mut self) -> Option<WeighedChange> {
        self.fit_guard.ended.take()
    }

    /// `change`'s caller asks another resize: one let start and not begun was
    /// weighed at another size.
    pub(super) fn forget_resize_permit(&mut self, change: GuardedChange) {
        let Some(scope) = self.fit_guard.scope.as_mut() else {
            return;
        };
        scope.granted.take_if(|granted| {
            granted.waited.key == change
                && matches!(
                    granted.waited.cause,
                    ChangeCause::Shrink | ChangeCause::Regrow
                )
        });
        if scope.granted.as_ref().map(|granted| granted.waited.key) != Some(change) {
            self.permit_guarded(change, Permit::None);
        }
    }

    /// Take in levels that appeared and let go of those that left. Whether
    /// bytes are on their way out.
    fn follow_levels(&self, scope: &mut Scope) -> bool {
        let built = self.guarded_sets();
        for &set in &built {
            if !scope.levels.contains(&set) {
                scope.levels.push(set);
            }
        }
        let ledger = self.device.ledger();
        scope.first.take_if(|first| {
            built.contains(&first.set)
                || match self.load_progress(first.set) {
                    BuildProgress::Open | BuildProgress::Parked => false,
                    BuildProgress::Failed => true,
                    // Built and not received holds bytes; dropped, none.
                    BuildProgress::Released => {
                        ledger.lifetime_bytes(first.set.lifetime()) == 0
                            && self.level_set_has_left(first.set)
                    }
                }
        });
        let loading = scope.first.as_ref().map(|first| first.set);
        let stays = |set: &LevelSetId| built.contains(set) || Some(*set) == loading;
        scope
            .levels
            .retain(|set| stays(set) || !self.level_set_has_left(*set));
        ledger.lifetime_bytes(Lifetime::Retiring) > 0 || !scope.levels.iter().all(stays)
    }

    fn load_progress(&self, set: LevelSetId) -> BuildProgress {
        self.level_build(set)
            .map_or(BuildProgress::Released, LevelSetBuilderProbe::progress)
    }

    fn level_build(&self, set: LevelSetId) -> Option<&LevelSetBuilderProbe> {
        let builds = &self.full.as_ref()?.level_builds;
        builds
            .iter()
            .find(|(build, _)| *build == set)
            .map(|(_, probe)| probe)
    }

    fn load_build(&self, set: LevelSetId) -> Option<LevelSetBuilder> {
        self.level_build(set)?.builder()
    }

    fn read_changes(&self, scope: &Scope) -> Reading {
        let running = self.active_level_set();
        let granted = scope.granted.as_ref().map(|granted| granted.waited.key);
        let sets = self.guarded_sets();
        let read = |needed| {
            let mut reading = Reading::default();
            for &set in &sets {
                for change in [GuardedChange::lightmap(set), GuardedChange::sh(set)] {
                    let granted = granted == Some(change);
                    let state = self.guarded_pools(change, Some(set) == running, granted, needed);
                    if state == PoolsState::Changes {
                        reading.changing.push(change);
                    }
                    reading.waiting.extend(state.waiting(change));
                }
            }
            reading
        };
        let mut reading = read(false);
        if reading.needed() {
            reading = read(true);
        }
        if let Some(first) = &scope.first {
            let key = GuardedChange::first(first.set);
            if granted == Some(key) {
                reading.changing.push(key);
            } else if let Some(price) = first.price
                && self.load_progress(first.set) == BuildProgress::Parked
            {
                // What was let go to upload is owed, whatever starts.
                let let_go = if first.assets_released {
                    price.parked
                } else {
                    0
                };
                let parked_whole = self.parked_bytes_made(first).max(let_go);
                reading.waiting.push(WaitingChange {
                    key,
                    cause: ChangeCause::FirstAllocation,
                    transient_bytes: price.total.saturating_sub(parked_whole),
                    passed_over: false,
                });
            }
        }
        reading
    }

    /// What the ledger would hold with the guarded load's pools made.
    #[cfg(test)]
    pub(super) fn projected_first_allocation(&self) -> Option<u64> {
        let scope = self.fit_guard.scope.as_ref()?;
        let reading = self.read_changes(scope);
        let first = |change: &&WaitingChange<_>| change.cause == ChangeCause::FirstAllocation;
        let first = reading.waiting.iter().find(first)?;
        let (held, owed) = self.bytes_held_and_owed(scope);
        Some(held + owed + first.transient_bytes)
    }

    /// What a load still building has made of what its price holds back: its own
    /// rows, and the models it offers the cache, which are the device's. Its
    /// sprites are in no price and are never parked, so they are left out.
    fn parked_bytes_made(&self, first: &FirstAllocation) -> u64 {
        let models = self
            .level_build(first.set)
            .and_then(LevelSetBuilderProbe::device_model_bytes)
            .unwrap_or(0);
        let ledger = self.device.ledger();
        let set = first.set.lifetime();
        // In this order, a sprite made between the reads counts as still to come.
        let own = ledger.lifetime_bytes(set);
        models + own.saturating_sub(ledger.bytes_of(Family::Particles, set))
    }

    /// What is held, and what may yet be allocated that no change's own bytes
    /// count: the device's staging, which any of them can make, and the textures
    /// and models a load was let go to upload. So every projection counts both.
    ///
    /// Other threads make textures and models, and make and drop staging,
    /// between the reads. Their order counts such bytes twice, never not at all.
    fn bytes_held_and_owed(&self, scope: &Scope) -> (u64, u64) {
        let ledger = self.device.ledger();
        let parked = self.parked_bytes_to_come(scope);
        let staging_before = price::staging_to_come(ledger);
        let held = ledger.held_bytes();
        let staging = staging_before.max(price::staging_to_come(ledger));
        (held, staging.saturating_add(parked))
    }

    /// The load beside made none of what its price holds back.
    fn beside_holds_nothing(&self, scope: &Scope) -> bool {
        let first = scope.first.as_ref();
        first.is_some_and(|first| !first.assets_released && self.parked_bytes_made(first) == 0)
    }

    /// What a load's textures and models have yet to allocate, once let go.
    fn parked_bytes_to_come(&self, scope: &Scope) -> u64 {
        let Some(first) = scope.first.as_ref() else {
            return 0;
        };
        // Nothing of an ended build is to come.
        if matches!(
            self.load_progress(first.set),
            BuildProgress::Released | BuildProgress::Failed
        ) {
            return 0;
        }
        let released = first.price.filter(|_| first.assets_released);
        released.map_or(0, |price| {
            price.parked.saturating_sub(self.parked_bytes_made(first))
        })
    }

    /// Where the change let start stands: over, begun, or let go of because it
    /// did not begin, was weighed at another size, or the running level's
    /// needed growth came first. One let go of lets the others go first. One
    /// that is over does not: its key may ask another change, a level's mask
    /// pool after its lightmap's.
    fn follow_grant(&mut self, scope: &mut Scope, reading: &Reading) {
        let Some(granted) = scope.granted.as_mut() else {
            return;
        };
        let key = granted.waited.key;
        granted.weighings += 1;
        if reading.changing.contains(&key) {
            granted.begun = true;
            return;
        }
        let waits = reading.waiting.iter().find(|change| change.key == key);
        let stands = !granted.begun
            && waits == Some(&granted.waited)
            && granted.weighings <= GRANT_WEIGHINGS
            && (granted.waited.cause == ChangeCause::RunningNeed || !reading.needed());
        if stands {
            return;
        }
        // A clearing set aside is not over: it is weighed again.
        let over = granted.begun && !self.still_asks(key);
        let granted = scope.granted.take().expect("read above");
        if !over {
            scope.passed.note(key);
            return;
        }
        let peak_bytes = granted.peak.close();
        log::debug!(
            "[Renderer] Fit guard: {key:?} is over, {} bytes projected and {peak_bytes} held",
            granted.projected_bytes,
        );
        self.fit_guard.ended = Some(WeighedChange {
            change: key,
            cause: granted.waited.cause,
            projected_bytes: granted.projected_bytes,
            peak_bytes,
        });
    }

    fn grant(
        &mut self,
        scope: &mut Scope,
        reading: &Reading,
        key: GuardedChange,
        projected_bytes: u64,
    ) {
        let waited = reading.waiting.iter().find(|change| change.key == key);
        let waited = WaitingChange {
            passed_over: false,
            ..*waited.expect("a waiting change is granted")
        };
        log::debug!(
            "[Renderer] Fit guard: {key:?} starts ({:?}), {projected_bytes} bytes projected",
            waited.cause,
        );
        scope.granted = Some(Granted {
            waited,
            projected_bytes,
            peak: self.device.ledger().open_step_peak(),
            begun: key.pools == GuardedPools::First,
            weighings: 0,
        });
        if key.pools == GuardedPools::First {
            self.release_parked_load(key.set);
        }
    }

    /// Let a priced load's textures and models upload.
    fn release_priced_assets(&self, scope: &mut Scope) {
        let priced = scope.first.as_mut().filter(|first| first.price.is_some());
        let Some(first) = priced else {
            return;
        };
        first.assets_released = true;
        if let Some(build) = self.load_build(first.set) {
            build.release_assets();
        }
    }

    fn release_parked_load(&self, set: LevelSetId) {
        if let Some(build) = self.load_build(set) {
            build.release_geometry();
        }
    }

    /// Refuse every pool but the one let start, and that one too once a permit
    /// has nothing left to let begin.
    fn apply_permits(&mut self, scope: &Scope) {
        for set in self.guarded_sets() {
            for change in [GuardedChange::lightmap(set), GuardedChange::sh(set)] {
                let granted = scope
                    .granted
                    .as_ref()
                    .filter(|granted| granted.waited.key == change);
                let permit = match granted {
                    None => Permit::None,
                    Some(granted) if granted.begun && !self.still_asks(change) => Permit::None,
                    Some(granted) => match granted.waited.cause {
                        ChangeCause::RunningNeed | ChangeCause::BesideNeed => Permit::Growth,
                        ChangeCause::Shrink | ChangeCause::Regrow => Permit::Resize,
                        ChangeCause::FirstAllocation => Permit::None,
                    },
                };
                self.permit_guarded(change, permit);
            }
        }
    }

    /// Whether `change`, begun, still reads its permit: a shrink does until its
    /// smaller generation is asked for.
    fn still_asks(&self, change: GuardedChange) -> bool {
        let Ok(level) = self.level_set(change.set) else {
            return false;
        };
        match change.pools {
            GuardedPools::First => false,
            GuardedPools::Lightmap => level
                .lightmap_resources
                .resizable_stream()
                .is_some_and(|stream| stream.resize_plans()),
            GuardedPools::Sh => level
                .sh_streaming
                .as_ref()
                .and_then(|sh| sh.pool_step())
                .is_some_and(|step| step.stage == super::ShPoolStepStage::Clearing),
        }
    }

    /// One level is left: it grows as a level alone does, and one still loading
    /// makes its pools.
    fn end_scope(&mut self, mut scope: Scope) {
        self.follow_grant(&mut scope, &Reading::default());
        self.await_change(None);
        if let Some(first) = scope.first {
            self.release_parked_load(first.set);
        }
        for set in self.guarded_sets() {
            self.free_guarded(set);
        }
    }
}

impl Reading {
    /// The growth the running level needs, if one waits.
    fn need(&self) -> Option<GuardedChange> {
        let need = |change: &&WaitingChange<_>| change.cause == ChangeCause::RunningNeed;
        let waiting = self.waiting.iter().filter(need);
        waiting
            .min_by_key(|change| change.transient_bytes)
            .map(|change| change.key)
    }

    fn needed(&self) -> bool {
        self.need().is_some()
    }
}
