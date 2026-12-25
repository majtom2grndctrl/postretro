// Clip playback on game time: the clip time an action shows, and the events each
// evaluation of it passes.
// See: context/lib/entity_model.md §Components (Weapon clips)

//! Every peer and view that plays an action's clip evaluates it here, so they
//! agree on what it shows and which events it owes.
//!
//! **Which events an evaluation passes.** Those after the last evaluation's
//! [`ClipTime`], up to and including this one's. So an event exactly on an
//! evaluation belongs to it and never to the next. An event at or past the
//! clip's length is the exception: only an evaluation that finishes the clip, or
//! wraps its loop, passes it, whatever the clip time rounds to. An evaluation no
//! further than the furthest one so far passes nothing.

mod cursor;
#[cfg(test)]
mod test_fixtures;
mod time;

pub use cursor::ClipEventCursor;
pub use time::{ClipTime, elapsed_over_ticks_ms, presented_elapsed_ms, ran_out};
