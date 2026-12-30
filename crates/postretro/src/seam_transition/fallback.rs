//! A seam that cannot swap crosses behind a loading screen, with one warning:
//! nobody is left standing at a door that will not open. What the load ahead of
//! it has done by then is kept.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use super::FailedSeam;
use super::table::SeamReading;
use crate::App;
use crate::startup::LevelRequest;
use crate::startup::settle_decision::SETTLE_TIMEOUT;

impl App {
    /// Ask for the level past `seam` behind a loading screen, and say why.
    pub(super) fn cross_behind_a_loading_screen(&mut self, seam: u16, reading: &SeamReading) {
        // The queue keeps one load, and one asked for already this frame wins.
        // Should it lead nowhere, whoever stands here goes for the seam again.
        if self.script_level_request_this_frame || !self.level_requests.is_empty() {
            self.seam_stage.note_newly_armed(&[seam]);
            return;
        }
        let prefetch = self.seam_transition.prefetch.as_ref();
        let held = prefetch.filter(|held| held.seam == seam);
        let held = held.map(|held| held.generation);
        let reason = self.warn_of_the_loading_screen(seam, reading);
        self.crossing_names(seam)
            .tell_fallback(held, reason, &reading.holders);
        self.request_seam_change(seam, held);
    }

    /// The level change asked for goes on with the load beside the running level:
    /// the wait is over, and the load stays wherever the eyes are by now.
    pub(crate) fn falls_back_with_the_held_load(&self) -> bool {
        self.level_requests.iter().any(|request| match request {
            LevelRequest::Seam { held, .. } => {
                held.is_some_and(|held| self.level_loads.runs_beside(held))
            }
            _ => false,
        })
    }

    /// Why, as an event names it. The line is left out where a load that failed
    /// has warned already.
    fn warn_of_the_loading_screen(&self, seam: u16, reading: &SeamReading) -> &'static str {
        if self.warn_without_seam_window(seam) {
            return "no_window";
        }
        let names = self.crossing_names(seam);
        let mut failed = self.seam_transition.failed.iter();
        let (reason, why) = match failed.find(|failed| failed.seam == seam) {
            Some(FailedSeam { warned: true, .. }) => return "load_failed",
            Some(_) => (
                "load_failed",
                format!("`{}` could not be loaded ahead of it", names.to),
            ),
            None => (
                "timeout",
                format!(
                    "it waited {} s; {}",
                    SETTLE_TIMEOUT.as_secs(),
                    names.describe(&reading.holders)
                ),
            ),
        };
        log::warn!(
            "[Loader] seamless seam `{}` crosses behind a loading screen: {why}",
            names.seam
        );
        reason
    }
}
