// Frame-loop glue: record link history after each fixed tick, evaluate membership per frame.
// See: context/lib/entity_model.md §7d · context/lib/networking.md §Current contract

use std::time::Instant;

use postretro_entities::ScriptCtx;

use super::GhostFrame;
use super::clocks::{ClockSource, PoseStamps, PresentationClocks};
use super::eligibility::CandidateView;
use crate::netcode::NetEndpoint;

impl crate::App {
    /// After each completed fixed tick on the host or in single player: stamp
    /// every link's end-of-tick state. A connected client simulates no link
    /// state; it takes it from replication.
    pub(crate) fn record_ghost_link_history(&mut self) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let host_tick = match session.net_endpoint.as_ref() {
            Some(NetEndpoint::Host { tick, .. }) => Some(*tick),
            Some(NetEndpoint::Client { .. }) => return,
            None => None,
        };
        let registry = session.scripting.script_ctx.registry.borrow();
        self.presentation
            .ghost_links
            .record_after_fixed_tick(&registry, host_tick);
    }

    /// Once per frame, after every presented pose is written (remote sampling,
    /// host-seat client pawns) and before render collection reads entities.
    /// A client's received link states were drained in the audio stage
    /// ([`Self::drain_received_ghost_link_state`]), so membership reads the
    /// history ghost-voice admission read.
    pub(crate) fn update_ghost_links(&mut self, alpha: f32, now: Instant) {
        self.presentation.ghost_links.frame_elapsed(now);
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let sources = frame_sources(
            session,
            self.remote_player_presentation.render_server_tick,
            &self.presentation.ghost_links,
            alpha,
        );
        self.presentation
            .ghost_links
            .present_frame(&session.scripting.script_ctx, sources, alpha);
    }
}

/// This frame's role-dependent membership inputs: the host-time source, how
/// this machine knows its candidates, and where delay-buffered members' pose
/// stamps come from.
pub(crate) struct FrameSources<'a> {
    pub(super) clocks: ClockSource,
    pub(super) view: CandidateView<'a>,
    pub(super) stamps: PoseStamps<'a>,
}

impl super::GhostLinks {
    /// The sources of a host with no net endpoint: its own tick count and the
    /// registry's own entities.
    pub(crate) fn single_player_sources(&self) -> FrameSources<'static> {
        FrameSources {
            clocks: ClockSource::SinglePlayer {
                completed_ticks: self.completed_ticks(),
            },
            view: CandidateView::Authoritative,
            stamps: PoseStamps::None,
        }
    }

    /// One presented frame's membership at the sub-tick `alpha`, over the
    /// seconds [`Self::frame_elapsed`] or [`Self::step_elapsed`] set. Looks
    /// present at the context's presentation script time.
    pub(crate) fn present_frame(
        &mut self,
        script_ctx: &ScriptCtx,
        sources: FrameSources<'_>,
        alpha: f32,
    ) {
        self.refresh_opt_ins(&script_ctx.data_registry.borrow());
        self.set_look_time(script_ctx.presentation_script_time.get());
        let elapsed_seconds = self.presented_elapsed();
        let registry = script_ctx.registry.borrow();
        self.update(
            &registry,
            GhostFrame {
                clocks: PresentationClocks::compute(sources.clocks, alpha),
                alpha,
                elapsed_seconds,
                view: sources.view,
                stamps: sources.stamps,
            },
        );
    }
}

/// This frame's sources by role. Shared by the membership update and
/// ghost-voice admission, so a voice reads its member at the clock its ghost
/// presents at.
pub(super) fn frame_sources<'a>(
    session: &'a crate::session::Session,
    render_server_tick: Option<f64>,
    links: &super::GhostLinks,
    alpha: f32,
) -> FrameSources<'a> {
    match session.net_endpoint.as_ref() {
        Some(NetEndpoint::Host {
            tick,
            client_pawn_presentation,
            allocator,
            ..
        }) => FrameSources {
            clocks: ClockSource::Host { tick: *tick },
            view: CandidateView::Authoritative,
            stamps: PoseStamps::HostSeat {
                buffer: client_pawn_presentation,
                allocator,
                tick: *tick,
                alpha,
            },
        },
        Some(NetEndpoint::Client {
            replication,
            time_sync,
            prediction,
            ..
        }) => FrameSources {
            clocks: ClockSource::Client {
                render_server_tick,
                estimated_server_tick: time_sync.estimated_server_tick(),
                predicted_server_tick: prediction.predicted_server_tick(),
                latest_snapshot_tick: replication.latest_server_tick(),
            },
            view: CandidateView::Client(replication),
            stamps: PoseStamps::Client(replication),
        },
        None => links.single_player_sources(),
    }
}
