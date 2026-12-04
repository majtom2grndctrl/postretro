// Soft shadow visibility over an emitter's sample lattice: the probe subset, its early-out and escalation.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12)

use glam::Vec3;

use super::area_visibility::{area_soft_visibility, area_visibility_one_sample};
use super::emitter_samples::{
    SAMPLING_LATTICE_OFFSET, area_sample_target, emitter_radius, hard_ray_target,
    probe_sample_direction,
};
use super::{DIRECTIONAL_LIGHT_RAY_LENGTH_METERS, RAY_EPSILON};
use crate::area_light::{area_lattice_point, area_probe_indices};
use crate::map_data::{LightType, MapLight};
use crate::texel_footprint::ProbeEarlyOut;

/// Epoch of soft-visibility sampling: the emitter lattices, the probe set
/// and its snap, the probe early-out and the escalation. It keys the SH base
/// patch layers (`surface_radiance::layer`) and, through them, the id-34
/// volume, and the per-light probe-direct memos (the mover channel's direct
/// half and the id-41 and id-45 deltas). Bump it whenever that sampling changes; the constants it reads
/// fold on their own ([`fold_soft_visibility_constants`]). The other stages
/// that depend on the same sampling key on their own versions, so a sampling
/// change also bumps each of them: `LAYER_FORMAT_VERSION` (lightmap layer),
/// `DIRECT_SH_STAGE_VERSION` (id 35), `BILLBOARD_DIRECT_SCATTER_STAGE_VERSION` and
/// `ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_VERSION` (ids 47/48), the
/// animated-light weight maps' `STAGE_VERSION` and
/// `INDIRECT_DELTA_SH_STAGE_VERSION` (id 27).
pub(crate) const SOFT_VISIBILITY_EPOCH: u32 = 1;

/// Fold everything soft visibility reads that its caller does not pass into
/// `hasher`: the shadow-ray lift, the lattice rotation, a sun's shadow-ray
/// length, the probe count and [`SOFT_VISIBILITY_EPOCH`]. The SH base patch
/// layer keys (`surface_radiance::layer::LayerKeys::new`) and the per-light
/// probe-direct memos fold this, so editing one misses them.
pub(crate) fn fold_soft_visibility_constants(hasher: &mut blake3::Hasher) {
    hasher.update(b"soft visibility\0");
    hasher.update(&SOFT_VISIBILITY_EPOCH.to_le_bytes());
    hasher.update(&RAY_EPSILON.to_le_bytes());
    hasher.update(&SAMPLING_LATTICE_OFFSET.to_le_bytes());
    hasher.update(&DIRECTIONAL_LIGHT_RAY_LENGTH_METERS.to_le_bytes());
    hasher.update(&SOFT_PROBE_SAMPLES.to_le_bytes());
}

// `soft_visibility_early_out` is the centre-point sampler's production entry;
// `soft_visibility` is its test-only `ProbeEarlyOut::Agreed` wrapper.
// `TexelSampler::Centre` (floor off) reaches it through `soft_visibility_with`.
// The probe-point bakers (direct SH, animated direct SH, scatter) call
// `soft_visibility_early_out` with `ProbeEarlyOut::for_probe_point`. Each
// wraps its own `segment_clear` as the trace closure. The SH bounce traces one
// sample of the same lattice per hit (`soft_visibility_one_sample`). The
// floored texel path is `texel_footprint`.

/// Probe samples traced before escalating. Tracing this many first lets the
/// fully-lit / fully-shadowed common case (where every probe agrees) stay cheap;
/// only a penumbra (probes disagree) pays for the full set. Fixed constant — the
/// adaptive-escalation threshold must not vary, so the bake stays deterministic
/// regardless of the caller's `full_samples` knob (Task 6).
///
/// The probe positions are a spread **subset** of the full lattice (each probe
/// snapped to the full-lattice index nearest one of [`SOFT_PROBE_SAMPLES`]
/// well-separated ideal directions), not the first N contiguous indices — see
/// [`probe_indices`] for why.
pub(crate) const SOFT_PROBE_SAMPLES: u32 = 4;

/// Default full stratified sample count once a penumbra is detected. The
/// area-sample-count bake knob overrides this per call via
/// soft visibility's `full_samples` argument; callers without a knob pass
/// this default, and the SH bounce, where bounce is low-frequency, uses it as
/// the lattice its one sample per hit draws from.
/// The probe set is a spread **subset** of `full_samples` (not a prefix), so a
/// penumbra's returned fraction is still `clear / full_samples`.
pub(crate) const DEFAULT_AREA_SAMPLE_COUNT: u32 = 32;

/// The `SOFT_PROBE_SAMPLES` full-lattice indices used as the cheap probe set,
/// chosen so the probes spread across the **whole** emitter (both poles and all
/// azimuths), while remaining a strict **subset** of the `full_samples` lattice.
///
/// Why not the first N contiguous indices (the old behaviour): on the Fibonacci
/// sphere/cone lattice the low indices `0,1,2,3` all cluster at the emitter's top
/// pole / hug the cone axis — they spread in azimuth but not in polar angle. An
/// occluder edge crossing the *lower* hemisphere of the emitter then leaves all
/// four contiguous probes in agreement, early-outs to a hard 0/1, and silently
/// drops the penumbra for occluders facing away from the pole.
///
/// Why not a plain index stride (`k·full/N`): on this lattice azimuth is linear in
/// the index (`golden_angle·i`), so any arithmetic stride aliases the azimuth into
/// a narrow wedge — it fixes polar coverage but *clusters* azimuth, trading one
/// blind spot for another (an azimuthal occluder split would then be missed).
///
/// So each probe `k` is **snapped** to the full-lattice index whose direction is
/// nearest the `k`-th direction of the inherently well-separated
/// `SOFT_PROBE_SAMPLES`-point Fibonacci lattice (computed with `seed == 0`; the
/// per-texel seed only adds a constant azimuth rotation to every sample, so it
/// cannot collapse the relative spread). The result spreads in BOTH polar and
/// azimuth for any `full_samples >= SOFT_PROBE_SAMPLES`. Deterministic — fixed
/// constants, no RNG. The chosen indices are a strict subset of `full_samples`, so
/// escalation only *adds* the remaining samples (no double-count, and no value
/// discontinuity between an escalated and an early-out texel).
///
/// The snap uses the same per-light-type mapping the actual sampling uses
/// (`fibonacci_sphere_sample` for Point/Spot, `cone_jittered_direction` for
/// Directional) so probes land on real sample directions of that emitter.
///
/// The returned indices are always **distinct**: a very narrow emitter collapses
/// its ideal probe directions together, so the naive nearest-index snap can pick
/// the same full-lattice index for several probes. A duplicate would be
/// double-counted into `clear` while a never-probed index is dropped — and at the
/// minimum sample count (`full_samples == SOFT_PROBE_SAMPLES`) escalation has
/// nothing left to add, so a real sub-0.05° penumbra would early-out to a hard
/// 0/1. The equal-count case returns the identity index set; the general case
/// skips already-chosen indices when snapping.
pub(super) fn probe_indices(
    light: &MapLight,
    full_samples: u32,
) -> [u32; SOFT_PROBE_SAMPLES as usize] {
    // Equal-count fast path: the probe set IS the full set, so no snapping is
    // needed — and snapping would be unsafe here. For a near-zero-span emitter
    // the `SOFT_PROBE_SAMPLES` ideal directions collapse together, so the nearest
    // full-lattice index can be the *same* index for several probes (e.g. all four
    // snap to `0` below ~0.03°). With `full_samples == SOFT_PROBE_SAMPLES` there is
    // then nothing left for escalation to add, and a real penumbra early-outs to a
    // hard 0/1. Returning the identity `[0, 1, …, N-1]` keeps all probes distinct.
    if full_samples == SOFT_PROBE_SAMPLES {
        let mut out = [0u32; SOFT_PROBE_SAMPLES as usize];
        for (k, slot) in out.iter_mut().enumerate() {
            *slot = k as u32;
        }
        return out;
    }

    let mut out = [0u32; SOFT_PROBE_SAMPLES as usize];
    for k in 0..SOFT_PROBE_SAMPLES as usize {
        // Ideal direction k of the small, well-separated probe-count lattice.
        let ideal = probe_sample_direction(light, k as u32, SOFT_PROBE_SAMPLES);
        // Snap to the nearest full-lattice index whose direction is closest, but
        // SKIP any index already chosen by an earlier probe so the four results
        // are always distinct. Without this, a narrow emitter (whose ideal probe
        // directions nearly coincide) can snap two probes to the same index — the
        // duplicate would be double-counted into `clear` while a never-probed index
        // is silently dropped, miscounting a penumbra. Ties resolve to the lowest
        // index (the `>` keeps the first-seen best), so the choice stays
        // deterministic.
        let mut best_index = 0u32;
        let mut best_dot = f32::NEG_INFINITY;
        for i in 0..full_samples {
            if out[..k].contains(&i) {
                continue;
            }
            let dir = probe_sample_direction(light, i, full_samples);
            let dot = dir.dot(ideal);
            if dot > best_dot {
                best_dot = dot;
                best_index = i;
            }
        }
        out[k] = best_index;
    }
    out
}

/// Soft area-light visibility for a `(surface_point, surface_normal, light)` pair:
/// the `[0, 1]` fraction of stratified area-samples whose shadow ray is unoccluded.
/// Contact hardening is emergent — near a contact every sample occludes together
/// (sharp); with receiver distance the sample cone subtends a wider region (soft) —
/// so no distance-to-occluder input is needed.
///
/// `trace(from, to)` returns true when the segment is clear; the max-distance clamp
/// lives inside the closure. This keeps the helper trace-context-agnostic so its
/// callers (the static lightmap and animated weight-map texels, direct SH and
/// animated direct SH through `bake_probe_direct_rgb`, scatter) and the SH
/// bounce's one-sample twin, [`soft_visibility_one_sample`], wrap their own
/// `segment_clear` — each with a different signature — as the closure.
///
/// Determinism: the sample pattern is a fixed Fibonacci lattice (mirroring
/// `sh_bake.rs`'s convention) rotated by `seed`. No RNG, no hash-order dependence —
/// the caller supplies `seed` deterministically (`chart_raster::chart_texel_seed`
/// for texels, or probe/ray/light indices) so the same inputs yield
/// byte-identical output.
///
/// `full_samples` is the area-sample-count bake knob (Task 6): the escalated
/// (penumbra) sample target. The fixed `SOFT_PROBE_SAMPLES` probe set is a spread
/// **subset** of the full lattice (see [`probe_indices`]), so `full_samples` is
/// clamped to at least the probe count. The escalation DECISION threshold (the
/// probe-disagreement count that triggers the full trace) is a fixed constant;
/// only the escalated sample count `full_samples` is caller-supplied — so the bake
/// stays deterministic regardless of the knob's value. Callers without a knob pass
/// [`DEFAULT_AREA_SAMPLE_COUNT`].
///
/// Either probe agreement ends the trace ([`ProbeEarlyOut::Agreed`]); a caller
/// that must trace the full set for a light whose emitter sphere reaches into
/// geometry, skipping both early-outs ([`ProbeEarlyOut::Off`]), calls
/// [`soft_visibility_early_out`]. Production callers name their early-out, so
/// only tests call this.
#[cfg(test)]
pub(crate) fn soft_visibility(
    surface_point: Vec3,
    surface_normal: Vec3,
    light: &MapLight,
    seed: u64,
    full_samples: u32,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> f32 {
    soft_visibility_early_out(
        surface_point,
        surface_normal,
        light,
        seed,
        full_samples,
        ProbeEarlyOut::Agreed,
        trace,
    )
}

/// Soft visibility ending the trace only on the probe agreements `early_out`
/// names. The probe-point bakes (direct SH and its deltas, billboard scatter)
/// pass [`ProbeEarlyOut::for_probe_point`] of the light's
/// [`EmbeddedEmitters`](crate::texel_footprint::EmbeddedEmitters) flag: a
/// flagged light traces its full set, since its embedded cap can hide from all
/// four probes. [`ProbeEarlyOut::Agreed`] is the plain centre-point sampler,
/// bit for bit.
pub(crate) fn soft_visibility_early_out(
    surface_point: Vec3,
    surface_normal: Vec3,
    light: &MapLight,
    seed: u64,
    full_samples: u32,
    early_out: ProbeEarlyOut,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> f32 {
    soft_visibility_with(
        surface_point,
        surface_normal,
        light,
        seed,
        || SoftProbes::new(light, full_samples),
        early_out,
        trace,
    )
}

/// A light's probe subset at one escalated sample count. It depends only on
/// the light and the count: the lightmap builds it once per chart, and point
/// and spot lights also reuse one snap per thread (see `new`), so per-call
/// callers need not hoist it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SoftProbes {
    pub(super) full_samples: u32,
    pub(super) probes: [u32; SOFT_PROBE_SAMPLES as usize],
}

impl SoftProbes {
    /// `full_samples` is clamped to at least the probe count, as in
    /// [`soft_visibility_early_out`].
    pub(crate) fn new(light: &MapLight, full_samples: u32) -> Self {
        let full_samples = full_samples.max(SOFT_PROBE_SAMPLES);
        let probes = match light.light_type {
            // Point and spot probe sets snap on the unrotated sphere lattice,
            // which depends on the count alone, so per-call callers (direct SH
            // and its deltas, scatter) reuse one snap per thread instead of
            // re-deriving it for every receiver and light.
            LightType::Point | LightType::Spot => SPHERE_PROBE_INDICES.with(|memo| {
                if let Some((count, probes)) = memo.get()
                    && count == full_samples
                {
                    return probes;
                }
                let probes = probe_indices(light, full_samples);
                memo.set(Some((full_samples, probes)));
                probes
            }),
            LightType::Directional => probe_indices(light, full_samples),
            // An area light's lattice is the polygon lattice, whose probe
            // subset depends on the count alone, but it never reads or writes
            // the count-keyed point/spot memo (research.md O9).
            LightType::Area => area_probe_indices(full_samples),
        };
        Self {
            full_samples,
            probes,
        }
    }

    /// The escalated count, clamped to at least the probe count.
    pub(crate) fn full_samples(&self) -> u32 {
        self.full_samples
    }

    /// The probe subset's lattice indices.
    pub(crate) fn indices(&self) -> &[u32; SOFT_PROBE_SAMPLES as usize] {
        &self.probes
    }
}

thread_local! {
    /// The last point/spot probe set this thread snapped, keyed by its count.
    /// One entry suffices: a stage bakes at one count, and stages run in turn.
    static SPHERE_PROBE_INDICES: std::cell::Cell<Option<(u32, [u32; SOFT_PROBE_SAMPLES as usize])>> =
        const { std::cell::Cell::new(None) };
}

/// [`soft_visibility_early_out`] with a caller-supplied probe set; `probes`
/// runs only for a soft (non-zero-radius) emitter.
pub(crate) fn soft_visibility_with(
    surface_point: Vec3,
    surface_normal: Vec3,
    light: &MapLight,
    seed: u64,
    probes: impl FnOnce() -> SoftProbes,
    early_out: ProbeEarlyOut,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> f32 {
    // An area light weighs each sample by its share of the unshadowed light.
    if light.light_type == LightType::Area {
        return area_soft_visibility(
            surface_point,
            surface_normal,
            light,
            seed,
            probes(),
            early_out,
            trace,
        );
    }

    let origin = surface_point + surface_normal * RAY_EPSILON;

    // An author's explicit `0` is a hard edge: collapse to the single hard ray so
    // the result is 1.0 clear / 0.0 occluded. (`shadow_visible` was the prior
    // hard-gate function, removed when soft visibility subsumed it; its behavior is
    // preserved here in the `radius <= 0` hard-ray branch.)
    if emitter_radius(light) <= 0.0 {
        let target = hard_ray_target(surface_point, light);
        return if trace(origin, target) { 1.0 } else { 0.0 };
    }

    // Probe set is a spread subset of the full set (`probe_indices`): the knob can
    // only raise the escalated count above the fixed probe floor, so escalation
    // only adds the in-between samples and the penumbra fraction stays
    // `clear / full_samples`. The subset spreads across the whole emitter (both
    // poles and all azimuths), so a penumbra anywhere splits the probes.
    let SoftProbes {
        full_samples,
        probes,
    } = probes();
    let mut clear = 0u32;
    for &i in &probes {
        if trace(
            origin,
            area_sample_target(surface_point, light, seed, i, full_samples),
        ) {
            clear += 1;
        }
    }

    // Fully-lit or fully-shadowed probes agree — no penumbra, stay cheap.
    // `early_out` names which agreements end the trace; `Off` (a flagged
    // embedded emitter at a probe point) never ends here and traces the full set.
    if early_out.ends(clear, SOFT_PROBE_SAMPLES) {
        return clear as f32 / SOFT_PROBE_SAMPLES as f32;
    }

    // Escalate: trace every full-lattice index that was NOT already a probe, so
    // probe rays are counted exactly once (no double-count) and the fraction is
    // over the full set.
    for i in 0..full_samples {
        if probes.contains(&i) {
            continue;
        }
        if trace(
            origin,
            area_sample_target(surface_point, light, seed, i, full_samples),
        ) {
            clear += 1;
        }
    }
    clear as f32 / full_samples as f32
}

/// One-ray twin of `soft_visibility` for an estimator that averages many
/// receivers, such as the SH bounce over a probe's gather rays: returns 1.0
/// when its single shadow ray is clear, 0.0 when occluded. A hard emitter
/// (`radius <= 0`) traces exactly the ray `soft_visibility` traces, so the
/// result matches it bit for bit, and `sample_index` is never called. A soft
/// emitter traces one sample of the same `full_samples` lattice, rotated by the
/// same `seed`, that `soft_visibility`'s escalated set traces: the one
/// `sample_index` picks, given the lattice size and reduced modulo it. The
/// mean over every index is the whole lattice's clear fraction, which
/// `soft_visibility` returns whenever it escalates; its 4-probe early-out can
/// differ. Choosing the index is the caller's stratification.
///
/// An area light takes the polygon arm instead
/// ([`area_visibility_one_sample`]): its value is an unbiased one-sample
/// estimate of the weighted visibility, not 0 or 1, and can exceed 1.
pub(crate) fn soft_visibility_one_sample(
    surface_point: Vec3,
    surface_normal: Vec3,
    light: &MapLight,
    seed: u64,
    sample_index: impl FnOnce(u32) -> u32,
    full_samples: u32,
    trace: impl Fn(Vec3, Vec3) -> bool,
) -> f32 {
    let origin = surface_point + surface_normal * RAY_EPSILON;
    if light.light_type == LightType::Area {
        // Same clamp as `SoftProbes::new`, so the lattice matches the full set's.
        let full_samples = full_samples.max(SOFT_PROBE_SAMPLES);
        let index = sample_index(full_samples) % full_samples;
        return area_visibility_one_sample(
            surface_point,
            surface_normal,
            light,
            area_lattice_point(index, full_samples, seed),
            |target| trace(origin, target),
        );
    }
    let target = if emitter_radius(light) <= 0.0 {
        hard_ray_target(surface_point, light)
    } else {
        // Same clamp as `SoftProbes::new`, so the lattice matches the full set's.
        let full_samples = full_samples.max(SOFT_PROBE_SAMPLES);
        let index = sample_index(full_samples) % full_samples;
        area_sample_target(surface_point, light, seed, index, full_samples)
    };
    if trace(origin, target) { 1.0 } else { 0.0 }
}
