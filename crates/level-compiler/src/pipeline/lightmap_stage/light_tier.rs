// Area-light reach tiers: the layer-light entry, whose tier view the partition readers take.
// See: context/lib/build_pipeline.md §Compiler pipeline (Area lights) · §Build Cache (Lightmap — per-light, per-atlas-layer partitions)

use std::mem::size_of;

use crate::area_light::EmitterPolygon;
use crate::light_namespaces::StaticBakedEntry;
use crate::map_data::MapLight;

/// The ratio between neighbouring reach tiers. Tier tops sit on one fixed
/// grid, `REACH_TIER_RATIO^k` metres for integer `k`, never relative to the
/// light, so an edit that crosses a tier and its revert land on the same
/// tops. At √2 a tier spans a 2× intensity band (reach grows with
/// √intensity), and tracing to its top covers at most 2× the exact reach's
/// area.
pub(crate) const REACH_TIER_RATIO: f64 = std::f64::consts::SQRT_2;

/// The top of the reach tier holding `reach`: the least `ratio^k`, `k` an
/// integer, at or above it. A reach that is not positive and finite has no
/// tier and stays as it is. The grid is a chain of f64 multiplications from
/// 1, never `powi` or a logarithm, whose rounding may vary by platform, so a
/// light's tier is the same on every build.
pub(crate) fn reach_tier_top(reach: f32, ratio: f64) -> f32 {
    let reach_m = f64::from(reach);
    if !(reach_m > 0.0 && reach_m.is_finite()) {
        return reach;
    }
    let mut top = 1.0_f64;
    if reach_m > top {
        while top < reach_m {
            top *= ratio;
        }
    } else {
        while top / ratio >= reach_m {
            top /= ratio;
        }
    }
    // Rounding is monotone, so `top >= reach_m` keeps the f32 top at or
    // above `reach`; a top past f32's range leaves the reach untiered.
    let top = top as f32;
    if top.is_finite() { top } else { reach }
}

/// One light the stage bakes layer partitions for. `light` is the light as
/// authored and resolved, with its exact reach: every reader but the tier
/// readers takes it. An area light whose reach derives from its intensity
/// (no `_falloff_range`) also carries a tier view: a clone with only
/// `falloff_range` replaced by its reach tier's top. Only the light's
/// identity, partition keys, chart planning, the chart coverage cull, the
/// chart walk, the reach cull's flood radius, reach geometry, the dense-signal
/// tile share (`flagged_tile_share`), and the window admission that prices the
/// partitions they plan read it, through
/// [`Self::tiered`]. Every other reader (the remap, fold, shadowmask fill,
/// texel steps, the mover gate, the inert verdicts' dark test and every layer
/// key) reads the exact reach, so the tier moves no output byte, and an
/// intensity edit within the tier re-partitions nothing.
pub(crate) struct LayerLight<'a> {
    pub(crate) source_index: usize,
    pub(crate) light: &'a MapLight,
    tier: Option<MapLight>,
}

impl<'a> LayerLight<'a> {
    pub(crate) fn new(entry: &StaticBakedEntry<'a>) -> Self {
        let light = entry.light;
        let tier = tier_ratio()
            .filter(|_| tiers_reach(light))
            .map(|ratio| reach_tier_top(light.falloff_range, ratio))
            .filter(|&top| top != light.falloff_range)
            .map(|top| MapLight {
                falloff_range: top,
                ..light.clone()
            });
        Self {
            source_index: entry.source_index,
            light,
            tier,
        }
    }

    /// The light as the tier readers take it: the tier view where the light
    /// has one, else the exact light.
    pub(crate) fn tiered(&self) -> &MapLight {
        self.tier.as_ref().unwrap_or(self.light)
    }
}

/// Whether `light` keys, traces and identifies its partitions on a reach
/// tier: an area light whose reach its intensity derives. A point, spot or
/// sun, and an area light with `_falloff_range`, keep the exact reach.
fn tiers_reach(light: &MapLight) -> bool {
    light
        .area
        .as_ref()
        .is_some_and(|emitter| emitter.reach_derived)
}

/// Bytes `light`'s tier view holds, priced for every light that may carry one
/// so the bound reads no ratio: one inline `MapLight` plus its emitter's
/// polygons. The view's clone also copies the light's `carrier` and `tags`
/// heap, which this does not price; the inline `MapLight` term is the only
/// allowance for it.
pub(super) fn tier_view_bytes(light: &MapLight) -> u64 {
    let Some(emitter) = light.area.as_ref().filter(|_| tiers_reach(light)) else {
        return 0;
    };
    let polygons = emitter
        .polygons
        .iter()
        .map(|polygon| {
            size_of::<EmitterPolygon>() as u64
                + (polygon.vertices.len() * size_of::<glam::DVec3>()) as u64
        })
        .sum::<u64>();
    size_of::<MapLight>() as u64 + polygons
}

/// The tier ratio stages on this thread use; `None` keys and traces every
/// light at its exact reach.
#[cfg(not(test))]
fn tier_ratio() -> Option<f64> {
    Some(REACH_TIER_RATIO)
}

#[cfg(test)]
fn tier_ratio() -> Option<f64> {
    match TIER_OVERRIDE.with(std::cell::Cell::get) {
        None => Some(REACH_TIER_RATIO),
        Some(ReachTiers::Exact) => None,
        Some(ReachTiers::Ratio(ratio)) => Some(ratio),
    }
}

/// How a test build tiers derived area-light reach.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ReachTiers {
    /// Every light keyed and traced at its exact reach: the reference a
    /// tiered build must equal.
    Exact,
    /// Tiers on a grid of this ratio.
    Ratio(f64),
}

#[cfg(test)]
thread_local! {
    static TIER_OVERRIDE: std::cell::Cell<Option<ReachTiers>> = const { std::cell::Cell::new(None) };
}

/// Run `f` with stages on this thread tiering as `tiers` says.
#[cfg(test)]
pub(crate) fn with_reach_tiers<T>(tiers: ReachTiers, f: impl FnOnce() -> T) -> T {
    let previous = TIER_OVERRIDE.with(|cell| cell.replace(Some(tiers)));
    let result = f();
    TIER_OVERRIDE.with(|cell| cell.set(previous));
    result
}
