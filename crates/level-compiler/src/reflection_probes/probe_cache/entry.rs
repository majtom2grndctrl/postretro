// Reflection-probe cache entry codec: one probe's whole encoded tiles and, apart, its light-share result.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)

use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_LOBE_COUNT, REFLECTION_PROBE_NO_LIGHT,
    ReflectionProbeLightShare,
};

use crate::reflection_probes::probe_reach::ClipNote;
use crate::reflection_probes::share::{ProbeShares, ShareReport};

/// Entry magic, ahead of the tiles.
const MAGIC: &[u8; 4] = b"RPE2";
const K: usize = REFLECTION_PROBE_LIGHTS_PER_PROBE;
const LOBES: usize = REFLECTION_PROBE_LOBE_COUNT;

/// One probe's cache entry: its whole encoded tiles, then its share result,
/// then what its capture clipped. Reuse is decided by the key it is stored
/// under; the entry holds no per-point or per-light lighting input.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::reflection_probes) struct ProbeEntry {
    pub(in crate::reflection_probes) tiles: EntryTiles,
    /// The probe's light-share entries and report, the share table's row.
    /// Kept apart from the tiles on purpose: whether a per-light share may
    /// be cached at all is an open owner question (IP fence 7), and a ruling
    /// against it changes this field and its codec alone.
    pub(in crate::reflection_probes) share: EntryShare,
    /// What its capture clipped and how long it took: the Build Summary's
    /// approximate mark for a probe served from it.
    pub(in crate::reflection_probes) clip: ClipNote,
}

/// The probe's encoded colour chain and distance tile, as id 54 stores them.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::reflection_probes) struct EntryTiles {
    /// The chain's mip count: 1, or the full chain when the section that
    /// wrote it bound a world face.
    pub(in crate::reflection_probes) colour_mip_count: u32,
    /// The prefilter's key bytes the chain's later mips were made under;
    /// empty for a mip-0 chain.
    pub(in crate::reflection_probes) prefilter: Vec<u8>,
    pub(in crate::reflection_probes) colour: Vec<u8>,
    pub(in crate::reflection_probes) distance: Vec<u8>,
}

/// A probe's share result with each light named by its rank among the
/// lights its derived inputs reference ([`super::derived::Derived::lights`]),
/// not by roster index: an animated light inserted ahead of every probe
/// shifts the roster, not the ranks.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::reflection_probes) struct EntryShare {
    entries: [ReflectionProbeLightShare; K],
    report: ShareReport,
}

impl EntryShare {
    /// `shares` with each stored light's roster index replaced by its rank
    /// in `lights` (ascending roster indices); `None` when a stored light is
    /// not among them.
    pub(in crate::reflection_probes) fn ranked(shares: &ProbeShares, lights: &[u32]) -> Option<Self> {
        let mut entries = shares.entries;
        for entry in entries.iter_mut().filter(|entry| entry.is_used()) {
            entry.roster_index = lights.binary_search(&entry.roster_index).ok()? as u32;
        }
        Some(Self {
            entries,
            report: shares.report,
        })
    }

    /// The shares with each rank mapped back through this build's `lights`;
    /// `None` when a rank lies past them.
    pub(in crate::reflection_probes) fn resolve(&self, lights: &[u32]) -> Option<ProbeShares> {
        let mut entries = self.entries;
        for entry in entries.iter_mut().filter(|entry| entry.is_used()) {
            entry.roster_index = *lights.get(entry.roster_index as usize)?;
        }
        Some(ProbeShares {
            entries,
            report: self.report,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        for entry in &self.entries {
            out.extend_from_slice(&entry.roster_index.to_le_bytes());
            for value in entry.reference.iter().chain(entry.shares.iter().flatten()) {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        self.report.to_bytes(out);
    }

    fn read(bytes: &mut &[u8]) -> Option<Self> {
        let mut entries = [ReflectionProbeLightShare::UNUSED; K];
        for entry in &mut entries {
            entry.roster_index = u32::from_le_bytes(take(bytes)?);
            for value in entry.reference.iter_mut() {
                *value = f32::from_le_bytes(take(bytes)?);
            }
            for value in entry.shares.iter_mut().flatten() {
                *value = f32::from_le_bytes(take(bytes)?);
            }
            if !entry.is_used() && *entry != ReflectionProbeLightShare::UNUSED {
                return None;
            }
        }
        let report = ShareReport::from_bytes(bytes.get(..ShareReport::BYTES)?)?;
        *bytes = &bytes[ShareReport::BYTES..];
        Some(Self { entries, report })
    }
}

/// Bytes one stored share takes: its rank, reference and shares.
const SHARE_BYTES: usize = 4 + 4 * 3 + 4 * 3 * LOBES;

/// Bytes an entry takes before compression around `tiles` bytes of
/// prefilter key, colour chain and distance tile: what a record price sets
/// aside for it.
pub(in crate::reflection_probes) fn entry_bytes(tiles: usize) -> usize {
    MAGIC.len() + 4 + 3 * 8 + tiles + K * SHARE_BYTES + ShareReport::BYTES + ClipNote::BYTES
}

impl ProbeEntry {
    #[cfg(test)]
    pub(in crate::reflection_probes) fn to_bytes(&self) -> Vec<u8> {
        let tiles = &self.tiles;
        Self::bytes_of(
            tiles.colour_mip_count,
            [&tiles.prefilter, &tiles.colour, &tiles.distance],
            &self.share,
            &self.clip,
        )
    }

    /// An entry's bytes from its parts borrowed, so a store never copies a
    /// probe's tiles before writing them: the mip count, then the prefilter
    /// key, colour chain and distance tile, then the share and the clip
    /// note.
    pub(in crate::reflection_probes) fn bytes_of(
        colour_mip_count: u32,
        parts: [&[u8]; 3],
        share: &EntryShare,
        clip: &ClipNote,
    ) -> Vec<u8> {
        let mut out = Vec::with_capacity(entry_bytes(
            parts.iter().map(|part| part.len()).sum::<usize>(),
        ));
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&colour_mip_count.to_le_bytes());
        for part in parts {
            out.extend_from_slice(&(part.len() as u64).to_le_bytes());
            out.extend_from_slice(part);
        }
        share.write(&mut out);
        clip.write(&mut out);
        out
    }

    /// `None` for bytes no [`Self::bytes_of`] wrote.
    pub(in crate::reflection_probes) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut rest = bytes.strip_prefix(MAGIC)?;
        let colour_mip_count = u32::from_le_bytes(take(&mut rest)?);
        let mut part = || -> Option<Vec<u8>> {
            let len = usize::try_from(u64::from_le_bytes(take(&mut rest)?)).ok()?;
            let (part, tail) = rest.split_at_checked(len)?;
            rest = tail;
            Some(part.to_vec())
        };
        let (prefilter, colour, distance) = (part()?, part()?, part()?);
        let share = EntryShare::read(&mut rest)?;
        let clip = ClipNote::read(rest)?;
        Some(Self {
            tiles: EntryTiles {
                colour_mip_count,
                prefilter,
                colour,
                distance,
            },
            share,
            clip,
        })
    }
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (head, tail) = bytes.split_first_chunk::<N>()?;
    *bytes = tail;
    Some(*head)
}

// The unused entry's roster index is the format's sentinel; a rank never
// takes it, as a probe references far fewer lights.
const _: () = assert!(REFLECTION_PROBE_NO_LIGHT == u32::MAX);

#[cfg(test)]
mod tests {
    use super::*;

    fn shares() -> ProbeShares {
        let mut entries = [ReflectionProbeLightShare::UNUSED; K];
        entries[0] = ReflectionProbeLightShare {
            roster_index: 7,
            reference: [1.0, 0.5, 0.25],
            shares: [[0.5; 3]; LOBES],
        };
        entries[1] = ReflectionProbeLightShare {
            roster_index: 3,
            reference: [2.0; 3],
            shares: [[0.125; 3]; LOBES],
        };
        ProbeShares {
            entries,
            report: ShareReport {
                animated_lights: 2,
                covered: 1.0,
                totals: [0.5, 0.125, 0.0, 0.0],
            },
        }
    }

    #[test]
    fn an_entry_round_trips_and_refuses_what_it_never_wrote() {
        let entry = ProbeEntry {
            tiles: EntryTiles {
                colour_mip_count: 6,
                prefilter: vec![1, 2, 3],
                colour: vec![9; 40],
                distance: vec![4; 12],
            },
            share: EntryShare::ranked(&shares(), &[3, 7]).unwrap(),
            clip: ClipNote {
                clipped: 5,
                rays: 64,
                time: std::time::Duration::from_micros(1_234),
            },
        };
        let bytes = entry.to_bytes();
        assert_eq!(bytes.len(), entry_bytes(3 + 40 + 12));
        assert_eq!(ProbeEntry::from_bytes(&bytes), Some(entry));
        assert_eq!(ProbeEntry::from_bytes(&bytes[..bytes.len() - 1]), None);
        let mut longer = bytes.clone();
        longer.push(0);
        assert_eq!(ProbeEntry::from_bytes(&longer), None);
        assert_eq!(ProbeEntry::from_bytes(b"RPS1"), None);
    }

    // Shares store ranks among the referenced lights, so a roster that
    // shifts every light by one resolves to the shifted indices.
    #[test]
    fn shares_store_ranks_and_resolve_through_this_builds_lights() {
        let ranked = EntryShare::ranked(&shares(), &[3, 7]).unwrap();
        assert_eq!(ranked.entries[0].roster_index, 1);
        assert_eq!(ranked.entries[1].roster_index, 0);
        assert!(!ranked.entries[2].is_used());
        let shifted = ranked.resolve(&[4, 8]).unwrap();
        assert_eq!(shifted.entries[0].roster_index, 8);
        assert_eq!(shifted.entries[1].roster_index, 4);
        assert_eq!(shifted.report, shares().report);
        assert_eq!(ranked.resolve(&[4]), None, "a rank past the lights");
        assert_eq!(EntryShare::ranked(&shares(), &[3]), None, "an unreferenced light");
    }
}
