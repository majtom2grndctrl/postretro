// Reflection-probe cache lookup: each probe's summary and entry read and served, and what a fresh capture writes.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)

#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};

use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, reflection_probe_colour_chain_bytes,
    reflection_probe_distance_tile_bytes,
};

use super::derived::{Derived, DerivedScene};
use super::entry::{EntryShare, EntryTiles, ProbeEntry};
use super::fold::Fold;
use super::identity::IdentityScene;
use super::summary::Summary;
use crate::cache::{CacheKey, ProbePart, StageCache};
use crate::reflection_probes::capture_exclusion::ProbeExclusion;
use crate::reflection_probes::placement::PlacedProbe;
use crate::reflection_probes::prefilter::key_bytes as prefilter_key_bytes;
use crate::reflection_probes::share::ProbeShares;
use crate::reflection_probes::tile::ProbeTile;
use crate::reflection_probes::{STAGE_ID, STAGE_VERSION};

/// One build's probe cache: the cache handle, each key's build-wide part,
/// and the section's colour chain. Built only for a build with a cache, so
/// `--release` and `--no-cache` read and write no probe part.
pub(in crate::reflection_probes) struct ProbeCache<'a> {
    cache: &'a StageCache,
    identity: IdentityScene<'a>,
    derived: DerivedScene<'a>,
    tile: ProbeTile,
    /// The section's colour mip count, which no key folds: a chain cached at
    /// the full count serves truncated to mip 0 when the count falls to 1.
    mip_count: u32,
    /// The prefilter's key bytes at `mip_count`; empty at 1.
    prefilter: Vec<u8>,
    #[cfg(test)]
    identities: AtomicU64,
}

/// One probe's lookup: its identity key, the summary read under it, and,
/// with a summary, its entry key and the lights its derived inputs name.
pub(in crate::reflection_probes) struct Lookup {
    identity: CacheKey,
    summary: Option<Summary>,
    entry: Option<(CacheKey, Derived)>,
}

/// A probe served from its entry: what the section stores of it.
pub(in crate::reflection_probes) struct Served {
    pub(in crate::reflection_probes) colour: Vec<u8>,
    pub(in crate::reflection_probes) distance: Vec<u8>,
    pub(in crate::reflection_probes) share: ProbeShares,
}

impl<'a> ProbeCache<'a> {
    pub(in crate::reflection_probes) fn new(
        cache: &'a StageCache,
        identity: IdentityScene<'a>,
        derived: DerivedScene<'a>,
        tile: ProbeTile,
        mip_count: u32,
    ) -> Self {
        Self {
            cache,
            identity,
            derived,
            tile,
            mip_count,
            prefilter: if mip_count > 1 {
                prefilter_key_bytes(mip_count, tile)
            } else {
                Vec::new()
            },
            #[cfg(test)]
            identities: AtomicU64::new(0),
        }
    }

    /// Key `probe`: its identity, then, when a summary is stored under it,
    /// its derived inputs and entry key. No summary (a geometry edit, or one
    /// lost) leaves the probe to capture whole.
    pub(in crate::reflection_probes) fn look_up(
        &self,
        probe: &PlacedProbe,
        exclusion: &ProbeExclusion<'_>,
    ) -> Lookup {
        #[cfg(test)]
        self.identities.fetch_add(1, Ordering::Relaxed);
        let identity = self.identity.key(probe, exclusion);
        let summary = self
            .cache
            .get_probe_part(ProbePart::Summary, &identity)
            .and_then(|bytes| {
                let summary = Summary::from_bytes(&bytes);
                if summary.is_none() {
                    log::warn!("[cache] corrupt reflection-probe summary; capturing the probe whole");
                }
                summary
            });
        let entry = summary
            .as_ref()
            .and_then(|summary| self.derived.derive(summary, exclusion))
            .map(|derived| (entry_key(&identity, &derived), derived));
        Lookup {
            identity,
            summary,
            entry,
        }
    }

    /// The probe's entry, served at the section's colour mip count: whole
    /// when its chain matches, truncated to mip 0 when the section binds no
    /// world face and the chain is full. A chain shorter than the section
    /// needs, or under another prefilter, misses.
    pub(in crate::reflection_probes) fn serve(&self, lookup: &Lookup) -> Option<Served> {
        let (key, derived) = lookup.entry.as_ref()?;
        let bytes = self.cache.get_probe_part(ProbePart::Entry, key)?;
        let Some(ProbeEntry { tiles, share }) = ProbeEntry::from_bytes(&bytes) else {
            log::warn!("[cache] corrupt reflection-probe entry; capturing the probe whole");
            return None;
        };
        let EntryTiles {
            colour_mip_count,
            prefilter,
            mut colour,
            distance,
        } = tiles;
        let dimension = self.tile.dimension();
        let chain = |mips| reflection_probe_colour_chain_bytes(IRRADIANCE_FORMAT_BC6H, dimension, mips);
        let whole = colour_mip_count == self.mip_count && prefilter == self.prefilter;
        let truncated = self.mip_count == 1 && colour_mip_count > 1;
        if !(whole || truncated)
            || Some(colour.len()) != chain(colour_mip_count)
            || Some(distance.len())
                != reflection_probe_distance_tile_bytes(REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1, dimension)
        {
            return None;
        }
        // Mip 0 leads the chain, encoded from the capture alone.
        colour.truncate(chain(self.mip_count)?);
        Some(Served {
            colour,
            distance,
            share: share.resolve(&derived.lights)?,
        })
    }

    /// File a fresh capture of the probe `lookup` keyed: its summary from
    /// the `faces` its rays shaded, and its entry under the inputs that
    /// summary derives. A summary equal to the one read is not rewritten.
    pub(in crate::reflection_probes) fn store(
        &self,
        lookup: &Lookup,
        exclusion: &ProbeExclusion<'_>,
        faces: &[u32],
        colour: &[u8],
        distance: &[u8],
        shares: &ProbeShares,
    ) {
        let geometry = self.derived_geometry();
        let summary = Summary::of_faces(geometry, faces.iter().copied());
        let Some(derived) = self.derived.derive(&summary, exclusion) else {
            return;
        };
        let Some(share) = EntryShare::ranked(shares, &derived.lights) else {
            log::warn!(
                "[cache] a reflection probe stores a light its derived inputs do not name; \
                 its entry is not cached"
            );
            return;
        };
        let entry = ProbeEntry::bytes_of(
            self.mip_count,
            [&self.prefilter, colour, distance],
            &share,
        );
        self.cache
            .put_probe_part(ProbePart::Entry, &entry_key(&lookup.identity, &derived), &entry);
        if lookup.summary.as_ref() != Some(&summary) {
            self.cache
                .put_probe_part(ProbePart::Summary, &lookup.identity, &summary.to_bytes());
        }
    }

    fn derived_geometry(&self) -> &crate::geometry::GeometryResult {
        self.identity.geometry()
    }

    /// Key and derive operations so far: one per identity key, plus every
    /// face, lattice probe, delta cell and sdf window derived.
    #[cfg(test)]
    pub(in crate::reflection_probes) fn key_work(&self) -> u64 {
        self.identities.load(Ordering::Relaxed) + self.derived.work()
    }
}

/// `E = H(I, D)`: a probe's entry key from its identity and the digest of
/// what its shading can read.
fn entry_key(identity: &CacheKey, derived: &Derived) -> CacheKey {
    let mut fold = Fold::new("reflection probe entry");
    fold.digest(identity.digest_bytes());
    fold.digest(&derived.digest);
    CacheKey::new(STAGE_ID, STAGE_VERSION, &fold.finish())
}
