// SH anchor lattice and march-carry tests for fog_volume.wgsl. The lattice
// helpers run from the shader source through the naga-IR interpreter, so these
// tests fail when the shader's arithmetic changes. Expectations are stated
// independently of the helper bodies: as properties, or from the named
// constants.
// See: context/lib/rendering_pipeline.md §7.5 (Probe read cadence)

use proptest::prelude::*;

use super::FOG_SHADER_SOURCE;
use super::shader_interpreter::{Value, call_shader, floats, global_constant};
use super::tests::assert_close;

fn band_stride(scale: f32, cell: f32, step: f32) -> f32 {
    call_shader("sh_band_stride", floats(&[scale, cell, step])).f32()
}

/// A ray's lattice, as the shader's `ShLattice` value.
#[derive(Clone)]
struct Lattice(Value);

impl Lattice {
    fn new(origin: f32, cell: f32, step: f32) -> Self {
        Self(call_shader("sh_lattice", floats(&[origin, cell, step])))
    }

    fn segment(&self, t: f32) -> f32 {
        call_shader("sh_lattice_segment", vec![self.0.clone(), Value::F32(t)]).f32()
    }

    fn point(&self, index: f32) -> f32 {
        call_shader("sh_lattice_point", vec![self.0.clone(), Value::F32(index)]).f32()
    }

    /// The read positions for a step at `t` on a ray whose first surface
    /// is at `max_t`. The lattice calls are the shader's; the clamp to
    /// `max_t` is restated here and bound to the march by `MARCH_SH_LINES`.
    fn reads(&self, t: f32, max_t: f32) -> (f32, f32) {
        let segment = self.segment(t);
        (self.point(segment), self.point(segment + 1.0).min(max_t))
    }
}

/// The weight a step at `t` gives the `hi` read, as the march computes it: the
/// pair's inverse span once per segment, then the per-step fraction.
fn fraction(t: f32, lo_t: f32, hi_t: f32) -> f32 {
    let inverse_span = call_shader("sh_segment_inverse_span", floats(&[lo_t, hi_t])).f32();
    call_shader("sh_segment_fraction", floats(&[t, lo_t, inverse_span])).f32()
}

#[test]
fn sh_band_constants_keep_bands_ordered_and_strides_from_narrowing() {
    let mid_start = global_constant("SH_STRIDE_MID_START");
    let far_start = global_constant("SH_STRIDE_FAR_START");
    let mid_scale = global_constant("SH_STRIDE_MID_SCALE");
    let far_scale = global_constant("SH_STRIDE_FAR_SCALE");
    assert!(global_constant("SH_COVERAGE_CELLS") > 0.0);
    assert!(0.0 <= mid_start && mid_start <= far_start);
    assert!(1.0 <= mid_scale && mid_scale <= far_scale);
    assert!(global_constant("MAX_SH_RESAMPLE_STRIDE") >= 1.0);
}

#[test]
fn sh_band_stride_scales_with_probe_cells_inside_the_step_floor_and_cap() {
    let cells = global_constant("SH_COVERAGE_CELLS");
    let max_steps = global_constant("MAX_SH_RESAMPLE_STRIDE");

    // No clamp in play: stride is cells × scale × cell size.
    assert_close(band_stride(1.0, 1.0, 0.5), cells);
    assert_close(band_stride(4.0, 1.0, 0.5), cells * 4.0);
    assert_close(band_stride(4.0, 0.5, 0.25), cells * 2.0);

    // Floor: cells far finer than the step still give one read per step,
    // whatever the band's scale.
    let fine_cell = 1.0 / (cells * 64.0);
    assert_close(band_stride(1.0, fine_cell, 1.0), 1.0);
    assert_close(band_stride(4.0, fine_cell, 1.0), 1.0);

    // Cap: the bound applies to the scaled stride, not to the cell.
    let step = 1.0e-2;
    let coarse_cell = step * max_steps / cells;
    assert_close(band_stride(1.0, coarse_cell, step), step * max_steps);
    assert_close(band_stride(4.0, coarse_cell, step), step * max_steps);
    assert_close(
        band_stride(4.0, coarse_cell / 8.0, step),
        step * max_steps / 2.0,
    );
}

#[test]
fn sh_lattice_gives_each_band_its_own_scale() {
    let cells = global_constant("SH_COVERAGE_CELLS");
    let mid_scale = global_constant("SH_STRIDE_MID_SCALE");
    let far_scale = global_constant("SH_STRIDE_FAR_SCALE");
    let mid_start = global_constant("SH_STRIDE_MID_START");
    let far_start = global_constant("SH_STRIDE_FAR_START");
    // Default probe spacing, medium-tier step; an origin that puts no
    // anchor on a threshold.
    let lattice = Lattice::new(0.3, 1.0, 0.5);
    let length_at = |t: f32| {
        let segment = lattice.segment(t);
        lattice.point(segment + 1.0) - lattice.point(segment)
    };
    assert_close(length_at(1.0), cells);
    assert_close(length_at(mid_start + 2.0 * cells), cells * mid_scale);
    assert_close(
        length_at(far_start + 2.0 * cells * mid_scale),
        cells * far_scale,
    );
    assert_close(length_at(far_start * 10.0), cells * far_scale);
}

#[test]
fn sh_lattice_band_starts_at_the_first_anchor_at_or_past_its_threshold() {
    let cells = global_constant("SH_COVERAGE_CELLS");
    let mid_start = global_constant("SH_STRIDE_MID_START");
    let far_start = global_constant("SH_STRIDE_FAR_START");
    let mid_scale = global_constant("SH_STRIDE_MID_SCALE");
    let far_scale = global_constant("SH_STRIDE_FAR_SCALE");
    // Index of the first anchor at or past `threshold`.
    let first_at_or_past = |lattice: &Lattice, threshold: f32| {
        let mut index = 0.0;
        while lattice.point(index) < threshold {
            index += 1.0;
        }
        index
    };
    let length = |lattice: &Lattice, index: f32| lattice.point(index + 1.0) - lattice.point(index);

    for origin in [0.0, 0.1, 0.35, 0.6] {
        let lattice = Lattice::new(origin, 1.0, 0.5);
        let mid = first_at_or_past(&lattice, mid_start);
        let far = first_at_or_past(&lattice, far_start);
        // The segment that opens there is the first of the wider band, and
        // the one before it the last of the narrower.
        assert_close(length(&lattice, mid - 1.0), band_stride(1.0, 1.0, 0.5));
        assert_close(length(&lattice, mid), band_stride(mid_scale, 1.0, 0.5));
        assert_close(
            length(&lattice, far - 1.0),
            band_stride(mid_scale, 1.0, 0.5),
        );
        assert_close(length(&lattice, far), band_stride(far_scale, 1.0, 0.5));
        // An anchor opens its own segment, at the band changes too. Exact
        // equality holds for the interpreter's IEEE f32, so these prove the
        // CPU-side result; the shader's band compares against stored starts
        // and its index clamps tolerate a ±1-ULP GPU difference.
        assert_eq!(lattice.segment(lattice.point(mid)), mid);
        assert_eq!(lattice.segment(lattice.point(far)), far);
    }

    // With thresholds a whole number of strides from the origin (the
    // shipped constants at 1 m cells), anchors sit exactly on them.
    if mid_start % cells == 0.0 {
        let lattice = Lattice::new(0.0, 1.0, 0.5);
        let mid = first_at_or_past(&lattice, mid_start);
        assert_eq!(lattice.point(mid), mid_start);
        assert_eq!(lattice.segment(mid_start), mid);
        assert_eq!(lattice.segment(0.0), 0.0);
        assert_eq!(lattice.segment(cells), 1.0);
    }
}

#[test]
fn sh_segment_fraction_spans_the_two_read_positions() {
    assert_close(fraction(2.0, 2.0, 6.0), 0.0);
    assert_close(fraction(4.0, 2.0, 6.0), 0.5);
    // `hi` clamped to a surface 1 m into a 4 m segment: the weight reaches
    // 1 at the surface, not a quarter.
    assert_close(fraction(3.0, 2.0, 3.0), 1.0);
    assert_close(fraction(2.5, 2.0, 3.0), 0.5);
    // Degenerate and out-of-range inputs stay finite and in [0, 1].
    assert_close(fraction(2.0, 2.0, 2.0), 0.0);
    assert_close(fraction(1.0, 2.0, 6.0), 0.0);
    assert_close(fraction(9.0, 2.0, 6.0), 1.0);
}

// naga cannot evaluate the march loop: it samples textures. Everything below
// that concerns the march itself, rather than the lattice helpers, therefore
// rests on text. `MARCH_SH_LINES` pins, as text and in source order: where the
// lattice comes from, how a step derives its segment and its two read
// positions (the `max_t` clamp included), the guard and the carry rule, what
// each read is taken at and stored into, the three stores that record the held
// segment, the per-step weight, and both blends. The pins bind
// `Lattice::reads` and `Carry` (Rust restatements of the clamp and the carry
// rule) to the shader. They do not prove values: a march that kept these lines
// and changed others around them could still blend something else.
const MARCH_SH_LINES: [&str; 21] = [
    "let sh_anchors = sh_lattice(start_t + step * ray_jitter, cell_min, step);",
    "var sh_held_segment: f32 = ",
    "let sh_segment = sh_lattice_segment(sh_anchors, t);",
    "if sh_segment != sh_held_segment {",
    "let sh_segment_lo_t = sh_lattice_point(sh_anchors, sh_segment);",
    "let sh_segment_hi_t = min(sh_lattice_point(sh_anchors, sh_segment + 1.0), ray.max_t);",
    "if sh_segment == sh_held_segment + 1.0 {",
    "sh_iso_lo = sh_iso_hi;",
    "sh_dir_lo = sh_dir_hi;",
    "let sh_lo = sample_sh_fog_dual(ray.origin + ray.direction * sh_segment_lo_t, sh_iso_direction, sh_view_direction);",
    "sh_iso_lo = sh_lo.a;",
    "sh_dir_lo = sh_lo.b;",
    "let sh_hi = sample_sh_fog_dual(ray.origin + ray.direction * sh_segment_hi_t, sh_iso_direction, sh_view_direction);",
    "sh_iso_hi = sh_hi.a;",
    "sh_dir_hi = sh_hi.b;",
    "sh_held_segment = sh_segment;",
    "sh_lo_t = sh_segment_lo_t;",
    "sh_inverse_span = sh_segment_inverse_span(sh_segment_lo_t, sh_segment_hi_t);",
    "let sh_frac = sh_segment_fraction(t, sh_lo_t, sh_inverse_span);",
    "let cached_sh_iso = mix(sh_iso_lo, sh_iso_hi, sh_frac);",
    "let cached_sh_dir = mix(sh_dir_lo, sh_dir_hi, sh_frac);",
];

/// The value `sh_held_segment` starts at: "nothing held".
fn held_segment_sentinel(source: &str) -> Option<f32> {
    let (_, rest) = source.split_once("var sh_held_segment: f32 = ")?;
    rest.split_once(';')?.0.trim().parse().ok()
}

/// Every way `source` departs from the pinned march text.
fn march_sh_pin_failures(source: &str) -> Vec<String> {
    let mut failures = Vec::new();
    let mut after = 0;
    for line in MARCH_SH_LINES {
        if source.matches(line).count() != 1 {
            failures.push(format!("expected exactly one `{line}`"));
        } else if let Some(at) = source.find(line) {
            if at < after {
                failures.push(format!("`{line}` is out of order"));
            }
            after = at;
        }
    }
    // The definition plus the pinned `lo` and `hi` reads: no other SH read.
    if source.matches("sample_sh_fog_dual(").count() != 3 {
        failures.push("expected exactly two SH reads in the march".into());
    }
    match held_segment_sentinel(source) {
        Some(sentinel) if first_fogged_step(sentinel) == Reads::Both => {}
        Some(sentinel) => failures.push(format!(
            "sentinel {sentinel} lets a ray's first fogged step carry a read never taken"
        )),
        None => failures.push("`sh_held_segment` must start at a literal".into()),
    }
    failures
}

/// The march's carry rule, restated: which reads a fogged step in
/// `segment` takes given the segment held. Bound to the shader by
/// `MARCH_SH_LINES`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reads {
    None,
    HiOnly,
    Both,
}

struct Carry {
    held: f32,
}

impl Carry {
    fn step(&mut self, segment: f32) -> Reads {
        if segment == self.held {
            return Reads::None;
        }
        let reads = if segment == self.held + 1.0 {
            Reads::HiOnly
        } else {
            Reads::Both
        };
        self.held = segment;
        reads
    }
}

/// What a ray's first fogged step reads when it lands in segment 0, the
/// segment every ray starts in with the camera inside a volume.
fn first_fogged_step(sentinel: f32) -> Reads {
    Carry { held: sentinel }.step(0.0)
}

#[test]
fn fog_march_sh_text_matches_the_pinned_lines() {
    let failures = march_sh_pin_failures(FOG_SHADER_SOURCE);
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Each edit below keeps the shader valid and every lattice test green, so
/// only the pins can catch it. Guards the pins themselves.
#[test]
fn march_sh_pins_reject_carry_and_blend_edits() {
    for (what, from, to) in [
        (
            "sentinel adjacent to segment 0: the first step carries a zero `hi`",
            "var sh_held_segment: f32 = -2.0;",
            "var sh_held_segment: f32 = -1.0;",
        ),
        (
            "fraction measured from the `hi` read position",
            "sh_lo_t = sh_segment_lo_t;",
            "sh_lo_t = sh_segment_hi_t;",
        ),
        (
            "inverse span taken with the read positions swapped",
            "sh_segment_inverse_span(sh_segment_lo_t, sh_segment_hi_t);",
            "sh_segment_inverse_span(sh_segment_hi_t, sh_segment_lo_t);",
        ),
        (
            "held segment never recorded: two reads on every step",
            "                    sh_held_segment = sh_segment;\n",
            "",
        ),
        (
            "carry copies after the `hi` store: `lo` takes the new `hi`",
            "                    sh_held_segment = sh_segment;\n",
            "                    sh_held_segment = sh_segment;\n                    sh_iso_lo = sh_iso_hi;\n",
        ),
        (
            "directional blend swapped: `lo` and `hi` trade weights",
            "mix(sh_dir_lo, sh_dir_hi, sh_frac);",
            "mix(sh_dir_hi, sh_dir_lo, sh_frac);",
        ),
        (
            "directional blend inverted",
            "mix(sh_dir_lo, sh_dir_hi, sh_frac);",
            "mix(sh_dir_lo, sh_dir_hi, 1.0 - sh_frac);",
        ),
    ] {
        assert_eq!(
            FOG_SHADER_SOURCE.matches(from).count(),
            1,
            "{what}: `{from}`"
        );
        let edited = FOG_SHADER_SOURCE.replacen(from, to, 1);
        assert!(
            !march_sh_pin_failures(&edited).is_empty(),
            "pins must reject: {what}",
        );
    }
}

proptest! {
    #[test]
    fn sh_lattice_segments_bracket_t_abut_and_never_narrow(
        jitter in 0.0f32..1.0,
        cell in 0.25f32..4.0,
        step in 0.1f32..1.0,
        distance in 0.0f32..120.0,
    ) {
        let origin = 0.1 + step * jitter;
        let lattice = Lattice::new(origin, cell, step);
        let t = origin + distance;
        let segment = lattice.segment(t);
        let (lo, hi) = (lattice.point(segment), lattice.point(segment + 1.0));
        let next = lattice.point(segment + 2.0);
        let slack = 1.0e-4 * (1.0 + t);

        prop_assert!(segment >= 0.0 && segment.fract() == 0.0);
        prop_assert!(lo <= t + slack && t < hi + slack, "[{lo}, {hi}) must bracket {t}");
        prop_assert!(hi - lo >= step - slack, "a march step crosses one anchor at most");
        prop_assert!(
            hi - lo <= step * global_constant("MAX_SH_RESAMPLE_STRIDE") + slack,
            "stride cap",
        );
        prop_assert!(next - hi >= hi - lo - slack, "strides never narrow along a ray");
        // The neighbouring segment starts where this one ends: at an anchor
        // strictly inside it, `t` maps to it.
        prop_assert_eq!(lattice.segment(hi + (next - hi) * 0.5), segment + 1.0);
    }

    /// A `hi` read is carried into the next segment as its `lo`. That is
    /// sound only if the carried read sits at the next segment's opening
    /// anchor, which a clamped `hi` does not. So a clamped `hi` must never
    /// be carried: no step before the surface may reach the next segment.
    /// The surface is placed anywhere from just past `t` to well beyond
    /// the segment, so both cases occur.
    #[test]
    fn sh_carried_hi_read_sits_on_the_next_segments_anchor(
        jitter in 0.0f32..1.0,
        cell in 0.25f32..4.0,
        step in 0.1f32..1.0,
        distance in 0.0f32..80.0,
        surface in 0.05f32..2.5,
    ) {
        let origin = 0.1 + step * jitter;
        let lattice = Lattice::new(origin, cell, step);
        let t = origin + distance;
        let segment = lattice.segment(t);
        let end = lattice.point(segment + 1.0);
        // In units of the distance left in this segment: below 1 the
        // surface cuts the segment short.
        let max_t = t + (end - t).max(1.0e-2) * surface;
        let (lo, hi) = lattice.reads(t, max_t);
        prop_assert!(lo < hi && hi <= max_t, "reads are distinct and before the surface");

        let slack = 1.0e-4 * (1.0 + t);
        if max_t < end - slack {
            prop_assert_eq!(hi, max_t, "clamped to the surface");
            // The last step a march could take before the surface.
            prop_assert!(
                lattice.segment(max_t - slack * 0.5) <= segment,
                "a step before the surface reached the next segment",
            );
        } else if max_t > end + slack {
            prop_assert_eq!(hi, end);
            // A step in the next segment reads its `lo` where this `hi` is.
            let next_t = (end + lattice.point(segment + 2.0).min(max_t)) * 0.5;
            prop_assert_eq!(lattice.segment(next_t), segment + 1.0);
            prop_assert_eq!(lattice.reads(next_t, max_t).0, hi);
        }
    }

    /// The carry rule over a whole march, stepping `t` as the shader does,
    /// with stretches of zero density. The test tracks what was actually
    /// read on its own, so the sentinel's arithmetic is under test too.
    #[test]
    fn sh_march_carry_reuses_only_taken_reads_and_reads_at_most_twice_per_step(
        jitter in 0.0f32..1.0,
        cell in 0.25f32..4.0,
        step in 0.1f32..1.0,
        // Half the marches start in segment 0, as every ray does with the
        // camera inside a volume.
        entry in prop_oneof![Just(0.0f32), 0.0f32..40.0],
        fogged in proptest::collection::vec(proptest::bool::weighted(0.8), 1..160),
    ) {
        let origin = 0.1 + step * jitter;
        let lattice = Lattice::new(origin, cell, step);
        let sentinel = held_segment_sentinel(FOG_SHADER_SOURCE).expect("sentinel literal");
        let mut carry = Carry { held: sentinel };
        // Segment whose two ends the march has really read, if any.
        let mut read: Option<f32> = None;
        let mut previous_step_fogged = false;
        let mut t = origin + entry + step * jitter;
        for &has_density in &fogged {
            if has_density {
                let segment = lattice.segment(t);
                match carry.step(segment) {
                    Reads::None => prop_assert_eq!(read, Some(segment)),
                    Reads::HiOnly => prop_assert_eq!(
                        read,
                        Some(segment - 1.0),
                        "carried a `hi` that was never read",
                    ),
                    Reads::Both => {
                        // In unbroken fog a step crosses one anchor, so one
                        // read suffices. The exception is a band floored to
                        // exactly one step, where accumulated `t` can round
                        // to either side of an anchor and skip a segment.
                        if previous_step_fogged {
                            let length = lattice.point(segment + 1.0) - lattice.point(segment);
                            prop_assert!(
                                length <= step * 1.001,
                                "two reads in unbroken fog on a {length} m segment",
                            );
                        }
                    }
                }
                read = Some(segment);
            }
            previous_step_fogged = has_density;
            t += step;
        }
    }

    /// Reads slide through a field; a linear field must come back exact at
    /// every step, including the last segment before a surface. Dividing by
    /// the stride instead of the read distance fails here.
    #[test]
    fn sh_interpolation_reconstructs_a_linear_field_up_to_the_surface(
        jitter in 0.0f32..1.0,
        cell in 0.25f32..4.0,
        step in 0.1f32..1.0,
        distance in 0.0f32..80.0,
        max_t_past in 0.01f32..10.0,
    ) {
        let origin = 0.1 + step * jitter;
        let lattice = Lattice::new(origin, cell, step);
        let t = origin + distance;
        let (lo, hi) = lattice.reads(t, t + max_t_past);
        let weight = fraction(t, lo, hi);
        let value = lo + (hi - lo) * weight;
        prop_assert!((value - t).abs() <= 1.0e-3 * (1.0 + t), "got {value} at t={t}");
    }
}
