// The `capture.video.slow` key: the spans of ticks that play in slow motion.
// See: context/lib/rendering_pipeline.md §7.8

use std::ops::RangeInclusive;

use serde::Deserialize;
use thiserror::Error;

/// At 60 a tick plays for a second. A factor of 1 slows nothing.
const FACTOR: RangeInclusive<u32> = 2..=60;

/// Each tick after `from`, through `to`, takes `factor` frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "a slow span, with `from`, `to` and `factor`"
)]
pub(crate) struct SlowSpan {
    pub(crate) from: u32,
    pub(crate) to: u32,
    pub(crate) factor: u32,
}

#[derive(Debug, Error)]
pub(in crate::observability::capture_run) enum SlowError {
    #[error(
        "capture.video.slow[{index}].factor = {factor} must be from {} to {}",
        FACTOR.start(),
        FACTOR.end()
    )]
    Factor { index: usize, factor: u32 },
    #[error(
        "capture.video.slow[{index}].from = {from} must be less than capture.video.slow[{index}].to = {to}"
    )]
    Empty { index: usize, from: u32, to: u32 },
    #[error(
        "capture.video.slow must be in tick order with no overlap; capture.video.slow[{index}].from = {from} is before the previous span's `to`, {previous}"
    )]
    Overlap {
        index: usize,
        from: u32,
        previous: u32,
    },
}

/// Refuses spans that no run could play.
pub(super) fn check_spans(spans: &[SlowSpan]) -> Result<(), SlowError> {
    let mut previous = 0;
    for (index, &SlowSpan { from, to, factor }) in spans.iter().enumerate() {
        if !FACTOR.contains(&factor) {
            return Err(SlowError::Factor { index, factor });
        }
        if from >= to {
            return Err(SlowError::Empty { index, from, to });
        }
        // Two that meet at one tick share no frame.
        if from < previous {
            return Err(SlowError::Overlap {
                index,
                from,
                previous,
            });
        }
        previous = to;
    }
    Ok(())
}
