// A keyed clamp that settles each frame once it presents or not: captures
// bypass it, and a frame that never presents leaves no trace but its time.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use std::hash::Hash;

use super::keyed::{KeyClamp, KeyedClamp};
use crate::flash_limiter::{LimiterFrameInput, LimiterFrameUniform, pack_limiter_frame};

/// A [`KeyedClamp`] whose frames may fail to present.
///
/// Each frame: [`Self::begin_frame`], then [`Self::limit`] once per presented
/// key, then [`Self::end_frame`], then [`Self::finish_presentation`] once the
/// renderer knows whether the frame presented.
#[derive(Clone, Debug)]
pub(super) struct SettledClamp<K, C> {
    live: KeyedClamp<K, C>,
    /// `live` as the unsettled frame began, restored if it never presents.
    /// Overwritten in place each frame. Both tables start allocated at the
    /// same size and only swap, so the snapshot allocates only when `live`
    /// outgrows it.
    frame_start: KeyedClamp<K, C>,
    /// The limiter input of the frame begun and not yet settled.
    unsettled: Option<LimiterFrameUniform>,
    /// Presented time of frames that never presented, which the next limited
    /// frame takes on.
    unconsumed: Option<LimiterFrameInput>,
    /// This frame runs the limiter: it was begun with a limiter input.
    limiting: bool,
}

impl<K, C> Default for SettledClamp<K, C> {
    fn default() -> Self {
        Self {
            live: KeyedClamp::default(),
            frame_start: KeyedClamp::default(),
            unsettled: None,
            unconsumed: None,
            limiting: false,
        }
    }
}

impl<K: Copy + Eq + Hash, C: KeyClamp> SettledClamp<K, C> {
    /// Start a frame. `frame` is this frame's limiter input (presented-frame
    /// time and the fail-safe enable flag), or `None` for a capture, which
    /// never involves the limiter. Time from earlier frames that never
    /// presented merges into it. A frame begun before the last one settled
    /// settles that one as presented.
    pub(super) fn begin_frame(&mut self, frame: Option<&LimiterFrameUniform>) {
        self.limiting = frame.is_some();
        self.unsettled = None;
        let Some(frame) = frame else {
            return;
        };
        let frame = match self.unconsumed.take() {
            Some(unconsumed) => pack_limiter_frame(
                unconsumed.merge(LimiterFrameInput {
                    elapsed_seconds: frame.dt_window,
                }),
                frame.enabled,
                frame.init,
            ),
            None => *frame,
        };
        self.frame_start.clone_from(&self.live);
        self.live.begin_frame(&frame);
        self.unsettled = Some(frame);
    }

    /// Limit `key`'s `value` for this frame, or pass it through on a capture.
    pub(super) fn limit(&mut self, key: K, value: C::Value) -> C::Value {
        if !self.limiting {
            return value;
        }
        self.live.limit(key, value)
    }

    /// End the frame: every key not limited presented nothing, and one at rest
    /// is dropped.
    pub(super) fn end_frame(&mut self) {
        if self.limiting {
            self.live.end_frame();
        }
    }

    /// Settle the frame last begun once the renderer knows whether it
    /// presented. A frame that presented nothing (its surface acquire failed)
    /// never consumes its presented time: every clamp returns to where the
    /// frame began, and its time merges into the next limited frame's, as the
    /// resolve's limiter input does.
    pub(super) fn finish_presentation(&mut self, presented: bool) {
        let Some(frame) = self.unsettled.take() else {
            return;
        };
        if presented {
            return;
        }
        std::mem::swap(&mut self.live, &mut self.frame_start);
        // The frame's time already holds any earlier unconsumed time.
        self.unconsumed = Some(LimiterFrameInput {
            elapsed_seconds: frame.dt_window,
        });
    }

    /// [`KeyedClamp::rename`], between two frames.
    pub(super) fn rename(&mut self, next: impl Fn(K) -> Option<K>) {
        self.live.rename(next);
    }

    /// `key`'s clamp, if the container holds one.
    #[cfg(test)]
    pub(super) fn clamp(&self, key: &K) -> Option<&C> {
        self.live.clamp(key)
    }

    /// Keys the live table and its snapshot hold room for without allocating.
    #[cfg(test)]
    pub(super) fn capacities(&self) -> (usize, usize) {
        (self.live.capacity(), self.frame_start.capacity())
    }
}
