// Procedural first-person weapon motion: render-rate, local pawn only, never
// tick state.
// See: context/lib/movement.md §1

mod host_reload_clock;
pub(crate) mod layer;
pub(crate) mod offset;
mod reload_dip;
pub(crate) mod signals;
mod switch_weight;
mod vault_lower;

#[cfg(test)]
mod test_rig;

/// Where one render frame falls between ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FrameClock {
    /// Fixed tick length, seconds.
    pub(crate) tick_dt: f32,
    /// Ticks run since the layer last advanced.
    pub(crate) ticks: u32,
    /// Interpolation share toward the latest tick, 0..=1.
    pub(crate) alpha: f32,
    /// Time since the previous frame, seconds.
    pub(crate) frame_dt: f32,
}

impl FrameClock {
    /// How far behind the latest tick this frame presents, seconds.
    fn behind_s(&self) -> f32 {
        (1.0 - self.alpha.clamp(0.0, 1.0)) * self.tick_dt
    }
}
