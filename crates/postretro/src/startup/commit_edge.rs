//! The commit edge: what turns a level its commit just installed into the
//! Running level, by how its players enter it.
//! See: context/lib/boot_sequence.md §1 (Commit edge)

use std::time::Instant;

use crate::startup::BootState;
use crate::startup::presented_pose::PresentedPose;
use crate::startup::settle_hold::SettleHold;
use crate::{App, netcode};

/// How the players enter a level: which column of [`COMMIT_EDGE`] its commit
/// takes, and whether the level clocks start over with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LevelEntry {
    /// Out of a loading screen, the frontend or a held menu.
    #[default]
    LoadingScreen,
    /// Out of the level drawn the frame before, through a seam.
    SeamSwap,
}

impl LevelEntry {
    /// The script and animation clocks start at zero. A swap's players watch
    /// one picture go on, so its clocks do too.
    pub(crate) fn restarts_clocks(self) -> bool {
        self == Self::LoadingScreen
    }
}

/// What one row does. The instant is when the commit's work ended.
type EdgeStep = fn(&mut App, Instant);

/// When a swap does what a row says.
enum OnSwapEdge {
    /// What the row resets carries across, or was never up.
    Nothing,
    /// On the swap frame, once its share of the commit ran.
    Frame(EdgeStep),
    /// On the frame that ran the commit's last stage.
    LastFrame(EdgeStep),
}

struct EdgeRow {
    /// What a loading screen's players are owed.
    loading_screen: EdgeStep,
    seam_swap: OnSwapEdge,
}

use OnSwapEdge::{Frame, LastFrame, Nothing};

/// Every row of the edge, in the order they apply. What both entries owe
/// besides is a stage of the commit's list: the camera's stage holds both
/// interpolation endpoints at the pose the level presents, and what `levelLoad`
/// queued dispatches after it on the same frame.
const COMMIT_EDGE: &[EdgeRow] = &[
    // Held input and look: a swap's players never let go.
    EdgeRow {
        loading_screen: |app, _| app.suspend_held_level_input(),
        seam_swap: Nothing,
    },
    EdgeRow {
        loading_screen: |app, _| app.end_entry_screen(),
        seam_swap: Nothing,
    },
    // A baked light lit live on the first drawn frame has nothing to fade from.
    EdgeRow {
        loading_screen: |app, _| app.start_first_promotions_whole(),
        seam_swap: Frame(|app, _| app.start_first_promotions_whole()),
    },
    // No CPU timing surface may show a window that spans two levels.
    EdgeRow {
        loading_screen: |app, _| app.cpu_timer.level_changed(),
        seam_swap: Frame(|app, _| app.cpu_timer.level_changed()),
    },
    // No client participates before the level is whole.
    EdgeRow {
        loading_screen: |app, _| app.publish_net_reveal(),
        seam_swap: LastFrame(|app, _| app.publish_net_reveal()),
    },
    // The first frame presents the pose the commit resolved: a hint its Control
    // drain brings moves the stand-in on the next.
    EdgeRow {
        loading_screen: |app, _| app.hold_spawn_pose_hint_through_commit_frame(),
        seam_swap: Frame(|app, _| app.hold_spawn_pose_hint_through_commit_frame()),
    },
    // Lead control's correction belongs to the level left behind. Only a client
    // has one, and no client swaps.
    EdgeRow {
        loading_screen: |app, _| app.restart_client_time_scale(),
        seam_swap: Nothing,
    },
    // A loading screen's players owe no tick for the load behind it. A swap's
    // are playing, so its frame is timed as any other: the next one's ticks
    // cover what the commit took, and game time never slips behind real time.
    EdgeRow {
        loading_screen: |app, now| app.frame_timing.rearm(now),
        seam_swap: Nothing,
    },
    EdgeRow {
        loading_screen: |app, _| app.boot_state = BootState::Running,
        seam_swap: Frame(|app, _| app.boot_state = BootState::Running),
    },
    // Line C closes when the level first presents, so its `first_level_frame`
    // holds the GPU work the player sees. A swap logs its own line instead.
    EdgeRow {
        loading_screen: |app, _| app.pending_level_log = true,
        seam_swap: Nothing,
    },
];

impl App {
    /// The redraw after a settle was decided, past its request drain: commit.
    /// This redraw goes on as the level's first Running frame.
    pub(super) fn commit_settled_load(&mut self) {
        self.level_timings.record("settle_hold");
        self.commit_held_bundle();
    }

    /// The commit placed the camera: warn once when it presents another pose
    /// than `settled`, the one the held frames streamed toward. Its own answer
    /// stands, and what it draws past the settle set shows the miss fallback.
    pub(super) fn check_presented_pose(&self, settled: Option<PresentedPose>) {
        let presented = self.presented_pose();
        let Some(settled) = settled.filter(|settled| presented.differs_from(*settled)) else {
            return;
        };
        log::warn!(
            "[Loader] the level settled toward {settled}, but its commit presents {presented}"
        );
    }

    /// The level `hold` settled is installed behind its loading screen: it is
    /// the Running level from here, a timed-out one alike.
    ///
    /// The fixed-tick clock restarts at `now`, past everything the commit
    /// spent, so this frame ticks nothing and the next only for the time since.
    pub(super) fn enter_running(&mut self, hold: SettleHold, now: Instant) {
        let (report, _) = self.settle_answer(
            self.renderer
                .as_ref()
                .and_then(|renderer| renderer.active_level_set()),
        );
        let (timed_out, summary) = hold.end(report, now);
        self.settle_summary = Some(summary);
        // A camera route's record names how its level settled.
        #[cfg(feature = "dev-tools")]
        self.playback_level_settled(timed_out);
        #[cfg(not(feature = "dev-tools"))]
        let _ = timed_out;
        for row in COMMIT_EDGE {
            (row.loading_screen)(self, now);
        }
    }

    /// The swap frame's share of a commit ran, the last of it at `now`: the
    /// level is the Running level from here, and the frame goes on in it with
    /// the ticks its clock already owed.
    pub(super) fn enter_running_through_a_seam(&mut self, now: Instant) {
        for row in COMMIT_EDGE {
            if let Frame(step) = row.seam_swap {
                step(self, now);
            }
        }
    }

    /// A swap's last commit stage ran, at `now`.
    pub(super) fn finish_seam_entry(&mut self, now: Instant) {
        for row in COMMIT_EDGE {
            if let LastFrame(step) = row.seam_swap {
                step(self, now);
            }
        }
    }

    /// The script and animation clocks start over with the level.
    /// `App::anim_time_scale` is engine config, not level state, and stays.
    ///
    /// An unload calls it, for the frames that draw no level. A commit does
    /// too, so the level starts at zero whatever ran before it. An install has
    /// zeroed scripts' own copy by then: its reactions run ahead of that stage.
    pub(super) fn restart_presentation_clocks(&mut self) {
        if let Some(session) = self.session.as_ref() {
            let script_ctx = &session.scripting.script_ctx;
            script_ctx.presentation_script_time.set(0.0);
        }
        self.presentation.script_time = 0.0;
        self.presentation.anim_time = 0.0;
    }

    fn end_entry_screen(&mut self) {
        self.end_loading_screen();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.clear_splash();
        }
    }

    fn start_first_promotions_whole(&mut self) {
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.start_next_promotions_whole();
        }
    }

    fn restart_client_time_scale(&mut self) {
        let time_scale = netcode::client_time_scale(
            self.session
                .as_mut()
                .and_then(|session| session.net_endpoint.as_mut()),
            true,
        );
        self.frame_timing.set_time_scale(time_scale);
    }

    /// Nothing the player does while the level is hidden acts on it: mouse
    /// look and gameplay presses lift without a pulse, as on the frontend.
    /// The pad's levels are recorded first, as the frontend does, so a pad
    /// input held through the hold stays inert after it instead of pressing
    /// fresh; the frame's pad presses and nav intents are dropped with it.
    fn suspend_held_level_input(&mut self) {
        let App {
            session,
            nav_stick_tracker,
            ..
        } = self;
        let Some(session) = session.as_mut() else {
            return;
        };
        let context = session.ui_nav_context();
        if let Some(gamepad) = session.gamepad_system.as_mut() {
            let _ = gamepad.update(
                &mut session.input_system,
                nav_stick_tracker,
                session.bindings.ui_nav(),
                context,
            );
        }
        session.input_system.suspend_gameplay();
    }
}

#[cfg(test)]
#[path = "commit_edge_tests.rs"]
mod tests;
