// Fixed-timestep accumulator and interpolable game state.
// See: context/lib/rendering_pipeline.md §1

use glam::{Affine3A, Vec3};
use postretro_entities::{EntityId, Transform};
use std::time::{Duration, Instant};

/// Fixed tick duration: 60 Hz (16.667ms per tick).
pub use postretro_foundation::TICK_DURATION;

/// Maximum accumulator value to prevent spiral-of-death catch-up after stalls.
/// Also the most gameplay time one frame can advance, which bounds presentation
/// clocks that follow it.
pub const MAX_ACCUMULATOR: Duration = Duration::from_millis(250);

/// Snapshot of game state that the renderer interpolates between frames.
/// Plain struct — no traits, generics, or macros.
pub struct InterpolableState {
    /// The presented eye.
    pub position: Vec3,
    /// The pawn the eye was pushed from, when it follows one. Holds and cuts
    /// carry none, so an interval they open never rides a mover.
    pub body: Option<EyeBody>,
}

/// The local pawn behind an eye endpoint (`movement.md` §6, Moving bases).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EyeBody {
    /// The pawn's capsule centre, its registry position at the push.
    pub centre: Vec3,
    /// The world-space presentation offset baked into the eye at the push.
    pub offset: Vec3,
    /// The mover the pawn stands on, with that mover's pose at the push.
    pub mover: Option<EyeMover>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EyeMover {
    pub mover_id: u32,
    pub entity: EntityId,
    pub pose: Transform,
}

/// The eye and pawn body one frame presents.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresentedEye {
    pub eye: Vec3,
    /// Where the local pawn's capsule centre draws, world offset included,
    /// when the eye follows a pawn at both endpoints.
    pub body: Option<Vec3>,
    /// The world-space presentation offset blended into `eye` and `body`.
    pub offset: Vec3,
    /// The mover whose presented pose placed the eye this frame.
    pub riding: Option<EyeMover>,
}

impl InterpolableState {
    pub fn new(position: Vec3) -> Self {
        Self {
            position,
            body: None,
        }
    }

    /// An eye pushed from a pawn.
    pub fn following(position: Vec3, body: EyeBody) -> Self {
        Self {
            position,
            body: Some(body),
        }
    }

    /// Linearly interpolate position between two tick-state snapshots, in world
    /// space; drops `body`. The presented eye comes from [`present_eye`].
    pub fn lerp(&self, other: &InterpolableState, alpha: f32) -> InterpolableState {
        InterpolableState::new(self.position.lerp(other.position, alpha))
    }
}

/// Present the eye between `previous` and `current` at `alpha`. When both
/// endpoints stand on one mover, the capsule centre blends in that mover's
/// frame and is placed through `presented(entity)`, the pose the mover draws
/// at; the offset and eye height then add along world axes, so mover pitch and
/// roll never tilt the eye. Any other interval, or a missing or degenerate
/// mover pose, blends in world space exactly as before.
pub fn present_eye(
    previous: &InterpolableState,
    current: &InterpolableState,
    alpha: f32,
    presented: impl Fn(EntityId) -> Option<Transform>,
) -> PresentedEye {
    let offset = previous
        .body
        .zip(current.body)
        .map_or(Vec3::ZERO, |(from, to)| from.offset.lerp(to.offset, alpha));
    let world = PresentedEye {
        eye: previous.position.lerp(current.position, alpha),
        body: previous
            .body
            .zip(current.body)
            .map(|(from, to)| from.centre.lerp(to.centre, alpha) + offset),
        offset,
        riding: None,
    };
    let (Some(from), Some(to)) = (previous.body, current.body) else {
        return world;
    };
    let (Some(from_mover), Some(to_mover)) = (from.mover, to.mover) else {
        return world;
    };
    if from_mover.mover_id != to_mover.mover_id || from_mover.entity != to_mover.entity {
        return world;
    }
    let placed = (|| {
        let local_from = frame(&from_mover.pose)?
            .inverse()
            .transform_point3(from.centre);
        let local_to = frame(&to_mover.pose)?.inverse().transform_point3(to.centre);
        let now = frame(&presented(to_mover.entity)?)?;
        Some(now.transform_point3(local_from.lerp(local_to, alpha)))
    })()
    .filter(|placed| placed.is_finite());
    let Some(placed) = placed else {
        return world;
    };
    let above = (previous.position - from.centre).lerp(current.position - to.centre, alpha);
    PresentedEye {
        eye: placed + above,
        body: Some(placed + offset),
        offset,
        riding: Some(to_mover),
    }
}

fn frame(transform: &Transform) -> Option<Affine3A> {
    let finite = transform.position.is_finite()
        && transform.rotation.is_finite()
        && transform.scale.is_finite();
    if !finite
        || transform.scale.abs().min_element() < 1.0e-6
        || transform.rotation.length_squared() < f32::EPSILON
    {
        return None;
    }
    Some(Affine3A::from_scale_rotation_translation(
        transform.scale,
        transform.rotation.normalize(),
        transform.position,
    ))
}

/// Fixed-timestep accumulator. Tracks wall-clock time and ticks game logic
/// at a constant rate, independent of render framerate.
pub struct FrameTiming {
    pub accumulator: Duration,
    pub tick_duration: Duration,
    pub previous_state: InterpolableState,
    pub current_state: InterpolableState,
    pub last_frame: Instant,
    first_tick_done: bool,
    /// Multiplier on the wall time fed to the accumulator; see
    /// [`Self::set_time_scale`].
    time_scale: f64,
    /// This frame's wall seconds and fixed-tick count, and the tick of it
    /// running now; see [`Self::running_tick_boundary_secs`].
    frame_dt: f32,
    frame_ticks: u32,
    running_tick: Option<u32>,
}

impl FrameTiming {
    pub fn new(initial_state: InterpolableState) -> Self {
        // Duplicate initial state so interpolation on the first frame
        // produces the initial state with no blending artifact.
        let previous = InterpolableState::new(initial_state.position);
        Self {
            accumulator: Duration::ZERO,
            tick_duration: TICK_DURATION,
            previous_state: previous,
            current_state: initial_state,
            last_frame: Instant::now(),
            first_tick_done: false,
            time_scale: 1.0,
            frame_dt: 0.0,
            frame_ticks: 0,
            running_tick: None,
        }
    }

    /// Scale the wall time that feeds the fixed-tick accumulator from the next
    /// frame on. Only the tick count changes: `frame_dt`, tick `dt` and the
    /// alpha formula stay as they are. The caller owns the policy and the band
    /// (`networking.md` §Host input command queue, Lead control); exactly 1.0
    /// takes the unscaled arithmetic. A non-finite or non-positive scale is a
    /// caller bug and falls back to 1.0.
    pub fn set_time_scale(&mut self, scale: f64) {
        let valid = scale.is_finite() && scale > 0.0;
        debug_assert!(valid, "time scale must be finite and positive, got {scale}");
        self.time_scale = if valid { scale } else { 1.0 };
    }

    /// The scale applied to accumulator input; 1.0 unless a caller set one.
    pub fn time_scale(&self) -> f64 {
        self.time_scale
    }

    /// Call at the start of each frame. Returns the number of ticks that ran
    /// and the interpolation alpha for rendering.
    pub fn begin_frame(&mut self, now: Instant) -> FrameTickResult {
        let elapsed = now.duration_since(self.last_frame);
        self.last_frame = now;
        self.accumulate(elapsed)
    }

    /// Accumulate a duration and return tick count + alpha. Separated from
    /// `begin_frame` for testability with deterministic durations.
    pub fn accumulate(&mut self, elapsed: Duration) -> FrameTickResult {
        let frame_dt = elapsed.as_secs_f32();
        self.frame_dt = frame_dt;
        self.frame_ticks = 0;
        self.running_tick = None;

        // Zero-time frame: skip ticking, render with previous alpha.
        if elapsed.is_zero() {
            return FrameTickResult {
                ticks: 0,
                alpha: self.current_alpha(),
                frame_dt,
            };
        }

        self.accumulator += self.scaled_for_accumulator(elapsed);

        // Clamp to prevent spiral-of-death after long stalls. The cap bounds
        // scaled time, so a scaled frame never runs more ticks than the cap holds.
        if self.accumulator > MAX_ACCUMULATOR {
            self.accumulator = MAX_ACCUMULATOR;
        }

        let mut ticks = 0u32;
        while self.accumulator >= self.tick_duration {
            self.accumulator -= self.tick_duration;
            ticks += 1;
        }
        self.frame_ticks = ticks;

        FrameTickResult {
            ticks,
            alpha: self.current_alpha(),
            frame_dt,
        }
    }

    /// `elapsed` scaled for the accumulator. Exactly 1.0 returns it untouched,
    /// so single player and the host seat keep today's arithmetic bit for bit.
    fn scaled_for_accumulator(&self, elapsed: Duration) -> Duration {
        if self.time_scale == 1.0 {
            return elapsed;
        }
        let scaled_secs = elapsed.as_secs_f64() * self.time_scale;
        // At or past the cap the clamp yields the cap whatever the accumulator
        // held, so saturate here rather than risk a `Duration` overflow panic.
        if scaled_secs >= MAX_ACCUMULATOR.as_secs_f64() {
            return MAX_ACCUMULATOR;
        }
        Duration::from_secs_f64(scaled_secs)
    }

    /// Drop accumulated time and restart the wall clock at `now`, so the next
    /// frame ticks only for the time since `now`. A level's commit calls it
    /// once its stages ran: a frame begun again at that `now` ticks nothing and
    /// presents both endpoints as they stand, and the frame after it owes
    /// neither the load nor the commit.
    pub fn rearm(&mut self, now: Instant) {
        self.accumulator = Duration::ZERO;
        self.last_frame = now;
    }

    /// Restart the wall clock at `now` and keep the tick the last frame had
    /// begun: the time since that frame's start is owed to no frame. A swap calls
    /// it once its commit's work is done, so motion goes on where it was and the
    /// commit's length causes no catch-up tick.
    pub fn leave_out_until(&mut self, now: Instant) {
        self.last_frame = now;
    }

    /// Swap current state into previous, write new current state.
    /// Called once per tick from the game logic.
    pub fn push_state(&mut self, new_state: InterpolableState) {
        self.previous_state = std::mem::replace(&mut self.current_state, new_state);
        self.first_tick_done = true;
    }

    /// Replace both interpolation endpoints with the same state. Used for camera
    /// teleports/holds where rendering must not blend from the previous pose.
    pub fn hold_state(&mut self, state: InterpolableState) {
        self.previous_state = InterpolableState::new(state.position);
        self.current_state = state;
        self.first_tick_done = true;
    }

    /// Shift both endpoints' eye and world offset by `delta`: a hand-off that
    /// moves a share of the eye between the drawn deck and the world offset
    /// reaches the eye at every alpha of the interval it lands in.
    pub fn shift_interval(&mut self, delta: Vec3) {
        if !delta.is_finite() {
            return;
        }
        for state in [&mut self.previous_state, &mut self.current_state] {
            state.position += delta;
            if let Some(body) = state.body.as_mut() {
                body.offset += delta;
            }
        }
    }

    /// The current alpha, for presenting outside the frame's render pass.
    pub fn alpha(&self) -> f32 {
        self.current_alpha()
    }

    /// Mark fixed tick `index` (from 0) of this frame's ticks as running. The
    /// frame loop calls it at the top of each tick and [`Self::leave_ticks`]
    /// once its ticks are done.
    pub fn enter_tick(&mut self, index: u32) {
        self.running_tick = Some(index);
    }

    /// Mark that no tick of this frame is running: the frame loop's ticks
    /// are done, so a push after them presents at no tick's boundary.
    pub fn leave_ticks(&mut self) {
        self.running_tick = None;
    }

    /// Wall seconds from the previous frame's presented instant to the
    /// instant at which this frame presents the running tick's push at alpha
    /// 0: the boundary between the interval that push ends and the one it
    /// opens. The frame presents its last tick's boundary `alpha` ticks before
    /// its own instant, each earlier tick's one tick before that, a tick
    /// lasting `tick_duration / time_scale` of wall time. Within
    /// `0..=frame_dt`; `None` outside a tick of this frame.
    pub fn running_tick_boundary_secs(&self) -> Option<f32> {
        let index = self
            .running_tick
            .filter(|&index| index < self.frame_ticks)?;
        let ticks_after = (self.frame_ticks - 1 - index) as f32;
        let tick_wall_secs = self.tick_dt() / self.time_scale as f32;
        let before_frame_end = (self.current_alpha() + ticks_after) * tick_wall_secs;
        Some((self.frame_dt - before_frame_end).clamp(0.0, self.frame_dt.max(0.0)))
    }

    /// The eye and pawn body to present this frame; see [`present_eye`].
    pub fn presented_eye(&self, presented: impl Fn(EntityId) -> Option<Transform>) -> PresentedEye {
        present_eye(
            &self.previous_state,
            &self.current_state,
            self.current_alpha(),
            presented,
        )
    }

    /// The world-space eye blend, ignoring any mover the endpoints ride; the
    /// presented eye comes from [`Self::presented_eye`].
    pub fn interpolated_state(&self) -> InterpolableState {
        self.previous_state
            .lerp(&self.current_state, self.current_alpha())
    }

    fn current_alpha(&self) -> f32 {
        if !self.first_tick_done {
            // Before any tick has run, return the initial state (alpha = 1.0
            // means "fully current_state", and both states are identical).
            return 1.0;
        }
        let tick_secs = self.tick_duration.as_secs_f32();
        if tick_secs == 0.0 {
            return 1.0;
        }
        self.accumulator.as_secs_f32() / tick_secs
    }

    /// The fixed tick duration as seconds, for use in game logic.
    pub fn tick_dt(&self) -> f32 {
        self.tick_duration.as_secs_f32()
    }
}

pub struct FrameTickResult {
    pub ticks: u32,
    /// Interpolation factor: 0.0 = previous state, 1.0 = current state.
    /// Available for callers that need direct access; `FrameTiming::interpolated_state`
    /// uses this internally.
    #[allow(dead_code)]
    pub alpha: f32,
    /// Wall-clock seconds elapsed since the previous frame — the same value
    /// fed to `accumulate()`, exposed here so view-rate updates (e.g. mouse
    /// look) can scale by real frame time rather than the fixed tick duration.
    /// `0.0` on zero-time frames.
    pub frame_dt: f32,
}

/// Shortest-path angular interpolation for angles in radians.
/// Wraps the difference to [-PI, PI] before lerping.
///
/// No current caller; kept for angle-interpolation consumers (weapon sway,
/// AI aim). The wrap-around math is non-trivial and tested independently.
#[allow(dead_code)]
pub fn lerp_angle(from: f32, to: f32, alpha: f32) -> f32 {
    let mut diff = to - from;
    // Wrap to [-PI, PI]
    diff = diff - (diff / std::f32::consts::TAU).round() * std::f32::consts::TAU;
    from + diff * alpha
}

// --- CPU frametime measurement ---

/// Number of frame samples retained in the ring buffer. 120 samples at 60fps
/// is two seconds of history — enough to smooth out jitter for averaging and
/// wide enough to catch recent hitches in the max.
const FRAMETIME_RING_SIZE: usize = 120;

/// Fixed-size ring buffer of recent per-frame CPU times. The buffer is a
/// stack-allocated array; `record()` and `stats()` never allocate, which is
/// the same invariant `App::scratch_ranges` enforces for visibility work.
pub struct FrameRateMeter {
    samples: [Duration; FRAMETIME_RING_SIZE],
    /// Index where the next sample will be written.
    head: usize,
    /// Number of valid samples, saturating at `FRAMETIME_RING_SIZE`.
    filled: usize,
}

/// Aggregated frame-time statistics over the ring buffer window, in
/// milliseconds. Reported as min/avg/max because averages hide hitches:
/// a 50ms spike in a 2-second window disappears into a 17ms average.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrametimeStats {
    pub min_ms: f32,
    pub avg_ms: f32,
    pub max_ms: f32,
}

impl FrameRateMeter {
    pub fn new() -> Self {
        Self {
            samples: [Duration::ZERO; FRAMETIME_RING_SIZE],
            head: 0,
            filled: 0,
        }
    }

    /// Record a single frame's measured CPU span. Called every frame.
    pub fn record(&mut self, frame_cpu_time: Duration) {
        self.samples[self.head] = frame_cpu_time;
        self.head = (self.head + 1) % self.samples.len();
        if self.filled < self.samples.len() {
            self.filled += 1;
        }
    }

    /// Drop all recorded samples. Used when a runtime diagnostic (e.g. the
    /// vsync toggle) invalidates the window's contents — holding onto the
    /// old samples would mean stats() keeps reporting the pre-toggle
    /// frametimes for two full seconds after the change.
    ///
    /// The sample array itself isn't zeroed: `filled == 0` is the sole
    /// signal `stats()` reads, and `record()` overwrites entries in place.
    pub fn clear(&mut self) {
        self.head = 0;
        self.filled = 0;
    }

    /// Compute min/avg/max over the filled portion of the ring buffer.
    /// Returns `None` if no samples have been recorded yet. O(N) over the
    /// window; intended to be called at title-update cadence (~4Hz), not
    /// per-frame.
    pub fn stats(&self) -> Option<FrametimeStats> {
        if self.filled == 0 {
            return None;
        }
        let slice = &self.samples[..self.filled];
        let mut min = slice[0];
        let mut max = slice[0];
        let mut total_secs = 0.0f64;
        for &s in slice {
            if s < min {
                min = s;
            }
            if s > max {
                max = s;
            }
            total_secs += s.as_secs_f64();
        }
        let avg_secs = total_secs / slice.len() as f64;
        Some(FrametimeStats {
            min_ms: (min.as_secs_f64() * 1000.0) as f32,
            avg_ms: (avg_secs * 1000.0) as f32,
            max_ms: (max.as_secs_f64() * 1000.0) as f32,
        })
    }
}

impl Default for FrameRateMeter {
    fn default() -> Self {
        Self::new()
    }
}

// --- Tests ---

#[cfg(test)]
#[path = "frame_timing_eye_tests.rs"]
mod eye_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    const EPSILON: f32 = 1e-4;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < EPSILON
    }

    fn assert_approx(actual: f32, expected: f32, msg: &str) {
        assert!(
            approx_eq(actual, expected),
            "{msg}: expected {expected:.5}, got {actual:.5}"
        );
    }

    // -- lerp_angle --

    #[test]
    fn lerp_angle_returns_start_at_alpha_zero() {
        let result = lerp_angle(1.0, 2.0, 0.0);
        assert_approx(result, 1.0, "alpha=0 should return start");
    }

    #[test]
    fn lerp_angle_returns_end_at_alpha_one() {
        let result = lerp_angle(1.0, 2.0, 1.0);
        assert_approx(result, 2.0, "alpha=1 should return end");
    }

    #[test]
    fn lerp_angle_returns_midpoint_at_alpha_half() {
        let result = lerp_angle(0.0, 1.0, 0.5);
        assert_approx(result, 0.5, "alpha=0.5 should return midpoint");
    }

    #[test]
    fn lerp_angle_takes_shortest_path_across_positive_wrap() {
        // From nearly 2*PI to just past 0 — should go forward, not backward.
        let from = 2.0 * PI - 0.1;
        let to = 0.1;
        let result = lerp_angle(from, to, 0.5);
        // Midpoint should be near 2*PI (i.e., near 0), not near PI.
        let normalized = result.rem_euclid(2.0 * PI);
        assert!(
            !(0.2..=2.0 * PI - 0.2).contains(&normalized),
            "should be near 0/2PI, got {normalized:.5}"
        );
    }

    #[test]
    fn lerp_angle_takes_shortest_path_across_negative_wrap() {
        // From just past 0 to nearly 2*PI — should go backward.
        let from = 0.1;
        let to = 2.0 * PI - 0.1;
        let result = lerp_angle(from, to, 0.5);
        let normalized = result.rem_euclid(2.0 * PI);
        assert!(
            !(0.2..=2.0 * PI - 0.2).contains(&normalized),
            "should be near 0/2PI, got {normalized:.5}"
        );
    }

    #[test]
    fn lerp_angle_handles_identical_angles() {
        let result = lerp_angle(1.5, 1.5, 0.5);
        assert_approx(result, 1.5, "identical angles should return that angle");
    }

    #[test]
    fn lerp_angle_handles_opposite_angles() {
        // PI apart — either direction is equally short. Just verify no NaN.
        let result = lerp_angle(0.0, PI, 0.5);
        assert!(result.is_finite(), "result should be finite");
    }

    // -- InterpolableState::lerp --

    #[test]
    fn interpolable_state_lerp_returns_start_at_alpha_zero() {
        let a = InterpolableState::new(Vec3::new(0.0, 0.0, 0.0));
        let b = InterpolableState::new(Vec3::new(10.0, 20.0, 30.0));
        let result = a.lerp(&b, 0.0);
        assert_approx(result.position.x, 0.0, "position.x at alpha=0");
        assert_approx(result.position.y, 0.0, "position.y at alpha=0");
        assert_approx(result.position.z, 0.0, "position.z at alpha=0");
    }

    #[test]
    fn interpolable_state_lerp_returns_end_at_alpha_one() {
        let a = InterpolableState::new(Vec3::new(0.0, 0.0, 0.0));
        let b = InterpolableState::new(Vec3::new(10.0, 20.0, 30.0));
        let result = a.lerp(&b, 1.0);
        assert_approx(result.position.x, 10.0, "position.x at alpha=1");
        assert_approx(result.position.y, 20.0, "position.y at alpha=1");
        assert_approx(result.position.z, 30.0, "position.z at alpha=1");
    }

    #[test]
    fn interpolable_state_lerp_interpolates_position_linearly() {
        let a = InterpolableState::new(Vec3::new(0.0, 0.0, 0.0));
        let b = InterpolableState::new(Vec3::new(100.0, 200.0, 300.0));
        let result = a.lerp(&b, 0.25);
        assert_approx(result.position.x, 25.0, "position.x at alpha=0.25");
        assert_approx(result.position.y, 50.0, "position.y at alpha=0.25");
        assert_approx(result.position.z, 75.0, "position.z at alpha=0.25");
    }

    // -- FrameTiming: accumulator --

    #[test]
    fn accumulator_produces_one_tick_for_one_tick_duration() {
        let state = InterpolableState::new(Vec3::ZERO);
        let mut timing = FrameTiming::new(state);
        let result = timing.accumulate(TICK_DURATION);
        assert_eq!(result.ticks, 1);
    }

    #[test]
    fn accumulator_produces_multiple_ticks_for_long_elapsed() {
        let state = InterpolableState::new(Vec3::ZERO);
        let mut timing = FrameTiming::new(state);
        let result = timing.accumulate(TICK_DURATION * 3);
        assert_eq!(result.ticks, 3);
    }

    #[test]
    fn accumulator_produces_zero_ticks_for_short_elapsed() {
        let state = InterpolableState::new(Vec3::ZERO);
        let mut timing = FrameTiming::new(state);
        let result = timing.accumulate(Duration::from_millis(5));
        assert_eq!(result.ticks, 0);
    }

    #[test]
    fn accumulator_carries_remainder_across_frames() {
        let state = InterpolableState::new(Vec3::ZERO);
        let mut timing = FrameTiming::new(state);
        // Add 10ms — not enough for a tick (16.667ms).
        let r1 = timing.accumulate(Duration::from_millis(10));
        assert_eq!(r1.ticks, 0);
        // Add another 10ms — total 20ms, enough for one tick with ~3.3ms remainder.
        let r2 = timing.accumulate(Duration::from_millis(10));
        assert_eq!(r2.ticks, 1);
    }

    #[test]
    fn accumulator_clamps_after_long_stall() {
        let state = InterpolableState::new(Vec3::ZERO);
        let mut timing = FrameTiming::new(state);
        // 2 seconds of stall — should be clamped to 250ms.
        let result = timing.accumulate(Duration::from_secs(2));
        // 250ms / 16.667ms = ~15 ticks max.
        assert!(
            result.ticks <= 15,
            "ticks should be clamped, got {}",
            result.ticks
        );
    }

    #[test]
    fn accumulator_handles_zero_elapsed_without_crash() {
        let state = InterpolableState::new(Vec3::ZERO);
        let mut timing = FrameTiming::new(state);
        let result = timing.accumulate(Duration::ZERO);
        assert_eq!(result.ticks, 0);
        assert!(result.alpha.is_finite());
        // Zero-elapsed frames report zero frame_dt — downstream view-rate
        // updates must not advance when wall-clock time hasn't moved.
        assert_approx(result.frame_dt, 0.0, "frame_dt on zero elapsed");
    }

    #[test]
    fn accumulate_returns_correct_frame_dt() {
        let state = InterpolableState::new(Vec3::ZERO);
        let mut timing = FrameTiming::new(state);
        // A known duration that is not a whole number of milliseconds, so
        // we exercise the f32 conversion rather than trivially matching
        // integer maths.
        let elapsed = Duration::from_micros(12_345);
        let result = timing.accumulate(elapsed);
        assert_approx(
            result.frame_dt,
            elapsed.as_secs_f32(),
            "frame_dt mirrors Duration::as_secs_f32()",
        );
    }

    // -- FrameTiming: interpolation alpha --

    #[test]
    fn alpha_is_one_before_first_tick() {
        let state = InterpolableState::new(Vec3::ZERO);
        let timing = FrameTiming::new(state);
        let interp = timing.interpolated_state();
        // Both states are identical, so any alpha produces the initial state.
        assert_approx(interp.position.x, 0.0, "initial interpolated position");
    }

    #[test]
    fn alpha_is_zero_immediately_after_exact_tick() {
        let state = InterpolableState::new(Vec3::ZERO);
        let mut timing = FrameTiming::new(state);
        // Push a new state (simulating a tick).
        timing.push_state(InterpolableState::new(Vec3::new(100.0, 0.0, 0.0)));
        // Accumulate exactly one tick — accumulator should be zero after.
        timing.accumulator = Duration::ZERO;
        let result = timing.accumulate(TICK_DURATION);
        assert_eq!(result.ticks, 1);
        // After consuming exactly one tick, remainder is zero → alpha ≈ 0.
        assert!(
            result.alpha < 0.01,
            "alpha should be near zero, got {}",
            result.alpha
        );
    }

    // -- FrameTiming: state management --

    #[test]
    fn push_state_moves_current_to_previous() {
        let state = InterpolableState::new(Vec3::new(1.0, 2.0, 3.0));
        let mut timing = FrameTiming::new(state);

        timing.push_state(InterpolableState::new(Vec3::new(10.0, 20.0, 30.0)));

        assert_approx(timing.previous_state.position.x, 1.0, "prev.x after push");
        assert_approx(timing.current_state.position.x, 10.0, "curr.x after push");
    }

    #[test]
    fn interpolated_state_blends_between_previous_and_current() {
        let state = InterpolableState::new(Vec3::new(0.0, 0.0, 0.0));
        let mut timing = FrameTiming::new(state);

        // Push a new state so previous and current differ.
        timing.push_state(InterpolableState::new(Vec3::new(100.0, 0.0, 0.0)));

        // Set accumulator to half a tick for alpha ≈ 0.5.
        timing.accumulator = Duration::from_micros(TICK_DURATION.as_micros() as u64 / 2);

        let interp = timing.interpolated_state();
        assert!(
            (interp.position.x - 50.0).abs() < 1.0,
            "interpolated x should be near 50, got {}",
            interp.position.x
        );
    }

    // -- FrameRateMeter --

    #[test]
    fn frame_rate_meter_stats_returns_none_when_empty() {
        let meter = FrameRateMeter::new();
        assert!(meter.stats().is_none());
    }

    #[test]
    fn frame_rate_meter_records_single_sample() {
        let mut meter = FrameRateMeter::new();
        meter.record(Duration::from_millis(16));
        let stats = meter.stats().expect("should have stats after one record");
        assert_approx(stats.min_ms, 16.0, "min after one sample");
        assert_approx(stats.avg_ms, 16.0, "avg after one sample");
        assert_approx(stats.max_ms, 16.0, "max after one sample");
    }

    #[test]
    fn frame_rate_meter_computes_min_avg_max() {
        let mut meter = FrameRateMeter::new();
        meter.record(Duration::from_millis(10));
        meter.record(Duration::from_millis(20));
        meter.record(Duration::from_millis(30));
        let stats = meter.stats().expect("three samples recorded");
        assert_approx(stats.min_ms, 10.0, "min of [10,20,30]");
        assert_approx(stats.avg_ms, 20.0, "avg of [10,20,30]");
        assert_approx(stats.max_ms, 30.0, "max of [10,20,30]");
    }

    #[test]
    fn frame_rate_meter_wraps_ring_buffer() {
        // Record 130 samples into a 120-slot ring. The first 10 should be
        // overwritten and invisible to stats. Strategy: record 10 low-cost
        // frames (1ms) that will be evicted, then 120 high-cost frames
        // (50..=169 ms, each unique). After wrap, stats should reflect only
        // the 50..=169 ms window.
        let mut meter = FrameRateMeter::new();
        for _ in 0..10 {
            meter.record(Duration::from_millis(1));
        }
        for i in 0..FRAMETIME_RING_SIZE {
            meter.record(Duration::from_millis(50 + i as u64));
        }
        let stats = meter.stats().expect("ring is filled");
        // If the early 1ms samples leaked through, min would be 1.0.
        assert_approx(stats.min_ms, 50.0, "min should reflect post-wrap window");
        assert_approx(
            stats.max_ms,
            (50 + FRAMETIME_RING_SIZE as u64 - 1) as f32,
            "max should be the last value in the window",
        );
        // Avg of 50..169 = (50 + 169) / 2 = 109.5
        assert_approx(stats.avg_ms, 109.5, "avg of the post-wrap window");
    }

    #[test]
    fn frame_rate_meter_clear_drops_samples_and_allows_reuse() {
        let mut meter = FrameRateMeter::new();
        for ms in [12, 14, 16, 18, 20] {
            meter.record(Duration::from_millis(ms));
        }
        assert!(meter.stats().is_some(), "stats should exist before clear");

        meter.clear();
        assert!(
            meter.stats().is_none(),
            "stats should be None immediately after clear",
        );

        // After clear, the meter must still accept new samples and report
        // them as if the buffer had never been used — pre-clear data must
        // not bleed into post-clear aggregates.
        meter.record(Duration::from_millis(5));
        let stats = meter
            .stats()
            .expect("stats should exist after a post-clear record");
        assert_approx(stats.min_ms, 5.0, "min reflects only post-clear sample");
        assert_approx(stats.avg_ms, 5.0, "avg reflects only post-clear sample");
        assert_approx(stats.max_ms, 5.0, "max reflects only post-clear sample");
    }

    #[test]
    fn frame_rate_meter_has_fixed_storage() {
        // Zero-allocation invariant pin. If a future refactor swaps the
        // fixed array for a growable container, this assertion breaks and
        // the reviewer has to re-read the "no per-frame alloc" contract
        // before approving the change.
        let meter = FrameRateMeter::new();
        assert_eq!(
            std::mem::size_of_val(&meter.samples),
            FRAMETIME_RING_SIZE * std::mem::size_of::<Duration>(),
            "samples buffer must be a fixed-size array",
        );
    }

    // A rearm drops leftover time and restarts the clock, so the next frame
    // ticks only for the time since the rearm.
    #[test]
    fn rearm_drops_held_time_so_the_next_frame_ticks_only_its_own() {
        let start = Instant::now();
        let mut timing = FrameTiming::new(InterpolableState::new(Vec3::ZERO));
        timing.last_frame = start;
        let held = timing.begin_frame(start + Duration::from_secs(5));
        assert!(
            held.ticks > 1,
            "without a rearm, the time since the last frame is owed"
        );

        // A held frame drains whole ticks and leaves just under one behind.
        let mut timing = FrameTiming::new(InterpolableState::new(Vec3::ZERO));
        timing.accumulate(Duration::from_millis(200));
        let reveal = start + Duration::from_secs(5);
        timing.rearm(reveal);
        let first = timing.begin_frame(reveal + TICK_DURATION);
        assert_eq!(first.ticks, 1, "only the frame since the rearm is owed");
    }

    // A swap's commit is owed to no frame, and the tick under way goes on.
    #[test]
    fn time_left_out_owes_no_tick_and_keeps_the_one_under_way() {
        let start = Instant::now();
        let mut timing = ticking_timing();
        timing.last_frame = start;
        let part = TICK_DURATION / 4;
        assert_eq!(timing.begin_frame(start + part).ticks, 0);
        let alpha = timing.alpha();

        let done = start + Duration::from_millis(300);
        timing.leave_out_until(done);
        assert_eq!(timing.alpha(), alpha, "motion goes on where it was");
        assert_eq!(timing.begin_frame(done + part).ticks, 0);
        assert_eq!(timing.begin_frame(done + TICK_DURATION).ticks, 1);
    }

    // -- FrameTiming: time scale --

    /// Today's accumulator arithmetic, copied before the time scale landed: the
    /// oracle scale 1 must match bit for bit.
    struct UnscaledReference {
        accumulator: Duration,
    }

    impl UnscaledReference {
        fn accumulate(&mut self, elapsed: Duration) -> u32 {
            if elapsed.is_zero() {
                return 0;
            }
            self.accumulator += elapsed;
            if self.accumulator > MAX_ACCUMULATOR {
                self.accumulator = MAX_ACCUMULATOR;
            }
            let mut ticks = 0u32;
            while self.accumulator >= TICK_DURATION {
                self.accumulator -= TICK_DURATION;
                ticks += 1;
            }
            ticks
        }

        fn alpha(&self) -> f32 {
            self.accumulator.as_secs_f32() / TICK_DURATION.as_secs_f32()
        }
    }

    /// A recorded jittered frame-time series: 60 Hz ± 3 ms at nanosecond
    /// resolution (xorshift, fixed seed). With `hitches`, it also carries
    /// zero-time frames, short frames and stalls past the accumulator cap.
    fn jittered_frame_series(frames: usize, seed: u64, hitches: bool) -> Vec<Duration> {
        let mut state = seed.max(1);
        (0..frames)
            .map(|index| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                if hitches {
                    match index % 97 {
                        13 => return Duration::ZERO,
                        41 => return Duration::from_millis(400),
                        70 => return Duration::from_micros(3_100),
                        _ => {}
                    }
                }
                let jitter_ns = (state % 6_000_001) as i64 - 3_000_000;
                Duration::from_nanos((16_666_667 + jitter_ns) as u64)
            })
            .collect()
    }

    /// A timing past its first tick, so alpha follows the accumulator.
    fn ticking_timing() -> FrameTiming {
        let mut timing = FrameTiming::new(InterpolableState::new(Vec3::ZERO));
        timing.push_state(InterpolableState::new(Vec3::X));
        timing
    }

    #[test]
    fn frame_timing_scale_one_matches_unscaled_arithmetic_over_jittered_series() {
        let series = jittered_frame_series(4_000, 0xE17C, true);
        let mut untouched = ticking_timing();
        let mut set_to_one = ticking_timing();
        set_to_one.set_time_scale(1.0);
        let mut reference = UnscaledReference {
            accumulator: Duration::ZERO,
        };
        for (frame, &elapsed) in series.iter().enumerate() {
            let expected_ticks = reference.accumulate(elapsed);
            let runs = [("untouched", &mut untouched), ("set to 1", &mut set_to_one)];
            for (label, timing) in runs {
                let result = timing.accumulate(elapsed);
                assert_eq!(
                    result.ticks, expected_ticks,
                    "{label}: ticks at frame {frame}"
                );
                assert_eq!(
                    result.alpha.to_bits(),
                    reference.alpha().to_bits(),
                    "{label}: alpha at frame {frame}"
                );
                assert_eq!(
                    result.frame_dt.to_bits(),
                    elapsed.as_secs_f32().to_bits(),
                    "{label}: frame_dt at frame {frame}"
                );
                assert_eq!(
                    timing.accumulator, reference.accumulator,
                    "{label}: frame {frame}"
                );
            }
        }
    }

    #[test]
    fn frame_timing_band_edge_scales_change_only_the_tick_count() {
        let series = jittered_frame_series(3_600, 0x5EED, false);
        let wall: Duration = series.iter().sum();
        let mut unit = ticking_timing();
        let unit_results: Vec<FrameTickResult> = series
            .iter()
            .map(|&elapsed| unit.accumulate(elapsed))
            .collect();
        let unit_ticks: u64 = unit_results.iter().map(|r| u64::from(r.ticks)).sum();

        for scale in [0.95, 1.05] {
            let mut scaled = ticking_timing();
            scaled.set_time_scale(scale);
            assert_eq!(scaled.time_scale(), scale);
            let mut total_ticks = 0u64;
            for (frame, (&elapsed, unit_result)) in series.iter().zip(&unit_results).enumerate() {
                let result = scaled.accumulate(elapsed);
                assert_eq!(
                    result.frame_dt.to_bits(),
                    unit_result.frame_dt.to_bits(),
                    "scale {scale}: frame_dt at frame {frame} keeps wall time"
                );
                // The alpha formula is unchanged: accumulator over tick.
                assert_eq!(
                    result.alpha.to_bits(),
                    (scaled.accumulator.as_secs_f32() / TICK_DURATION.as_secs_f32()).to_bits(),
                    "scale {scale}: alpha formula at frame {frame}"
                );
                assert!(
                    result.ticks <= 2,
                    "a jittered 60 Hz frame runs at most two ticks"
                );
                total_ticks += u64::from(result.ticks);
            }
            // Short of the exact count only by the remainder left in the
            // accumulator (under one tick) and nanosecond rounding per frame.
            let expected = scale * wall.as_secs_f64() / TICK_DURATION.as_secs_f64();
            assert!(
                (total_ticks as f64 - expected).abs() < 1.01,
                "scale {scale}: {total_ticks} ticks over {wall:?}, expected about {expected:.2}"
            );
            if scale < 1.0 {
                assert!(total_ticks < unit_ticks, "0.95 runs fewer ticks than 1");
            } else {
                assert!(total_ticks > unit_ticks, "1.05 runs more ticks than 1");
            }
        }
    }

    #[test]
    fn frame_timing_returning_to_scale_one_continues_unscaled_arithmetic() {
        let series = jittered_frame_series(2_000, 0xC10, true);
        let (client_session, after) = series.split_at(1_000);
        let mut timing = ticking_timing();
        timing.set_time_scale(1.05);
        for &elapsed in client_session {
            timing.accumulate(elapsed);
        }

        // Leaving the client session: from the first frame on, today's arithmetic
        // from wherever the accumulator stands.
        timing.set_time_scale(1.0);
        assert_eq!(timing.time_scale(), 1.0);
        let mut reference = UnscaledReference {
            accumulator: timing.accumulator,
        };
        for (frame, &elapsed) in after.iter().enumerate() {
            let result = timing.accumulate(elapsed);
            assert_eq!(
                result.ticks,
                reference.accumulate(elapsed),
                "ticks at frame {frame}"
            );
            assert_eq!(
                result.alpha.to_bits(),
                reference.alpha().to_bits(),
                "alpha at frame {frame}"
            );
            assert_eq!(timing.accumulator, reference.accumulator, "frame {frame}");
        }
    }

    // A tick's boundary presents where the accumulator crossed it: one tick
    // past the frame's leftover, each in `tick / scale` of wall time.
    #[test]
    fn running_tick_boundary_falls_where_the_accumulator_crossed_it() {
        let tick = TICK_DURATION.as_secs_f64();
        for scale in [1.0, 0.95, 1.05] {
            let mut timing = ticking_timing();
            timing.set_time_scale(scale);
            let leftover = Duration::from_secs_f64(0.3 * tick);
            timing.accumulator = leftover;
            let elapsed = Duration::from_micros(36_000);
            let result = timing.accumulate(elapsed);
            assert_eq!(timing.running_tick_boundary_secs(), None, "no tick running");
            assert!(result.ticks >= 2, "scale {scale}: {} ticks", result.ticks);
            for index in 0..result.ticks {
                timing.enter_tick(index);
                let expected = ((f64::from(index) + 1.0) * tick - leftover.as_secs_f64()) / scale;
                let boundary = f64::from(timing.running_tick_boundary_secs().unwrap());
                assert!(
                    (boundary - expected).abs() < 1.0e-6,
                    "scale {scale}, tick {index}: {boundary} vs {expected}"
                );
            }
            timing.leave_ticks();
            assert_eq!(
                timing.running_tick_boundary_secs(),
                None,
                "after the frame's ticks"
            );
            timing.enter_tick(result.ticks);
            assert_eq!(timing.running_tick_boundary_secs(), None, "past the frame");
            timing.accumulate(elapsed);
            assert_eq!(timing.running_tick_boundary_secs(), None, "a new frame");
        }
    }

    #[test]
    fn frame_timing_scaled_stall_saturates_at_the_accumulator_cap() {
        let mut timing = ticking_timing();
        timing.set_time_scale(1.05);
        let result = timing.accumulate(Duration::from_secs(3_600));
        let mut reference = UnscaledReference {
            accumulator: Duration::ZERO,
        };
        assert_eq!(
            result.ticks,
            reference.accumulate(Duration::from_secs(3_600))
        );
        assert_eq!(timing.accumulator, reference.accumulator);
        assert_eq!(
            result.frame_dt, 3_600.0,
            "frame time stays unclamped wall time"
        );
    }
}
