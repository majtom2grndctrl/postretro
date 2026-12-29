//! What times a player's strike: its view clip's `hit` span, its authored
//! milliseconds, or the clip's own length.
//! See: context/lib/entity_model.md §Components (Weapon activations)
use super::StrikeTiming;
use crate::{MAX_STRIKE_MS, StrikeDescriptor};

/// The span of a view clip that is a strike's window.
pub const HIT_EVENT: &str = "hit";

/// Where a strike's length and window came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrikeTimingSource {
    /// The span its clip carries.
    Clip,
    /// Its authored milliseconds; no clip of its own times it.
    Ms,
    /// Its clip resolved without a span: its authored milliseconds, or with
    /// none the clip's own length.
    MsClipLacksHit,
    /// Its clip did not resolve, so its authored milliseconds.
    MsClipMissing,
}

impl StrikeTimingSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clip => "clip",
            Self::Ms => "ms",
            Self::MsClipLacksHit => "ms_clip_lacks_hit",
            Self::MsClipMissing => "ms_clip_missing",
        }
    }
}

/// A resolved view clip as a strike reads it, in the whole milliseconds the
/// host runs and sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StrikeClip {
    length_ms: u32,
    hit_ms: Option<(u32, u32)>,
}

impl StrikeClip {
    /// `hit`: both ends of the clip's `hit` span, in seconds from its start.
    pub fn from_seconds(length: f32, hit: Option<(f32, f32)>) -> Self {
        Self {
            length_ms: whole_ms(length.into()),
            hit_ms: hit.map(|(start, end)| (whole_ms(start.into()), whole_ms(end.into()))),
        }
    }
}

/// Seconds as the nearest whole millisecond a strike may run. A payload with
/// more would be refused.
pub fn whole_ms(seconds: f64) -> u32 {
    (seconds * 1000.0).round().clamp(0.0, MAX_STRIKE_MS.into()) as u32
}

impl StrikeTiming {
    /// The timing `strike` authors in milliseconds. `last`: nothing follows it,
    /// so its chain is unread.
    pub(super) fn authored(strike: &StrikeDescriptor, last: bool) -> Self {
        let window = strike.window_or_start();
        Self {
            swing_ms: strike.swing_or_window_ms(),
            window_ms: (window.start_ms, window.end_ms),
            chain_ms: strike
                .chain
                .filter(|_| !last)
                .map(|chain| (chain.start_ms, chain.end_ms)),
        }
    }

    /// The timing of `strike` with the view clip it names. A chain is always
    /// authored, so a clip's span may end after it opens.
    pub(super) fn with_clip(
        strike: &StrikeDescriptor,
        last: bool,
        clip: Option<StrikeClip>,
    ) -> (Self, StrikeTimingSource) {
        let authored = Self::authored(strike, last);
        match clip {
            None => (authored, StrikeTimingSource::MsClipMissing),
            Some(StrikeClip {
                length_ms,
                hit_ms: Some(window_ms),
            }) => (
                Self {
                    swing_ms: length_ms,
                    window_ms,
                    ..authored
                },
                StrikeTimingSource::Clip,
            ),
            Some(clip) => {
                let numbers = strike.swing_ms.is_some() || strike.window.is_some();
                let swing_ms = if numbers {
                    authored.swing_ms
                } else {
                    clip.length_ms
                };
                let timing = Self {
                    swing_ms,
                    ..authored
                };
                (timing, StrikeTimingSource::MsClipLacksHit)
            }
        }
    }
}
