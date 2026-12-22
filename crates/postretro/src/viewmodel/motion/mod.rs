// Procedural first-person weapon motion: render-rate, local pawn only, never
// tick state.
// See: context/lib/movement.md §1

pub(crate) mod signals;
pub(crate) mod switch_weight;

/// Where one render frame falls between ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FrameClock {
    /// Fixed tick length, seconds.
    pub(crate) tick_dt: f32,
    /// Interpolation share toward the latest tick, 0..=1.
    pub(crate) alpha: f32,
    /// Time since the previous frame, seconds.
    pub(crate) frame_dt: f32,
}
