// Animation time-slicing: how often a skinned instance samples its pose, by its
// distance from the camera.
// See: context/lib/rendering_pipeline.md §9

/// Animation time-slicing distance thresholds + per-bucket resample strides.
/// DISTANT skinned instances re-sample their pose every Nth frame and re-upload a
/// cached palette on the skipped frames, trading pose freshness for CPU sampling
/// cost. Off-screen instances already cost nothing (culled before planning); this
/// cuts the steady-state per-instance sample rate for the ones that are visible
/// but far.
///
/// TUNABLE, not a contract: the ~20 m / ~40 m split and the 1 / 2 / 4 strides are
/// picked so a near monster stays frame-fresh while a distant crowd de-syncs its
/// sampling. Adjust against the camera FOV and the representative wave size; the
/// acceptance test pins the *shape* (near every frame, far at stride) and
/// survives a retune of the exact numbers.
pub(super) const RESAMPLE_NEAR_DISTANCE: f32 = 20.0;
/// Upper distance threshold (meters): beyond this an instance falls in the
/// farthest bucket ([`RESAMPLE_STRIDE_FAR`]). TUNABLE — see
/// [`RESAMPLE_NEAR_DISTANCE`].
pub(super) const RESAMPLE_FAR_DISTANCE: f32 = 40.0;
/// Near bucket (`distance <= RESAMPLE_NEAR_DISTANCE`): resample every frame —
/// stride 1 means the modulo test is always true.
pub(super) const RESAMPLE_STRIDE_NEAR: u64 = 1;
/// Mid bucket (`RESAMPLE_NEAR_DISTANCE < distance <= RESAMPLE_FAR_DISTANCE`):
/// resample every 2nd frame. TUNABLE — see [`RESAMPLE_NEAR_DISTANCE`].
pub(super) const RESAMPLE_STRIDE_MID: u64 = 2;
/// Far bucket (`distance > RESAMPLE_FAR_DISTANCE`): resample every 4th frame.
/// TUNABLE — see [`RESAMPLE_NEAR_DISTANCE`].
pub(super) const RESAMPLE_STRIDE_FAR: u64 = 4;

/// The resample stride (in frames) for an instance at `distance` meters from the
/// camera. A larger stride means a lower re-sample rate (more cached re-uploads).
/// Pure data logic — the bucketing half of the time-slicing decision, factored
/// out so a collector unit test asserts the near/mid/far rates without a device.
pub(super) fn resample_stride(distance: f32) -> u64 {
    if distance <= RESAMPLE_NEAR_DISTANCE {
        RESAMPLE_STRIDE_NEAR
    } else if distance <= RESAMPLE_FAR_DISTANCE {
        RESAMPLE_STRIDE_MID
    } else {
        RESAMPLE_STRIDE_FAR
    }
}

/// A collector's place in the resample stride.
#[derive(Clone, Debug, Default)]
pub(super) struct ResampleClock {
    /// Collections so far, wrapping: the modulo phase does not mind.
    frame: u64,
    held: bool,
}

impl ResampleClock {
    /// Whether an instance re-samples its pose this collection. `force`
    /// short-circuits the stride (a just-changed state or an active crossfade
    /// must resample so the transition is never frozen on a skipped frame).
    /// Otherwise the per-entity phase `(frame + seed) % stride == 0` decides:
    /// folding `seed` in de-syncs distant instances so a far crowd does not
    /// resample in lock-step. The renderer-side cache may still upgrade a
    /// `false` to a resample on a cache miss.
    pub(super) fn resamples(&self, distance: f32, seed: u32, force: bool) -> bool {
        let stride = resample_stride(distance);
        let due = self
            .frame
            .wrapping_add(u64::from(seed))
            .is_multiple_of(stride);
        force || stride == RESAMPLE_STRIDE_NEAR || (due && !self.held)
    }

    pub(super) fn advance(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }

    /// Never comes due again: a frame between two ticks holds the pose a
    /// distant instance last sampled, until the tick that samples the next.
    #[cfg(all(feature = "capture", feature = "observability"))]
    pub(super) fn hold(&mut self) {
        self.held = true;
    }
}
