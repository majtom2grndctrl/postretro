// Per-recipient input-playout record: the host's buffered-input depth for the recipient and its adaptive target.
// See: context/lib/networking.md §Host input command queue (Lead control)

use bitcode::{Decode, Encode};

/// Lowest adaptive playout target, in commands buffered after a tick's consume.
/// It equals the host's standing depth: the buildup latch disarms at two pending
/// commands and the same tick consumes one.
pub const INPUT_PLAYOUT_TARGET_FLOOR: u8 = 1;

/// Highest adaptive playout target, on the same after-consume basis: 8 ticks,
/// about 133 ms at 60 Hz.
pub const INPUT_PLAYOUT_TARGET_CEILING: u8 = 8;

/// `depth` is unsigned 8.8 fixed point: 256 steps per tick.
const DEPTH_STEPS_PER_TICK: f32 = 256.0;

/// The recipient's input depth and target on the host, both counted after each
/// tick's consume. `depth` is the mean over the host ticks since this
/// recipient's previous record; with no host tick since that record it repeats
/// the latest after-consume depth. The client's lead controller drives it toward
/// `target`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub struct WireInputPlayout {
    /// Mean depth in ticks, unsigned 8.8 fixed point, saturating at
    /// `u16::MAX` (just under 256 ticks).
    pub depth: u16,
    /// The host's adaptive target, within
    /// [`INPUT_PLAYOUT_TARGET_FLOOR`, `INPUT_PLAYOUT_TARGET_CEILING`].
    pub target: u8,
}

/// Why an input-playout record failed validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputPlayoutFault {
    /// The target lies outside the host's floor and ceiling.
    TargetOutOfRange(u8),
}

impl WireInputPlayout {
    /// Build a record from a mean depth in ticks; see [`Self::encode_depth`].
    #[must_use]
    pub fn new(depth_ticks: f32, target: u8) -> Self {
        Self {
            depth: Self::encode_depth(depth_ticks),
            target,
        }
    }

    /// Ticks to unsigned 8.8 fixed point, rounded to the nearest step and
    /// saturating at `u16::MAX`. A depth is a mean of buffer lengths, so the
    /// host never produces a negative or non-finite one; those encode as 0
    /// (NaN, negative) or saturate (+inf) rather than panic.
    #[must_use]
    pub fn encode_depth(ticks: f32) -> u16 {
        if ticks.is_nan() || ticks <= 0.0 {
            return 0;
        }
        let steps = (ticks * DEPTH_STEPS_PER_TICK).round();
        if steps >= f32::from(u16::MAX) {
            u16::MAX
        } else {
            steps as u16
        }
    }

    /// The carried depth in ticks.
    #[must_use]
    pub fn depth_ticks(&self) -> f32 {
        f32::from(self.depth) / DEPTH_STEPS_PER_TICK
    }

    /// Reject what the wire format forbids: a target outside the host's floor
    /// and ceiling. Every depth value is representable.
    pub fn validate(&self) -> Result<(), InputPlayoutFault> {
        if !(INPUT_PLAYOUT_TARGET_FLOOR..=INPUT_PLAYOUT_TARGET_CEILING).contains(&self.target) {
            return Err(InputPlayoutFault::TargetOutOfRange(self.target));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_playout_depth_encodes_eight_point_eight_and_decodes_back() {
        for ticks in [0.0, 1.0, 1.5, 2.25, 8.0, 12.75] {
            let record = WireInputPlayout::new(ticks, 4);
            assert!(
                (record.depth_ticks() - ticks).abs() < 1e-6,
                "{ticks} is exact in 8.8"
            );
        }
        // Rounded to the nearest 1/256 tick.
        let record = WireInputPlayout::new(1.0 + 0.4 / 256.0, 4);
        assert_eq!(record.depth, 256);
        let record = WireInputPlayout::new(1.0 + 0.6 / 256.0, 4);
        assert_eq!(record.depth, 257);
    }

    #[test]
    fn input_playout_depth_encode_saturates_and_floors_out_of_range_values() {
        assert_eq!(WireInputPlayout::encode_depth(256.0), u16::MAX);
        assert_eq!(WireInputPlayout::encode_depth(10_000.0), u16::MAX);
        assert_eq!(WireInputPlayout::encode_depth(f32::INFINITY), u16::MAX);
        assert_eq!(
            WireInputPlayout::encode_depth(255.0 + 255.0 / 256.0),
            u16::MAX
        );
        assert_eq!(WireInputPlayout::encode_depth(-1.0), 0);
        assert_eq!(WireInputPlayout::encode_depth(f32::NAN), 0);
        assert_eq!(WireInputPlayout::encode_depth(f32::NEG_INFINITY), 0);
    }

    #[test]
    fn input_playout_validate_accepts_floor_through_ceiling_and_rejects_outside() {
        for target in INPUT_PLAYOUT_TARGET_FLOOR..=INPUT_PLAYOUT_TARGET_CEILING {
            assert_eq!(WireInputPlayout::new(2.0, target).validate(), Ok(()));
        }
        for target in [0, INPUT_PLAYOUT_TARGET_CEILING + 1, u8::MAX] {
            let record = WireInputPlayout::new(2.0, target);
            assert_eq!(
                record.validate(),
                Err(InputPlayoutFault::TargetOutOfRange(target))
            );
            let decoded: WireInputPlayout =
                crate::wire::decode(&crate::wire::encode(&record)).unwrap();
            assert_eq!(
                decoded.validate(),
                Err(InputPlayoutFault::TargetOutOfRange(target)),
                "target {target} survives the codec to be rejected"
            );
        }
    }
}
