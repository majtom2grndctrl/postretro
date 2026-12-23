//! The reveal edge: a released settle hold's level becomes the Running level.
//! See: context/lib/boot_sequence.md §1 (Settling)

use crate::App;
use crate::startup::BootState;
use crate::startup::settle_hold::{SETTLE_TIMEOUT, SettleRelease};

impl App {
    /// Reveal on the redraw after a release decision; returns whether it did.
    /// Input that arrived since the deciding frame is suspended as on a held
    /// frame, so a mouse delta or press from that gap neither turns the pose
    /// the reveal frame presents nor reaches its first tick. The frame loop
    /// applies no look on the reveal frame, so a held stick does not turn it
    /// either. Tests reveal a committed level through it.
    pub(in crate::startup) fn reveal_if_released(&mut self) -> bool {
        let Some(release) = self.settle.as_ref().and_then(|settle| settle.release) else {
            return false;
        };
        self.suspend_held_level_input();
        self.reveal_level(release);
        true
    }

    /// The reveal edge: the held level becomes the Running level. A
    /// timed-out reveal is a reveal for every purpose.
    fn reveal_level(&mut self, release: SettleRelease) {
        if let SettleRelease::TimedOut(report) = release {
            log::warn!(
                "[Loader] revealing the level after the {} s settle timeout: {}",
                SETTLE_TIMEOUT.as_secs(),
                report.describe(),
            );
        }
        let mut hold_marked = false;
        if let Some(settle) = self.settle.take() {
            let timed_out = matches!(release, SettleRelease::TimedOut(_));
            hold_marked = settle.hold_marked;
            self.settle_summary = Some(settle.log.finish(timed_out, settle.hold));
        }
        // A camera route's record names how its Settling ended.
        #[cfg(feature = "dev-tools")]
        self.playback_level_revealed(matches!(release, SettleRelease::TimedOut(_)));
        // Line C's `reveal`: the deciding frame to this edge, a timed-out
        // reveal included. A hold no deciding frame closed (none in
        // production: a release is always decided first) is closed here.
        if !hold_marked {
            self.level_timings.record("settle_hold");
        }
        self.level_timings.record("reveal");
        self.end_loading_screen();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.clear_splash();
            renderer.start_next_promotions_whole();
        }
        // Settling frames never count, and no CPU timing surface may show a
        // window from before the reveal.
        self.cpu_timer.level_changed();
        self.publish_net_reveal();
        // The reveal frame presents the settled pose: a spawn-pose hint its
        // Control drain brings moves the stand-in on the next frame.
        self.hold_spawn_pose_hint_through_reveal_frame();
        self.boot_state = BootState::Running;
        // Defer log line C until after the reveal frame's render returns, so
        // `first_level_frame` captures GPU work the user actually sees.
        self.pending_level_log = true;
    }
}

#[cfg(test)]
#[path = "settle_reveal_tests.rs"]
mod tests;
