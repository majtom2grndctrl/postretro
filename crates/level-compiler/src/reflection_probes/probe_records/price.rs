// Reflection-probe record pricing: which probes keep records this build, priced against the probe budget before any ray traces.
// See: context/lib/build_pipeline.md §Build Cache (Eviction, Local-edit locality: Reflection-probe locality)
//
// A probe's records cost 4 B per primary ray plus the header, before
// compression. The ceiling is the probe budget less this build's entries
// and its geometry snapshot; summaries, filings and compression are
// headroom.
// Probes in placement order keep records until the ceiling.

use super::record::{HEADER_BYTES, RAY_WORD_BYTES, rays_per_row};
use super::snapshot::TRIANGLE_BYTES;
use crate::cache::human_bytes;
use crate::reflection_probes::STAGE_ID;

/// This build's verdict: how many probes, in placement order, keep records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::reflection_probes) struct RecordAdmission {
    pub(in crate::reflection_probes) admitted: usize,
    pub(in crate::reflection_probes) probes: usize,
    /// One probe's records before compression.
    pub(in crate::reflection_probes) price: u64,
    /// The budget less the build's entries and snapshot.
    pub(in crate::reflection_probes) ceiling: u64,
    pub(in crate::reflection_probes) budget: u64,
}

impl RecordAdmission {
    /// Price `probes` probes of an `interior`-texel tile, whose entries take
    /// `entry_bytes` each, over `triangles` static triangles, against
    /// `budget`.
    pub(in crate::reflection_probes) fn of(
        budget: u64,
        probes: usize,
        interior: u32,
        entry_bytes: u64,
        triangles: usize,
    ) -> Self {
        let price = HEADER_BYTES as u64
            + RAY_WORD_BYTES as u64 * u64::from(rays_per_row(interior)) * u64::from(interior);
        let set_aside = (probes as u64)
            .saturating_mul(entry_bytes)
            .saturating_add((triangles as u64).saturating_mul(TRIANGLE_BYTES as u64));
        let ceiling = budget.saturating_sub(set_aside);
        let admitted = usize::try_from(ceiling / price.max(1))
            .unwrap_or(usize::MAX)
            .min(probes);
        Self {
            admitted,
            probes,
            price,
            ceiling,
            budget,
        }
    }

    /// Whether the probe at `index` in placement order keeps records.
    pub(in crate::reflection_probes) fn admits(&self, index: usize) -> bool {
        index < self.admitted
    }

    /// Probes whose records are priced off.
    pub(in crate::reflection_probes) fn priced_off(&self) -> usize {
        self.probes - self.admitted
    }

    /// The build's one warning when any probe's records are priced off.
    pub(in crate::reflection_probes) fn warn(&self) {
        if self.priced_off() == 0 {
            return;
        }
        log::warn!(
            "[cache] {STAGE_ID}: records priced off for {} of {} probe(s): {} each, past the probe \
             ceiling {} (budget {} less entries and geometry); a light edit re-captures them whole",
            self.priced_off(),
            self.probes,
            human_bytes(self.price),
            human_bytes(self.ceiling),
            human_bytes(self.budget),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_keep_records_in_placement_order_until_the_ceiling() {
        // 126² interior: 63 504 rays, 254 016 B of words plus the header.
        let price = 56 + 4 * 4 * 126 * 126;
        let fits = RecordAdmission::of(10 * price + 300, 4, 126, 50, 2);
        assert_eq!((fits.admitted, fits.priced_off()), (4, 0));
        assert_eq!(fits.price, price);
        let tight = RecordAdmission::of(2 * price + 4 * 50 + 2 * 52, 4, 126, 50, 2);
        assert_eq!((tight.admitted, tight.priced_off()), (2, 2));
        assert!(tight.admits(1) && !tight.admits(2));
        let none = RecordAdmission::of(100, 4, 126, 50, 2);
        assert_eq!(none.admitted, 0);
    }
}
