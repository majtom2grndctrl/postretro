// Clip event cursor: which of a clip's events each evaluation passes.
// See: context/lib/entity_model.md §Components (Weapon clips)

use std::cmp::Ordering;

use super::time::ClipTime;
use crate::clip_events::ClipEvent;

/// How far one playback of one clip has fired its events. The caller keeps it for
/// as long as that playback runs, and starts a new one for the next action, the
/// next shell or the next shot.
///
/// To cut an action, drop its cursor. To end one that may have run out, advance to
/// [`ClipTime::fitted_end`] first. A clip replaced under a running action starts
/// over from [`ClipEventCursor::joined_at`] on the new clip's time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipEventCursor {
    furthest: Option<ClipTime>,
}

impl ClipEventCursor {
    /// Playback from the clip's start. Its first evaluation fires everything up to
    /// where that evaluation is, an event at 0 included, so an action that arrives
    /// late still pays what it passed.
    pub fn from_start() -> Self {
        Self { furthest: None }
    }

    /// Playback first seen at `now`. Events up to and including `now` never fire.
    pub fn joined_at(now: ClipTime) -> Self {
        Self {
            furthest: Some(now),
        }
    }

    /// Move to `now`, visiting each event passed since the last evaluation in clip
    /// order, by the rule on [`super`]. Events at one time go in the order listed. A
    /// loop visits each event once per pass. Allocates nothing.
    pub fn advance<'a>(
        &mut self,
        events: &'a [ClipEvent],
        now: ClipTime,
        mut visit: impl FnMut(&'a ClipEvent),
    ) {
        let last = self.furthest;
        if last.is_some_and(|last| now.is_no_further_than(&last)) {
            return;
        }
        self.furthest = Some(now);
        if events.is_empty() {
            return;
        }
        for pass in last.map_or(0, |last| last.pass())..=now.pass() {
            let owed = |event: &ClipEvent| {
                now.has_passed(event, pass) && last.is_none_or(|last| !last.has_passed(event, pass))
            };
            let mut visited = None;
            while let Some(next) = next_in_clip_order(events, visited, owed) {
                visit(next.1);
                visited = Some(next);
            }
        }
    }
}

/// The first owed event after `visited`. Clips list events as authored, not by time,
/// and hold few of them.
fn next_in_clip_order<'a>(
    events: &'a [ClipEvent],
    visited: Option<(usize, &'a ClipEvent)>,
    owed: impl Fn(&ClipEvent) -> bool,
) -> Option<(usize, &'a ClipEvent)> {
    events
        .iter()
        .enumerate()
        .filter(|&(_, event)| owed(event))
        .filter(|&entry| visited.is_none_or(|visited| clip_order(&entry, &visited).is_gt()))
        .min_by(clip_order)
}

fn clip_order(a: &(usize, &ClipEvent), b: &(usize, &ClipEvent)) -> Ordering {
    a.1.time.total_cmp(&b.1.time).then(a.0.cmp(&b.0))
}

#[cfg(test)]
#[path = "cursor_tests.rs"]
mod tests;
