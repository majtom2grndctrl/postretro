// Reflection-probe primary-ray records: per ray its outcome kind and stable triangle, per fill its covering sides, and the record set's codec.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)
//
// IP fence (owner): a record names only what a ray reached, its outcome
// kind and triangle; a fill also names the side that set its distance and,
// when different, the side that shaded it. No texture, material, normal,
// colour, distance or per-light value. The set's stamp names the geometry
// the set is valid at: what a trace at that geometry would record, set when
// the rays were traced or when a judge found every ray as recorded. An SH
// record likewise keys on its baseline geometry digest.

use crate::brush_identity::StableSideId;
use crate::geometry::StableTriangleId;
use crate::map_data::BrushVolume;
use crate::reflection_probes::capture::SUPERSAMPLE_OFFSETS;
use crate::reflection_probes::capture_exclusion::RayOutcome;
use crate::reflection_probes::hit::{SceneTracer, SurfaceHit};
use crate::surface_radiance::truncated_triangle_id;

/// Record-set magic, ahead of the header.
const MAGIC: &[u8; 4] = b"RPR1";
/// Header bytes: magic, stamp, interior, ray count and side-word count.
pub(in crate::reflection_probes) const HEADER_BYTES: usize = 4 + 32 + 4 + 8 + 8;
/// Bytes one ray's word takes, whatever its kind.
pub(in crate::reflection_probes) const RAY_WORD_BYTES: usize = 4;
/// Bytes one side word takes.
pub(in crate::reflection_probes) const SIDE_WORD_BYTES: usize = 4;

/// The low bits of a ray word: its triangle's fold.
const TRIANGLE_BITS: u32 = 30;
const TRIANGLE_MASK: u32 = (1 << TRIANGLE_BITS) - 1;
/// A distance-side word's flag: another side shaded the fill, and its word
/// follows.
const SHADED_ELSEWHERE: u32 = 1 << 31;
const SIDE_MASK: u32 = !SHADED_ELSEWHERE;

/// What one primary ray reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::reflection_probes) enum RecordKind {
    Miss = 0,
    Hit = 1,
    LeakGuard = 2,
    Fill = 3,
}

impl RecordKind {
    /// A record's bytes in its set: its ray word, then a fill's side words.
    /// `shaded_elsewhere` counts for a fill only.
    #[cfg(test)]
    pub(in crate::reflection_probes) fn bytes(self, shaded_elsewhere: bool) -> usize {
        match self {
            Self::Miss | Self::Hit | Self::LeakGuard => RAY_WORD_BYTES,
            Self::Fill => RAY_WORD_BYTES + SIDE_WORD_BYTES * (1 + usize::from(shaded_elsewhere)),
        }
    }
}

/// One ray's word: its kind in the top two bits, its triangle's 30-bit fold
/// below; all zero for a miss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::reflection_probes) struct RecordWord(pub(in crate::reflection_probes) u32);

impl RecordWord {
    pub(in crate::reflection_probes) const MISS: Self = Self(0);

    fn new(kind: RecordKind, triangle: u32) -> Self {
        Self(((kind as u32) << TRIANGLE_BITS) | (triangle & TRIANGLE_MASK))
    }

    pub(in crate::reflection_probes) fn kind(self) -> RecordKind {
        match self.0 >> TRIANGLE_BITS {
            0 => RecordKind::Miss,
            1 => RecordKind::Hit,
            2 => RecordKind::LeakGuard,
            _ => RecordKind::Fill,
        }
    }

    /// The triangle's fold; meaningless for a miss.
    pub(in crate::reflection_probes) fn triangle(self) -> u32 {
        self.0 & TRIANGLE_MASK
    }
}

/// `id` folded to the 30 bits a ray word holds: SH's 32-bit fold, masked.
/// Two triangles may fold alike; a record then names neither, and its ray
/// re-traces.
pub(in crate::reflection_probes) fn triangle_fold(id: StableTriangleId) -> u32 {
    truncated_triangle_id(id) & TRIANGLE_MASK
}

/// `id` folded to the 31 bits a side word holds (SplitMix over its words).
pub(in crate::reflection_probes) fn side_fold(id: StableSideId) -> u32 {
    let mut z = (id.polygon as u64)
        ^ ((id.polygon >> 64) as u64).rotate_left(29)
        ^ id.texture.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    ((z >> 32) as u32) & SIDE_MASK
}

/// One row's records as the capture writes them, in ray order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::reflection_probes) struct RowRecords {
    pub(in crate::reflection_probes) words: Vec<u32>,
    pub(in crate::reflection_probes) sides: Vec<u32>,
    /// An outcome that named no triangle or side the stage knows: the
    /// probe writes no records this build.
    pub(in crate::reflection_probes) broken: bool,
}

impl RowRecords {
    /// Append the record of `outcome` over the static world `tracer` reads
    /// and the brushes `volumes`.
    pub(in crate::reflection_probes) fn push(
        &mut self,
        tracer: &SceneTracer<'_>,
        volumes: &[BrushVolume],
        outcome: &RayOutcome,
    ) {
        let triangle = |hit: &SurfaceHit| {
            tracer
                .triangle_offset(hit)
                .map(|offset| triangle_fold(tracer.geometry().triangle_id(offset)))
        };
        let side = |(brush, side): (u32, u32)| {
            volumes
                .get(brush as usize)
                .and_then(|volume| volume.sides.get(side as usize))
                .map(|side| side_fold(StableSideId::of(side)))
        };
        let word = match outcome {
            RayOutcome::Miss => Some(RecordWord::MISS),
            RayOutcome::Hit(hit) => triangle(hit).map(|t| RecordWord::new(RecordKind::Hit, t)),
            RayOutcome::LeakGuard(hit) => {
                triangle(hit).map(|t| RecordWord::new(RecordKind::LeakGuard, t))
            }
            RayOutcome::Fill(fill) => {
                let shading = (fill.brush, fill.side);
                match (triangle(&fill.lit), side(fill.distance_side), side(shading)) {
                    (Some(lit), Some(distance), Some(shaded)) => {
                        if fill.distance_side == shading {
                            self.sides.push(distance);
                        } else {
                            self.sides.push(distance | SHADED_ELSEWHERE);
                            self.sides.push(shaded);
                        }
                        Some(RecordWord::new(RecordKind::Fill, lit))
                    }
                    _ => None,
                }
            }
        };
        match word {
            Some(word) => self.words.push(word.0),
            None => {
                self.broken = true;
                self.words.push(RecordWord::MISS.0);
            }
        }
    }
}

/// A fill's side words: the distance side's fold, and the shading side's
/// when another side shaded it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::reflection_probes) struct FillSides {
    pub(in crate::reflection_probes) distance: u32,
    pub(in crate::reflection_probes) shading: u32,
}

/// A probe's records: one word per primary ray in capture order (row, then
/// column, then supersample), each fill's side words in the same order,
/// and the stamp of the geometry the set is valid at (what a trace there
/// would record).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::reflection_probes) struct ProbeRecordSet {
    pub(in crate::reflection_probes) stamp: [u8; 32],
    pub(in crate::reflection_probes) interior: u32,
    pub(in crate::reflection_probes) words: Vec<u32>,
    pub(in crate::reflection_probes) sides: Vec<u32>,
    /// Per row, where its fills' side words begin; one more than the rows.
    row_sides: Vec<u32>,
}

/// Primary rays one row of an `interior`-texel tile traces.
pub(in crate::reflection_probes) fn rays_per_row(interior: u32) -> u32 {
    interior * SUPERSAMPLE_OFFSETS.len() as u32
}

impl ProbeRecordSet {
    /// The set of `rows` in order, stamped `stamp`; `None` when a row broke.
    pub(in crate::reflection_probes) fn of_rows(
        stamp: [u8; 32],
        interior: u32,
        rows: impl IntoIterator<Item = RowRecords>,
    ) -> Option<Self> {
        let (mut words, mut sides) = (Vec::new(), Vec::new());
        for row in rows {
            if row.broken {
                return None;
            }
            words.extend(row.words);
            sides.extend(row.sides);
        }
        Self::checked(stamp, interior, words, sides)
    }

    /// The set when its words and side words agree with `interior`.
    fn checked(stamp: [u8; 32], interior: u32, words: Vec<u32>, sides: Vec<u32>) -> Option<Self> {
        let per_row = rays_per_row(interior) as usize;
        if per_row == 0 || words.len() != per_row * interior as usize {
            return None;
        }
        let mut row_sides = Vec::with_capacity(interior as usize + 1);
        let mut at = 0usize;
        for row in words.chunks_exact(per_row) {
            row_sides.push(u32::try_from(at).ok()?);
            for &word in row {
                if RecordWord(word).kind() == RecordKind::Fill {
                    let first = *sides.get(at)?;
                    at += 1 + usize::from(first & SHADED_ELSEWHERE != 0);
                }
            }
        }
        if at != sides.len() {
            return None;
        }
        row_sides.push(u32::try_from(at).ok()?);
        Some(Self {
            stamp,
            interior,
            words,
            sides,
            row_sides,
        })
    }

    /// Primary rays the set records.
    #[cfg(test)]
    pub(in crate::reflection_probes) fn rays(&self) -> usize {
        self.words.len()
    }

    /// Records of fills, and of fills another side shaded.
    #[cfg(test)]
    pub(in crate::reflection_probes) fn fills(&self) -> (usize, usize) {
        let fills = self
            .words
            .iter()
            .filter(|&&word| RecordWord(word).kind() == RecordKind::Fill)
            .count();
        (fills, self.sides.len() - fills)
    }

    /// Row `row`'s words and side words.
    pub(in crate::reflection_probes) fn row(&self, row: u32) -> RecordRow<'_> {
        let per_row = rays_per_row(self.interior) as usize;
        let start = row as usize * per_row;
        let sides =
            self.row_sides[row as usize] as usize..self.row_sides[row as usize + 1] as usize;
        RecordRow {
            words: &self.words[start..start + per_row],
            sides: &self.sides[sides],
            at: 0,
        }
    }

    #[cfg(test)]
    pub(in crate::reflection_probes) fn to_bytes(&self) -> Vec<u8> {
        self.to_bytes_stamped(&self.stamp)
    }

    /// The set's bytes under `stamp` in place of its own: the production
    /// writer for every stored set, since fresh captures and re-shades write
    /// the current stamp too. A judge that found every ray as recorded files
    /// the set under this build's geometry this way. Each record names a
    /// triangle and sides by stable identity, so a ray whose outcome no edit
    /// moved records alike under either stamp.
    pub(in crate::reflection_probes) fn to_bytes_stamped(&self, stamp: &[u8; 32]) -> Vec<u8> {
        let mut out = Vec::with_capacity(
            HEADER_BYTES + RAY_WORD_BYTES * self.words.len() + SIDE_WORD_BYTES * self.sides.len(),
        );
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(stamp);
        out.extend_from_slice(&self.interior.to_le_bytes());
        out.extend_from_slice(&(self.words.len() as u64).to_le_bytes());
        out.extend_from_slice(&(self.sides.len() as u64).to_le_bytes());
        for word in self.words.iter().chain(&self.sides) {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out
    }

    /// `None` for bytes no [`Self::to_bytes`] wrote, or a set whose rays do
    /// not fill an `interior`-texel tile.
    pub(in crate::reflection_probes) fn from_bytes(bytes: &[u8], interior: u32) -> Option<Self> {
        let rest = bytes.strip_prefix(MAGIC)?;
        let (stamp, rest) = rest.split_first_chunk::<32>()?;
        let (stored, rest) = rest.split_first_chunk::<4>()?;
        if u32::from_le_bytes(*stored) != interior {
            return None;
        }
        let (rays, rest) = rest.split_first_chunk::<8>()?;
        let (sides, rest) = rest.split_first_chunk::<8>()?;
        let rays = usize::try_from(u64::from_le_bytes(*rays)).ok()?;
        let sides = usize::try_from(u64::from_le_bytes(*sides)).ok()?;
        if rest.len() != rays.checked_add(sides)?.checked_mul(4)? {
            return None;
        }
        let mut words: Vec<u32> = rest
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| u32::from_le_bytes(*chunk))
            .collect();
        let sides = words.split_off(rays);
        Self::checked(*stamp, interior, words, sides)
    }
}

/// One row's records, read in ray order: each fill takes its side words as
/// it is read.
pub(in crate::reflection_probes) struct RecordRow<'a> {
    words: &'a [u32],
    sides: &'a [u32],
    at: usize,
}

impl RecordRow<'_> {
    /// Ray `ray`'s word and, for a fill, its side words. Rays must be read
    /// in order, each once.
    pub(in crate::reflection_probes) fn next(
        &mut self,
        ray: u32,
    ) -> (RecordWord, Option<FillSides>) {
        let word = RecordWord(self.words[ray as usize]);
        if word.kind() != RecordKind::Fill {
            return (word, None);
        }
        let first = self.sides[self.at];
        self.at += 1;
        let distance = first & SIDE_MASK;
        let shading = if first & SHADED_ELSEWHERE != 0 {
            self.at += 1;
            self.sides[self.at - 1]
        } else {
            distance
        };
        (word, Some(FillSides { distance, shading }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(words: Vec<u32>, sides: Vec<u32>) -> Option<ProbeRecordSet> {
        ProbeRecordSet::checked([7; 32], 1, words, sides)
    }

    // Sizes by kind: 4 B for a miss, hit or leak guard, 8 B for a
    // fill, 12 B for a fill another side shaded; a fixed 56 B header.
    #[test]
    fn record_sizes_by_type() {
        assert_eq!(RecordKind::Miss.bytes(false), 4);
        assert_eq!(RecordKind::Hit.bytes(false), 4);
        assert_eq!(RecordKind::LeakGuard.bytes(false), 4);
        assert_eq!(RecordKind::Fill.bytes(false), 8);
        assert_eq!(RecordKind::Fill.bytes(true), 12);
        let hit = RecordWord::new(RecordKind::Hit, 5).0;
        let leak = RecordWord::new(RecordKind::LeakGuard, 6).0;
        let fill = RecordWord::new(RecordKind::Fill, 7).0;
        // One interior texel: four rays, a miss, a hit, a leak guard and a
        // fill shaded by another side.
        let records = set(vec![0, hit, leak, fill], vec![3 | SHADED_ELSEWHERE, 4]).unwrap();
        let bytes = records.to_bytes();
        assert_eq!(bytes.len(), HEADER_BYTES + 4 + 4 + 4 + 12);
        assert_eq!(HEADER_BYTES, 56);
        assert_eq!(ProbeRecordSet::from_bytes(&bytes, 1), Some(records.clone()));
        assert_eq!(ProbeRecordSet::from_bytes(&bytes, 2), None, "another tile");
        assert_eq!(
            ProbeRecordSet::from_bytes(&bytes[..bytes.len() - 1], 1),
            None
        );
        let mut row = records.row(0);
        assert_eq!(row.next(0), (RecordWord::MISS, None));
        assert_eq!(row.next(1).0.kind(), RecordKind::Hit);
        assert_eq!(row.next(2).0.triangle(), 6);
        assert_eq!(
            row.next(3),
            (
                RecordWord(fill),
                Some(FillSides {
                    distance: 3,
                    shading: 4
                })
            )
        );
    }

    #[test]
    fn a_set_whose_side_words_disagree_with_its_fills_is_refused() {
        let fill = RecordWord::new(RecordKind::Fill, 1).0;
        assert!(
            set(vec![0, 0, 0, fill], vec![]).is_none(),
            "a fill with no side word"
        );
        assert!(
            set(vec![0, 0, 0, 0], vec![2]).is_none(),
            "a side word no fill takes"
        );
        assert!(set(vec![0, 0, 0], vec![]).is_none(), "a ray short");
        assert!(set(vec![0, 0, 0, fill], vec![2]).is_some());
    }

    #[test]
    fn folds_stay_inside_their_words() {
        let id = StableSideId {
            polygon: u128::MAX,
            texture: u64::MAX,
        };
        assert_eq!(side_fold(id) & SHADED_ELSEWHERE, 0);
        assert_eq!(
            RecordWord::new(RecordKind::Fill, u32::MAX).triangle(),
            TRIANGLE_MASK
        );
        assert_eq!(
            RecordWord::new(RecordKind::Hit, u32::MAX).kind(),
            RecordKind::Hit
        );
    }
}
