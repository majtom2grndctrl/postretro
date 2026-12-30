// The collapse pass: after the exterior flood and before runtime cells, it
// undoes occluder-tier splits whose two sides see each other.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::HashSet;
use std::fmt;

use glam::DVec3;

use crate::map_data::MapStreamingHintRegion;
use crate::partition::brush_bsp::REGION_CLASSIFICATION_EPSILON;
use crate::partition::occluder_classify::OpenSpace;
use crate::partition::{
    Aabb, BspChild, BspTree, CAP_AXES, OccluderTier, RegionKey, SeamBrush, SeamCuts, TierLeaf,
    find_leaf_for_point,
};

mod guards;
mod seeds;

pub(crate) use guards::DoorPlanes;
use guards::{doors_reached, hinted_splits, seam_ends_in, split_planes};
use seeds::{Draws, Seed, lowest_ranked, open_seed, plane_bytes, seed};
pub(crate) use seeds::{Sample, merged_samples};

/// A split is undone when at least this share of its sampled point pairs see
/// each other. Compared in integers, so a share exactly at it is exact.
pub(crate) const COLLAPSE_MIN_SEEN_SHARE: Share = Share { seen: 9, of: 10 };

/// Points each open full-tree leaf draws in its own space.
pub(crate) const COLLAPSE_SAMPLES_PER_LEAF: usize = 12;

/// Draws an open full-tree leaf's sampler makes before it stops short of
/// `COLLAPSE_SAMPLES_PER_LEAF`.
pub(crate) const COLLAPSE_SAMPLE_TRIES: usize = 400;

/// Share of an open full-tree leaf's box, on each side of each axis, the
/// sampler keeps clear of, so a sample does not sit on the box's faces,
/// where its leaf is decided by plane order.
pub(crate) const COLLAPSE_SAMPLE_INSET: f64 = 0.02;

/// Samples a side keeps of its open full-tree leaves' draws, so a side
/// merged up a deep run of splits carries a bounded set rather than every
/// descendant's. It keeps the lowest-ranked, each draw weighted by its
/// leaf's estimated volume shared among the leaf's draws, so the kept set
/// spreads over the side's open space by volume and depends only on which
/// open leaves the side holds: never on how the tier grouped them, nor on
/// the order the tree merged them in.
pub(crate) const COLLAPSE_MERGED_SAMPLES: usize = 48;

/// Point pairs a split's test draws, with replacement, one point from each
/// side.
pub(crate) const COLLAPSE_PAIRS: u32 = 64;

/// A share as `seen` of every `of`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Share {
    pub(crate) seen: u32,
    pub(crate) of: u32,
}

impl Share {
    /// True when `seen` of `pairs` is at least this share.
    pub(crate) fn met_by(self, seen: u32, pairs: u32) -> bool {
        u64::from(seen) * u64::from(self.of) >= u64::from(self.seen) * u64::from(pairs)
    }
}

impl fmt::Display for Share {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.seen, self.of)
    }
}

/// The pass's verdict on a split whose sides are both whole tier leaves,
/// `seen` of `pairs` sampled pairs seeing each other.
pub(crate) fn sees_enough(seen: u32, pairs: u32) -> bool {
    COLLAPSE_MIN_SEEN_SHARE.met_by(seen, pairs)
}

/// How the pass judged one split, in the order its guards read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Kept: the split is on a plane of a door an open leaf of either side
    /// reaches.
    Door,
    /// Kept: a `stream_split_volume` matches a runtime portal on the split
    /// before the pass.
    Hint,
    /// Kept: the two sides' open space together is wider than the pitch.
    Wide,
    /// Undone: a side has no open space, so it folds into its sibling.
    Fold,
    /// Kept: undone, a level seam's cell would run on past its brush.
    Seam,
    /// Undone: this many of `COLLAPSE_PAIRS` sampled pairs saw each other.
    Seen(u32),
    /// Kept: only this many of `COLLAPSE_PAIRS` sampled pairs saw each other.
    Hidden(u32),
}

impl Verdict {
    fn undoes(self) -> bool {
        matches!(self, Verdict::Fold | Verdict::Seen(_))
    }
}

/// The pass's verdict on each split it judged, by full-tree node, and how
/// many open full-tree leaves the draws kept no sample of.
#[derive(Debug, Default)]
pub(crate) struct CollapseRecord {
    pub(crate) verdicts: Vec<(usize, Verdict)>,
    pub(crate) sampled_at_centroids: usize,
    /// Each judged split by what it judged, in `verdicts`' order.
    #[cfg(test)]
    pub(crate) judged: Vec<JudgedSplit>,
    /// Each original tier leaf's open keys and samples, in rank order.
    #[cfg(test)]
    pub(crate) leaf_samples: Vec<(Vec<RegionKey>, Vec<DVec3>)>,
}

/// A judged split as the pass saw it: its plane, each side's open keys, its
/// verdict, and when undone, the merged side's open bounds and samples.
#[cfg(test)]
#[derive(Debug, Clone)]
pub(crate) struct JudgedSplit {
    pub(crate) plane: [u8; 32],
    pub(crate) front: Vec<RegionKey>,
    pub(crate) back: Vec<RegionKey>,
    pub(crate) verdict: Verdict,
    pub(crate) merged: Option<(Aabb, Vec<DVec3>)>,
}

impl CollapseRecord {
    fn count(&self, pick: impl Fn(Verdict) -> bool) -> usize {
        self.verdicts.iter().filter(|(_, v)| pick(*v)).count()
    }
}

/// Undo each occluder-tier split whose two sides are whole tier leaves and
/// see each other, bottom-up, so a merge makes its parent's sides whole in
/// turn. A split is kept when it is on a plane of one of `doors` that an
/// open leaf of either side reaches, when one of `split_hints` matches a
/// runtime portal on it before the pass (by the match that resolves the
/// hint), or when the two sides' open space together spans more than
/// `pitch_m` on a horizontal axis. Otherwise a side with no open space folds
/// into its sibling. Two open sides stay when a brush of `seams` would cut the
/// region they make together, so a seam's cells end where its brushes do
/// though both sides see each other, and are otherwise undone when at least
/// `COLLAPSE_MIN_SEEN_SHARE` of sampled point pairs between them see each
/// other through the full tree. A merged leaf is the split's own convex
/// region. Every input to a split's verdict reads its sides' own open
/// full-tree leaves on the region-key grid, never the void-spanning tier
/// regions, so a split whose sides hold the same open leaves gets the same
/// verdict and samples whatever a brush elsewhere, one that grows the
/// world's bounds, brush or side order, or a second compile does. Whether
/// the partition gives a room the same splits is the partition's own
/// matter: its splitter scores planes over regions that reach other rooms.
/// Logs what it undid at info.
pub(crate) fn collapse(
    tree: &BspTree,
    tier: OccluderTier,
    exterior: &HashSet<usize>,
    doors: &[DoorPlanes],
    seams: &[SeamBrush],
    split_hints: &[MapStreamingHintRegion],
    pitch_m: f64,
) -> OccluderTier {
    let leaves_before = tier.leaves.len();
    let (tier, record) =
        collapse_recorded(tree, tier, exterior, doors, seams, split_hints, pitch_m);
    log_collapse(&record, leaves_before, tier.leaves.len());
    tier
}

/// [`collapse`] with its verdicts, and no log.
pub(crate) fn collapse_recorded(
    tree: &BspTree,
    tier: OccluderTier,
    exterior: &HashSet<usize>,
    doors: &[DoorPlanes],
    seams: &[SeamBrush],
    split_hints: &[MapStreamingHintRegion],
    pitch_m: f64,
) -> (OccluderTier, CollapseRecord) {
    if tree.nodes.is_empty() {
        return (tier, CollapseRecord::default());
    }
    let hinted = hinted_splits(tree, &tier, exterior, split_hints);
    let mut pass = Pass::new(tree, &tier, exterior, doors, seams, pitch_m);
    pass.hinted = hinted;
    if let Some(whole) = pass.process(&BspChild::Node(0)) {
        pass.out.push(whole.leaf);
    }
    let Pass {
        node_is_tier,
        out: mut leaves,
        record,
        ..
    } = pass;
    leaves.sort_by_key(|leaf| leaf.leaf_range.start);
    let mut leaf_tier_leaf = vec![usize::MAX; tree.leaves.len()];
    for (index, leaf) in leaves.iter().enumerate() {
        for full_leaf in leaf.leaf_range.clone() {
            leaf_tier_leaf[full_leaf] = index;
        }
    }
    debug_assert!(
        leaf_tier_leaf.iter().all(|&index| index != usize::MAX),
        "every full-tree leaf lies under exactly one occluder-tier leaf"
    );
    let collapsed = OccluderTier {
        node_is_tier,
        leaves,
        leaf_tier_leaf,
        regions: tier.regions,
    };
    (collapsed, record)
}

/// The kept counts cover judged splits only: a split with a kept split
/// beneath it has a side that is not a whole tier leaf, so the pass never
/// judges it and no verdict counts it, a door-plane split among them.
fn log_collapse(record: &CollapseRecord, leaves_before: usize, leaves_after: usize) {
    log::info!(
        "[Compiler] Collapse: {} occluder-tier splits undone ({} folding in a side with no open \
         space); of the judged splits, kept {} on door planes, {} under split hints, {} wider than the pitch, {} at a level \
         seam's ends, {} seen in under \
         {COLLAPSE_MIN_SEEN_SHARE} of {COLLAPSE_PAIRS} sampled pairs; occluder-tier leaves {} -> \
         {}; {COLLAPSE_SAMPLES_PER_LEAF} samples an open leaf from {COLLAPSE_SAMPLE_TRIES} \
         tries, inset {COLLAPSE_SAMPLE_INSET} ({} open leaves sampled at their centroids), \
         {COLLAPSE_MERGED_SAMPLES} kept a side by volume-weighted rank",
        record.count(Verdict::undoes),
        record.count(|v| v == Verdict::Fold),
        record.count(|v| v == Verdict::Door),
        record.count(|v| v == Verdict::Hint),
        record.count(|v| v == Verdict::Wide),
        record.count(|v| v == Verdict::Seam),
        record.count(|v| matches!(v, Verdict::Hidden(_))),
        leaves_before,
        leaves_after,
        record.sampled_at_centroids,
    );
}

/// One side of a split as the pass carries it upward: a whole tier leaf,
/// original or merged, the sorted region keys of its open full-tree leaves,
/// its seed, its samples in rank order, the bounds of its open space on the
/// region-key grid (invalid when it has none), and the doors its open leaves
/// reach, by index into the pass's doors, sorted. Everything but the leaf is
/// a function of the side's own open full-tree leaves, so two trees that
/// reach the same side by different merges carry the same seed, samples and
/// doors.
struct Side {
    leaf: TierLeaf,
    open_keys: Vec<RegionKey>,
    seed: Seed,
    samples: Vec<Sample>,
    open: Aabb,
    doors: Vec<usize>,
}

impl Side {
    fn has_open_space(&self) -> bool {
        self.open.is_valid()
    }
}

/// A tier leaf's samples in rank order and the bounds of its open space.
pub(crate) struct LeafSamples {
    pub(crate) samples: Vec<Sample>,
    pub(crate) open: Aabb,
    /// Open full-tree leaves whose draws kept none, each sampled at its
    /// vertex centroid instead.
    pub(crate) at_centroids: usize,
}

/// One open full-tree leaf's draws, ranked.
struct LeafDraws {
    samples: Vec<Sample>,
    at_centroid: bool,
}

struct Pass<'a> {
    tree: &'a BspTree,
    tier: &'a OccluderTier,
    /// Per full-tree leaf: neither solid nor exterior.
    open: Vec<bool>,
    doors: &'a [DoorPlanes],
    /// `None` on a map with no seamless seam.
    seams: Option<SeamCuts<'a>>,
    pitch_m: f64,
    /// Per full-tree node and leaf: the tier leaf whose sub-tree it roots.
    node_roots: Vec<Option<usize>>,
    leaf_roots: Vec<Option<usize>>,
    node_is_tier: Vec<bool>,
    /// The tier nodes a split hint matches a portal on before the pass.
    hinted: HashSet<usize>,
    /// Tier leaves final in the collapsed tier, in no order.
    out: Vec<TierLeaf>,
    record: CollapseRecord,
}

impl<'a> Pass<'a> {
    fn new(
        tree: &'a BspTree,
        tier: &'a OccluderTier,
        exterior: &'a HashSet<usize>,
        doors: &'a [DoorPlanes],
        seams: &'a [SeamBrush],
        pitch_m: f64,
    ) -> Self {
        let open = (0..tree.leaves.len())
            .map(|leaf| !exterior.contains(&leaf) && !tree.leaves[leaf].is_solid)
            .collect();
        let mut node_roots = vec![None; tree.nodes.len()];
        let mut leaf_roots = vec![None; tree.leaves.len()];
        for (index, leaf) in tier.leaves.iter().enumerate() {
            match leaf.subtree {
                BspChild::Node(node) => node_roots[node] = Some(index),
                BspChild::Leaf(full_leaf) => leaf_roots[full_leaf] = Some(index),
            }
        }
        Self {
            tree,
            tier,
            open,
            doors,
            seams: (!seams.is_empty())
                .then(|| SeamCuts::new(seams, OpenSpace::new(tree, exterior))),
            pitch_m,
            node_roots,
            leaf_roots,
            node_is_tier: tier.node_is_tier.clone(),
            hinted: HashSet::new(),
            out: Vec::new(),
            record: CollapseRecord::default(),
        }
    }

    /// The whole tier leaf `child` stands for, original or merged, or `None`
    /// when a split beneath it stays: whatever is whole under it is then
    /// final.
    fn process(&mut self, child: &BspChild) -> Option<Side> {
        let root = match *child {
            BspChild::Node(node) => self.node_roots[node],
            BspChild::Leaf(leaf) => self.leaf_roots[leaf],
        };
        if let Some(index) = root {
            return Some(self.side_of_tier_leaf(index));
        }
        let BspChild::Node(node) = *child else {
            unreachable!("every full-tree leaf lies under an occluder-tier leaf");
        };
        debug_assert!(
            self.node_is_tier[node],
            "only tier nodes lie above tier leaves"
        );
        let (front, back) = {
            let entry = &self.tree.nodes[node];
            (entry.front.clone(), entry.back.clone())
        };
        let front = self.process(&front);
        let back = self.process(&back);
        match (front, back) {
            (Some(front), Some(back)) => {
                let verdict = self.judge(node, &front, &back);
                self.record.verdicts.push((node, verdict));
                #[cfg(test)]
                let judged = JudgedSplit {
                    plane: {
                        let entry = &self.tree.nodes[node];
                        plane_bytes((entry.plane_normal, entry.plane_distance))
                    },
                    front: front.open_keys.clone(),
                    back: back.open_keys.clone(),
                    verdict,
                    merged: None,
                };
                if verdict.undoes() {
                    self.node_is_tier[node] = false;
                    let merged = self.merge(node, front, back);
                    #[cfg(test)]
                    self.record.judged.push(JudgedSplit {
                        merged: Some((
                            merged.open.clone(),
                            merged.samples.iter().map(|s| s.point).collect(),
                        )),
                        ..judged
                    });
                    Some(merged)
                } else {
                    #[cfg(test)]
                    self.record.judged.push(judged);
                    self.out.push(front.leaf);
                    self.out.push(back.leaf);
                    None
                }
            }
            (front, back) => {
                self.out
                    .extend([front, back].into_iter().flatten().map(|side| side.leaf));
                None
            }
        }
    }

    /// The door guard, then the hint guard, then the pitch bound, then the
    /// fold rule, then the seam guard, then the share of sampled pairs that see
    /// each other.
    /// Folding reads after the guards, so a door edge plane with a solid jamb
    /// on one side stays: the other side's open leaves reach the door. A
    /// hinted split never meets the fold rule: its matched portal joins two
    /// interior cells, so both sides have open space.
    fn judge(&self, node: usize, front: &Side, back: &Side) -> Verdict {
        let entry = &self.tree.nodes[node];
        let plane = (entry.plane_normal, entry.plane_distance);
        if front
            .doors
            .iter()
            .chain(&back.doors)
            .any(|&door| self.doors[door].on_plane(plane))
        {
            return Verdict::Door;
        }
        if self.hinted.contains(&node) {
            return Verdict::Hint;
        }
        let mut open = front.open.clone();
        open.expand_aabb(&back.open);
        if open.is_valid()
            && CAP_AXES.into_iter().any(|axis| {
                open.max[axis] - open.min[axis] > self.pitch_m + REGION_CLASSIFICATION_EPSILON
            })
        {
            return Verdict::Wide;
        }
        if !front.has_open_space() || !back.has_open_space() {
            return Verdict::Fold;
        }
        if self
            .seams
            .as_ref()
            .is_some_and(|seams| seam_ends_in(seams, &front.leaf, &back.leaf))
        {
            return Verdict::Seam;
        }
        let seen = self.seen_pairs(plane, front, back);
        if sees_enough(seen, COLLAPSE_PAIRS) {
            Verdict::Seen(seen)
        } else {
            Verdict::Hidden(seen)
        }
    }

    /// How many of `COLLAPSE_PAIRS` pairs, one sample from each side drawn
    /// with replacement, see each other: their segment crosses only open
    /// full-tree leaves.
    fn seen_pairs(&self, plane: (DVec3, f64), front: &Side, back: &Side) -> u32 {
        debug_assert!(!front.samples.is_empty() && !back.samples.is_empty());
        let mut draws = Draws::new(&seed(
            "pair",
            &[&plane_bytes(plane), &front.seed, &back.seed],
        ));
        let mut seen = 0;
        for _ in 0..COLLAPSE_PAIRS {
            let a = front.samples[draws.below(front.samples.len())].point;
            let b = back.samples[draws.below(back.samples.len())].point;
            if self.clear(&BspChild::Node(0), a, b) {
                seen += 1;
            }
        }
        seen
    }

    /// True when the segment `a`–`b` crosses only open leaves under `child`.
    fn clear(&self, child: &BspChild, a: DVec3, b: DVec3) -> bool {
        match *child {
            BspChild::Leaf(leaf) => self.open[leaf],
            BspChild::Node(node) => {
                let entry = &self.tree.nodes[node];
                let da = a.dot(entry.plane_normal) - entry.plane_distance;
                let db = b.dot(entry.plane_normal) - entry.plane_distance;
                if da >= 0.0 && db >= 0.0 {
                    self.clear(&entry.front, a, b)
                } else if da < 0.0 && db < 0.0 {
                    self.clear(&entry.back, a, b)
                } else {
                    let mid = a + (b - a) * (da / (da - db));
                    let (near, far) = if da >= 0.0 {
                        (&entry.front, &entry.back)
                    } else {
                        (&entry.back, &entry.front)
                    };
                    self.clear(near, a, mid) && self.clear(far, mid, b)
                }
            }
        }
    }

    fn side_of_tier_leaf(&mut self, index: usize) -> Side {
        let leaf = self.tier.leaves[index].clone();
        let open_keys = self.open_keys(index);
        let seed = open_seed(&open_keys);
        let samples = self.sample(index);
        self.record.sampled_at_centroids += samples.at_centroids;
        let mut doors: Vec<usize> = self
            .open_leaves(index)
            .flat_map(|full_leaf| {
                doors_reached(self.doors, self.tier.regions.quantised_bounds(full_leaf))
            })
            .collect();
        doors.sort_unstable();
        doors.dedup();
        #[cfg(test)]
        self.record.leaf_samples.push((
            open_keys.clone(),
            samples.samples.iter().map(|s| s.point).collect(),
        ));
        Side {
            leaf,
            open_keys,
            seed,
            samples: samples.samples,
            open: samples.open,
            doors,
        }
    }

    /// Tier leaf `index`'s open full-tree leaves.
    fn open_leaves(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        self.tier.leaves[index]
            .leaf_range
            .clone()
            .filter(|&leaf| self.open[leaf])
    }

    /// The sorted region keys of tier leaf `index`'s open full-tree leaves.
    fn open_keys(&self, index: usize) -> Vec<RegionKey> {
        let mut keys: Vec<RegionKey> = self
            .open_leaves(index)
            .map(|leaf| self.tier.regions.key(leaf))
            .collect();
        keys.sort_unstable();
        keys
    }

    /// Tier leaf `index`'s samples: the lowest-ranked
    /// `COLLAPSE_MERGED_SAMPLES` of its open full-tree leaves' draws, and the
    /// bounds of its open space, the union of those leaves' boxes on the
    /// region-key grid. A merge keeps the lowest-ranked of its two sides'
    /// samples, so a side holds the samples a tier leaf with the same open
    /// leaves would, whatever tier leaves the partition grouped them into.
    fn sample(&self, index: usize) -> LeafSamples {
        let mut open = Aabb::empty();
        let mut samples = Vec::new();
        let mut at_centroids = 0;
        for leaf in self.open_leaves(index) {
            let bounds = self.tier.regions.quantised_bounds(leaf);
            if bounds.is_valid() {
                open.expand_aabb(bounds);
            }
            let draws = self.leaf_draws(leaf);
            at_centroids += usize::from(draws.at_centroid);
            samples.extend(draws.samples);
        }
        LeafSamples {
            samples: lowest_ranked(samples),
            open,
            at_centroids,
        }
    }

    /// Up to `COLLAPSE_SAMPLES_PER_LEAF` points uniform over open full-tree
    /// leaf `leaf`'s box on the region-key grid, inset `COLLAPSE_SAMPLE_INSET`
    /// a side, each kept when it locates to `leaf`, drawn from the leaf's own
    /// key, so equal keys give bit-equal points however the leaf was clipped.
    /// The draws share the leaf's volume, estimated as the box's volume times
    /// the share of tries kept, as their weight, so a side's kept samples
    /// spread over its open space by volume rather than by leaf count. When
    /// the draws keep none, the leaf takes its vertex centroid, at the weight
    /// of one kept try in `COLLAPSE_SAMPLE_TRIES`: a leaf with open space
    /// always offers a sample.
    fn leaf_draws(&self, leaf: usize) -> LeafDraws {
        let bounds = self.tier.regions.quantised_bounds(leaf);
        let mut points = Vec::new();
        let mut tries = 0;
        let mut box_volume = 0.0;
        if bounds.is_valid() {
            let extent = bounds.max - bounds.min;
            box_volume = extent.x * extent.y * extent.z;
            let mut draws = Draws::new(&open_seed(&[self.tier.regions.key(leaf)]));
            while tries < COLLAPSE_SAMPLE_TRIES && points.len() < COLLAPSE_SAMPLES_PER_LEAF {
                tries += 1;
                let u = DVec3::new(draws.unit(), draws.unit(), draws.unit());
                let point = bounds.min
                    + extent * (u * (1.0 - 2.0 * COLLAPSE_SAMPLE_INSET) + COLLAPSE_SAMPLE_INSET);
                if find_leaf_for_point(self.tree, point) == leaf {
                    points.push(point);
                }
            }
        }
        let at_centroid = points.is_empty();
        let volume = if at_centroid {
            points.push(self.tier.regions.centroid(leaf));
            box_volume / COLLAPSE_SAMPLE_TRIES as f64
        } else {
            box_volume * points.len() as f64 / tries as f64
        };
        let weight = volume / points.len() as f64;
        LeafDraws {
            samples: points
                .into_iter()
                .map(|point| Sample::new(point, weight))
                .collect(),
            at_centroid,
        }
    }

    /// The split's own region as one tier leaf: a child's defining planes
    /// are its parent's plus one, and its full-tree leaves run front then
    /// back, so the two ranges join.
    fn merge(&self, node: usize, front: Side, back: Side) -> Side {
        let mut open_keys = front.open_keys;
        open_keys.extend(back.open_keys);
        open_keys.sort_unstable();
        let seed = open_seed(&open_keys);
        let samples = merged_samples(front.samples, back.samples);
        let defining_planes = split_planes(&front.leaf, &back.leaf).to_vec();
        debug_assert_eq!(
            front.leaf.leaf_range.end, back.leaf.leaf_range.start,
            "the front side's full-tree leaves precede the back side's"
        );
        let mut bounds = front.leaf.bounds;
        bounds.expand_aabb(&back.leaf.bounds);
        let mut open = front.open;
        open.expand_aabb(&back.open);
        let mut doors = front.doors;
        doors.extend(back.doors);
        doors.sort_unstable();
        doors.dedup();
        Side {
            leaf: TierLeaf {
                subtree: BspChild::Node(node),
                leaf_range: front.leaf.leaf_range.start..back.leaf.leaf_range.end,
                defining_planes,
                bounds,
            },
            open_keys,
            seed,
            samples,
            open,
            doors,
        }
    }
}

/// Tier leaf `index`'s samples, as the pass draws them.
#[cfg(test)]
pub(crate) fn tier_leaf_samples(
    tree: &BspTree,
    tier: &OccluderTier,
    exterior: &HashSet<usize>,
    index: usize,
) -> LeafSamples {
    Pass::new(tree, tier, exterior, &[], &[], f64::INFINITY).sample(index)
}
