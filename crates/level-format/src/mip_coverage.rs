// Cut coverage across mips: how many of a mip's texels pass a half-alpha cut,
// and which ones, so cut art keeps its share of the texels as it shrinks.
// See: context/lib/build_pipeline.md §Baked texture mips

/// The largest stored alpha that is a hole: under one half, the draw's cut.
pub const HOLE_ALPHA_MAX: u8 = 127;

/// The share of cut art's base texels that pass the cut.
#[derive(Clone, Copy)]
pub struct Coverage {
    passing: u64,
    texels: u64,
}

impl Coverage {
    pub fn of_base(rgba: &[u8]) -> Self {
        let texels = rgba.as_chunks::<4>().0;
        Self {
            passing: texels.iter().filter(|t| t[3] > HOLE_ALPHA_MAX).count() as u64,
            texels: texels.len() as u64,
        }
    }

    /// How many of `texels` pass at this share: the nearest count, a half
    /// rounding up. So a thin wire's last mips go clear and a mostly solid
    /// plate's go solid, the smaller error either way.
    pub fn passing_of(self, texels: usize) -> usize {
        ((2 * self.passing * texels as u64 + self.texels) / (2 * self.texels)) as usize
    }
}

/// A texel's place in an order that scatters any first few of a grid evenly
/// over it (Bayer's), so a cut through equal alphas leans to no corner. No two
/// texels of one mip share a place.
fn scatter_rank(x: u32, y: u32) -> u32 {
    let diagonal = x ^ y;
    (0..u16::BITS).fold(0, |rank, bit| {
        rank << 2 | (diagonal >> bit & 1) << 1 | (y >> bit & 1)
    })
}

/// Sixteen bits of alpha, so rounding noise between equal alphas is a tie.
const STEPS: f32 = 65535.0;

/// Higher alphas first, then the scatter.
fn cut_key(alpha: f32, x: u32, y: u32) -> u64 {
    let steps = (alpha.clamp(0.0, 1.0) * STEPS).round() as u64;
    (STEPS as u64 - steps) << 32 | u64::from(scatter_rank(x, y))
}

fn alpha_of(key: u64) -> f32 {
    (STEPS as u64 - (key >> 32)) as f32 / STEPS
}

/// One mip's texels split at its cut: the highest alphas pass, equal ones
/// scattered evenly.
pub struct CutTexels {
    keys: Vec<u64>,
    first_failing: u64,
    /// 1 when none passes.
    pub lowest_passing: f32,
    /// 0 when none fails.
    pub highest_failing: f32,
}

impl CutTexels {
    /// Exactly `passing` of the mip's `alphas`, in rows of `width`, pass.
    pub fn new(alphas: &[f32], width: u32, passing: usize) -> Self {
        let keys: Vec<u64> = (0..)
            .zip(alphas)
            .map(|(index, &alpha)| cut_key(alpha, index % width, index / width))
            .collect();
        let mut ranked = keys.clone();
        let first_failing = if passing < ranked.len() {
            *ranked.select_nth_unstable(passing).1
        } else {
            u64::MAX
        };
        let lowest_passing = ranked[..passing]
            .iter()
            .max()
            .map_or(1.0, |&key| alpha_of(key));
        let highest_failing = if first_failing == u64::MAX {
            0.0
        } else {
            alpha_of(first_failing)
        };
        Self {
            keys,
            first_failing,
            lowest_passing,
            highest_failing,
        }
    }

    /// Each texel's alpha, clamped and in sixteen bits, and whether it passes.
    pub fn texels(&self) -> impl Iterator<Item = (f32, bool)> + '_ {
        self.keys
            .iter()
            .map(|&key| (alpha_of(key), key < self.first_failing))
    }
}
