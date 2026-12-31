//! What a crossing says of itself before its swap: a line and an event as the
//! load ahead starts, gets ready and ends, as a wait opens, is held by something
//! else and ends, and as a seam falls back to a loading screen.
//! See: context/lib/entity_model.md §7e · context/lib/development_guide.md §6.5

use std::fmt;
use std::time::{Duration, Instant};

use postretro_telemetry::Kind;
use serde::Serialize;

use super::table::{Holder, Holders, Side};
use super::wait::{SeamWait, WaitEnd};
use super::{Prefetch, PrefetchEnd, SeamTransition, Viewer};
use crate::startup::timing_events::ms;

/// Where a crossing leads, as its lines and events name it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct CrossingNames {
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
            names: CrossingNames { seam, from, to },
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
            Self::Converted => ("converted", "loading_screen"),
            Self::Swapped => return None,
        })
    }
}

/// `transition_wait`: a wait at a seam opened, is held by something else, or
/// ended. The envelope names the running level.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct TransitionWaitEvent<'a> {
    seam: &'a str,
    from: &'a str,
    to: &'a str,
    /// The load ahead of the seam now; `None` with none.
    generation: Option<u64>,
    state: &'static str,
    /// Why it ended; `None` while it has not.
    reason: Option<&'static str>,
    /// Every one there is, at the evaluation that wrote this, or at the last
    /// before an end.
    holders: Vec<HolderReport<'a>>,
    since_open_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct HolderReport<'a> {
    pub(super) holder: &'static str,
    /// Whose eye it is, and the level it sees past the seam in.
    pub(super) viewer: Option<String>,
    pub(super) map: Option<&'a str>,
}

impl fmt::Display for Viewer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Local => write!(f, "the local player"),
            Self::Remote(seat) => write!(f, "the player in seat {}", seat.0),
        }
    }
}

impl CrossingNames {
    fn map(&self, side: Side) -> &str {
        match side {
            Side::Running => &self.from,
            Side::Held => &self.to,
        }
    }

    /// Every one of `holders`, for a line.
    pub(super) fn describe(&self, holders: &Holders) -> String {
        let described: Vec<String> = holders
            .iter()
            .map(|holder| match *holder {
                Holder::NotReady => format!("`{}` is not ready", self.to),
                Holder::ScriptVm => {
                    format!("`{}` is settled, but its script cannot run yet", self.to)
                }
                Holder::BlockedArrival => {
                    format!("something in `{}` stands where the host arrives", self.to)
                }
                Holder::Eye { viewer, side } => {
                    format!("{viewer} sees past the seam in `{}`", self.map(side))
                }
                Holder::Npc => "an NPC is in the seam".to_owned(),
            })
            .collect();
        described.join("; ")
    }

    /// A crossing behind a loading screen, for `reason`, with the load
    /// `generation`.
    pub(super) fn tell_fallback(
        &self,
        generation: Option<u64>,
        reason: &'static str,
        holders: &Holders,
    ) {
        postretro_telemetry::emit_with(Kind::TransitionFallback, || TransitionFallbackEvent {
            seam: &self.seam,
            from: &self.from,
            to: &self.to,
            generation,
            reason,
            holders: holders.iter().map(|&holder| self.report(holder)).collect(),
        });
    }

    pub(super) fn report(&self, holder: Holder) -> HolderReport<'_> {
        let bare = |holder| HolderReport {
            holder,
            viewer: None,
            map: None,
        };
        match holder {
            Holder::NotReady => bare("not_ready"),
            Holder::ScriptVm => bare("script_vm"),
            Holder::BlockedArrival => bare("blocked_arrival"),
            Holder::Npc => bare("npc"),
            Holder::Eye { viewer, side } => HolderReport {
                holder: "eye",
                viewer: Some(match viewer {
                    Viewer::Local => "local".to_owned(),
                    Viewer::Remote(seat) => format!("seat {}", seat.0),
                }),
                map: Some(self.map(side)),
            },
        }
    }
}

/// `transition_fallback`: a seamless seam crosses behind a loading screen. The
/// envelope names the running level.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct TransitionFallbackEvent<'a> {
    seam: &'a str,
    from: &'a str,
    to: &'a str,
    /// The load ahead of the seam, which goes on. `None` loads the level afresh.
    generation: Option<u64>,
    reason: &'static str,
    /// Every one there was at the evaluation that gave the wait up.
    holders: Vec<HolderReport<'a>>,
}

/// How a wait's event came to be written.
enum WaitNews {
    Opened,
    HeldByOthers,
    Ended(WaitEnd),
}

impl SeamTransition {
    pub(super) fn open_wait(&mut self, wait: SeamWait) {
        self.tell_wait(&wait, WaitNews::Opened, wait.opened);
        self.wait = Some(wait);
    }

    /// The open wait goes on, held by `holders`.
    pub(super) fn hold_wait(&mut self, holders: Holders, now: Instant) {
        if let Some(mut wait) = self.wait.take() {
            if wait.holders != holders {
                wait.holders = holders;
                self.tell_wait(&wait, WaitNews::HeldByOthers, now);
            }
            self.wait = Some(wait);
        }
    }

    /// Whoever waited waits no more. Does nothing with no wait open.
    pub(super) fn end_wait(&mut self, why: WaitEnd, now: Instant) {
        if let Some(wait) = self.wait.take() {
            self.tell_wait(&wait, WaitNews::Ended(why), now);
        }
    }

    fn tell_wait(&self, wait: &SeamWait, news: WaitNews, now: Instant) {
        let SeamWait {
            names,
            holders,
            opened,
            ..
        } = wait;
        let since = now.duration_since(*opened);
        let CrossingNames { seam, from, to } = names;
        let (state, reason) = match news {
            WaitNews::Opened => ("opened", None),
            WaitNews::HeldByOthers => ("holders", None),
            WaitNews::Ended(why) => ("ended", Some(why.told_as())),
        };
        match news {
            WaitNews::Opened => log::info!(
                "[Loader] seam `{seam}`, `{from}` to `{to}`, waits: {}",
                names.describe(holders),
            ),
            // An eye at the edge of a doorway may change it on every frame.
            WaitNews::HeldByOthers => log::debug!(
                "[Loader] seam `{seam}` still waits: {}",
                names.describe(holders),
            ),
            WaitNews::Ended(why) => log::info!(
                "[Loader] seam `{seam}` waited {:.1}ms: {}",
                ms(since),
                why.told_as().replace('_', " "),
            ),
        }
        postretro_telemetry::emit_with(Kind::TransitionWait, || TransitionWaitEvent {
            seam,
            from,
            to,
            generation: self.prefetch.as_ref().map(|held| held.generation),
            state,
            reason,
            holders: holders.iter().map(|&holder| names.report(holder)).collect(),
            since_open_ms: ms(since),
        });
    }
}

impl WaitEnd {
    /// The end's name in a line or event.
    fn told_as(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Fallback => "loading_screen",
            Self::Emptied => "seam_empty",
            Self::Disarmed => "disarmed",
            Self::AnotherSeam => "another_seam",
            Self::LevelRequest => "level_request",
            Self::Suspend => "suspend",
            Self::SessionEnd => "session_end",
        }
    }
}
