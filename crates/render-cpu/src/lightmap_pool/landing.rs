// Placed pairs until the batch carrying their texels lands: what a drain reports as installed and evicted, and when.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use std::collections::VecDeque;

/// What landed since the last report. An installed block may also be
/// evicted: it left the targets while its batch was out. Apply `installed`
/// first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LandedPairs {
    pub installed: Vec<u32>,
    pub evicted: Vec<u32>,
}

#[derive(Debug, Default)]
struct OutBatch {
    installs: Vec<u32>,
    /// Blocks of `installs` evicted since the batch was asked for.
    evictions: Vec<u32>,
}

/// The batches out, oldest first, each with the pairs it installs.
///
/// The model places a pair, and may evict it, as a drain plans; the pair is
/// sampleable only once its batch lands. This holds the report of both to
/// that landing, so a controller hears each pair installed, then evicted,
/// once each. The renderer and every harness that stands in for it share it.
#[derive(Debug, Default)]
pub struct PairLandings {
    out: VecDeque<OutBatch>,
    report: LandedPairs,
}

impl PairLandings {
    /// A drain's batch went out: it installs `placed`, and the drain evicted
    /// `evicted`. An evicted block whose own install is still out is
    /// reported when that lands; any other is reported now. Work: the
    /// evictions times the pairs out, both bounded by the permits.
    pub fn request(&mut self, placed: &[u32], evicted: impl IntoIterator<Item = u32>) {
        for block in evicted {
            let holder = self
                .out
                .iter_mut()
                .rev()
                .find(|batch| batch.installs.contains(&block));
            match holder {
                Some(batch) => batch.evictions.push(block),
                None => self.report.evicted.push(block),
            }
        }
        self.out.push_back(OutBatch {
            installs: placed.to_vec(),
            evictions: Vec::new(),
        });
    }

    /// The oldest batch out landed.
    pub fn land(&mut self) {
        let Some(batch) = self.out.pop_front() else {
            debug_assert!(false, "a batch landed that was never asked for");
            return;
        };
        self.report.installed.extend(batch.installs);
        self.report.evicted.extend(batch.evictions);
    }

    pub fn has_out(&self) -> bool {
        !self.out.is_empty()
    }

    /// What landed since the last take, sorted. A failed drain takes
    /// nothing, so its landings ride the next outcome.
    pub fn take_report(&mut self) -> LandedPairs {
        let mut report = std::mem::take(&mut self.report);
        report.installed.sort_unstable();
        report.evicted.sort_unstable();
        report
    }

    /// A new controller took over: the batches out still land, in order, but
    /// report nothing to it.
    pub fn forget(&mut self) {
        for batch in &mut self.out {
            *batch = OutBatch::default();
        }
        self.report = LandedPairs::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_is_reported_in_the_landing_of_its_own_batch() {
        let mut landings = PairLandings::default();
        landings.request(&[7, 3], [9]);
        landings.request(&[5], []);
        let now = landings.take_report();
        assert_eq!((now.installed, now.evicted), (vec![], vec![9]));
        landings.land();
        assert_eq!(landings.take_report().installed, vec![3, 7]);
        assert!(landings.has_out());
        landings.land();
        assert_eq!(landings.take_report().installed, vec![5]);
        assert!(!landings.has_out());
    }

    // P21: evicted while its batch is out, a block is installed, then freed,
    // each once, in the landing that makes it real.
    #[test]
    fn an_eviction_of_a_pair_still_out_waits_for_its_landing() {
        let mut landings = PairLandings::default();
        landings.request(&[4], []);
        landings.request(&[6], [4, 8]);
        assert_eq!(landings.take_report().evicted, vec![8]);
        landings.land();
        let landed = landings.take_report();
        assert_eq!((landed.installed, landed.evicted), (vec![4], vec![4]));
        landings.land();
        let landed = landings.take_report();
        assert_eq!((landed.installed, landed.evicted), (vec![6], vec![]));
    }

    // P35: an old controller's batches land and reach no one.
    #[test]
    fn a_forgotten_batch_lands_in_order_and_reports_nothing() {
        let mut landings = PairLandings::default();
        landings.request(&[1], []);
        landings.forget();
        landings.request(&[2], []);
        landings.land();
        assert_eq!(landings.take_report(), LandedPairs::default());
        landings.land();
        assert_eq!(landings.take_report().installed, vec![2]);
    }
}
