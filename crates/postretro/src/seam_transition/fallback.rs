//! A seam that cannot swap crosses behind a loading screen, with one warning:
//! nobody is left standing at a door that will not open.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use super::FailedSeam;
use super::table::SeamReading;
use crate::App;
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
        self.warn_of_the_loading_screen(seam, reading);
        self.request_seam_change(seam);
    }

    fn warn_of_the_loading_screen(&self, seam: u16, reading: &SeamReading) {
        if self.warn_without_seam_window(seam) {
            return;
        }
        let names = self.crossing_names(seam);
        let mut failed = self.seam_transition.failed.iter();
        let why = match failed.find(|failed| failed.seam == seam) {
            Some(FailedSeam { warned: true, .. }) => return,
            Some(_) => format!("`{}` could not be loaded ahead of it", names.to),
            None => format!(
                "it waited {} s; {}",
                SETTLE_TIMEOUT.as_secs(),
                names.describe(&reading.holders)
            ),
        };
        log::warn!(
            "[Loader] seamless seam `{}` crosses behind a loading screen: {why}",
            names.seam
        );
    }
}
