// Per-emitter transient state: its random stream, seeding and warning throttle.
// See: context/lib/scripting.md

use glam::Vec3;
use postretro_entities::components::billboard_emitter::SpinAnimation;
use postretro_entities::registry::EntityId;

/// Per-emitter transient state held bridge-side. Insert when first seen drawn;
/// kept while undrawn; remove when the emitter is despawned or loses its
/// `BillboardEmitterComponent`.
/// Authoritative component fields stay on the component itself — the bridge
/// only owns simulation-derived state that the script surface should not see.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct EmitterBridgeState {
    /// Fractional emission accumulator. Advances by `delta * rate` each tick;
    /// decremented by `1.0` per spawned particle. Reset to `0.0` when `rate`
    /// drops to zero so a re-activation does not produce an immediate extra
    /// particle from prior fractional state.
    pub(super) accumulator: f32,
    /// Elapsed time within the active `SpinAnimation` tween, in seconds. Reset
    /// to `0.0` when a new tween starts or the tween completes.
    pub(super) spin_elapsed: f32,
    /// A new tween starts at this frame's sample time; a replicated age already
    /// includes this frame's elapsed time.
    pub(super) skip_next_spin_advance: bool,
    /// Per-emitter LCG state. Seeded once on first-seen from the emitter's
    /// world-space position so two emitters at distinct positions produce
    /// independent spawn streams; advanced via the Park-Miller-style mix in
    /// [`EmitterBridgeState::next_u32`]. Held here (not as a global) so a
    /// shared static does not leak deterministic seeds across emitters.
    pub(super) rand_state: u32,
    /// Frame-tick counter; XORed into the seed on first-seen so the same
    /// emitter position across reload runs does not always reproduce the same
    /// stream. Bumped each frame the entry is observed.
    pub(super) step: u32,
    /// Last frame on which a per-cap warning was emitted, in seconds since
    /// level load. Used to throttle `log::warn!` to at most once per second
    /// per emitter (spec §"Budget enforcement").
    last_warn_time: f32,
    /// Last spin animation observed on the component. Used to detect external
    /// mutations (e.g. the billboard-emitter `setSpinRate` reaction installing or
    /// clearing a tween mid-flight) so [`spin_elapsed`] can be reset on transition.
    /// Without this, a mid-tween cancellation would leak elapsed time into the
    /// next tween.
    pub(super) last_spin_animation: Option<SpinAnimation>,
}

impl EmitterBridgeState {
    pub(super) fn new(seed: u32) -> Self {
        Self {
            accumulator: 0.0,
            spin_elapsed: 0.0,
            skip_next_spin_advance: false,
            rand_state: seed,
            step: 0,
            last_warn_time: f32::NEG_INFINITY,
            last_spin_animation: None,
        }
    }

    /// LCG advance — Park-Miller / Numerical Recipes constants. Lifted from
    /// the retired `fx::smoke` ring-buffer emitter but per-emitter (not
    /// global) so two emitters never share a stream.
    fn next_u32(&mut self) -> u32 {
        self.rand_state = self
            .rand_state
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        self.rand_state
    }

    /// Pseudo-random `f32` in `[0.0, 1.0)`. Mirrors the smoke helper.
    pub(super) fn next_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1 << 24) as f32
    }
}

/// Throttle `log::warn!` to at most once per second per emitter. Updates
/// `state.last_warn_time` when it fires.
pub(super) fn rate_limited_warn(
    state: &mut EmitterBridgeState,
    current_time: f32,
    args: std::fmt::Arguments<'_>,
) {
    if current_time - state.last_warn_time >= 1.0 {
        log::warn!("{args}");
        state.last_warn_time = current_time;
    }
}

pub(super) fn emitter_seed(id: EntityId, origin: Vec3) -> u32 {
    origin.x.to_bits() ^ origin.y.to_bits() ^ origin.z.to_bits() ^ id.to_raw() ^ 0xDEAD_BEEF
}
