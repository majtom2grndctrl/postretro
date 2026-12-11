// The collapse pass's seeds and sample ranks: blake3 seeds under the "leaf",
// "merge" and "pair" tags, one SplitMix64 stream per seed, and the weighted
// rank a side keeps its samples by.
// See: context/lib/build_pipeline.md §Compiler pipeline

use glam::DVec3;

use super::COLLAPSE_MERGED_SAMPLES;
use crate::bake_math;
use crate::partition::RegionKey;

/// Quantum of a split plane's normal and distance in its pair seed.
const PLANE_SEED_QUANTUM: f64 = 1e-6;

/// A seed: a blake3 digest under one of the pass's domain tags.
pub(super) type Seed = [u8; 32];

/// The seed under `tag` of `parts`: `"leaf"` for an open full-tree leaf's
/// draws and a side's identity, `"merge"` for a sample's rank, `"pair"` for
/// a split's pair draws.
pub(super) fn seed(tag: &str, parts: &[&[u8]]) -> Seed {
    let mut hasher = blake3::Hasher::new_derive_key(tag);
    for part in parts {
        hasher.update(part);
    }
    *hasher.finalize().as_bytes()
}

/// A split plane's bytes for its pair seed: normal and distance quantised.
/// Node planes are canonical, so a plane is one key whichever brush offered
/// it.
pub(super) fn plane_bytes((normal, distance): (DVec3, f64)) -> [u8; 32] {
    let quantise = |value: f64| (value / PLANE_SEED_QUANTUM).round() as i64;
    let mut bytes = [0u8; 32];
    for (slot, value) in [normal.x, normal.y, normal.z, distance]
        .into_iter()
        .enumerate()
    {
        bytes[slot * 8..slot * 8 + 8].copy_from_slice(&quantise(value).to_le_bytes());
    }
    bytes
}

/// A SplitMix64 stream from one seed. Each stream belongs to one full-tree
/// leaf or one split, so none runs in tree order.
pub(super) struct Draws(u64);

impl Draws {
    pub(super) fn new(seed: &Seed) -> Self {
        let mut state = [0u8; 8];
        state.copy_from_slice(&seed[..8]);
        Self(u64::from_le_bytes(state))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    pub(super) fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in `0..n`; `n` is never zero.
    pub(super) fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// The `"leaf"` seed of the open full-tree leaves with the sorted region
/// keys `open_keys`: of one leaf, the seed of its draws; of a side's, the
/// side's identity in its splits' pair seeds. Open leaves lie inside their
/// own room's walls, so a brush in another room, or one that grows the
/// world's bounds, leaves the seed as it was; the side's own region, which
/// runs on through the void to another room's planes, would not.
pub(super) fn open_seed(open_keys: &[RegionKey]) -> Seed {
    let parts: Vec<&[u8]> = open_keys.iter().map(|key| key.0.as_slice()).collect();
    seed("leaf", &parts)
}

/// A sample point and its rank, the Efraimidis–Spirakis key `-ln(u) / w`:
/// `u` in `(0, 1]` from the `"merge"` digest of the point's bits, `w` the
/// point's weight. Keeping the lowest ranks of a set of points is a draw
/// without replacement weighted by `w`, and a function of the set alone.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    pub(crate) point: DVec3,
    pub(crate) rank: f64,
}

impl Sample {
    /// `point` ranked at `weight`; a weight that is not positive ranks as
    /// the least positive one, so the point sorts after every weighted one.
    pub(crate) fn new(point: DVec3, weight: f64) -> Self {
        let digest = seed("merge", &[&point_bytes(point)]);
        let mut head = [0u8; 8];
        head.copy_from_slice(&digest[..8]);
        let u = ((u64::from_le_bytes(head) >> 11) + 1) as f64 / (1u64 << 53) as f64;
        Self {
            point,
            rank: bake_math::ln(u).abs() / weight.max(f64::MIN_POSITIVE),
        }
    }

    fn bits(&self) -> [u64; 3] {
        [self.point.x, self.point.y, self.point.z].map(f64::to_bits)
    }
}

fn point_bytes(point: DVec3) -> [u8; 24] {
    let mut bytes = [0u8; 24];
    for (slot, value) in [point.x, point.y, point.z].into_iter().enumerate() {
        bytes[slot * 8..slot * 8 + 8].copy_from_slice(&value.to_bits().to_le_bytes());
    }
    bytes
}

/// The first `COLLAPSE_MERGED_SAMPLES` of `samples` by rank, then by the
/// point's bits. Rank and bits are a total order, so keeping the lowest of a
/// union keeps the same points however the union was gathered.
pub(super) fn lowest_ranked(mut samples: Vec<Sample>) -> Vec<Sample> {
    samples.sort_by(|a, b| {
        a.rank
            .total_cmp(&b.rank)
            .then_with(|| a.bits().cmp(&b.bits()))
    });
    samples.truncate(COLLAPSE_MERGED_SAMPLES);
    samples
}

/// The samples a merged side keeps of its two sides': the lowest-ranked
/// `COLLAPSE_MERGED_SAMPLES` of their union. A side's samples are the
/// lowest-ranked of its open full-tree leaves' draws, so a merged side keeps
/// the samples a tier leaf holding the same open leaves would, and merging
/// three sides keeps the same points whichever two merge first.
pub(crate) fn merged_samples(front: Vec<Sample>, back: Vec<Sample>) -> Vec<Sample> {
    let mut samples = front;
    samples.extend(back);
    lowest_ranked(samples)
}
