// Reflection-probe cache lookup: each probe's ray and identity keys, its summary and entry read and served, and what a fresh capture writes.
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
use super::summary::HitFaceSummary;
use crate::cache::{CacheKey, ProbePart, StageCache};
use crate::geometry::GeometryResult;
use crate::reflection_probes::capture_exclusion::ProbeExclusion;
use crate::reflection_probes::placement::PlacedProbe;
use crate::reflection_probes::prefilter::key_bytes as prefilter_key_bytes;
use crate::reflection_probes::probe_reach::{
    ClipNote, GeometryScope, TriangleSet, shadow_boxes, with_shadow,
};
use crate::reflection_probes::probe_records::{
    CurrentGeometry, ProbeRecordSet, RecordAdmission, Snapshots, Stamp,
};
use crate::reflection_probes::share::ProbeShares;
use crate::reflection_probes::tile::ProbeTile;
use crate::reflection_probes::{STAGE_ID, STAGE_VERSION};

/// One build's probe cache: the cache handle, each key's build-wide part,
/// the section's colour chain, and the records' geometry and pricing. Built
/// only for a build with a cache, so `--release` and `--no-cache` read and
/// write no probe part.
pub(in crate::reflection_probes) struct ProbeCache<'a> {
    pub(in crate::reflection_probes) cache: &'a StageCache,
    identity: IdentityScene<'a>,
    pub(in crate::reflection_probes) derived: DerivedScene<'a>,
    pub(in crate::reflection_probes) tile: ProbeTile,
    /// The section's colour mip count, which no key folds: a chain cached at
    /// the full count serves truncated to mip 0 when the count falls to 1.
    mip_count: u32,
    /// The prefilter's key bytes at `mip_count`; empty at 1.
    prefilter: Vec<u8>,
    /// This build's static triangles: the stamp `G` and what records
    /// resolve through.
    pub(in crate::reflection_probes) current: CurrentGeometry,
    pub(in crate::reflection_probes) snapshots: Snapshots,
    pub(in crate::reflection_probes) admission: RecordAdmission,
    #[cfg(test)]
    identities: AtomicU64,
}

/// One probe's lookup: its ray key `R`, the static triangles its keys read,
/// its identity key `I = H(R, G)`, the summary read under `I`, and, with a
/// summary, its entry key and the lights its derived inputs name.
pub(in crate::reflection_probes) struct Lookup {
    pub(in crate::reflection_probes) ray_key: CacheKey,
    pub(in crate::reflection_probes) scope: GeometryScope,
    pub(in crate::reflection_probes) identity: CacheKey,
    pub(in crate::reflection_probes) summary: Option<HitFaceSummary>,
    entry: Option<(CacheKey, Derived)>,
}

/// A probe served from its entry: what the section stores of it.
pub(in crate::reflection_probes) struct Served {
    pub(in crate::reflection_probes) colour: Vec<u8>,
    pub(in crate::reflection_probes) distance: Vec<u8>,
    pub(in crate::reflection_probes) share: ProbeShares,
    /// What its capture clipped, as the entry kept it.
    pub(in crate::reflection_probes) clip: ClipNote,
}

impl<'a> ProbeCache<'a> {
    pub(in crate::reflection_probes) fn new(
        cache: &'a StageCache,
        identity: IdentityScene<'a>,
        derived: DerivedScene<'a>,
        tile: ProbeTile,
        mip_count: u32,
        current: CurrentGeometry,
        admission: RecordAdmission,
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
            current,
            snapshots: Snapshots::default(),
            admission,
            #[cfg(test)]
            identities: AtomicU64::new(0),
        }
    }

    /// Key `probe` at its `exclusion`'s reach: its ray key, its identity
    /// under this build's triangles in its scope, then, when a summary is
    /// stored under it, its derived inputs and entry key. No summary (a
    /// geometry edit in its scope, or one lost) leaves the probe to its
    /// records or a whole capture.
    pub(in crate::reflection_probes) fn look_up(
        &self,
        probe: &PlacedProbe,
        exclusion: &ProbeExclusion<'_>,
    ) -> Lookup {
        #[cfg(test)]
        self.identities.fetch_add(1, Ordering::Relaxed);
        let ray_key = self.identity.ray_key(probe, exclusion);
        let scope = GeometryScope::of(probe, exclusion.reach());
        let identity = IdentityScene::identity(&ray_key, &self.current.set().scope_digest(&scope));
        let summary = self.summary_at(&identity);
        let entry = summary
            .as_ref()
            .and_then(|summary| self.derive(summary, exclusion, &scope, self.current.set()))
            .map(|derived| (entry_key(&identity, &derived), derived));
        Lookup {
            ray_key,
            scope,
            identity,
            summary,
            entry,
        }
    }

    /// What `summary`'s shading reads, over the static triangles `set`: its
    /// derived inputs, and for a clipped probe the triangles its shadow
    /// segments can meet, which no reach box holds.
    fn derive(
        &self,
        summary: &HitFaceSummary,
        exclusion: &ProbeExclusion<'_>,
        scope: &GeometryScope,
        set: &TriangleSet,
    ) -> Option<Derived> {
        let mut derived = self.derived.derive(summary, exclusion)?;
        if let GeometryScope::Reach(_) = scope {
            let boxes = shadow_boxes(&self.derived, summary)?;
            derived.digest = with_shadow(derived.digest, set.digest_within(&boxes));
        }
        Some(derived)
    }

    /// The identity key and derived inputs `lookup`'s probe had over the
    /// geometry its records' `stamp` names; `None` when that geometry is
    /// lost or a summary face is not in this build's.
    fn keys_at(
        &self,
        lookup: &Lookup,
        exclusion: &ProbeExclusion<'_>,
        summary: &HitFaceSummary,
        stamp: &Stamp,
    ) -> Option<(CacheKey, Derived)> {
        let set = stamp.triangles(&self.current)?;
        let identity = IdentityScene::identity(&lookup.ray_key, &set.scope_digest(&lookup.scope));
        let derived = self.derive(summary, exclusion, &lookup.scope, set)?;
        Some((identity, derived))
    }

    fn summary_at(&self, identity: &CacheKey) -> Option<HitFaceSummary> {
        self.cache
            .get_probe_part(ProbePart::Summary, identity)
            .and_then(|bytes| {
                let summary = HitFaceSummary::from_bytes(&bytes);
                if summary.is_none() {
                    log::warn!("[cache] corrupt reflection-probe summary; capturing the probe whole");
                }
                summary
            })
    }

    /// The probe's entry, served at the section's colour mip count.
    pub(in crate::reflection_probes) fn serve(&self, lookup: &Lookup) -> Option<Served> {
        let (key, derived) = lookup.entry.as_ref()?;
        self.serve_entry(key, derived).map(|(served, _)| served)
    }

    /// The entry under `key` with its bytes, served at the section's colour
    /// mip count: whole when its chain matches, truncated to mip 0 when the
    /// section binds no world face and the chain is full. A chain shorter
    /// than the section needs, or under another prefilter, misses.
    pub(in crate::reflection_probes) fn serve_entry(
        &self,
        key: &CacheKey,
        derived: &Derived,
    ) -> Option<(Served, Vec<u8>)> {
        let bytes = self.cache.get_probe_part(ProbePart::Entry, key)?;
        let Some(ProbeEntry { tiles, share, clip }) = ProbeEntry::from_bytes(&bytes) else {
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
        let served = Served {
            colour,
            distance,
            share: share.resolve(&derived.lights)?,
            clip,
        };
        Some((served, bytes))
    }

    /// File a fresh capture or re-shade of the probe `lookup` keyed, in
    /// order: its `records` (stamped with this build's geometry, after its
    /// snapshot), its entry under the inputs its summary derives, then its
    /// summary, from the `faces` its rays shaded. A summary equal to the one
    /// read is not rewritten. With `superseded`, the summary and entry filed
    /// under the probe's records' earlier stamp are removed: its new records
    /// replace those. The entry keeps `clip`, what its capture clipped.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::reflection_probes) fn store(
        &self,
        lookup: &Lookup,
        exclusion: &ProbeExclusion<'_>,
        faces: &[u32],
        tiles: [&[u8]; 2],
        shares: &ProbeShares,
        clip: ClipNote,
        records: Option<&ProbeRecordSet>,
        superseded: Option<[u8; 32]>,
    ) {
        if let Some(records) = records
            && self.snapshots.file_current(self.cache, &self.current)
        {
            self.cache
                .put_probe_part(ProbePart::Records, &lookup.ray_key, &records.to_bytes());
        }
        let summary = HitFaceSummary::of_faces(self.geometry(), faces.iter().copied());
        let Some(derived) = self.derive(&summary, exclusion, &lookup.scope, self.current.set())
        else {
            return;
        };
        let Some(share) = EntryShare::ranked(shares, &derived.lights) else {
            log::warn!(
                "[cache] a reflection probe stores a light its derived inputs do not name; \
                 its entry is not cached"
            );
            return;
        };
        let [colour, distance] = tiles;
        let entry = ProbeEntry::bytes_of(
            self.mip_count,
            [&self.prefilter, colour, distance],
            &share,
            &clip,
        );
        self.cache
            .put_probe_part(ProbePart::Entry, &entry_key(&lookup.identity, &derived), &entry);
        if lookup.summary.as_ref() != Some(&summary) {
            self.cache
                .put_probe_part(ProbePart::Summary, &lookup.identity, &summary.to_bytes());
        }
        if let Some(stamp) = superseded {
            let stamp = self.snapshots.stamp(self.cache, &self.current, stamp);
            if let Some((old, derived)) = self.keys_at(lookup, exclusion, &summary, &stamp)
                && old.digest_bytes() != lookup.identity.digest_bytes()
            {
                self.cache
                    .remove_superseded_probe_part(ProbePart::Entry, &entry_key(&old, &derived));
                self.cache
                    .remove_superseded_probe_part(ProbePart::Summary, &old);
            }
        }
    }

    /// Serve the probe from the entry filed under its records' `stamp`, its
    /// summary rebuilt from the `faces` its judged rays shade: a probe whose
    /// records an edit does not reach. The entry and summary are filed again
    /// under this build's keys, so the next build finds them without reading
    /// records; the stamp's own stay for a later build's judge.
    pub(in crate::reflection_probes) fn serve_judged(
        &self,
        lookup: &Lookup,
        exclusion: &ProbeExclusion<'_>,
        stamp: &Stamp,
        faces: &[u32],
    ) -> Option<Served> {
        let summary = HitFaceSummary::of_faces(self.geometry(), faces.iter().copied());
        let (home_identity, home_derived) = self.keys_at(lookup, exclusion, &summary, stamp)?;
        let home = entry_key(&home_identity, &home_derived);
        let (served, bytes) = self.serve_entry(&home, &home_derived)?;
        let derived = self.derive(&summary, exclusion, &lookup.scope, self.current.set())?;
        let now = entry_key(&lookup.identity, &derived);
        if now.digest_bytes() != home.digest_bytes() {
            self.cache.put_probe_part(ProbePart::Entry, &now, &bytes);
        }
        if lookup.summary.as_ref() != Some(&summary) {
            self.cache
                .put_probe_part(ProbePart::Summary, &lookup.identity, &summary.to_bytes());
        }
        Some(served)
    }

    pub(in crate::reflection_probes) fn geometry(&self) -> &GeometryResult {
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
