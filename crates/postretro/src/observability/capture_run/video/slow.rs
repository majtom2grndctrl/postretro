// The `capture.video.slow` key: the spans of ticks that play in slow motion.
// See: context/lib/rendering_pipeline.md §7.8

use std::fmt;
use std::ops::RangeInclusive;

use serde::de::{SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use thiserror::Error;

use super::entries::entries;
use crate::observability::runspec::named;

/// At 60 a tick plays for a second. A factor of 1 slows nothing.
const FACTOR: RangeInclusive<u32> = 2..=60;

/// Each tick after `from`, through `to`, takes `factor` frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "a slow span, with `from`, `to` and `factor`"
)]
pub(crate) struct SlowSpan {
    #[serde(deserialize_with = "from")]
    pub(crate) from: u32,
    #[serde(deserialize_with = "to")]
    pub(crate) to: u32,
    #[serde(deserialize_with = "factor")]
    pub(crate) factor: u32,
}

fn from<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    named("from", deserializer)
}

fn to<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    named("to", deserializer)
}

fn factor<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    named("factor", deserializer)
}

/// Reads the list under the key.
pub(super) fn slow_spans<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<SlowSpan>, D::Error> {
    struct Spans;

    impl<'de> Visitor<'de> for Spans {
        type Value = Vec<SlowSpan>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("capture.video.slow to be a list of slow spans")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, list: A) -> Result<Self::Value, A::Error> {
            entries("capture.video.slow", list)
        }
    }

    deserializer.deserialize_seq(Spans)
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
