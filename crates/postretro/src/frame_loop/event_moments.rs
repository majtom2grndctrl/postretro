// When each of a frame's named events happened. Their reactions run once the
// frame's ticks are done, and a throw of theirs still belongs to its event.
// See: context/lib/entity_model.md §8

use postretro_entities::{EntityRegistry, EventMoment};

use crate::netcode::weapon_cues::cue_late_secs;

/// How many events of each kind a frame has raised so far.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct EventCounts {
    pub(crate) movement: usize,
    pub(crate) ai: usize,
    pub(crate) weapon: usize,
    pub(crate) movers: usize,
}

/// The moment of each event, by its place in its own list. An event raised
/// after the ticks has none: it happens as its reactions run.
#[derive(Debug, Default)]
pub(crate) struct EventMoments {
    /// Each tick's moment and what the frame had raised by its end.
    ticks: Vec<(EventMoment, EventCounts)>,
    observed: Option<ObservedClock>,
}

/// What dates an observed weapon cue: it is shown once remotes are drawn past
/// its host tick, so it happened up to a frame ago.
#[derive(Debug, Clone, Copy)]
struct ObservedClock {
    now: EventMoment,
    render_server_tick: Option<f64>,
    tick_dt: f32,
}

impl EventMoments {
    /// Close the running tick, `raised` counting its events and those before.
    pub(crate) fn end_tick(&mut self, registry: &EntityRegistry, raised: EventCounts) {
        self.ticks.push((registry.event_moment(), raised));
    }

    /// Date this frame's observed cues against the host tick remotes are drawn
    /// at, after the ticks.
    pub(crate) fn observe(
        &mut self,
        registry: &EntityRegistry,
        render_server_tick: Option<f64>,
        tick_dt: f32,
    ) {
        self.observed = Some(ObservedClock {
            now: registry.event_moment(),
            render_server_tick,
            tick_dt,
        });
    }

    pub(crate) fn movement(&self, index: usize) -> Option<EventMoment> {
        self.at(index, |raised| raised.movement)
    }

    pub(crate) fn ai(&self, index: usize) -> Option<EventMoment> {
        self.at(index, |raised| raised.ai)
    }

    pub(crate) fn weapon(&self, index: usize) -> Option<EventMoment> {
        self.at(index, |raised| raised.weapon)
    }

    pub(crate) fn mover(&self, index: usize) -> Option<EventMoment> {
        self.at(index, |raised| raised.movers)
    }

    /// The moment of an observed cue of host tick `cue_tick`.
    pub(crate) fn cue(&self, cue_tick: u32) -> Option<EventMoment> {
        self.observed.map(|clock| EventMoment {
            age_secs: clock.now.age_secs
                + cue_late_secs(clock.render_server_tick, cue_tick, clock.tick_dt),
            ..clock.now
        })
    }

    fn at(&self, index: usize, kind: impl Fn(&EventCounts) -> usize) -> Option<EventMoment> {
        self.ticks
            .iter()
            .find(|(_, raised)| index < kind(raised))
            .map(|(moment, _)| *moment)
    }
}
