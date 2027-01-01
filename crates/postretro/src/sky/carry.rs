// The sky controls across a seamless seam: what the next level takes over from the one before it.
// See: context/lib/entity_model.md §7e, Sky controls at a seam

use postretro_foundation::{SkyControlMove, SkyControlPath};

use super::state::SkyControls;

/// The controls of a level left through a `seamless` seam, on the way to the next
/// one.
#[derive(Debug, Clone)]
pub(crate) struct LeftSky {
    pub(super) controls: SkyControls,
    /// How far the script clock falls on the way: to 0 behind a loading screen,
    /// and not at all where the levels swap.
    pub(super) clock_back: f64,
}

impl LeftSky {
    /// `fresh`, the next level's controls, as its first frame draws them: what was
    /// under way goes on from the time it had run.
    ///
    /// The host carries them before it sends any record of the next level, and a
    /// client loads that level behind a loading screen of its own, so the first
    /// record it hears there is a joiner's: no moved play is new to it.
    pub(super) fn go_on_in(self, fresh: SkyControls) -> SkyControls {
        carry(self.controls, fresh, self.clock_back)
    }
}

/// The next level's controls as its first frame draws them. `next` holds them
/// fresh, with any call its `levelLoad` has made. A control both levels use
/// goes on by name: its value, a change under way, a streak's map and what the
/// flash limiter has shown of it. Calls still queued come over ahead of the
/// next level's, so its `levelLoad` has the last word.
///
/// `clock_back` is how far the script clock fell between the two: 0 for a swap
/// in place, the old level's time where a loading screen stood between them.
/// The limiter keeps ages, not times, and needs no move.
///
/// Moving a play's start time has two faults: a client that joins later may
/// work out another of a streak's maps from it, and one already here may take
/// the moved play as a new one.
pub(crate) fn carry(old: SkyControls, mut next: SkyControls, clock_back: f64) -> SkyControls {
    let back = |moved: SkyControlMove| SkyControlMove {
        start_time: moved.start_time - clock_back,
        ..moved
    };
    let mut from = Vec::with_capacity(next.controls.len());
    for control in &mut next.controls {
        let index = old
            .controls
            .iter()
            .position(|before| before.name == control.name);
        from.push(index);
        let Some(before) = index.map(|index| &old.controls[index]) else {
            continue;
        };
        // One no call has moved still keeps its value, wherever the next
        // level's own start is.
        let standing = (before.start != control.start).then_some(SkyControlMove {
            path: SkyControlPath::Set {
                from: before.start,
                to: before.start,
            },
            start_time: 0.0,
            period_ms: 0.0,
        });
        control.moved = before.moved.map(back).or(standing);
        control.map = before.map;
        control.calls = before.calls;
        control.heard = before.heard.map(back);
        control.waiting = before.waiting;
    }
    next.clamp = next.clamp.carrying(&old.clamp, &from);
    next.has_heard = old.has_heard;
    let queued = std::mem::replace(&mut next.pending, old.pending);
    next.pending.extend(queued);
    next.write_record();
    next
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
