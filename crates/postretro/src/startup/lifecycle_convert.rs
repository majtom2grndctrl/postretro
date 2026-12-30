//! A load ahead of a seam that goes on behind a loading screen: its seam could
//! not swap in time, so the running level unloads as for a classic crossing,
//! and what the load has read, built and streamed by then is kept.
//! See: context/lib/boot_sequence.md §4 (Commit orders) · context/lib/entity_model.md §7e (Seamless crossing)

use std::sync::Arc;
use std::time::Instant;

use super::*;
use crate::seam_transition::PrefetchEnd;
use crate::startup::level_loads::ActivePhase;

impl App {
    /// Cross `seam` behind a loading screen with the load beside the running
    /// level, in whatever phase it is. Does nothing with no such load.
    ///
    /// The level unloads through its seam, so its players' arrivals are read
    /// and its streaming ends. The load then stands as if it had begun behind
    /// the loading screen: a host names a ready level to its clients now, and
    /// it settles afresh on what its first frame will draw. Pools it still
    /// waits for are made once the ones the level leaves are gone
    /// ([`Self::step_loading_pools`]).
    pub(super) fn convert_held_prefetch(&mut self, seam: &str) {
        let Some(generation) = self.level_loads.beside().map(|load| load.generation) else {
            return;
        };
        // Told while the running level is still the one events name.
        self.seam_transition
            .end_load(generation, PrefetchEnd::Converted);
        self.level_timings.record("beside_level");
        self.unload_level_crossing(Some(seam));
        self.level_timings.record("running_release");
        if let Some(load) = self.level_loads.convert_to_loading_screen() {
            self.save_on_level_start(&load, Some(seam));
            self.go_on_behind_a_loading_screen(*load);
        }
    }

    fn go_on_behind_a_loading_screen(&mut self, load: InFlightLevelLoad) {
        let Some(active) = self.level_loads.active_mut() else {
            return;
        };
        let progress = Arc::clone(&active.progress);
        // No level runs now, so an error no scope caught is this load's. A
        // queued one is armed as it starts.
        if !matches!(active.phase, ActivePhase::Queued)
            && let Some(renderer) = self.renderer.as_ref()
        {
            renderer.arm_load_error_capture(active.generation);
            active.error_capture_armed = true;
        }
        self.show_loading_screen(&load.entry, progress);
        self.level_load = Some(load);
        self.boot_state = BootState::Loading;
        self.settle_ready_bundle_afresh();
        self.try_dispatch_level_load();
    }

    /// The bundle the load holds, if it does, as the frame its checks passed on
    /// would hold it now.
    fn settle_ready_bundle_afresh(&mut self) {
        let Some(active) = self.level_loads.active_mut() else {
            return;
        };
        if !matches!(active.phase, ActivePhase::Ready(_)) {
            return;
        }
        let ActivePhase::Ready(held) = std::mem::replace(&mut active.phase, ActivePhase::Queued)
        else {
            unreachable!("matched above");
        };
        // Its lights were chosen for players who arrive through the seam now.
        // The loading screen's first frame chooses its own.
        if let (Some(renderer), Some(set)) = (self.renderer.as_mut(), held.bundle.set) {
            renderer.forget_predicted_promotions(set);
        }
        let held = self.settle_checked_bundle(held.bundle, Instant::now());
        if let Some(active) = self.level_loads.active_mut() {
            active.phase = ActivePhase::Ready(Box::new(held));
        }
    }
}
