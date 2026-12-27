// What each authored number of a sky accepts: one table for the build's validator and the loader.
// See: context/lib/resource_management.md §4.9

use crate::emissive::EMISSIVE_VALUE_CEILING;

/// The shortest a blink's loop may be, in seconds: the flash limit nothing turns
/// off. The build raises a shorter one with a warning, and drawing holds it too.
pub const SHORTEST_BLINK_SECONDS: f32 = 0.5;

/// The numbers one field accepts. A number that is not finite is outside every
/// bound.
#[derive(Debug, Clone, Copy)]
pub struct SkyBound {
    holds: fn(f32) -> bool,
    /// The bound in words, to follow "must be".
    pub words: &'static str,
}

impl SkyBound {
    pub fn accepts(self, value: f32) -> bool {
        value.is_finite() && (self.holds)(value)
    }
}

/// `height`, `texel`, `span`, `distance`.
pub const LENGTH: SkyBound = SkyBound {
    holds: |value| value > 0.0,
    words: "above 0",
};
pub const ARC: SkyBound = SkyBound {
    holds: |value| value > 0.0 && value <= 360.0,
    words: "above 0, to 360",
};
pub const TILT: SkyBound = SkyBound {
    holds: |value| (0.0..=80.0).contains(&value),
    words: "0 to 80",
};
/// A streak's `width`.
pub const WIDTH: SkyBound = SkyBound {
    holds: |value| value > 0.0 && value <= 1.0,
    words: "above 0, to 1",
};
/// A blink's `share`.
pub const SHARE: SkyBound = SkyBound {
    holds: |value| value > 0.0 && value < 1.0,
    words: "above 0, below 1",
};
/// A blink's `seconds`, every colour channel, and a light's `strength`.
pub const AT_LEAST_ZERO: SkyBound = SkyBound {
    holds: |value| value >= 0.0,
    words: "0 or more",
};
/// A layer's `emissive`, once the build has clamped it.
pub const EMISSIVE: SkyBound = SkyBound {
    holds: |value| (0.0..=EMISSIVE_VALUE_CEILING).contains(&value),
    words: "0 to 64",
};
/// A control's `start`.
pub const START: SkyBound = SkyBound {
    holds: |value| (0.0..=1.0).contains(&value),
    words: "0 to 1",
};
/// Speeds, bearings, angles and places.
pub const FINITE: SkyBound = SkyBound {
    holds: |_| true,
    words: "a finite number",
};
