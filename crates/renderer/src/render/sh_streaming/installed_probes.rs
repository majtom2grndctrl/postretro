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

    /// Every run: its first dense index and its length.
    pub(super) fn spans(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.runs.iter().copied()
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

/// A placement's probes gathered a run of consecutive dense indices at a
/// time, in the chunk's order. Canonical chunks name probes ascending, so
/// the runs become an [`InstalledProbes`] as they stand; a chunk out of that
/// order is sorted probe by probe, as [`InstalledProbes::from_probes`] does.
#[derive(Debug, Default)]
pub(super) struct ProbeRuns {
    runs: Vec<(u32, u32)>,
    moments: Vec<(u16, u16)>,
    /// Some run began below the probe before it.
    unsorted: bool,
    /// Probes given one at a time (the per-patch reference).
    #[cfg(test)]
    probes: Option<Vec<InstalledProbe>>,
}

impl ProbeRuns {
    pub(super) fn reserve_runs(&mut self, runs: usize) {
        self.runs.reserve(runs);
    }

    /// `len` probes from `start`; their moment pairs come with every
    /// probe's at once ([`Self::set_moments`]).
    pub(super) fn push_run(&mut self, start: u32, len: u32) {
        match self.runs.last_mut() {
            // Consecutive with the last probe: the same run.
            Some((last, last_len)) if last.checked_add(*last_len) == Some(start) => {
                *last_len += len;
            }
            Some(&mut (last, last_len)) => {
                // A run may restart at the last probe (a probe named
                // twice) and stay ascending; one below it may not.
                self.unsorted |= start.checked_add(1) < last.checked_add(last_len);
                self.runs.push((start, len));
            }
            None => self.runs.push((start, len)),
        }
    }

    /// Every probe's moment pair, run after run.
    pub(super) fn set_moments(&mut self, moments: Vec<(u16, u16)>) {
        self.moments = moments;
    }

    /// The moment pairs given, back (a placement begun again).
    pub(super) fn take_moments(self) -> Vec<(u16, u16)> {
        self.moments
    }

    /// Probes given one at a time, sorted at the end (the reference).
    #[cfg(test)]
    pub(super) fn from_probes(probes: Vec<InstalledProbe>) -> Self {
        Self {
            probes: Some(probes),
            ..Self::default()
        }
    }

    /// Every probe's dense index, in the chunk's order.
    pub(super) fn dense(&self) -> impl Iterator<Item = u32> + '_ {
        #[cfg(test)]
        let given = self.probes.iter().flatten().map(|probe| probe.dense);
        #[cfg(not(test))]
        let given = std::iter::empty();
        self.runs
            .iter()
            .flat_map(|&(start, len)| start..start + len)
            .chain(given)
    }

    /// The installed record.
    pub(super) fn into_installed(self) -> InstalledProbes {
        #[cfg(test)]
        if let Some(probes) = self.probes {
            return InstalledProbes::from_probes(probes);
        }
        if !self.unsorted {
            return InstalledProbes {
                runs: self.runs,
                moments: self.moments,
            };
        }
        let mut moments = self.moments.into_iter();
        let probes = self
            .runs
            .iter()
            .flat_map(|&(start, len)| start..start + len)
            .map(|dense| {
                let (mean_distance, mean_sq_distance) =
                    moments.next().expect("a moment pair per probe");
                InstalledProbe {
                    dense,
                    mean_distance,
                    mean_sq_distance,
                }
            })
            .collect();
        InstalledProbes::from_probes(probes)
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

    /// `ProbeRuns` fed `runs` of consecutive probes, in order.
    fn gathered(runs: &[(u32, u32)]) -> InstalledProbes {
        let mut gathered = ProbeRuns::default();
        for &(start, len) in runs {
            gathered.push_run(start, len);
        }
        gathered.set_moments(
            runs.iter()
                .flat_map(|&(start, len)| start..start + len)
                .map(|dense| {
                    let probe = probe(dense);
                    (probe.mean_distance, probe.mean_sq_distance)
                })
                .collect(),
        );
        gathered.into_installed()
    }

    /// What the probes of `runs`, one at a time, make.
    fn one_at_a_time(runs: &[(u32, u32)]) -> InstalledProbes {
        InstalledProbes::from_probes(
            runs.iter()
                .flat_map(|&(start, len)| start..start + len)
                .map(probe)
                .collect(),
        )
    }

    // Gathering a run at a time makes what probe-by-probe sorting makes:
    // runs that join, a probe named twice in order, and runs out of order.
    #[test]
    fn runs_gather_to_what_sorting_each_probe_gives() {
        for runs in [
            &[(3, 2), (5, 3), (9, 1)][..],
            &[(3, 2), (4, 2), (20, 1)],
            &[(9, 2), (3, 3), (4, 1)],
            &[(5, 1), (5, 1)],
            &[],
        ] {
            assert_eq!(gathered(runs), one_at_a_time(runs), "{runs:?}");
        }
        let mut gathered = ProbeRuns::default();
        gathered.push_run(7, 2);
        gathered.push_run(2, 1);
        assert_eq!(gathered.dense().collect::<Vec<_>>(), [7, 8, 2]);
    }
}
