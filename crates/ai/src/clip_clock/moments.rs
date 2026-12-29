// A clip-timed attack's moments on the clip clock: which of its events this run
// reached, in clip order, and when the next one falls.
// See: context/lib/entity_model.md §7c (Clip-timed attacks; Stances and
//      attacks, Release exit)

use postretro_entities::components::brain::{BrainComponent, ClipClock, ClipFacts, TravelVariant};
use postretro_entities::components::mesh::MeshComponent;
use postretro_foundation::{ActionVerb, ClipMoments, MAX_CLIP_MOMENTS};

use super::release::{
    end_pass, release_gate, release_passes, resolve_on_passes, resolve_release,
    whiff_unreached_passes,
};
use super::{CLIP_TIME_SLACK, ClipSource, awaits_clips, read_clip, sync_drawn_state};
use crate::launch;

/// Whether the active path's attack may form a proposal this tick.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Moment {
    /// No clip-timed attack on the path, or one its drawn clip cannot time
    /// (the clip did not resolve or has none of its events) while this entry's
    /// moments are unspent. The untimed rule: the attack may propose from its
    /// first dwell tick. A stance release whose moment an earlier clip of this
    /// entry timed reads [`Moment::Pending`] instead.
    Untimed,
    /// These moments fall inside this run, in clip order. Never empty.
    Reached(Vec<ReachedMoment>),
    /// Before the next moment, or this entry's last is spent.
    Pending,
}

/// One of an attack's moments, on the run that reached it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ReachedMoment {
    /// Its place in the attack's `at`.
    pub(crate) event: usize,
    /// Ticks before this one it fell on: a run over several ticks may pass
    /// some moments before its last.
    pub(crate) ago_ticks: u32,
    /// Clip seconds between the event and that tick, which starts its swing.
    pub(crate) late: f64,
    /// The pass of the clip it belongs to, counted from the entry.
    pub(crate) pass: u32,
}

impl Moment {
    pub(crate) fn allows_proposal(&self) -> bool {
        !matches!(self, Moment::Pending)
    }

    pub(crate) fn is_clip_moment(&self) -> bool {
        matches!(self, Moment::Reached(_))
    }
}

/// Where each of an attack's events falls in the drawn clip, by its place in
/// `at`. `None` for one the clip lacks, and past the list's end.
type EventTimes = [Option<f64>; MAX_CLIP_MOMENTS];

/// The depth of the activity on the path whose own action fires at a clip
/// event. Read from the path's activities, not the action a selector resolves
/// this tick: a `move` selector resolving a position goal suppresses the action
/// for that tick, and must neither close the latch on entry nor defer the
/// moment past its tick. Only leaves author an action, so the deepest one owns
/// the path's.
pub(super) fn timed_owner(brain: &BrainComponent) -> Option<usize> {
    let depth = (0..brain.active_depth()).rev().find(|&depth| {
        brain
            .activity_at_depth(depth)
            .is_some_and(|(_, activity)| activity.action.is_some())
    })?;
    moments_at(brain, depth).map(|_| depth)
}

/// The clip events the action of the activity at `depth` fires at.
pub(super) fn moments_at(brain: &BrainComponent, depth: usize) -> Option<&ClipMoments> {
    match brain.activity_at_depth(depth)?.1.action.as_ref()? {
        ActionVerb::Attack { at, .. } => at.as_ref(),
        ActionVerb::Wield { .. } => None,
    }
}

/// The Attack block's clip work, after transitions and heading: the moment
/// latch opens on its activity's entry; a knockback launch closes it; the
/// clock restarts when the drawn state changed; then the moments of this run,
/// `span` ticks long, are read, and reaching one spends it whether or not this
/// tick's gates pass or a selector resolves the action.
pub(crate) fn settle(
    brain: &mut BrainComponent,
    source: &ClipSource<'_>,
    entry_depth: Option<usize>,
    travel_variant: TravelVariant,
    span: u32,
) -> Moment {
    let owner = timed_owner(brain);
    // An enemy only finishing a committed swing begins no other: what it enters
    // has no moment, and leaving it is no whiff.
    let begins_nothing = brain.stand_down_due;
    let clock = &mut brain.clip_clock;
    match (entry_depth, owner) {
        (Some(entry), Some(owner)) if entry <= owner => {
            clock.moment_open = !begins_nothing;
            clock.moment_timed = false;
        }
        (Some(_), None) => {
            clock.moment_open = false;
            clock.moment_timed = false;
        }
        _ => {}
    }
    if entry_depth.is_some() && begins_nothing {
        clock.release_resolved = true;
        clock.release_cut_short = true;
    }
    // Whatever clip shows, a launched swing never connects, including one
    // entered mid-air after drag spent the knockback.
    if launch::launched(&brain.launch) {
        brain.clip_clock.moment_open = false;
    }
    sync_drawn_state(brain, source, travel_variant);
    let gate = release_gate(brain);
    let passes = gate.map_or(1, |depth| release_passes(brain, depth));
    if gate.is_some() && brain.clip_clock.release_cut_short {
        // Its rows open on the next decide. Until then a release whose clip
        // times no moment would begin its attack over again.
        return Moment::Pending;
    }

    let Some(owner) = owner else {
        // No moment: the release lasts its passes of its clip.
        if gate.is_some() {
            resolve_on_passes(&mut brain.clip_clock, passes);
        }
        return Moment::Untimed;
    };
    let timing = event_timing(brain, source, owner);
    let defaulted = brain
        .activity_at_depth(owner)
        .and_then(|(_, activity)| activity.action.as_ref())
        .is_some_and(|action| {
            matches!(
                action,
                ActionVerb::Attack {
                    at_default: true,
                    ..
                }
            )
        });
    let gated = gate == Some(owner);
    let clock = &mut brain.clip_clock;
    let Some((events, facts)) = timing else {
        if gated && clock.moment_timed {
            // A release's moments an earlier clip of this entry timed (or ones
            // resolved on its entry tick) stay pending on a later clip that
            // cannot time them, such as a travel variant's lacking the events:
            // it never fires mid-swing as without `at`. Unreached within its
            // summed pass of the clip, they whiff.
            whiff_unreached_passes(clock, passes);
            resolve_release(clock, passes);
            return Moment::Pending;
        }
        // A clip that cannot time a moment fires as without `at`, unless
        // this entry already spent those a clip timed.
        let moment = if clock.moment_timed && !clock.moment_open {
            Moment::Pending
        } else {
            Moment::Untimed
        };
        if gated && defaulted {
            // A defaulted `hit` the clip lacks is no moment at all: the
            // attack fires on its first passing tick, once, while the
            // release lasts its passes of the clip.
            resolve_on_passes(clock, passes);
        } else if gated {
            // Named moments its clip cannot time resolve on this, the
            // release's entry tick, for every pass: the attack fires now if
            // its gates pass, and nothing fires later in the entry.
            clock.moment_timed = true;
            clock.moment_open = false;
            clock.passes_done = passes;
            resolve_release(clock, passes);
        }
        return moment;
    };
    if clock.redraw {
        // The clock holds its old clip time until the redraw restarts it, so
        // no moment is reached on it and the latch stays as it is.
        return Moment::Pending;
    }
    clock.moment_timed = true;
    let reached = reach(clock, &events, facts, passes, span);
    if gated {
        whiff_unreached_passes(clock, passes);
        resolve_release(clock, passes);
    }
    if reached.is_empty() {
        Moment::Pending
    } else {
        Moment::Reached(reached)
    }
}

/// Spend the moments this run's window holds, in the order the clip plays them,
/// and close the latch on the last of the last pass. A pass ends once every
/// event its clip has is spent, so one the clip lacks keeps nothing waiting. A
/// clip drawn afresh repeats none already spent.
fn reach(
    clock: &mut ClipClock,
    events: &EventTimes,
    facts: ClipFacts,
    passes: u32,
    span: u32,
) -> Vec<ReachedMoment> {
    // Allocates only on a run that reaches one.
    let mut reached = Vec::new();
    if !clock.moment_open {
        return reached;
    }
    let mut crossings = Vec::new();
    let (open, close) = window(clock);
    // No event is worth more crossings than one a pass left, and one more that
    // a redraw plays again.
    let most = passes.saturating_sub(clock.passes_done).saturating_add(1);
    let period = loop_period(facts);
    for (event, time) in present(events) {
        let mut pass = next_pass(open, time, facts);
        for _ in 0..most {
            if !(open < pass && pass <= close) {
                break;
            }
            crossings.push((pass, event));
            let Some(period) = period else { break };
            pass += period;
        }
    }
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));

    let in_clip = present(events).fold(0, |bits, (event, _)| bits | bit(event));
    // A restart's window is all slack, which is no tick, and opens below 0,
    // which is no part of one.
    let run = clock.time - clock.previous_time.max(0.0);
    let a_tick = (run / f64::from(span.max(1))).max(10.0 * CLIP_TIME_SLACK);
    for (time, event) in crossings {
        if !clock.moment_open {
            break;
        }
        if clock.moments_done & bit(event) == 0 {
            let ago_ticks = (((close - time) / a_tick) as u32).min(span.max(1) - 1);
            reached.push(ReachedMoment {
                event,
                ago_ticks,
                late: clock.time - time - f64::from(ago_ticks) * a_tick,
                pass: clock.passes_done,
            });
        }
        clock.moments_done |= bit(event);
        if period.is_none() {
            // A clip entered past a moment never comes back to it.
            let passed = present(events).filter(|&(_, other)| events[event] > Some(other));
            clock.moments_done |= passed.fold(0, |bits, (event, _)| bits | bit(event));
        }
        if clock.moments_done & in_clip == in_clip {
            end_pass(clock, passes);
        }
    }
    reached
}

fn bit(event: usize) -> u16 {
    1 << event
}

fn present(events: &EventTimes) -> impl Iterator<Item = (usize, f64)> + '_ {
    events
        .iter()
        .enumerate()
        .filter_map(|(event, time)| Some((event, (*time)?)))
}

/// Game seconds from now until the path's next clip moment, read after
/// [`settle`]: it falls on the first later tick whose clip time, advancing at
/// the drawn rate, reaches it (the window [`reached`] tests). `None` once this
/// entry's last moment is spent, while a redraw is pending, or when the drawn
/// clip cannot time it. A `leap` arrives by it.
pub(crate) fn seconds_to_moment(brain: &BrainComponent, source: &ClipSource<'_>) -> Option<f32> {
    let clock = &brain.clip_clock;
    if !clock.moment_open || clock.redraw {
        return None;
    }
    let (events, facts) = event_timing(brain, source, timed_owner(brain)?)?;
    let state = clock.state.as_deref()?;
    // The rate the clock advances at (`begin_tick`): the mesh's drawn rate, or
    // for a state apply has yet to draw, the rate it will be drawn at.
    let rate = source
        .registry
        .get_component::<MeshComponent>(source.id)
        .ok()
        .and_then(|mesh| mesh.animation.as_ref())
        .filter(|animation| animation.current_state == state)
        .map_or_else(
            || undrawn_rate(brain, source, state),
            |animation| f64::from(animation.drawn_rate()),
        );
    if rate <= 0.0 {
        return None;
    }
    let next = unspent(clock, &events, facts).min_by(f64::total_cmp)?;
    Some((next / rate).max(0.0) as f32)
}

/// The path's attack while the clip it plays still has a moment of it to reach:
/// from the run after its activity's entry until the last one. `None` on a clip
/// that can time none, or that has played past them all.
pub(crate) fn attack_to_come<'b>(
    brain: &'b BrainComponent,
    source: &ClipSource<'_>,
) -> Option<&'b str> {
    let clock = &brain.clip_clock;
    if brain.entry_pending || !clock.moment_open {
        return None;
    }
    let owner = timed_owner(brain)?;
    let (events, facts) = event_timing(brain, source, owner)?;
    let to_come = if clock.redraw {
        // The clip starts over, once its mesh can draw it.
        !awaits_clips(source.registry, source.id)
    } else {
        unspent(clock, &events, facts).any(|left| left > 0.0)
    };
    let (_, activity) = brain.activity_at_depth(owner)?;
    match activity.action.as_ref()? {
        ActionVerb::Attack { name, .. } if to_come => Some(name),
        _ => None,
    }
}

/// Clip seconds from now to each moment this pass has yet to reach; negative
/// for one a clip that plays once has passed.
fn unspent<'a>(
    clock: &'a ClipClock,
    events: &'a EventTimes,
    facts: ClipFacts,
) -> impl Iterator<Item = f64> + 'a {
    let now = clock.time + CLIP_TIME_SLACK;
    present(events)
        .filter(|(event, _)| clock.moments_done & bit(*event) == 0)
        .map(move |(_, time)| next_pass(now, time, facts) - now)
}

/// The rate `state` will play at once drawn: its declared rate times the attack
/// speed its activity latched.
fn undrawn_rate(brain: &BrainComponent, source: &ClipSource<'_>, state: &str) -> f64 {
    let declared = source
        .registry
        .get_component::<MeshComponent>(source.id)
        .ok()
        .and_then(|mesh| mesh.animation.as_ref()?.states.get(state))
        .map_or(1.0, |declared| declared.playback_rate());
    let pace = brain.attack_pace.as_ref();
    let scale = pace.and_then(|pace| pace.rate_scale(state)).unwrap_or(1.0);
    f64::from(declared) * f64::from(scale)
}

/// Where the owner's events fall in the drawn state's resolved clip, with the
/// clip's facts. `None` when the clip did not resolve or has none of them.
fn event_timing(
    brain: &BrainComponent,
    source: &ClipSource<'_>,
    owner: usize,
) -> Option<(EventTimes, ClipFacts)> {
    let at = moments_at(brain, owner)?;
    let state = brain.clip_clock.state.as_deref()?;
    let mut events = EventTimes::default();
    for (slot, event) in events.iter_mut().zip(at.iter()) {
        *slot = read_clip(source, state, Some(event))?.event.map(f64::from);
    }
    let facts = read_clip(source, state, None)?.facts()?;
    present(&events).next().is_some().then_some((events, facts))
}

/// The clip times this tick's window lies between, open at its start.
fn window(clock: &ClipClock) -> (f64, f64) {
    (
        clock.previous_time + CLIP_TIME_SLACK,
        clock.time + CLIP_TIME_SLACK,
    )
}

/// How long a loop's pass lasts. `None` for a clip that plays once.
fn loop_period(facts: ClipFacts) -> Option<f64> {
    (facts.looping && facts.duration > 0.0).then(|| f64::from(facts.duration))
}

/// The first time after `from` the clip is at `event` seconds; clip time never
/// wraps. A clip that plays once is there once, whether or not `from` is past.
fn next_pass(from: f64, event: f64, facts: ClipFacts) -> f64 {
    loop_period(facts).map_or(event, |period| {
        event + (((from - event) / period).floor() + 1.0) * period
    })
}

/// Whether a moment at `event` seconds falls in this tick's window. A loop
/// tests the first pass after the window opens.
pub(super) fn reached(clock: &ClipClock, event: f64, facts: ClipFacts) -> bool {
    let (open, close) = window(clock);
    let pass = next_pass(open, event, facts);
    open < pass && pass <= close
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn events<const N: usize>(times: [f64; N]) -> EventTimes {
        let mut events = EventTimes::default();
        for (slot, time) in events.iter_mut().zip(times) {
            *slot = Some(time);
        }
        events
    }

    fn started() -> ClipClock {
        ClipClock {
            moment_open: true,
            previous_time: -2.0 * CLIP_TIME_SLACK,
            ..ClipClock::default()
        }
    }

    fn advance(clock: &mut ClipClock, seconds: f64) {
        clock.previous_time = clock.time;
        clock.time += seconds;
    }

    // A loop played at a fixed 2.5× (`playbackRate`) advances clip time by
    // `dt × 2.5` per tick, and every pass of its moment falls in exactly one
    // tick's window: once per pass, never skipped or doubled.
    #[test]
    fn a_loop_at_two_and_a_half_times_reaches_its_moment_once_per_pass() {
        const RATE: f64 = 2.5;
        let facts = ClipFacts {
            duration: 0.8,
            looping: true,
            zero_phase: false,
        };
        let ticks = 600; // 10 s of game time: 25 s of clip time.
        let mut clock = ClipClock::default();
        let mut reached_ticks = Vec::new();
        for tick in 0..ticks {
            advance(&mut clock, DT * RATE);
            if reached(&clock, 0.4, facts) {
                reached_ticks.push(tick);
            }
        }
        // Passes at 0.4, 1.2, … 24.4 s of clip time: 31 of them.
        assert_eq!(reached_ticks.len(), 31, "{reached_ticks:?}");
        assert!(
            reached_ticks
                .windows(2)
                .all(|pair| (19..=20).contains(&(pair[1] - pair[0]))),
            "one pass per 0.32 s of game time: {reached_ticks:?}"
        );
    }

    /// Every moment `passes` passes reach over two seconds in runs of `span`
    /// ticks: its event, its pass and the tick it fell on.
    fn reached_over(
        times: &EventTimes,
        facts: ClipFacts,
        passes: u32,
        span: u32,
    ) -> Vec<(usize, u32, u32)> {
        let mut clock = started();
        let mut all = Vec::new();
        for run in 1..=120 / span {
            advance(&mut clock, DT * f64::from(span));
            for moment in reach(&mut clock, times, facts, passes, span) {
                all.push((moment.event, moment.pass, run * span - moment.ago_ticks));
            }
        }
        assert!(!clock.moment_open, "the last moment closed the latch");
        all
    }

    // Each moment falls on the tick its own clip time does, however many ticks a
    // run spans, in clip order whatever order the list has.
    #[test]
    fn a_long_run_reaches_the_moments_every_tick_would_have() {
        let loops = ClipFacts {
            duration: 0.5,
            looping: true,
            zero_phase: true,
        };
        let once = ClipFacts {
            looping: false,
            ..loops
        };
        let times = events([0.3, 0.1, 0.2, 0.2]);
        for (facts, passes) in [(once, 1), (loops, 1), (loops, 3)] {
            let ticked = reached_over(&times, facts, passes, 1);
            assert_eq!(ticked.len(), 4 * passes as usize);
            let first: Vec<_> = ticked[..4].iter().map(|&(event, ..)| event).collect();
            assert_eq!(first, [1, 2, 3, 0], "clip order, then list order");
            for span in [4, 30, 120] {
                assert_eq!(reached_over(&times, facts, passes, span), ticked, "{span}");
            }
        }
    }

    // A clip starts a slack below 0, which is no part of a tick: the first run
    // counts its ticks from 0.
    #[test]
    fn a_long_first_run_dates_its_moment_from_the_clips_start() {
        let once = ClipFacts {
            duration: 1.0,
            looping: false,
            zero_phase: false,
        };
        let times = events([0.1]);
        let mut clock = started();
        assert!(clock.previous_time < 0.0, "fixture");
        clock.time = DT * 30.0;
        let reached = reach(&mut clock, &times, once, 1, 30);
        assert_eq!(reached[0].ago_ticks, 24);
    }

    // A clip drawn afresh between two moments repeats the ones already reached
    // without firing them, and reaches the rest.
    #[test]
    fn a_redrawn_clip_reaches_only_the_moments_left() {
        let facts = ClipFacts {
            duration: 0.5,
            looping: false,
            zero_phase: false,
        };
        let times = events([0.1, 0.3]);
        let mut clock = started();
        advance(&mut clock, 0.2);
        assert_eq!(reach(&mut clock, &times, facts, 1, 1)[0].event, 0);
        clock.time = 0.0;
        advance(&mut clock, 0.2);
        assert!(reach(&mut clock, &times, facts, 1, 1).is_empty());
        advance(&mut clock, 0.2);
        assert_eq!(reach(&mut clock, &times, facts, 1, 1)[0].event, 1);
        assert!(!clock.moment_open);
    }
}
