//! One frame's step: the facts read off the App, and the policy's answer
//! turned into asks, warnings and a release.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use postretro_level_format::lightmap_pool::PoolKind;

use super::SeamPools;
use super::asks::{RendererPools, take_need_growth};
use super::policy::{EntryWindow, Facts, HeldLevel, Release};
use super::turns::Family;
use crate::App;
use crate::level_load::SeamLoad;
use crate::render::{BesideRelease, GuardedPools, LevelSetId, LightmapPoolStepCause, Renderer};
use crate::seam_transition::{EyeCells, PrefetchEnd, SeamTransition, Viewer};
use crate::session::level_streaming::SessionStreaming;
use crate::startup::level_loads::{ActivePhase, LevelLoads, SetBuild};

impl App {
    /// Size the running level's pools for where its players' eyes are, let go
    /// of the level beside when it must, and let at most one waiting change
    /// start. Once a Running frame, once [`EyeCells`] holds its eyes and before
    /// its streaming drains.
    pub(crate) fn step_seam_pools(&mut self) {
        let falls_back = self.falls_back_with_the_held_load();
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        self.seam_pools.follow_running(renderer.active_level_set());
        let streaming = self.session.as_mut().map(|session| &mut session.streaming);
        self.seam_pools
            .follow_held(&self.level_loads, renderer, streaming);
        let release =
            self.seam_pools
                .release(&self.eye_cells, &self.seam_transition, falls_back, renderer);
        if let Some(release) = release {
            self.release_for_window(release);
        }
        if let (Some(renderer), Some(session)) = (self.renderer.as_mut(), self.session.as_mut()) {
            let holds = self.level_loads.beside_active();
            self.seam_pools
                .size_running(renderer, &mut session.streaming, &self.eye_cells, holds);
        }
        self.weigh_pool_changes();
    }

    /// The pools of a load behind a loading screen, once a Loading frame and
    /// before it drains any streaming. One that ran beside a level until then may
    /// wait for its first pools or for a growth: it gets them once the level that
    /// left holds nothing, with nothing weighed any more.
    pub(crate) fn step_loading_pools(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            let streaming = self.session.as_mut().map(|session| &mut session.streaming);
            self.seam_pools
                .follow_held(&self.level_loads, renderer, streaming);
        }
        self.weigh_pool_changes();
    }

    /// Let at most one waiting change of the pools of two levels start: once a
    /// frame that drains either's streaming, before it does. A growth the
    /// running level needs that does not fit releases the level beside.
    pub(crate) fn weigh_pool_changes(&mut self) {
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };
        let swap_queued = self.seam_transition.swap_queued();
        let Some(BesideRelease {
            growth,
            projected_bytes,
        }) = renderer.weigh_residency_changes(swap_queued)
        else {
            return;
        };
        let pools = match growth.pools {
            GuardedPools::Lightmap => "lightmap",
            GuardedPools::Sh => "SH",
            GuardedPools::First => "first",
        };
        let map = self.beside_map();
        let warns = self.seam_transition.gives_way_to_a_need();
        if self.end_prefetch(PrefetchEnd::NeedGrowth) && warns {
            log::warn!(
                "[Streaming] the running level's {pools} pools need a growth that would hold \
                 {projected_bytes} bytes beside {map}, past the GPU memory target; the level \
                 beside is released"
            );
        }
    }

    pub(crate) fn release_for_window(&mut self, release: Release) {
        if release == Release::WindowEmpty {
            self.end_prefetch(PrefetchEnd::WindowEmpty);
            return;
        }
        let map = self.beside_map();
        let seam = self
            .level_loads
            .active()
            .and_then(|active| match &active.set_build {
                SetBuild::ThroughSeam(seam) => Some(seam.to_string()),
                SetBuild::AtOnce | SetBuild::Parked => None,
            });
        if self.end_prefetch(PrefetchEnd::NoEntryWindow) {
            log::warn!(
                "[Loader] {map} has no window at seam `{}`, so it is not loaded beside the \
                 running level",
                seam.unwrap_or_default(),
            );
        }
    }

    fn beside_map(&self) -> String {
        self.level_loads
            .active()
            .map(|active| active.map_path.display().to_string())
            .unwrap_or_default()
    }
}

impl SeamPools {
    /// Learn what the held load's stages told since the last frame, and price
    /// it for the fit guard. Once its set arrives, expect the growths its
    /// settling needs.
    fn follow_held(
        &mut self,
        loads: &LevelLoads,
        renderer: &mut Renderer,
        streaming: Option<&mut SessionStreaming>,
    ) {
        let active = loads.active();
        let generation = active.map(|active| active.generation);
        self.held
            .take_if(|held| Some(held.generation) != generation);
        let (Some(held), Some(active)) = (self.held.as_mut(), active) else {
            return;
        };
        let stages = match &active.phase {
            ActivePhase::Queued => return,
            ActivePhase::Staged(stages) => stages,
            ActivePhase::Ready(ready) => {
                // Both may come between two frames.
                held.set = ready.bundle.set;
                if let (EntryWindow::Unread, Some(load)) = (held.entry_window(), &ready.bundle.seam)
                {
                    held.note_load(load);
                }
                if let (false, Some(set), Some(streaming)) =
                    (held.quiet, ready.bundle.set, streaming)
                {
                    held.quiet = true;
                    for family in Family::ALL {
                        expect_growth(renderer, streaming, set, family, true);
                    }
                }
                return;
            }
        };
        let Some(set) = stages.set() else {
            return;
        };
        held.set = Some(set);
        if held.entry.is_some() || held.missing {
            return;
        }
        let Some(load) = stages.seam_load() else {
            return;
        };
        held.note_load(&load);
        if let SeamLoad::Windowed(windowed) = &*load {
            if windowed.is_lower_bound() {
                log::debug!(
                    "[Streaming] {} is weighed without a model that could not be read",
                    active.map_path.display()
                );
            }
            let bytes = renderer.load_bytes(windowed.price());
            renderer.price_load_beside(set, bytes);
        }
    }

    /// The policy's step: the size wanted is kept for [`Self::size_running`].
    fn release(
        &mut self,
        eyes: &EyeCells,
        transition: &SeamTransition,
        falls_back: bool,
        renderer: &mut Renderer,
    ) -> Option<Release> {
        let running = self.running.as_mut()?;
        let grown = running.turns.below_whole_map_only(
            take_need_growth(renderer, running.set),
            running.asked.lightmap_changed(),
        );
        let decision = running.policy.step(&Facts {
            eyes,
            held: self.held.as_ref().map(|held| HeldLevel {
                exit: &held.exit,
                entry: held.entry_window(),
            }),
            superseded: transition.supersedes_next(),
            grown,
            wait_open: transition.wait_open() || falls_back,
            swap_queued: transition.swap_queued(),
        });
        running.want = decision.want;
        decision.release
    }

    fn size_running(
        &mut self,
        renderer: &mut Renderer,
        streaming: &mut SessionStreaming,
        eyes: &EyeCells,
        holds: bool,
    ) {
        let Some(running) = self.running.as_mut() else {
            return;
        };
        let local = eyes.of(Viewer::Local);
        let moved = std::mem::replace(&mut running.local, local) != local;
        // A level that left still holds bytes until the guard is idle, and so
        // does a lightmap pool just replaced, though its ask is over. Alone,
        // nothing else keeps two changes apart.
        let may_ask = (holds || !renderer.guards_residency())
            && renderer.lightmap_pools_change(running.set) != Ok(true);
        running.turns.step(
            &running.want,
            may_ask,
            moved,
            &mut RendererPools {
                renderer,
                set: running.set,
                asked: &mut running.asked,
            },
        );
        for (family, quiet) in Family::ALL.into_iter().zip(&mut running.quiet) {
            let expects = running.turns.expects_growth(family, local);
            let lands_quiet = family == Family::Lightmap && *quiet;
            if lands_quiet && lightmap_growth_open(renderer, running.set) {
                continue;
            }
            if *quiet != expects {
                *quiet = expects;
                expect_growth(renderer, streaming, running.set, family, expects);
            }
        }
    }
}

/// Whether a growth the lightmap's demand needs is sized or under way. It
/// warns as it lands, by when the eye may have come back.
fn lightmap_growth_open(renderer: &Renderer, set: LevelSetId) -> bool {
    let sized = PoolKind::ALL.into_iter().any(|kind| {
        let step = renderer.lightmap_pool_step(set, kind).ok().flatten();
        step.is_some_and(|step| step.cause == LightmapPoolStepCause::NeedGrowth)
    });
    sized || renderer.lightmap_pools_change(set) == Ok(true)
}

/// Whether growths of `family` up to its whole map's size go unwarned: the
/// pools stand below it on purpose, and what the level draws or settles on is
/// where they were not sized for.
fn expect_growth(
    renderer: &mut Renderer,
    streaming: &mut SessionStreaming,
    set: LevelSetId,
    family: Family,
    expects: bool,
) {
    match family {
        Family::Lightmap => {
            let layers = expects
                .then(|| renderer.lightmap_whole_map_layers(set).ok())
                .flatten()
                .unwrap_or_default();
            if let Some(lightmap) = streaming.load_mut(set).and_then(|load| load.lightmap_mut()) {
                lightmap.expect_growth_within(layers);
            }
        }
        Family::Sh => {
            let bound = expects
                .then(|| renderer.sh_whole_map_bound(set).ok())
                .flatten();
            // A family that stopped streaming grows no more.
            let _ = renderer.expect_sh_pool_growth_within(set, bound);
        }
    }
}
