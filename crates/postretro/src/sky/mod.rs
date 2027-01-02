// A level's sky controls on this peer, and where the frame loop reaches them.
// See: context/lib/scripting.md §10.4 · context/lib/networking.md §Current contract

//! The host applies script's calls at its next tick and replicates what each
//! control was last told, by name. A client draws that, on its own estimate of
//! host time. Neither's flash limiter changes it.

mod carry;
mod intake;
/// Live preview, a development engine's alone. Its PNG reader comes with
/// `dev-tools`, and its script evaluator with debug assertions.
#[cfg(all(debug_assertions, feature = "dev-tools"))]
mod preview;
mod state;

#[cfg(test)]
mod app_test_fixtures;
#[cfg(test)]
mod app_tests;
#[cfg(test)]
mod example_tests;
#[cfg(test)]
mod peer_tests;
#[cfg(test)]
mod release_tests;
#[cfg(test)]
mod shipped_tests;
#[cfg(test)]
mod test_fixtures;

pub(crate) use carry::LeftSky;
#[cfg(all(debug_assertions, feature = "dev-tools"))]
pub(crate) use preview::SkyPreview;
pub(crate) use state::{SkyControlCall, SkyControls};

use postretro_level_format::seams::SeamMode;

use crate::ghost_links::host_clock_offset;
use crate::netcode::{NetEndpoint, sky_controls_from_wire};

impl crate::App {
    /// Before a level unloads: one left through a `seamless` seam leaves its
    /// controls to its crossing, so the next level's sky goes on from them. A
    /// classic seam's level leaves none. `clock_back` is how far the script clock
    /// falls on the way.
    pub(crate) fn leave_sky_controls_to_crossing(&mut self, clock_back: f64) {
        let Some(crossing) = self.seam_crossing.as_mut() else {
            return;
        };
        let index = self.seam_stage.index_by_name(&crossing.seam);
        let seam = index.and_then(|index| self.seam_stage.record(index));
        if seam.is_some_and(|seam| seam.mode == SeamMode::Seamless) {
            crossing.sky = Some(LeftSky {
                controls: std::mem::take(&mut self.presentation.sky_controls),
                clock_back,
            });
        }
    }

    /// The installed level's controls: at their start values, or as the level it
    /// was crossed to from left them.
    pub(crate) fn install_level_sky_controls(&mut self) {
        let fresh = self.level.as_ref().map(SkyControls::of).unwrap_or_default();
        let crossing = self.seam_crossing.as_mut();
        let left = crossing.and_then(|crossing| crossing.sky.take());
        self.presentation.sky_controls = match left {
            Some(left) => left.go_on_in(fresh),
            None => fresh,
        };
        #[cfg(all(debug_assertions, feature = "dev-tools"))]
        preview::install(self);
    }

    /// Takes what live preview has read since the last frame. Nothing in a
    /// release engine.
    pub(crate) fn poll_sky_preview(&mut self) {
        #[cfg(all(debug_assertions, feature = "dev-tools"))]
        preview::poll(self);
    }

    /// The frame-end drain of a control's `set` and `play`. Host and single
    /// player queue the call for the next fixed tick; a connected client drops
    /// it, since the host's state reaches it by replication.
    pub(crate) fn queue_sky_control(&mut self, call: impl Into<SkyControlCall>) {
        if !self.is_connected_client() {
            self.presentation.sky_controls.queue(call.into());
        }
    }

    /// Host and single player, at each fixed tick's start, beside the
    /// ghost-link and Ghost bus commands.
    pub(crate) fn apply_pending_sky_controls(&mut self) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let time = session.scripting.script_ctx.presentation_script_time.get();
        self.presentation.sky_controls.apply_pending(time);
    }

    /// On a connected client, before the frame's presentation: take the newest
    /// received record onto this client's script clock.
    pub(crate) fn drain_received_sky_controls(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let now = session.scripting.script_ctx.presentation_script_time.get();
        let Some(NetEndpoint::Client {
            replication,
            time_sync,
            ..
        }) = session.net_endpoint.as_mut()
        else {
            return;
        };
        let record = replication.take_sky_controls().map(sky_controls_from_wire);
        let offset = host_clock_offset(replication, now, time_sync.rtt_micros());
        self.presentation
            .sky_controls
            .intake_received(record, offset, now);
    }
}
