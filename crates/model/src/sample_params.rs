// Model-layer animation sample parameters shared by CPU pose consumers.
// Render-free by contract: no wgpu and no renderer-owned types.
// See: context/lib/rendering_pipeline.md §9 · entity_model.md §7

use crate::anim::Loop;

/// Derive a per-instance animation phase offset (seconds) from the instance's
/// deterministic seed (raw `EntityId`). Spreads a spawned wave across the clip
/// so instances do not animate lock-step. The seed's low bits (entity slot
/// index) vary per entity, so hashing it and mapping to `[0, duration)` yields a
/// stable, well-distributed offset. A zero-length clip yields phase 0.
///
/// Shared CPU logic with no GPU dependency: both the renderer's collector
/// (postretro: `scripting/systems/mesh_render`) and the hit-zone facility
/// (postretro: `scripting/systems/hit_zones`) call it with the SAME seed + clip
/// duration so a hit capsule samples the same clip-local time the renderer draws.
pub fn instance_phase(seed: u32, clip_duration: f32) -> f32 {
    if clip_duration <= 0.0 {
        return 0.0;
    }
    // Cheap integer hash (splitmix32-style finalizer) so adjacent seeds — which
    // EntityId slot indices tend to be — scatter rather than march in lockstep.
    let mut h = seed;
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    // Map to [0, 1) then to [0, duration).
    let frac = (h as f32) / (u32::MAX as f32 + 1.0);
    frac * clip_duration
}

/// One sampled clip leg: its index into the model's clip list, the clip-local
/// time (seconds) to sample at, and whether time wraps (looping) or clamps
/// (one-shot). `Copy` plain-old-data — no heap, so a per-instance buffer of
/// these allocates nothing in steady state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipSample {
    /// Index into the model's glTF-order clip list.
    pub clip_index: usize,
    /// Clip-local time (seconds) to sample at. The caller feeds this to the pose
    /// sampler, which applies the wrap/clamp itself.
    pub time: f32,
    /// Loop policy: `Wrap` for looping states, `Clamp` for one-shot states.
    pub loop_policy: Loop,
}

/// Which source the active crossfade blends *out of*, plus the data the pose
/// consumer needs to resolve it. `Copy` POD: a snapshot is referenced by tag in
/// the [`crate::fade_store::FadePoseStore`], never carried inline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FadeSource {
    /// Blend from a clip leg (the outgoing state's clip on its own advanced
    /// timeline — `"snap"` interrupts and normal clip→clip fades).
    Clip(ClipSample),
    /// Blend from the per-entity snapshot captured for a `"smooth"` interrupt.
    /// `tag` matches the store entry's tag (a store miss or tag mismatch
    /// degrades to `fallback`). `fallback` is the interrupted state's
    /// `(clip, time)` — the SAME pair a `"snap"` would have used, so a missed
    /// capture cleanly downgrades the fade to a hard clip blend.
    Snapshot {
        /// Entry-stamp tag identifying which capture this fade expects.
        tag: SnapshotTag,
        /// Fallback clip leg if the snapshot store misses (capture frame culled).
        fallback: ClipSample,
    },
}

/// Per-instance animation sample parameters — what the pose consumer feeds the
/// sampler this frame. `Copy` plain-old-data. Animation-free holders explicitly
/// select [`MeshSampleParams::rest`]; unresolved animated states may still use
/// [`MeshSampleParams::stateless`] as their clip-zero fallback.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshSampleParams {
    /// The state currently being entered / held — always sampled.
    pub primary: ClipSample,
    /// The active crossfade, if a fade is in flight: what to blend *from* and
    /// the blend weight (`0` → all `from`, `1` → all `primary`). `None` once the
    /// fade window closes (steady state — one clip sample per instance).
    pub fade: Option<MeshFade>,
    /// The action played over the base pose above, on the joints the model's
    /// [`crate::anim::ActionLayerMask`] covers. `None` for a base pose alone.
    pub action: Option<ActionSample>,
}

/// One action layer's sample: a blend of two sources on the joints the layer
/// covers. `Copy` POD, like the base it plays over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionSample {
    pub from: ActionSource,
    pub to: ActionSource,
    /// `0` or less → exactly `from`, `1` or more → exactly `to`.
    pub weight: f32,
}

/// One side of an action layer's blend.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ActionSource {
    /// Each joint's base-layer pose this frame, so a layer fading in or out keeps
    /// following a moving base.
    Base,
    Clip(ClipSample),
    /// The composed pose captured when a new action interrupted a fading one.
    Snapshot {
        tag: SnapshotTag,
        /// Stands in when the capture is missing; `None` is the base pose.
        fallback: Option<ClipSample>,
    },
}

/// An active crossfade leg: the outgoing source and the current blend weight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshFade {
    /// What the fade blends out of (clip leg or snapshot reference).
    pub from: FadeSource,
    /// Blend weight in `[0, 1]`: `0` → all `from`, `1` → all `primary`.
    pub weight: f32,
}

/// Tag identifying one snapshot-store entry: the entered state's pending-or-
/// resolved entry stamp, quantized to the clock's bit pattern so a re-emitted
/// capture under a frozen clock compares equal (idempotent capture). Derived
/// from the entered state's `entered_at: f64`; a `None` (pending) stamp never
/// produces a snapshot fade, so the tag always has a concrete origin.
pub type SnapshotTag = u64;

/// A one-time snapshot-capture instruction emitted on a `"smooth"` interrupt
/// frame: capture the in-flight blended pose into the fade store,
/// tagged so subsequent frames blend against it. All `Copy` POD; the outgoing
/// source may itself reference a prior snapshot (snapshot×clip capture), in
/// which case `outgoing` carries the same `(clip, time)` fallback the sampling
/// frames use so a store miss degrades cleanly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaptureInstruction {
    /// Tag for the new store entry (the entered state's entry stamp bits). The
    /// store skips a capture whose tag already matches the stored entry.
    pub tag: SnapshotTag,
    /// The in-flight blend's outgoing source.
    pub outgoing: FadeSource,
    /// The in-flight blend's incoming (entered) clip leg.
    pub incoming: ClipSample,
    /// The in-flight blend's weight at the interrupt instant.
    pub weight: f32,
}

/// A snapshot-capture instruction for the action layer: freeze the composed pose
/// (this frame's base under `previous`) ahead of the pose modifiers. `previous`
/// may itself fade out of a snapshot, so interrupts chain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionCapture {
    pub tag: SnapshotTag,
    /// What the layer drew when it was interrupted, at its last weight.
    pub previous: ActionSample,
}

/// What one body asks the fade store to capture this frame, by layer.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FadeCaptures {
    pub base: Option<CaptureInstruction>,
    pub action: Option<ActionCapture>,
}

impl MeshSampleParams {
    /// Select the skeleton's authored rest pose without sampling any clip.
    ///
    /// The reserved clip index is interpreted explicitly by pose consumers; it
    /// is distinct from the rigid identity-palette sentinel.
    pub fn rest() -> Self {
        Self {
            primary: ClipSample {
                clip_index: usize::MAX - 1,
                time: 0.0,
                loop_policy: Loop::Clamp,
            },
            fade: None,
            action: None,
        }
    }

    /// Whether this sample explicitly selects the authored rest pose.
    pub fn is_rest_pose(self) -> bool {
        self.primary.clip_index == usize::MAX - 1
    }

    /// Legacy clip-zero fallback for an animated state whose authored clip does
    /// not resolve. Samples glTF clip index 0, looping, with no crossfade.
    pub fn stateless(time: f32) -> Self {
        Self {
            primary: ClipSample {
                clip_index: 0,
                time,
                loop_policy: Loop::Wrap,
            },
            fade: None,
            action: None,
        }
    }

    /// A rigid instance has no animation sample. The intentionally-invalid
    /// clip index selects the mesh pass's existing identity-palette fallback,
    /// which is the rigid-model path (one synthetic identity joint).
    pub fn rigid() -> Self {
        Self {
            primary: ClipSample {
                clip_index: usize::MAX,
                time: 0.0,
                loop_policy: Loop::Clamp,
            },
            fade: None,
            action: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_phase_spreads_distinct_seeds_across_the_clip() {
        let duration = 2.0;
        let p0 = instance_phase(0, duration);
        let p1 = instance_phase(1, duration);
        let p2 = instance_phase(2, duration);
        // All in range.
        for p in [p0, p1, p2] {
            assert!((0.0..duration).contains(&p), "phase {p} in [0, {duration})");
        }
        // Adjacent seeds do not collapse to the same phase (de-sync the wave).
        assert!(
            (p0 - p1).abs() > 1.0e-4,
            "seeds 0 and 1 produce distinct phases"
        );
        assert!(
            (p1 - p2).abs() > 1.0e-4,
            "seeds 1 and 2 produce distinct phases"
        );
    }

    #[test]
    fn instance_phase_zero_for_zero_length_clip() {
        assert_eq!(instance_phase(12345, 0.0), 0.0);
    }

    #[test]
    fn rest_pose_selection_is_distinct_from_clip_and_rigid_samples() {
        let rest = MeshSampleParams::rest();

        assert!(rest.is_rest_pose());
        assert!(!MeshSampleParams::stateless(0.0).is_rest_pose());
        assert!(!MeshSampleParams::rigid().is_rest_pose());
    }
}
