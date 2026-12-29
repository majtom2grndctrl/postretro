//! What a load ahead of a seam says of itself: a line and an event as it
//! starts, gets ready and ends.
//! See: context/lib/entity_model.md §7e · context/lib/development_guide.md §6.5

use std::time::Duration;

use postretro_telemetry::Kind;
use serde::Serialize;

use super::{Prefetch, PrefetchEnd};
use crate::startup::timing_events::ms;

/// Where a load ahead leads, as its lines and events name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PrefetchNames {
    pub(super) seam: String,
    /// The running level, by the name a peer knows it by.
    pub(super) from: String,
    pub(super) to: String,
}

/// `transition_prefetch`: a load ahead of a seam started, got ready or ended.
/// The envelope names the running level.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct TransitionPrefetchEvent<'a> {
    seam: &'a str,
    from: &'a str,
    to: &'a str,
    generation: u64,
    state: &'static str,
    /// Why it ended; `None` while it has not.
    reason: Option<&'a str>,
    since_dispatch_ms: f64,
}

impl Prefetch {
    pub(super) fn tell_started(&self) {
        self.tell("started", None, Duration::ZERO);
    }

    pub(super) fn tell_ready(&self) {
        self.tell("ready", None, self.dispatched.elapsed());
    }

    /// A swap tells its own end.
    pub(super) fn tell_ended(&self, why: PrefetchEnd<'_>) {
        if let Some((state, reason)) = why.told_as() {
            self.tell(state, Some(reason), self.dispatched.elapsed());
        }
    }

    fn tell(&self, state: &'static str, reason: Option<&str>, since: Duration) {
        let Self {
            names: PrefetchNames { seam, from, to },
            generation,
            ..
        } = self;
        let why = reason.map(|why| format!(": {why}")).unwrap_or_default();
        log::info!(
            "[Loader] load {generation} ahead of seam `{seam}`, `{from}` to `{to}`, {state} at \
             {:.1}ms{why}",
            ms(since),
        );
        postretro_telemetry::emit_with(Kind::TransitionPrefetch, || TransitionPrefetchEvent {
            seam,
            from,
            to,
            generation: *generation,
            state,
            reason,
            since_dispatch_ms: ms(since),
        });
    }
}

impl<'a> PrefetchEnd<'a> {
    /// The end's name in a line or event, and why.
    fn told_as(self) -> Option<(&'static str, &'a str)> {
        Some(match self {
            Self::WindowEmpty => ("released", "window_empty"),
            Self::Superseded => ("released", "superseded"),
            Self::NeedGrowth => ("released", "need_growth"),
            Self::LevelRequest => ("released", "level_request"),
            Self::Suspend => ("released", "suspend"),
            Self::SessionEnd => ("released", "session_end"),
            Self::LevelGone => ("released", "level_gone"),
            Self::TierRestart => ("restarted", "shadow_tier"),
            Self::NoEntryWindow => ("failed", "no_entry_window"),
            Self::Failed(reason) => ("failed", reason),
            Self::Swapped => return None,
        })
    }
}
