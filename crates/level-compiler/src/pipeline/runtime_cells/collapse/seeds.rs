// The collapse pass's seeds and sample order: blake3 seeds under the "leaf",
// "merge" and "pair" tags, one SplitMix64 stream per seed, and the rank order
// a merged side trims its samples by.
// See: context/lib/build_pipeline.md §Compiler pipeline

use glam::DVec3;

use super::COLLAPSE_MERGED_SAMPLES;
use crate::partition::RegionKey;
/// Quantum of a split plane's normal and distance in its pair seed.
const PLANE_SEED_QUANTUM: f64 = 1e-6;

/// A seed: a blake3 digest under one of the pass's domain tags.
pub(super) type Seed = [u8; 32];

/// The seed under `tag` of `parts`: `"leaf"` for a side's draws, `"merge"`
/// for a sample's rank, `"pair"` for a split's pair draws.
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
pub(crate) fn plane_bytes((normal, distance): (DVec3, f64)) -> [u8; 32] {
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

/// A SplitMix64 stream from one seed. Each stream belongs to one region or
/// one split, so none runs in tree order.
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

/// The `"leaf"` seed of a side whose open full-tree leaves have the sorted
/// region keys `open_keys`. A side's open leaves lie inside its own room's
/// walls, so a brush in another room, or one that grows the world's bounds,
/// leaves the seed as it was; the side's own region, which runs on through
/// the void to another room's planes, would not.
pub(super) fn open_seed(open_keys: &[RegionKey]) -> Seed {
    let parts: Vec<&[u8]> = open_keys.iter().map(|key| key.0.as_slice()).collect();
    seed("leaf", &parts)
}

/// `samples` in rank order: by the `"merge"` digest of each point's bits,
/// then by the bits themselves. Keeping a prefix of the order keeps the same
/// points whichever order their tier leaves merged in.
pub(super) fn rank_order(mut samples: Vec<DVec3>) -> Vec<DVec3> {
    let bits = |p: &DVec3| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
    let rank = |p: &DVec3| {
        let mut bytes = [0u8; 24];
        for (slot, value) in bits(p).into_iter().enumerate() {
            bytes[slot * 8..slot * 8 + 8].copy_from_slice(&value.to_le_bytes());
        }
        let digest = seed("merge", &[&bytes]);
        let mut head = [0u8; 8];
        head.copy_from_slice(&digest[..8]);
        u64::from_le_bytes(head)
    };
    samples.sort_by_cached_key(|p| (rank(p), bits(p)));
    samples
}

/// The samples a merged side keeps of its two sides': the first
/// `COLLAPSE_MERGED_SAMPLES` of their union in rank order. Rank is a total
/// order on points, so merging three sides keeps the same points whichever
/// two merge first.
pub(crate) fn merged_samples(front: Vec<DVec3>, back: Vec<DVec3>) -> Vec<DVec3> {
    let mut samples = front;
    samples.extend(back);
    let mut samples = rank_order(samples);
    samples.truncate(COLLAPSE_MERGED_SAMPLES);
    samples
}
