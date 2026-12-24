// How steep the ground gets between any two regions at best, built once at load,
// so a route to somewhere a character cannot get is refused without a search.
// See: context/lib/build_pipeline.md §Navigation bake (Slopes in routes)

/// Regions merged in order of steepness. Two regions first share a tree at the
/// steepest ground the easiest way between them has to cross. Joining the
/// smaller tree under the larger keeps every climb to a root logarithmic.
#[derive(Debug, Clone, Default)]
pub(super) struct ClimbTree {
    /// `(parent, steepness in degrees at which it was joined)`. A root is its
    /// own parent.
    joins: Vec<(u32, f32)>,
}

impl ClimbTree {
    /// `neighbours` are the region pairs a route may ever step between: every
    /// portal and mover link, whatever the doors and lifts do. Pairs naming a
    /// region out of range are dropped.
    pub(super) fn build(slope_deg: &[f32], neighbours: impl Iterator<Item = (u32, u32)>) -> Self {
        let mut edges: Vec<(f32, u32, u32)> = neighbours
            .filter_map(|(a, b)| {
                let steepness = slope_deg.get(a as usize)?.max(*slope_deg.get(b as usize)?);
                Some((steepness, a, b))
            })
            .collect();
        edges.sort_by(|a, b| a.0.total_cmp(&b.0));

        let count = slope_deg.len() as u32;
        let mut tree = Self {
            joins: (0..count).map(|region| (region, 0.0)).collect(),
        };
        let mut sizes = vec![1u32; slope_deg.len()];
        for (steepness, a, b) in edges {
            let (a, b) = (tree.root(a, steepness), tree.root(b, steepness));
            if a == b {
                continue;
            }
            let (under, over) = if sizes[a as usize] < sizes[b as usize] {
                (a, b)
            } else {
                (b, a)
            };
            tree.joins[under as usize] = (over, steepness);
            sizes[over as usize] += sizes[under as usize];
        }
        tree
    }

    /// Whether some way from `a` to `b` crosses nothing steeper than
    /// `steepest_deg`, both ends included.
    pub(super) fn connects(&self, a: usize, b: usize, steepest_deg: f32) -> bool {
        a == b || self.root(a as u32, steepest_deg) == self.root(b as u32, steepest_deg)
    }

    fn root(&self, mut region: u32, steepest_deg: f32) -> u32 {
        loop {
            let (parent, steepness) = self.joins[region as usize];
            if parent == region || steepness > steepest_deg {
                return region;
            }
            region = parent;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer by flooding from `a` over regions no steeper than `limit`.
    fn floods_to(slopes: &[f32], pairs: &[(u32, u32)], a: usize, b: usize, limit: f32) -> bool {
        if a == b {
            return true;
        }
        let mut seen = vec![false; slopes.len()];
        let mut open = vec![a];
        while let Some(region) = open.pop() {
            if slopes[region] > limit || std::mem::replace(&mut seen[region], true) {
                continue;
            }
            for &(from, to) in pairs {
                if from as usize == region {
                    open.push(to as usize);
                } else if to as usize == region {
                    open.push(from as usize);
                }
            }
        }
        seen[b]
    }

    #[test]
    fn agrees_with_a_flood_on_random_graphs_at_every_steepness() {
        let mut state = 7u64;
        let mut below = |n: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize % n
        };
        for _ in 0..60 {
            let regions = 2 + below(24);
            let slopes: Vec<f32> = (0..regions).map(|_| 10.0 * below(7) as f32).collect();
            let pairs: Vec<(u32, u32)> = (0..below(2 * regions))
                .map(|_| (below(regions) as u32, below(regions) as u32))
                .collect();
            let tree = ClimbTree::build(&slopes, pairs.iter().copied());
            for limit in [-1.0, 0.0, 15.0, 30.0, 45.0, f32::INFINITY] {
                for a in 0..regions {
                    for b in 0..regions {
                        assert_eq!(
                            tree.connects(a, b, limit),
                            floods_to(&slopes, &pairs, a, b, limit),
                            "{a} to {b} at {limit}: {slopes:?} {pairs:?}"
                        );
                    }
                }
            }
        }
    }

    // A corrupt section may name a region that is not there.
    #[test]
    fn a_pair_out_of_range_joins_nothing() {
        let tree = ClimbTree::build(&[0.0, 0.0], [(0, 9), (7, 1)].into_iter());
        assert!(!tree.connects(0, 1, f32::INFINITY));
    }
}
