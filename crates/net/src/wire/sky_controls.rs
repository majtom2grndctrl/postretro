// Level-scoped sky-control record: the controls a script has moved, by name, each with its last call.
// See: context/lib/networking.md §Current contract

use bitcode::{Decode, Encode};

/// Controls one record may name: what one level's skies may use between them.
pub const MAX_WIRE_SKY_CONTROLS: usize = 16;
/// A control's name, in bytes.
pub const MAX_WIRE_SKY_CONTROL_NAME_BYTES: usize = 64;

/// `WireSkyControl::kind`: a `set`, ramping `from` to `to`.
pub const SKY_CONTROL_SET: u8 = 0;
/// `WireSkyControl::kind`: a `play`, running 0 to 1 and resting at 0.
pub const SKY_CONTROL_PLAY: u8 = 1;

/// Why a sky-control record failed validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkyControlFault {
    /// More than [`MAX_WIRE_SKY_CONTROLS`] entries.
    TooManyControls,
    /// An empty, overlong or non-ASCII name.
    InvalidName,
    /// Two entries name one control.
    RepeatedName,
    /// A kind past [`SKY_CONTROL_PLAY`].
    UnknownKind,
    /// A ramp end outside `0..=1`, NaN included.
    ValueOutOfRange,
    /// A non-finite start time.
    NonFiniteStart,
    /// A negative or non-finite period.
    InvalidPeriod,
}

/// One control as the last call on it left it, on the host's script clock.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct WireSkyControl {
    pub name: String,
    /// The literal byte the wire format names, so an unknown one stays
    /// representable and validation (not bitcode) rejects it.
    pub kind: u8,
    pub from: f32,
    pub to: f32,
    pub start_time: f64,
    pub period_ms: f32,
}

/// The host's sky controls a script has moved, one record per snapshot envelope.
///
/// Whole in every snapshot, as the ghost-audio record is: a late joiner's first
/// snapshot is its baseline, and an empty list means no script has moved one.
/// By name, since two peers' levels may list their controls differently.
#[derive(Debug, Clone, PartialEq, Default, Encode, Decode)]
pub struct WireSkyControls {
    pub controls: Vec<WireSkyControl>,
}

impl WireSkyControls {
    /// Reject what the wire format forbids. Whether a level has the control a
    /// name asks for is the receiving peer's to know.
    pub fn validate(&self) -> Result<(), SkyControlFault> {
        if self.controls.len() > MAX_WIRE_SKY_CONTROLS {
            return Err(SkyControlFault::TooManyControls);
        }
        for (index, control) in self.controls.iter().enumerate() {
            control.validate()?;
            if self.controls[..index]
                .iter()
                .any(|earlier| earlier.name == control.name)
            {
                return Err(SkyControlFault::RepeatedName);
            }
        }
        Ok(())
    }
}

impl WireSkyControl {
    fn validate(&self) -> Result<(), SkyControlFault> {
        if !(1..=MAX_WIRE_SKY_CONTROL_NAME_BYTES).contains(&self.name.len())
            || !self.name.is_ascii()
        {
            return Err(SkyControlFault::InvalidName);
        }
        if self.kind > SKY_CONTROL_PLAY {
            return Err(SkyControlFault::UnknownKind);
        }
        if ![self.from, self.to]
            .iter()
            .all(|end| (0.0..=1.0).contains(end))
        {
            return Err(SkyControlFault::ValueOutOfRange);
        }
        if !self.start_time.is_finite() {
            return Err(SkyControlFault::NonFiniteStart);
        }
        if !self.period_ms.is_finite() || self.period_ms < 0.0 {
            return Err(SkyControlFault::InvalidPeriod);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "sky_controls_tests.rs"]
mod tests;
