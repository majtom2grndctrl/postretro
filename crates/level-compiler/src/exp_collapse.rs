// EXPERIMENT (portal-reduction study, not engine code): a bottom-up collapse
// of occluder-tier splits. A tier node whose two children are tier leaves is
// undone when the open space on its two sides is visibility-coherent: at
// least `tau` of sampled point pairs across the plane see each other. The
// merged region is the node's own convex region, so every invariant of a tier
// leaf holds for it. Door planes are never collapsed.
//
// Enabled by `PR_EXP_COLLAPSE_TAU`; `PR_EXP_COLLAPSE_CAP_M` bounds the merged
// open space's horizontal extent (default: the cell-size cap; 0 disables).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use glam::DVec3;

use crate::partition::{Aabb, BspChild, BspTree, OccluderTier, TierLeaf};

/// Door planes of the map being compiled, recorded by the partition stage.
pub(crate) static DOOR_PLANES: Mutex<Vec<(DVec3, f64)>> = Mutex::new(Vec::new());

fn env(name: &str) -> Option<f64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

pub(crate) fn tau() -> Option<f64> {
    env("PR_EXP_COLLAPSE_TAU")
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn key(child: &BspChild) -> (bool, usize) {
    match child {
        BspChild::Node(i) => (true, *i),
        BspChild::Leaf(i) => (false, *i),
    }
}

struct Ctx<'a> {
    tree: &'a BspTree,
    exterior: &'a HashSet<usize>,
    tier: &'a OccluderTier,
    leaf_of: HashMap<(bool, usize), usize>,
    doors: Vec<(DVec3, f64)>,
    tau: f64,
    cap: f64,
    pairs: usize,
    keep: usize,
    rng: Rng,
    node_is_tier: Vec<bool>,
    out: Vec<TierLeaf>,
    collapsed: usize,
    refused_cap: usize,
    refused_door: usize,
    refused_tau: usize,
}

struct Acc {
    leaf: TierLeaf,
    samples: Vec<DVec3>,
    open: Aabb,
}

impl Ctx<'_> {
    fn open(&self, leaf: usize) -> bool {
        !self.tree.leaves[leaf].is_solid && !self.exterior.contains(&leaf)
    }

    fn locate(&self, p: DVec3) -> usize {
        let mut child = if self.tree.nodes.is_empty() {
            BspChild::Leaf(0)
        } else {
            BspChild::Node(0)
        };
        loop {
            match child {
                BspChild::Leaf(i) => return i,
                BspChild::Node(i) => {
                    let n = &self.tree.nodes[i];
                    child = if p.dot(n.plane_normal) - n.plane_distance >= 0.0 {
                        n.front.clone()
                    } else {
                        n.back.clone()
                    };
                }
            }
        }
    }

    fn clear(&self, child: &BspChild, a: DVec3, b: DVec3) -> bool {
        match child {
            BspChild::Leaf(i) => self.open(*i),
            BspChild::Node(i) => {
                let n = &self.tree.nodes[*i];
                let da = a.dot(n.plane_normal) - n.plane_distance;
                let db = b.dot(n.plane_normal) - n.plane_distance;
                if da >= 0.0 && db >= 0.0 {
                    self.clear(&n.front, a, b)
                } else if da < 0.0 && db < 0.0 {
                    self.clear(&n.back, a, b)
                } else {
                    let mid = a + (b - a) * (da / (da - db));
                    let (first, second) = if da >= 0.0 {
                        (&n.front, &n.back)
                    } else {
                        (&n.back, &n.front)
                    };
                    self.clear(first, a, mid) && self.clear(second, mid, b)
                }
            }
        }
    }

    fn acc_of_leaf(&mut self, index: usize) -> Acc {
        let leaf = self.tier.leaves[index].clone();
        let mut open = Aabb::empty();
        for full in leaf.leaf_range.clone() {
            if self.open(full) {
                open.expand_aabb(&self.tree.leaves[full].bounds);
            }
        }
        let mut samples = Vec::new();
        if open.is_valid() {
            let extent = open.max - open.min;
            for _ in 0..400 {
                if samples.len() >= self.keep {
                    break;
                }
                let p = open.min
                    + extent
                        * DVec3::new(self.rng.unit(), self.rng.unit(), self.rng.unit())
                        * 0.96
                    + extent * 0.02;
                let at = self.locate(p);
                if leaf.leaf_range.contains(&at) && self.open(at) {
                    samples.push(p);
                }
            }
        }
        Acc {
            leaf,
            samples,
            open,
        }
    }

    fn process(&mut self, child: &BspChild) -> Option<Acc> {
        if let Some(&index) = self.leaf_of.get(&key(child)) {
            return Some(self.acc_of_leaf(index));
        }
        let BspChild::Node(n) = child else {
            unreachable!("a full-tree leaf outside every tier leaf");
        };
        let node = self.tree.nodes[*n].clone();
        let front = self.process(&node.front);
        let back = self.process(&node.back);
        let (front, back) = match (front, back) {
            (Some(front), Some(back)) => (front, back),
            (front, back) => {
                // One side stays split: whatever is whole on the other is final.
                for whole in [front, back].into_iter().flatten() {
                    self.out.push(whole.leaf);
                }
                return None;
            }
        };
        if self.accepts(*n, &front, &back) {
            self.collapsed += 1;
            self.node_is_tier[*n] = false;
            let mut planes = front.leaf.defining_planes.clone();
            planes.pop();
            let mut bounds = front.leaf.bounds.clone();
            bounds.expand_aabb(&back.leaf.bounds);
            let mut open = front.open.clone();
            if back.open.is_valid() {
                open.expand_aabb(&back.open);
            }
            let mut samples = front.samples;
            samples.extend(back.samples);
            while samples.len() > self.keep * 4 {
                let k = self.rng.below(samples.len());
                samples.swap_remove(k);
            }
            let start = front.leaf.leaf_range.start.min(back.leaf.leaf_range.start);
            let end = front.leaf.leaf_range.end.max(back.leaf.leaf_range.end);
            Some(Acc {
                leaf: TierLeaf {
                    subtree: child.clone(),
                    leaf_range: start..end,
                    defining_planes: planes,
                    bounds,
                },
                samples,
                open,
            })
        } else {
            self.out.push(front.leaf);
            self.out.push(back.leaf);
            None
        }
    }

    fn accepts(&mut self, n: usize, front: &Acc, back: &Acc) -> bool {
        // A side with no open space adds nothing to the cells: fold it in.
        if front.samples.is_empty() || back.samples.is_empty() {
            return true;
        }
        let node = &self.tree.nodes[n];
        let plane = (node.plane_normal, node.plane_distance);
        let same = |a: (DVec3, f64), b: (DVec3, f64)| {
            ((a.0 - b.0).length_squared() < 1e-6 && (a.1 - b.1).abs() < 1e-4)
                || ((a.0 + b.0).length_squared() < 1e-6 && (a.1 + b.1).abs() < 1e-4)
        };
        if self.doors.iter().any(|&door| same(door, plane)) {
            self.refused_door += 1;
            return false;
        }
        if self.cap > 0.0 {
            let mut open = front.open.clone();
            open.expand_aabb(&back.open);
            let extent = open.max - open.min;
            if extent.x > self.cap + 0.01 || extent.z > self.cap + 0.01 {
                self.refused_cap += 1;
                return false;
            }
        }
        let root = if self.tree.nodes.is_empty() {
            BspChild::Leaf(0)
        } else {
            BspChild::Node(0)
        };
        let mut seen = 0;
        for _ in 0..self.pairs {
            let a = front.samples[self.rng.below(front.samples.len())];
            let b = back.samples[self.rng.below(back.samples.len())];
            if self.clear(&root, a, b) {
                seen += 1;
            }
        }
        let ok = seen as f64 >= self.tau * self.pairs as f64;
        if !ok {
            self.refused_tau += 1;
        }
        ok
    }
}

pub(crate) fn collapse(
    tree: &BspTree,
    tier: OccluderTier,
    exterior: &HashSet<usize>,
    tau: f64,
) -> OccluderTier {
    if tree.nodes.is_empty() {
        return tier;
    }
    let leaf_of = tier
        .leaves
        .iter()
        .enumerate()
        .map(|(i, leaf)| (key(&leaf.subtree), i))
        .collect();
    let mut ctx = Ctx {
        tree,
        exterior,
        tier: &tier,
        leaf_of,
        doors: DOOR_PLANES.lock().expect("door planes").clone(),
        tau,
        cap: env("PR_EXP_COLLAPSE_CAP_M").unwrap_or(26.0096),
        pairs: env("PR_EXP_COLLAPSE_PAIRS").unwrap_or(64.0) as usize,
        keep: env("PR_EXP_COLLAPSE_SAMPLES").unwrap_or(12.0) as usize,
        rng: Rng(0xC011_A95E),
        node_is_tier: tier.node_is_tier.clone(),
        out: Vec::new(),
        collapsed: 0,
        refused_cap: 0,
        refused_door: 0,
        refused_tau: 0,
    };
    if let Some(whole) = ctx.process(&BspChild::Node(0)) {
        ctx.out.push(whole.leaf);
    }
    let mut leaves = std::mem::take(&mut ctx.out);
    leaves.sort_by_key(|leaf| leaf.leaf_range.start);
    let mut leaf_tier_leaf = vec![usize::MAX; tree.leaves.len()];
    for (i, leaf) in leaves.iter().enumerate() {
        for full in leaf.leaf_range.clone() {
            leaf_tier_leaf[full] = i;
        }
    }
    assert!(leaf_tier_leaf.iter().all(|&t| t != usize::MAX));
    eprintln!(
        "[EXP] collapse tau {tau}: tier leaves {} -> {}, {} collapsed; refused: {} coherence, {} cap, {} door",
        tier.leaves.len(),
        leaves.len(),
        ctx.collapsed,
        ctx.refused_tau,
        ctx.refused_cap,
        ctx.refused_door,
    );
    OccluderTier {
        node_is_tier: ctx.node_is_tier,
        leaves,
        leaf_tier_leaf,
    }
}
