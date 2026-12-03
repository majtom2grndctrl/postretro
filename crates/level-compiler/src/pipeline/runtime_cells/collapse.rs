// The collapse pass: after the exterior flood and before runtime cells, it
// undoes occluder-tier splits whose two sides see each other.
// See: context/lib/build_pipeline.md §Compiler pipeline

use std::collections::HashSet;
use std::fmt;

use glam::DVec3;

use crate::map_data::MapStreamingHintRegion;
use crate::partition::brush_bsp::REGION_CLASSIFICATION_EPSILON;
use crate::partition::{
    Aabb, BspChild, BspTree, CAP_AXES, OccluderTier, RegionKey, TierLeaf, find_leaf_for_point,
};

mod guards;
mod seeds;

pub(crate) use guards::DoorPlanes;
use guards::hinted_splits;
pub(crate) use seeds::merged_samples;
use seeds::{Draws, Seed, open_seed, plane_bytes, rank_order, seed};

/// A split is undone when at least this share of its sampled point pairs see
/// each other. Compared in integers, so a share exactly at it is exact.
pub(crate) const COLLAPSE_MIN_SEEN_SHARE: Share = Share { seen: 9, of: 10 };

/// Points kept from each tier leaf's open space.
pub(crate) const COLLAPSE_SAMPLES_PER_LEAF: usize = 12;

/// Draws a tier leaf's sampler makes before it stops short of
/// `COLLAPSE_SAMPLES_PER_LEAF`.
pub(crate) const COLLAPSE_SAMPLE_TRIES: usize = 400;

/// Share of the open space's bounds, on each side of each axis, the sampler
/// keeps clear of, so a sample does not sit on the faces that bound the open
/// space, where its leaf is decided by plane order.
pub(crate) const COLLAPSE_SAMPLE_INSET: f64 = 0.02;

/// Samples a merged leaf keeps of its tier leaves' samples, so a leaf merged
/// up a deep run of splits carries a bounded set rather than every
/// descendant's. It keeps the samples ranking lowest by a hash of the point
/// alone, so the kept set depends on which tier leaves merged, never on the
/// order the tree merged them in.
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
    /// Kept: the split is on a door plane, in a region holding the door.
    Door,
    /// Kept: a `stream_split_volume` matches a runtime portal on the split
    /// before the pass.
    Hint,
    /// Kept: the two sides' open space together is wider than the pitch.
    Wide,
    /// Undone: a side has no open space, so it folds into its sibling.
    Fold,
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
/// many tier leaves with open space the draws kept no sample of.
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
/// turn. A split is kept when it is on one of `doors`' planes in a region
/// holding that door, when one of `split_hints` matches a runtime portal on
/// it before the pass (by the match that resolves the hint, so a hint that
/// matches before the pass still matches after), or when the two sides'
/// open space together spans more than `pitch_m` on a horizontal axis.
/// Otherwise a side with no open space
/// folds into its sibling, and two open sides are undone when at least
/// `COLLAPSE_MIN_SEEN_SHARE` of sampled point pairs between them see each
/// other through the full tree. A merged
/// leaf is the split's own convex region. Every input to a split's verdict
/// reads its sides' own full-tree leaves on the region-key grid, never the
/// void-spanning tier regions, so a split whose sides hold the same leaves
/// gets the same verdict and samples whatever a brush elsewhere, one that
/// grows the world's bounds, brush or side order, or a second compile does.
/// Whether the partition gives a room the same splits is the partition's
/// own matter: its splitter scores planes over regions that reach other
/// rooms. Logs what it undid at info.
pub(crate) fn collapse(
    tree: &BspTree,
    tier: OccluderTier,
    exterior: &HashSet<usize>,
    doors: &[DoorPlanes],
    split_hints: &[MapStreamingHintRegion],
    pitch_m: f64,
) -> OccluderTier {
    let leaves_before = tier.leaves.len();
    let (tier, record) = collapse_recorded(tree, tier, exterior, doors, split_hints, pitch_m);
    log_collapse(&record, leaves_before, tier.leaves.len());
    tier
}

/// [`collapse`] with its verdicts, and no log.
pub(crate) fn collapse_recorded(
    tree: &BspTree,
    tier: OccluderTier,
    exterior: &HashSet<usize>,
    doors: &[DoorPlanes],
    split_hints: &[MapStreamingHintRegion],
    pitch_m: f64,
) -> (OccluderTier, CollapseRecord) {
    if tree.nodes.is_empty() {
        return (tier, CollapseRecord::default());
    }
    let hinted = hinted_splits(tree, &tier, exterior, split_hints);
    let mut pass = Pass::new(tree, &tier, exterior, doors, pitch_m);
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
         space); of the judged splits, kept {} on door planes, {} under split hints, {} wider than the pitch, {} seen in under \
         {COLLAPSE_MIN_SEEN_SHARE} of {COLLAPSE_PAIRS} sampled pairs; occluder-tier leaves {} -> \
         {}; {COLLAPSE_SAMPLES_PER_LEAF} samples a leaf from {COLLAPSE_SAMPLE_TRIES} tries, inset \
         {COLLAPSE_SAMPLE_INSET} ({} leaves sampled at sub-leaf centroids), \
         {COLLAPSE_MERGED_SAMPLES} kept on a merge",
        record.count(Verdict::undoes),
        record.count(|v| v == Verdict::Fold),
        record.count(|v| v == Verdict::Door),
        record.count(|v| v == Verdict::Hint),
        record.count(|v| v == Verdict::Wide),
        record.count(|v| matches!(v, Verdict::Hidden(_))),
        leaves_before,
        leaves_after,
        record.sampled_at_centroids,
    );
}

/// One side of a split as the pass carries it upward: a whole tier leaf,
/// original or merged, the sorted region keys of its open full-tree leaves,
/// its seed, its samples in rank order, the bounds of its open space
/// (invalid when it has none), and the bounds of its geometry, open and
/// solid, which the door guard reads. Both bounds are on the region-key grid
/// and skip the exterior, so neither runs through the void to the world box.
/// Everything but the leaf is a function of the side's own full-tree leaves,
/// so two trees that reach the same side by different merges carry the same
/// seed and samples.
struct Side {
    leaf: TierLeaf,
    open_keys: Vec<RegionKey>,
    seed: Seed,
    samples: Vec<DVec3>,
    open: Aabb,
    geometry: Aabb,
}

impl Side {
    fn has_open_space(&self) -> bool {
        self.open.is_valid()
    }
}

/// A tier leaf's samples and the bounds of its open space.
pub(crate) struct LeafSamples {
    pub(crate) points: Vec<DVec3>,
    pub(crate) open: Aabb,
    /// True when rejection sampling kept none and the points are the vertex
    /// centroids of the leaf's open sub-leaves.
    pub(crate) from_centroids: bool,
}

struct Pass<'a> {
    tree: &'a BspTree,
    tier: &'a OccluderTier,
    /// Per full-tree leaf: neither solid nor exterior.
    open: Vec<bool>,
    /// Per full-tree leaf: not exterior.
    inside: Vec<bool>,
    doors: &'a [DoorPlanes],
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
        exterior: &HashSet<usize>,
        doors: &'a [DoorPlanes],
        pitch_m: f64,
    ) -> Self {
        let inside: Vec<bool> = (0..tree.leaves.len())
            .map(|leaf| !exterior.contains(&leaf))
            .collect();
        let open = (0..tree.leaves.len())
            .map(|leaf| inside[leaf] && !tree.leaves[leaf].is_solid)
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
            inside,
            doors,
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
                        merged: Some((merged.open.clone(), merged.samples.clone())),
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
    /// fold rule, then the share of sampled pairs that see each other.
    /// Folding reads after the guards, so a door edge plane with a solid jamb
    /// on one side stays. A hinted split never meets the fold rule: its
    /// matched portal joins two interior cells, so both sides have open
    /// space.
    fn judge(&self, node: usize, front: &Side, back: &Side) -> Verdict {
        let entry = &self.tree.nodes[node];
        let plane = (entry.plane_normal, entry.plane_distance);
        let mut region_bounds = front.geometry.clone();
        region_bounds.expand_aabb(&back.geometry);
        if self
            .doors
            .iter()
            .any(|door| door.splits(plane, &region_bounds))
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
            let a = front.samples[draws.below(front.samples.len())];
            let b = back.samples[draws.below(back.samples.len())];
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
        let samples = self.sample(index, &seed);
        if samples.from_centroids {
            self.record.sampled_at_centroids += 1;
        }
        let mut geometry = Aabb::empty();
        for full_leaf in leaf.leaf_range.clone().filter(|&l| self.inside[l]) {
            let bounds = self.tier.regions.quantised_bounds(full_leaf);
            if bounds.is_valid() {
                geometry.expand_aabb(bounds);
            }
        }
        let samples_ranked = rank_order(samples.points);
        #[cfg(test)]
        self.record
            .leaf_samples
            .push((open_keys.clone(), samples_ranked.clone()));
        Side {
            leaf,
            open_keys,
            seed,
            samples: samples_ranked,
            open: samples.open,
            geometry,
        }
    }

    /// The sorted region keys of tier leaf `index`'s open full-tree leaves.
    fn open_keys(&self, index: usize) -> Vec<RegionKey> {
        let mut keys: Vec<RegionKey> = self.tier.leaves[index]
            .leaf_range
            .clone()
            .filter(|&leaf| self.open[leaf])
            .map(|leaf| self.tier.regions.key(leaf))
            .collect();
        keys.sort_unstable();
        keys
    }

    /// Up to `COLLAPSE_SAMPLES_PER_LEAF` points uniform over the bounds of
    /// tier leaf `index`'s open space, inset `COLLAPSE_SAMPLE_INSET` a side,
    /// each kept when it locates to an open sub-leaf of this leaf. The bounds
    /// are the open sub-leaves' boxes on the region-key grid, so equal keys
    /// give bit-equal points however the sub-leaves were clipped. A leaf
    /// with open space always gets a sample: when the draws keep none, it
    /// takes the vertex centroid of each open sub-leaf.
    fn sample(&self, index: usize, seed: &Seed) -> LeafSamples {
        let open_leaves: Vec<usize> = self.tier.leaves[index]
            .leaf_range
            .clone()
            .filter(|&leaf| self.open[leaf])
            .collect();
        let mut open = Aabb::empty();
        for &leaf in &open_leaves {
            let bounds = self.tier.regions.quantised_bounds(leaf);
            if bounds.is_valid() {
                open.expand_aabb(bounds);
            }
        }
        let mut points = Vec::new();
        if open_leaves.is_empty() {
            return LeafSamples {
                points,
                open,
                from_centroids: false,
            };
        }
        let extent = open.max - open.min;
        let mut draws = Draws::new(seed);
        for _ in 0..COLLAPSE_SAMPLE_TRIES {
            if points.len() >= COLLAPSE_SAMPLES_PER_LEAF {
                break;
            }
            let u = DVec3::new(draws.unit(), draws.unit(), draws.unit());
            let point = open.min
                + extent * (u * (1.0 - 2.0 * COLLAPSE_SAMPLE_INSET) + COLLAPSE_SAMPLE_INSET);
            let at = find_leaf_for_point(self.tree, point);
            if self.tier.leaf_tier_leaf[at] == index && self.open[at] {
                points.push(point);
            }
        }
        let from_centroids = points.is_empty();
        if from_centroids {
            points = open_leaves
                .iter()
                .map(|&leaf| self.tier.regions.centroid(leaf))
                .collect();
        }
        LeafSamples {
            points,
            open,
            from_centroids,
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
        let mut defining_planes = front.leaf.defining_planes;
        defining_planes.pop();
        debug_assert_eq!(
            defining_planes.as_slice(),
            &back.leaf.defining_planes[..back.leaf.defining_planes.len() - 1],
            "both sides bound their parent's region plus one plane"
        );
        debug_assert_eq!(
            front.leaf.leaf_range.end, back.leaf.leaf_range.start,
            "the front side's full-tree leaves precede the back side's"
        );
        let mut bounds = front.leaf.bounds;
        bounds.expand_aabb(&back.leaf.bounds);
        let mut open = front.open;
        open.expand_aabb(&back.open);
        let mut geometry = front.geometry;
        geometry.expand_aabb(&back.geometry);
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
            geometry,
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
    let pass = Pass::new(tree, tier, exterior, &[], f64::INFINITY);
    pass.sample(index, &open_seed(&pass.open_keys(index)))
}
