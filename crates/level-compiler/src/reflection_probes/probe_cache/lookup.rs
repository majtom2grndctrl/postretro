// Reflection-probe cache lookup: each probe's ray and identity keys, its summary and entry read and served, and what a capture or judged serve files in place of the parts it supersedes.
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
use super::filing::Filing;
use super::fold::Fold;
use super::identity::IdentityScene;
use super::summary::HitFaceSummary;
use crate::cache::{CacheKey, ProbePart, StageCache};
use crate::geometry::GeometryResult;
use crate::reflection_probes::capture_exclusion::ProbeExclusion;
use crate::reflection_probes::placement::PlacedProbe;
use crate::reflection_probes::prefilter::key_bytes as prefilter_key_bytes;
use crate::reflection_probes::probe_records::{
    CurrentGeometry, ProbeRecordSet, RecordAdmission, Snapshots,
};
use crate::reflection_probes::section_assembly::probe_colour_mip_count;
use crate::reflection_probes::share::ProbeShares;
use crate::reflection_probes::tile::ProbeTile;
use crate::reflection_probes::{STAGE_ID, STAGE_VERSION};

/// One build's probe cache: the cache handle, each key's build-wide part,
/// the full colour chain's prefilter, and the records' geometry and pricing.
/// Built only for a build with a cache, so `--release` and `--no-cache` read
/// and write no probe part.
pub(in crate::reflection_probes) struct ProbeCache<'a> {
    pub(in crate::reflection_probes) cache: &'a StageCache,
    identity: IdentityScene<'a>,
    pub(in crate::reflection_probes) derived: DerivedScene<'a>,
    pub(in crate::reflection_probes) tile: ProbeTile,
    /// The prefilter's key bytes for the full chain, which a probe binding a
    /// world face carries; a mip-0 chain carries none. No key folds a mip
    /// count: each probe's is checked at serve, and a chain cached full
    /// serves truncated to mip 0 for a probe that needs mip 0 alone.
    full_prefilter: Vec<u8>,
    /// This build's static triangles: the stamp `G` and what records
    /// resolve through.
    pub(in crate::reflection_probes) current: CurrentGeometry,
    pub(in crate::reflection_probes) snapshots: Snapshots,
    pub(in crate::reflection_probes) admission: RecordAdmission,
    #[cfg(test)]
    identities: AtomicU64,
}

/// One probe's lookup: its ray key `R`, its identity key `I = H(R, G)`, the
/// summary read under `I`, and, with a summary, its entry key and the lights
/// its derived inputs name.
pub(in crate::reflection_probes) struct Lookup {
    pub(in crate::reflection_probes) ray_key: CacheKey,
    pub(in crate::reflection_probes) identity: CacheKey,
    pub(in crate::reflection_probes) summary: Option<HitFaceSummary>,
    entry: Option<(CacheKey, Derived)>,
    /// The colour mips this probe's classes read
    /// ([`probe_colour_mip_count`]): what it serves and files at.
    mip_count: u32,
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
        current: CurrentGeometry,
        admission: RecordAdmission,
    ) -> Self {
        Self {
            cache,
            identity,
            derived,
            tile,
            full_prefilter: prefilter_key_bytes(tile.full_colour_mip_count(), tile),
            current,
            snapshots: Snapshots::default(),
            admission,
            #[cfg(test)]
            identities: AtomicU64::new(0),
        }
    }

    /// Key `probe`: its ray key, its identity under this build's geometry,
    /// then, when a summary is stored under it, its derived inputs and entry
    /// key. No summary (a geometry edit, or one lost) leaves the probe to its
    /// records or a whole capture.
    pub(in crate::reflection_probes) fn look_up(
        &self,
        probe: &PlacedProbe,
        exclusion: &ProbeExclusion<'_>,
    ) -> Lookup {
        #[cfg(test)]
        self.identities.fetch_add(1, Ordering::Relaxed);
        let ray_key = self.identity.ray_key(probe, exclusion);
        let identity = IdentityScene::identity(&ray_key, &self.current.stamp());
        let summary = self.summary_at(&identity);
        let entry = summary
            .as_ref()
            .and_then(|summary| self.derived.derive(summary, exclusion))
            .map(|derived| (entry_key(&identity, &derived.digest), derived));
        Lookup {
            ray_key,
            identity,
            summary,
            entry,
            mip_count: probe_colour_mip_count(probe, self.tile),
        }
    }

    /// The prefilter key bytes a chain of `mip_count` mips is made under.
    fn prefilter(&self, mip_count: u32) -> &[u8] {
        if mip_count > 1 {
            &self.full_prefilter
        } else {
            &[]
        }
    }

    fn summary_at(&self, identity: &CacheKey) -> Option<HitFaceSummary> {
        self.cache
            .get_probe_part(ProbePart::Summary, identity)
            .and_then(|bytes| {
                let summary = HitFaceSummary::from_bytes(&bytes);
                if summary.is_none() {
                    log::warn!(
                        "[cache] corrupt reflection-probe summary; capturing the probe whole"
                    );
                }
                summary
            })
    }

    /// The probe's entry, served at its own colour mip count. A hit
    /// refreshes the entry and summary it read, and the filing that names
    /// them, so the three age together. A filing missing or naming other
    /// keys (a build stopped before its filing write, or a cache from before
    /// filings) is filed again naming these, and what it named removed.
    pub(in crate::reflection_probes) fn serve(&self, lookup: &Lookup) -> Option<Served> {
        let (key, derived) = lookup.entry.as_ref()?;
        let (served, _) = self.serve_entry(key, derived, lookup.mip_count)?;
        let filing = Filing {
            stamp: self.current.stamp(),
            derived: derived.digest,
        };
        self.refile(lookup, key, filing, None);
        Some(served)
    }

    /// The entry under `key` with its bytes, served at `mip_count`, the
    /// probe's own: whole when its chain matches, truncated to mip 0 when the
    /// probe binds no world face and the chain is full. A chain shorter than
    /// the probe needs, or under another prefilter, misses.
    pub(in crate::reflection_probes) fn serve_entry(
        &self,
        key: &CacheKey,
        derived: &Derived,
        mip_count: u32,
    ) -> Option<(Served, Vec<u8>)> {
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
        let chain =
            |mips| reflection_probe_colour_chain_bytes(IRRADIANCE_FORMAT_BC6H, dimension, mips);
        let whole = colour_mip_count == mip_count && prefilter == self.prefilter(mip_count);
        let truncated = mip_count == 1 && colour_mip_count > 1;
        if !(whole || truncated)
            || Some(colour.len()) != chain(colour_mip_count)
            || Some(distance.len())
                != reflection_probe_distance_tile_bytes(
                    REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
                    dimension,
                )
        {
            return None;
        }
        // Mip 0 leads the chain, encoded from the capture alone.
        colour.truncate(chain(mip_count)?);
        let served = Served {
            colour,
            distance,
            share: share.resolve(&derived.lights)?,
        };
        Some((served, bytes))
    }

    /// File a fresh capture or re-shade of the probe `lookup` keyed, in
    /// order: its `records` (stamped with this build's geometry, after its
    /// snapshot), its entry under the inputs its summary derives, and its
    /// summary, from the `faces` its rays shaded; then, unless the entry or
    /// summary write failed, the removal of the summary and entry its
    /// previous filing named where this build's keys moved them, and its
    /// filing (see [`Self::file`]).
    pub(in crate::reflection_probes) fn store(
        &self,
        lookup: &Lookup,
        exclusion: &ProbeExclusion<'_>,
        faces: &[u32],
        tiles: [&[u8]; 2],
        shares: &ProbeShares,
        records: Option<&ProbeRecordSet>,
    ) {
        let summary = HitFaceSummary::of_faces(self.geometry(), faces.iter().copied());
        // Neither fails by construction: the summary names only this build's
        // faces, and the derived lights hold every light shading reads
        // through them. Were one to fail, the probe would file nothing,
        // records included, so no record set would outlive a missing entry.
        let derived = self.derived.derive(&summary, exclusion);
        let share = derived
            .as_ref()
            .and_then(|derived| EntryShare::ranked(shares, &derived.lights));
        debug_assert!(share.is_some(), "a summary derives its shares' lights");
        let (Some(derived), Some(share)) = (derived, share) else {
            log::warn!(
                "[cache] a reflection probe stores a light its derived inputs do not name; \
                 none of its parts is cached"
            );
            return;
        };
        if let Some(records) = records {
            self.put_records(&lookup.ray_key, records);
        }
        let [colour, distance] = tiles;
        let entry = ProbeEntry::bytes_of(
            lookup.mip_count,
            [self.prefilter(lookup.mip_count), colour, distance],
            &share,
        );
        self.file(lookup, &summary, &derived, Some(entry.as_slice()), None);
    }

    /// Serve the probe from the entry filed under its `records`' stamp, its
    /// summary rebuilt from the `faces` its judged rays shade: a probe whose
    /// records an edit does not reach. Its parts then move to this build's
    /// keys, so the next build finds them without reading records and no
    /// copy is left behind: the entry and summary filed under its identity,
    /// then the records re-stamped with this build's geometry. Filed first,
    /// so a build stopped between them leaves the next one a direct hit.
    ///
    /// When that entry is gone, the one under this build's keys serves: a
    /// twin probe of the same ray key judged earlier in the window moved it
    /// there (and filed everything). A stopped build that moved it had filed
    /// the summary too, so the next build hits directly; this path follows a
    /// stop only when that summary was lost since.
    ///
    /// The entry's home comes from the records' stamp, never the filing's:
    /// an entry filed under a later stamp than its records' (records priced
    /// off, or not re-stamped) was shaded at a geometry the judge never
    /// compared: had an edit reached the probe there and been undone since,
    /// it would serve wrong.
    pub(in crate::reflection_probes) fn serve_judged(
        &self,
        lookup: &Lookup,
        exclusion: &ProbeExclusion<'_>,
        records: &ProbeRecordSet,
        faces: &[u32],
    ) -> Option<Served> {
        let summary = HitFaceSummary::of_faces(self.geometry(), faces.iter().copied());
        let derived = self.derived.derive(&summary, exclusion)?;
        let home = Filing {
            stamp: records.stamp,
            derived: derived.digest,
        };
        let home_key = entry_key(
            &IdentityScene::identity(&lookup.ray_key, &home.stamp),
            &home.derived,
        );
        let moved = records.stamp != self.current.stamp();
        if let Some((served, bytes)) = self.serve_entry(&home_key, &derived, lookup.mip_count) {
            let filed = self.file(
                lookup,
                &summary,
                &derived,
                moved.then_some(bytes.as_slice()),
                Some(home),
            );
            if filed && moved {
                // The judge found every ray as recorded, and a record names
                // its triangle and sides by stable identity: under this
                // build's stamp each names what a fresh trace here would.
                self.put_records(&lookup.ray_key, records);
            }
            return Some(served);
        }
        if !moved {
            return None;
        }
        let now = entry_key(&lookup.identity, &derived.digest);
        let (served, _) = self.serve_entry(&now, &derived, lookup.mip_count)?;
        if !self.snapshots.refiled(&lookup.ray_key)
            && self.file(lookup, &summary, &derived, None, Some(home))
        {
            self.put_records(&lookup.ray_key, records);
        }
        Some(served)
    }

    /// File `records` under the probe's ray key, stamped with this build's
    /// geometry, once that geometry's snapshot is on disk.
    fn put_records(&self, ray_key: &CacheKey, records: &ProbeRecordSet) {
        if self.snapshots.file_current(self.cache, &self.current) {
            let bytes = records.to_bytes_stamped(&self.current.stamp());
            if self
                .cache
                .put_probe_part(ProbePart::Records, ray_key, &bytes)
            {
                self.snapshots.note_refiled(ray_key);
            }
        }
    }

    /// File `entry` (when given) and `summary` under this build's keys, then
    /// the probe's filing (see [`Self::refile`]): whether both are on disk.
    /// A failed write of either files nothing more and removes nothing, so
    /// the parts the previous filing and `home` name stay, the only copy of
    /// an entry a judged serve just read among them. A failed filing write
    /// still removes them, since both are on disk: the old filing then names
    /// removed parts, and the next build to serve or file the probe files it
    /// again.
    fn file(
        &self,
        lookup: &Lookup,
        summary: &HitFaceSummary,
        derived: &Derived,
        entry: Option<&[u8]>,
        home: Option<Filing>,
    ) -> bool {
        let now = entry_key(&lookup.identity, &derived.digest);
        if let Some(entry) = entry
            && !self.cache.put_probe_part(ProbePart::Entry, &now, entry)
        {
            return false;
        }
        if lookup.summary.as_ref() != Some(summary)
            && !self
                .cache
                .put_probe_part(ProbePart::Summary, &lookup.identity, &summary.to_bytes())
        {
            return false;
        }
        let filing = Filing {
            stamp: self.current.stamp(),
            derived: derived.digest,
        };
        self.refile(lookup, &now, filing, home);
        true
    }

    /// Remove the summary and entry the probe's previous filing and `home`
    /// name, where they differ from the summary under its identity and the
    /// entry under `now`, both on disk; then file `filing`, naming those,
    /// under its ray key, unless it is filed already. So a probe keeps one
    /// summary and one entry however its keys move under one ray key: a
    /// light edit moves its entry, a geometry edit both. Removed first, so a
    /// build stopped between the two leaves the previous filing naming
    /// removed parts, which the next build files again, never parts no
    /// filing names. An edit that changes the ray key (box fit, a bound
    /// face, a contact brush) or removes the probe leaves the old ray key's
    /// parts for the sweep.
    fn refile(&self, lookup: &Lookup, now: &CacheKey, filing: Filing, home: Option<Filing>) {
        let previous = self
            .cache
            .get_probe_part(ProbePart::Filing, &lookup.ray_key)
            .and_then(|bytes| {
                let previous = Filing::from_bytes(&bytes);
                if previous.is_none() {
                    log::warn!(
                        "[cache] corrupt reflection-probe filing; filing it again, the parts \
                         it named left for the sweep"
                    );
                }
                previous
            });
        for stale in previous.iter().chain(&home) {
            let identity = IdentityScene::identity(&lookup.ray_key, &stale.stamp);
            let entry = entry_key(&identity, &stale.derived);
            if entry.digest_bytes() != now.digest_bytes() {
                self.cache
                    .remove_superseded_probe_part(ProbePart::Entry, &entry);
            }
            if identity.digest_bytes() != lookup.identity.digest_bytes() {
                self.cache
                    .remove_superseded_probe_part(ProbePart::Summary, &identity);
            }
        }
        if previous != Some(filing) {
            self.cache
                .put_probe_part(ProbePart::Filing, &lookup.ray_key, &filing.to_bytes());
        }
    }

    /// Close the stage's cache work, after every record read and write: see
    /// [`Snapshots::refresh_current`] and [`Snapshots::remove_superseded`].
    pub(in crate::reflection_probes) fn finish(&self) {
        self.snapshots.refresh_current(self.cache, &self.current);
        self.snapshots.remove_superseded(self.cache);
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
fn entry_key(identity: &CacheKey, derived: &[u8; 32]) -> CacheKey {
    let mut fold = Fold::new("reflection probe entry");
    fold.digest(identity.digest_bytes());
    fold.digest(derived);
    CacheKey::new(STAGE_ID, STAGE_VERSION, &fold.finish())
}
