//! An installed cluster's probes kept as runs of consecutive dense indices,
//! so eviction releases and zeroes them a run at a time.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::InstalledProbe;

/// A cluster's probes, ascending by dense index, as runs of consecutive
/// indices with each probe's id-34 moment pair beside it in the same order.
/// Every probe holds one word reference, as its patch did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct InstalledProbes {
    /// `(start, len)`: `len` consecutive dense indices from `start`,
    /// ascending by start. A probe a chunk names twice starts a run of its
    /// own beside its first.
    runs: Vec<(u32, u32)>,
    /// `(mean_distance, mean_sq_distance)` for every probe, run after run.
    moments: Vec<(u16, u16)>,
}

impl InstalledProbes {
    /// The chunk's patches in any order. Canonical chunks name their probes
    /// ascending, so the sort is a check.
    pub(super) fn from_probes(mut probes: Vec<InstalledProbe>) -> Self {
        if !probes.is_sorted_by_key(|probe| probe.dense) {
            probes.sort_by_key(|probe| probe.dense);
        }
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for probe in &probes {
            match runs.last_mut() {
                Some((start, len)) if start.checked_add(*len) == Some(probe.dense) => *len += 1,
                _ => runs.push((probe.dense, 1)),
            }
        }
        Self {
            runs,
            moments: probes
                .iter()
                .map(|probe| (probe.mean_distance, probe.mean_sq_distance))
                .collect(),
        }
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.moments.len()
    }

    /// How many runs.
    pub(super) fn run_count(&self) -> usize {
        self.runs.len()
    }

    /// Run `index`'s first dense index and its probes' moment pairs, where
    /// `moment_at` is the moments of every run before it: a cursor that
    /// steps run by run keeps both.
    pub(super) fn run_at(&self, index: usize, moment_at: usize) -> (u32, &[(u16, u16)]) {
        let (start, len) = self.runs[index];
        (start, &self.moments[moment_at..moment_at + len as usize])
    }

    /// Each run's first dense index and its probes' moment pairs.
    #[cfg(test)]
    pub(super) fn runs(&self) -> impl Iterator<Item = (u32, &[(u16, u16)])> + '_ {
        let mut at = 0usize;
        self.runs.iter().map(move |&(start, len)| {
            let moments = &self.moments[at..at + len as usize];
            at += len as usize;
            (start, moments)
        })
    }

    /// Every probe, ascending.
    #[cfg(test)]
    pub(super) fn iter(&self) -> impl Iterator<Item = InstalledProbe> + '_ {
        self.runs().flat_map(|(start, moments)| {
            (start..)
                .zip(moments)
                .map(
                    |(dense, &(mean_distance, mean_sq_distance))| InstalledProbe {
                        dense,
                        mean_distance,
                        mean_sq_distance,
                    },
                )
        })
    }

    /// Every probe's dense index, ascending.
    #[cfg(test)]
    pub(super) fn dense(&self) -> impl Iterator<Item = u32> + '_ {
        self.runs
            .iter()
            .flat_map(|&(start, len)| start..start + len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(dense: u32) -> InstalledProbe {
        InstalledProbe {
            dense,
            mean_distance: dense as u16,
            mean_sq_distance: !(dense as u16),
        }
    }

    // Runs join consecutive indices whatever order the chunk named them in,
    // and each probe keeps its own moment pair; a repeated probe keeps both
    // its references.
    #[test]
    fn probes_become_ascending_runs_with_their_moments() {
        let probes =
            InstalledProbes::from_probes([9, 3, 4, 5, 10, 20, 4].into_iter().map(probe).collect());
        assert_eq!(probes.runs, [(3, 2), (4, 2), (9, 2), (20, 1)]);
        assert_eq!(probes.len(), 7);
        assert_eq!(probes.dense().collect::<Vec<_>>(), [3, 4, 4, 5, 9, 10, 20]);
        for installed in probes.iter() {
            let expected = probe(installed.dense);
            assert_eq!(
                (installed.mean_distance, installed.mean_sq_distance),
                (expected.mean_distance, expected.mean_sq_distance)
            );
        }
        assert!(
            InstalledProbes::from_probes(Vec::new())
                .runs()
                .next()
                .is_none()
        );
    }
}
