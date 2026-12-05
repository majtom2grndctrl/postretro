// How the SH base stage keeps its ray records this build: off, past the ceiling, or a session.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use super::super::patches::PatchSet;
use super::buckets::{patch_buckets, probe_bricks};
use super::locality::{RayRecordLocality, RecordOutcome};
use super::session::{RecordSession, manifest_identity, manifest_key, write_past_ceiling_manifest};
use crate::cache::{RayRecordVerdict, StageCache};
use crate::sh_bake::{ProbeGridLayout, RaytracingCtx};

/// The SH base stage's ray records for one gather.
pub(crate) enum StageRecords<'a> {
    /// No cache: nothing is read or kept.
    Off,
    /// Priced past the ceiling at the SH base gate: SH traces whole, and
    /// the build leaves a manifest with no chunk.
    PastCeiling(&'a StageCache),
    Session(Box<RecordSession<'a>>),
}

impl<'a> StageRecords<'a> {
    /// Open this gather's records: a session over the patch buckets and
    /// probe bricks when `cache` keeps them and the gate priced them under
    /// the ceiling. `patch_records` is whether the later bounces trace.
    /// Opened only when the id-34 volume missed, so a gather past the
    /// ceiling warns here that SH bakes whole; a volume hit never does.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open(
        cache: Option<&'a StageCache>,
        verdict: RayRecordVerdict,
        ctx: &RaytracingCtx<'a>,
        patches: &PatchSet,
        layout: &ProbeGridLayout,
        probe_spacing: f32,
        patch_records: bool,
    ) -> Self {
        let Some(cache) = cache else {
            return Self::Off;
        };
        if verdict == RayRecordVerdict::PastCeiling {
            cache.note_sh_baked_past_ceiling();
            return Self::PastCeiling(cache);
        }
        Self::Session(Box::new(RecordSession::open(
            cache,
            ctx,
            layout,
            probe_spacing,
            patch_records,
            if patch_records {
                patch_buckets(patches)
            } else {
                Vec::new()
            },
            probe_bricks(layout),
        )))
    }

    pub(crate) fn session(&self) -> Option<&RecordSession<'a>> {
        match self {
            Self::Session(session) => Some(session),
            _ => None,
        }
    }

    /// Write what the build keeps and log its counts: the session's
    /// manifest, or past the ceiling the manifest with no chunk. Returns the
    /// counts and what the gathered volume lists: the key input of the
    /// manifest written and of every ray-chunk memo entry the build used.
    pub(crate) fn finish(
        self,
        ctx: &RaytracingCtx<'_>,
        layout: &ProbeGridLayout,
        probe_spacing: f32,
    ) -> (RayRecordLocality, VolumeListing) {
        let (locality, listing) = match self {
            Self::Off => (RayRecordLocality::default(), VolumeListing::default()),
            Self::PastCeiling(cache) => (
                RayRecordLocality::with_outcome(RecordOutcome::PastCeiling),
                VolumeListing {
                    manifest: Some(write_past_ceiling_manifest(
                        cache,
                        ctx.geometry,
                        layout,
                        probe_spacing,
                    )),
                    chunks: Vec::new(),
                },
            ),
            Self::Session(session) => {
                let manifest = Some(session.manifest_input());
                let (locality, chunks) = session.finish(layout);
                (locality, VolumeListing { manifest, chunks })
            }
        };
        locality.log();
        (locality, listing)
    }
}

/// What the gathered volume's entry lists of the records its gather used:
/// the key input of the ray-record manifest it left, and of every ray-chunk
/// memo entry it read or wrote, sorted, once each. A volume hit marks them
/// used, so the next edit finds them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VolumeListing {
    pub(crate) manifest: Option<[u8; 32]>,
    pub(crate) chunks: Vec<[u8; 32]>,
}

/// On a volume hit, count the manifest the volume lists as this build's
/// use, so its chunks stay this map's newest references, and every
/// ray-chunk memo entry it lists, so the next edit's chunks hit.
pub(crate) fn mark_listed_manifest(
    cache: &StageCache,
    listing: &VolumeListing,
) -> RayRecordLocality {
    super::chunk_memo::mark_listed(cache, &listing.chunks);
    if let Some(input) = listing.manifest {
        cache.mark_manifest_used(
            &manifest_key(&input),
            &manifest_identity(cache, crate::ray_traversal::TRACER_EPOCH),
        );
    }
    let locality = RayRecordLocality::with_outcome(RecordOutcome::VolumeHit);
    locality.log();
    locality
}
