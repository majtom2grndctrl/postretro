// The dense-change backstop: when an edit's changed set covers a large share of what a warm
// diff runs over, diffing costs more than the tracing it saves, so that light's lightmap
// partitions or SH patch-direct layer, the build's SH ray records, or a reflection probe's
// records, bake whole, exactly as a cold build bakes them.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// Each signal reads only the changed set, by stable identity, and what the
// diff would run over, so the same inputs give the same verdict on any worker
// count or order. Baking whole is the cold path itself, so a verdict moves
// time, never bytes. The thresholds are measured (see each constant).

use super::ChangedTriangles;
use crate::cache::StageCache;

/// Which warm diff asks, and so which signal and threshold it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DenseSignal {
    /// A lightmap light: the share of its kept charts' shaft-cull tiles
    /// (charts its baseline holds) whose tile capsule may meet a changed
    /// triangle (`lightmap_layer::flagged_tile_share`).
    LightmapTiles,
    /// An SH patch-direct layer: the changed triangles' share of its reach.
    PatchLayerReach,
    /// The SH ray records: the changed triangles' share of the map's.
    RayRecordMap,
    /// A reflection probe's records: the triangles changed since its record
    /// set's geometry over the triangles inside its reach box (the map until
    /// capture reach scopes it).
    ReflectionProbeReach,
}

/// Lightmap: a light bakes whole past this share of its tiles flagged.
/// Measured per light on `glossy-reflections-test` (local brush moves, a
/// moved dividing block, and a re-save that re-cut 103 faces) and on the
/// stress-street arm edit, diff and whole each timed twice: every light
/// past 0.32 flagged lost (diff 1.3 to 4.7 times its whole bake), and below
/// 0.30 the diff won or broke even but for two small point lights. 0.30
/// keeps each measured build's lightmap within 4% of the per-light best.
pub(crate) const LIGHTMAP_DENSE_TILE_SHARE: f64 = 0.30;
/// SH patch-direct layers: the changed triangles' share of the light's
/// reach. Point-light layers diffed faster up to the largest local share
/// measured (0.27) and lost at the re-cut's (0.52 and up); area-light
/// layers lost by a few milliseconds at every share, a cost below noise.
pub(crate) const PATCH_LAYER_DENSE_SHARE: f64 = 0.50;
/// SH ray records: the changed triangles' share of the map's. Judging a
/// record costs a fraction of a trace, so the diff still won at the
/// re-cut's 0.59 (58% of rays traced, 1.45 to 1.51 s against 1.52 to
/// 1.64 s whole); the timed trend crosses near 0.70.
pub(crate) const RAY_RECORD_DENSE_SHARE: f64 = 0.70;

/// Reflection-probe records: the changed triangles' share of a probe's
/// reach. Measured on `stress-warren-mini-glossy` at 128² (256 probes, map
/// reach), each change timed twice against whole captures at 44.8 to
/// 48.8 s summed over workers. Re-shading dominates both paths, so a diff
/// saves little more than the primary traces and the probes it serves
/// clean. A change clustered in a slab diffed faster up to 0.7 (33 to 40 s
/// to 0.5, 44 s at 0.7) and lost at 0.9 (47 s). Whole faces spread across
/// the map broke even by 0.2 (44.4 s) and lost 3% at 0.5 and 6% at 0.7.
/// 0.50 keeps the spread change's loss under 3% while clustered edits,
/// which win by 10% or more there, still diff.
pub(crate) const REFLECTION_PROBE_DENSE_SHARE: f64 = 0.50;

impl DenseSignal {
    fn threshold(self) -> f64 {
        match self {
            Self::LightmapTiles => LIGHTMAP_DENSE_TILE_SHARE,
            Self::PatchLayerReach => PATCH_LAYER_DENSE_SHARE,
            Self::RayRecordMap => RAY_RECORD_DENSE_SHARE,
            Self::ReflectionProbeReach => REFLECTION_PROBE_DENSE_SHARE,
        }
    }
}

/// A changed set's size against what a diff runs over: changed triangles,
/// old and new, over every triangle either reach holds, or for a lightmap
/// light its flagged tiles over its tiles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ChangedShare {
    pub(crate) changed: u64,
    pub(crate) reach: u64,
}

impl ChangedShare {
    /// The share `changed` covers of its two reaches, the baseline's holding
    /// `baseline_reach` triangles: their union is the baseline's plus the
    /// triangles the current reach added.
    pub(crate) fn of(changed: &ChangedTriangles, baseline_reach: usize) -> Self {
        Self {
            changed: (changed.added() + changed.removed()) as u64,
            reach: (baseline_reach + changed.added()) as u64,
        }
    }

    /// The share as a fraction in `[0, 1]`; an empty reach changed nothing.
    pub(crate) fn fraction(self) -> f64 {
        if self.reach == 0 {
            0.0
        } else {
            self.changed as f64 / self.reach as f64
        }
    }

    /// Whole percent for the Build Summary: rounded, never 0 for a nonzero
    /// change.
    pub(crate) fn percent(self) -> u64 {
        if self.reach == 0 {
            return 0;
        }
        let rounded = (self.changed * 100 + self.reach / 2) / self.reach;
        rounded.max(u64::from(self.changed > 0))
    }

    /// Whether the share passes `threshold`: strictly above it, so a
    /// threshold of 0 bakes every changed reach whole and 1 bakes none.
    pub(crate) fn past(self, threshold: f64) -> bool {
        self.changed > 0 && self.fraction() > threshold
    }
}

/// The share past which `cache`'s builds bake a reach whole: `signal`'s
/// measured threshold, or in tests the cache's own override.
pub(crate) fn dense_change_threshold(
    #[cfg_attr(not(test), allow(unused_variables))] cache: &StageCache,
    signal: DenseSignal,
) -> f64 {
    #[cfg(test)]
    if let Some(threshold) = cache.dense_change_override() {
        return threshold;
    }
    signal.threshold()
}

/// The verdict for one diff: `Some(share)` when it bakes whole.
pub(crate) fn bakes_whole(
    cache: &StageCache,
    signal: DenseSignal,
    share: ChangedShare,
) -> Option<ChangedShare> {
    share
        .past(dense_change_threshold(cache, signal))
        .then_some(share)
}

#[cfg(test)]
mod tests {
    use super::ChangedShare;

    #[test]
    fn the_share_passes_strictly_above_its_threshold() {
        let share = |changed, reach| ChangedShare { changed, reach };
        assert!(
            !share(0, 10).past(0.0),
            "an unchanged reach never bakes whole"
        );
        assert!(
            share(1, 1000).past(0.0),
            "threshold 0 bakes every change whole"
        );
        assert!(!share(1000, 1000).past(1.0), "threshold 1 bakes none whole");
        assert!(!share(1, 4).past(0.25), "at the threshold it still diffs");
        assert!(share(26, 100).past(0.25));
        assert_eq!(share(0, 0).fraction(), 0.0);
    }

    #[test]
    fn the_percent_rounds_and_never_hides_a_change() {
        let share = |changed, reach| ChangedShare { changed, reach };
        assert_eq!(share(1, 1000).percent(), 1);
        assert_eq!(share(0, 1000).percent(), 0);
        assert_eq!(share(125, 1000).percent(), 13);
        assert_eq!(share(1000, 1000).percent(), 100);
        assert_eq!(share(3, 0).percent(), 0);
    }
}

#[cfg(test)]
mod pipeline_tests;
