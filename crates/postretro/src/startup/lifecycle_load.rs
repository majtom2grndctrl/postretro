//! The level-load state machine's App side: starting a load, dispatching its
//! stages, the Loading frame that polls the load, holds its bundle until it
//! settles and then commits it, and cancellation (supersede, a queued unload,
//! suspend) with every cancelled load's stages handed to the App's one
//! retirement list. Nothing here waits on a stage thread or the GPU.
//! See: context/lib/boot_sequence.md §1 (Loading screen), §4 · context/plans/done/level-load-pipeline/index.md (Cancellation, The commit cannot fail on level data, Settings and scene extent, dispatch to commit) · research.md §9 (P1–P8, P10, P12, P20, P22, P24)

use super::lifecycle_bundle_ready::BundlePoll;
use super::*;
use crate::level_load::LevelLoadFailure;
use crate::seam_transition::PrefetchEnd;
use crate::startup::level_loads::{ActivePhase, LoadOrder};
use crate::startup::loading_screen::{LoadingFrame, LoadingStep};

impl App {
    /// Start a load: the loading screen and a queued load under the next
    /// generation, then dispatch its stages at once when nothing blocks it.
    ///
    /// A load still in flight is superseded: its stages are cancelled and
    /// retire, it reports nothing, and the loading screen keeps its tree and
    /// UI clock, shows the new level's name and restarts the bar at 0 on the
    /// new load's own counter, which the old stages never credit.
    pub(in crate::startup) fn begin_level_load(&mut self, load: InFlightLevelLoad) {
        let superseded = self.cancel_active_level_load();
        if superseded {
            // The superseded load's arrivals never reach a level, and a CLI
            // boot load superseded while it settled leaves a runtime load.
            self.clear_seam_crossing();
            self.boot_load = false;
        }
        self.level_timings = StartupTimings::new();
        let progress = superseded
            .then(|| self.supersede_loading_screen(&load.entry))
            .flatten()
            .unwrap_or_else(|| self.begin_loading_screen(&load.entry));
        self.level_loads
            .start(load.map_path.clone(), load.content_root.clone(), progress);
        self.level_load = Some(load);
        self.boot_state = BootState::Loading;
        self.try_dispatch_level_load();
    }

    /// Dispatch the queued load's stages when nothing blocks them: a
    /// full-ready renderer and the session exist, and no older generation's
    /// stages still run (generations never overlap, pin P4; after a suspend
    /// the resumed load waits for the old device's stages, pin P6). A load
    /// never dispatches against a renderer that is not full-ready: it stays
    /// queued, doing no stage work (pin P12), so every production bundle
    /// carries a resident set. The tiers are read here, at dispatch (pin
    /// P21). A load beside a running level dispatches by the same rules.
    /// Never waits.
    pub(in crate::startup) fn try_dispatch_level_load(&mut self) {
        let Some(active) = self.level_loads.active() else {
            return;
        };
        if !matches!(active.phase, ActivePhase::Queued) {
            return;
        }
        if !self.stage_retirements.is_empty() || self.session.is_none() {
            return;
        }
        if !self
            .renderer
            .as_ref()
            .is_some_and(crate::render::Renderer::is_full_ready)
        {
            return;
        }
        let (generation, set_build, map_path, content_root, progress) = (
            active.generation,
            active.set_build.clone(),
            active.map_path.clone(),
            active.content_root.clone(),
            std::sync::Arc::clone(&active.progress),
        );
        let loading_screen_order = matches!(active.order, LoadOrder::LoadingScreen);
        let group = match self.load_pool.get_or_build() {
            Ok(pool) => pool.group(),
            Err(error) => {
                // Left queued: the next Loading frame routes the failure.
                self.level_loads.pending_dispatch_failure = Some(LevelLoadFailure::dispatch(
                    format!("the engine load pool could not start: {error}"),
                ));
                return;
            }
        };
        // While this load is uncommitted and no level runs, an uncaptured
        // wgpu error is this load's failure, not wgpu's panic: armed before
        // any of its stages starts, under its generation, so an error held
        // for a cancelled load never reaches a later one. Beside a running
        // level an uncaptured error cannot be told from the running level's
        // own, so the capture stays disarmed and wgpu's default holds; the
        // errors the upload thread's scopes catch still fail the load.
        let capture = loading_screen_order && !self.level_is_installed_state();
        if capture && let Some(renderer) = self.renderer.as_ref() {
            renderer.arm_load_error_capture(generation);
        }
        #[cfg(feature = "dev-tools")]
        let renderer = self.renderer.as_ref();
        #[cfg(feature = "dev-tools")]
        let told = renderer.and_then(|renderer| renderer.mark_call("load_dispatch"));
        let stages =
            self.begin_level_load_stages(group, map_path, content_root, &set_build, progress);
        #[cfg(feature = "dev-tools")]
        drop(told);
        let Some(stages) = stages else {
            if capture && let Some(renderer) = self.renderer.as_ref() {
                renderer.disarm_load_error_capture();
            }
            return;
        };
        #[cfg(test)]
        self.level_loads
            .test
            .dispatched
            .push((generation, self.level.is_some()));
        if let Some(active) = self.level_loads.active_mut() {
            active.phase = ActivePhase::Staged(Box::new(stages));
            active.error_capture_armed = capture;
        }
        self.level_timings.record("load_dispatch");
    }

    pub(in crate::startup) fn run_loading_frame(
        &mut self,
        event_loop: &ActiveEventLoop,
        frame_dt: f32,
    ) -> bool {
        let frame = self.step_loading_frame(event_loop, frame_dt);
        if frame == LoadingFrame::Paint {
            // Loading redraws unconditionally; painting never advances state.
            self.paint_loading_frame(event_loop, frame_dt);
            self.request_redraw();
        }
        frame == LoadingFrame::Committed
    }

    /// One Loading frame up to its paint: poll the transport (a load may
    /// outlast the netcode timeout), then decide the step. A ready bundle is
    /// held, from this frame on, until a held frame decides its settle; the
    /// next redraw commits it with no transport poll of its own. A request
    /// queued by then cancels the load at the next drain instead, so it is
    /// held once more.
    pub(in crate::startup) fn step_loading_frame(
        &mut self,
        event_loop: &impl LoopExit,
        frame_dt: f32,
    ) -> LoadingFrame {
        let commits = self.settle_release_decided() && self.level_requests.is_empty();
        if !commits {
            let _ = self.poll_world_less_transport(frame_dt);
            #[cfg(test)]
            {
                self.level_loads.test.transport_polls += 1;
                if let Some(received) = self.level_loads.test.on_transport_poll.take() {
                    received(self);
                }
            }
        }
        match self.next_loading_step() {
            LoadingStep::Paint => {
                self.step_loading_pools();
                LoadingFrame::Paint
            }
            LoadingStep::Hold if commits => {
                self.commit_settled_load();
                LoadingFrame::Committed
            }
            LoadingStep::Hold if self.step_held_bundle(event_loop) => LoadingFrame::Paint,
            LoadingStep::Hold => LoadingFrame::Ended,
            LoadingStep::Fail(failure) => {
                self.finish_level_failure(failure.to_string(), event_loop);
                LoadingFrame::Ended
            }
        }
    }

    /// Decide one Loading frame: dispatch a queued load when it may start, then
    /// poll the load once; nothing here blocks.
    pub(in crate::startup) fn next_loading_step(&mut self) -> LoadingStep {
        if let Some(failure) = self.level_loads.pending_dispatch_failure.take() {
            return LoadingStep::Fail(failure);
        }
        self.try_dispatch_level_load();
        match self.poll_active_bundle() {
            BundlePoll::Pending => LoadingStep::Paint,
            BundlePoll::Held => LoadingStep::Hold,
            BundlePoll::Failed(failure) => LoadingStep::Fail(failure),
        }
    }

    /// End the active load's tenure without reporting anything: cancel its
    /// stages (a cancelled load's errors, the cancel included, reach no
    /// failure path, pin P20), hand them to the retirement list, and disarm
    /// the uncaptured-error capture. A load holding its checked bundle releases
    /// the bundle's set and what streams into it, and withdraws the level it
    /// named to its clients; its stages already retire.
    /// Returns whether a load was active.
    pub(in crate::startup) fn cancel_active_level_load(&mut self) -> bool {
        let Some(active) = self.level_loads.take_active() else {
            return false;
        };
        self.seam_transition
            .end_load(active.generation, PrefetchEnd::LevelGone);
        if active.error_capture_armed
            && let Some(renderer) = self.renderer.as_ref()
        {
            renderer.disarm_load_error_capture();
        }
        match active.phase {
            ActivePhase::Queued => {}
            ActivePhase::Staged(stages) => {
                let retirement = stages.cancel(self.renderer.as_mut());
                self.stage_retirements
                    .push_load(active.generation, retirement);
            }
            ActivePhase::Ready(held) => {
                // The model entries it would have offered drop uncommitted.
                if let Some(set) = held.bundle.set {
                    self.release_bundle_set(set);
                }
                if held.named_when_ready {
                    self.withdraw_level_name();
                }
            }
        }
        self.level_loads.pending_dispatch_failure = None;
        true
    }

    /// [`Self::cancel_active_level_load`] for a load that failed: the same
    /// hand-off, under the name its callers mean.
    pub(in crate::startup) fn retire_active_level_load(&mut self) {
        self.cancel_active_level_load();
    }

    /// An unload request drained while a load is in flight: cancel the load
    /// and enter Frontend, ending its loading screen (pin P3). A backdrop
    /// arrives only through a load the same return already queued (pin P24).
    pub(in crate::startup) fn abandon_level_load_for_frontend(&mut self) {
        if self.boot_state != BootState::Loading || !self.cancel_active_level_load() {
            return;
        }
        self.clear_seam_crossing();
        self.level_load = None;
        self.boot_load = false;
        self.end_loading_screen();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.clear_splash();
        }
        self.boot_state = BootState::Frontend;
        self.request_redraw();
    }

    /// Suspend, before the renderer drops: cancel the load in flight. A set
    /// it received is released on the renderer that holds it, every builder
    /// clone drops (so the retired upload thread's channel can close), a
    /// ready bundle drops uncommitted with every model entry it would have
    /// offered (pin P7), and its stages join through the retirement list on
    /// later frames, Booting and Splash included (pins P6, P22).
    pub(crate) fn cancel_level_load_for_suspend(&mut self) {
        self.clear_seam_crossing();
        self.cancel_active_level_load();
    }
}
