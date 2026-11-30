// The chart walk's side of the reach cull: which pairs it culls, its stage
// tallies, and verify mode's record comparison.
// See: context/lib/build_pipeline.md §Compiler pipeline step 12 (Exact skips)

use std::fmt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::{DVec3, Vec3};

use super::SharedAtlas;
use super::chart_cull::ExactSkips;
use super::chart_records::ChartTexel;
use crate::chart_raster::{chart_interior_dims, chart_texel_world_position};
use crate::lightmap_bake::Chart;
use crate::lightmap_reach::{ChartReach, LightmapReachIndex};

/// One light's view of the reach index for its chart walks.
#[derive(Clone, Copy)]
pub(crate) struct ReachWalk<'a> {
    pub(crate) index: &'a LightmapReachIndex<'a>,
    /// The light's position in the stage's layer-light list.
    pub(crate) light: usize,
    /// Re-walk every culled pair as a kept pair and require equal records.
    pub(crate) verify: bool,
    pub(crate) tally: &'a ReachTally,
    pub(crate) mismatch: &'a ReachMismatchSlot,
}

impl<'a> ReachWalk<'a> {
    /// The chart's reach when this walk culls the pair, else `None`.
    pub(super) fn culled_chart(
        &self,
        face_idx: usize,
        chart: &Chart,
        exact_skips: ExactSkips,
    ) -> Option<&'a ChartReach> {
        #[cfg(test)]
        if exact_skips.force_reach_cull {
            return self.index.forced_chart(face_idx, chart);
        }
        if !exact_skips.reach_cull {
            return None;
        }
        self.index.culled_chart(self.light, face_idx, chart)
    }
}

/// Stage totals of the reach cull, summed over every walk.
#[derive(Debug, Default)]
pub(crate) struct ReachTally {
    pub(crate) pairs_walked: AtomicU64,
    pub(crate) pairs_culled: AtomicU64,
    pub(crate) texels_skipped: AtomicU64,
    pub(crate) texels_traced_in_culled: AtomicU64,
    pub(crate) pairs_rewalked: AtomicU64,
    pub(crate) partitions_baked: AtomicU64,
    pub(crate) partitions_loaded: AtomicU64,
}

impl ReachTally {
    pub(crate) fn add(counter: &AtomicU64, n: u64) {
        counter.fetch_add(n, Ordering::Relaxed);
    }

    pub(crate) fn read(counter: &AtomicU64) -> u64 {
        counter.load(Ordering::Relaxed)
    }
}

/// A culled pair whose record differs from the kept walk's.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReachMismatch {
    pub(crate) light: usize,
    pub(crate) light_origin: DVec3,
    pub(crate) chart: usize,
    pub(crate) texel: (i32, i32),
    pub(crate) world: Vec3,
    /// The culled walk's raw visibility, `None` when it held no record.
    pub(crate) culled: Option<f32>,
    pub(crate) kept: Option<f32>,
}

impl fmt::Display for ReachMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value =
            |v: Option<f32>| v.map_or_else(|| "no record".to_string(), |v| format!("{v:?}"));
        write!(
            f,
            "lightmap reach verify: light {} at ({:.3}, {:.3}, {:.3}), chart {}, texel ({}, {}) \
             at ({:.3}, {:.3}, {:.3}): the culled walk stored {}, the kept walk {}",
            self.light,
            self.light_origin.x,
            self.light_origin.y,
            self.light_origin.z,
            self.chart,
            self.texel.0,
            self.texel.1,
            self.world.x,
            self.world.y,
            self.world.z,
            value(self.culled),
            value(self.kept),
        )
    }
}

/// Where a mismatch sorts: (light position, chart, atlas texel index).
type MismatchKey = (usize, usize, u32);

/// The first mismatch by (light, chart, texel index), whatever order the
/// workers find them in, so the error names the same texel at any worker
/// count.
#[derive(Debug, Default)]
pub(crate) struct ReachMismatchSlot {
    first: Mutex<Option<(MismatchKey, ReachMismatch)>>,
}

impl ReachMismatchSlot {
    fn record(&self, key: MismatchKey, mismatch: ReachMismatch) {
        let mut first = self
            .first
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if first.as_ref().is_none_or(|(held, _)| key < *held) {
            *first = Some((key, mismatch));
        }
    }

    pub(crate) fn take(&self) -> Option<ReachMismatch> {
        self.first
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
            .map(|(_, mismatch)| mismatch)
    }
}

/// Verify mode: compare a culled walk's records with the kept walk's, bit
/// for bit, and record the first difference. Returns whether they differ.
pub(super) fn check_rewalk(
    walk: &ReachWalk<'_>,
    light_origin: DVec3,
    atlas: &SharedAtlas<'_>,
    face_idx: usize,
    culled: &[ChartTexel],
    kept: &[ChartTexel],
) -> bool {
    let same = |a: &ChartTexel, b: &ChartTexel| {
        a.local == b.local && a.raw_visibility.to_bits() == b.raw_visibility.to_bits()
    };
    let differs = (0..culled.len().max(kept.len()))
        .find(|&i| !matches!((culled.get(i), kept.get(i)), (Some(a), Some(b)) if same(a, b)));
    let Some(at) = differs else {
        return false;
    };
    // Both walks visit texels in one order and record the same reached set,
    // so a difference at `at` names one texel; take the lower index.
    let local = match (culled.get(at), kept.get(at)) {
        (Some(a), Some(b)) => a.local.min(b.local),
        (Some(a), None) | (None, Some(a)) => a.local,
        (None, None) => return false,
    };
    let find = |records: &[ChartTexel]| {
        records
            .iter()
            .find(|texel| texel.local == local)
            .map(|texel| texel.raw_visibility)
    };
    let chart = &atlas.charts[face_idx];
    let (width, _) = chart_interior_dims(chart);
    let (tx, ty) = (local as i32 % width, local as i32 / width);
    walk.mismatch.record(
        (walk.light, face_idx, local),
        ReachMismatch {
            light: walk.light,
            light_origin,
            chart: face_idx,
            texel: (tx, ty),
            world: chart_texel_world_position(chart, tx, ty),
            culled: find(culled),
            kept: find(kept),
        },
    );
    true
}
