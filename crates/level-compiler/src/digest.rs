// Digest-once stage-key inputs: one blake3 digest per final section and per geometry state.
// See: context/lib/build_pipeline.md §Build Cache (Key inputs)

mod geometry;
mod sections;

#[cfg(test)]
mod key_gate_tests;
#[cfg(test)]
mod revert_tests;
#[cfg(test)]
mod test_fixtures;
#[cfg(test)]
mod tests;

use std::io::{self, Write};
use std::ops::Deref;
use std::sync::OnceLock;

pub(crate) use geometry::{
    GeometryDigests, GeometryState, LazyGeometryDigests, SurfaceDigests, fold_see_through,
};

/// Bytes the writer gathers before feeding the hasher, so record-sized
/// writes reach blake3 as large, SIMD-friendly updates.
const CHUNK_BYTES: usize = 1 << 20;

/// blake3 over a value's canonical bytes: a section's wire bytes, or one
/// geometry component's postcard bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Digest([u8; 32]);

impl Digest {
    pub(crate) fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// One labelled input of a key, by its digest.
pub(crate) fn fold(hasher: &mut blake3::Hasher, label: &str, digest: Digest) {
    hasher.update(label.as_bytes());
    hasher.update(digest.as_bytes());
}

/// An `io::Write` (and postcard flavor) that hashes what it is given. Small
/// writes gather into fixed chunks; large ones feed the hasher directly.
/// The digest is the same however the bytes were split.
pub(crate) struct DigestWriter {
    hasher: blake3::Hasher,
    chunk: Vec<u8>,
}

impl DigestWriter {
    pub(crate) fn new() -> Self {
        Self {
            hasher: blake3::Hasher::new(),
            chunk: Vec::with_capacity(CHUNK_BYTES),
        }
    }

    pub(crate) fn finish(mut self) -> Digest {
        self.feed_chunk();
        Digest(*self.hasher.finalize().as_bytes())
    }

    // Serial on purpose: a key digest runs outside any governor permit, so
    // a parallel hash would take cores `-j` does not grant.
    fn feed(hasher: &mut blake3::Hasher, bytes: &[u8]) {
        hasher.update(bytes);
    }

    fn feed_chunk(&mut self) {
        Self::feed(&mut self.hasher, &self.chunk);
        self.chunk.clear();
    }

    fn take(&mut self, bytes: &[u8]) {
        if bytes.len() >= CHUNK_BYTES {
            self.feed_chunk();
            Self::feed(&mut self.hasher, bytes);
            return;
        }
        if self.chunk.len() + bytes.len() > CHUNK_BYTES {
            self.feed_chunk();
        }
        self.chunk.extend_from_slice(bytes);
    }
}

impl Write for DigestWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.take(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl postcard::ser_flavors::Flavor for &mut DigestWriter {
    type Output = ();

    fn try_push(&mut self, byte: u8) -> postcard::Result<()> {
        self.take(&[byte]);
        Ok(())
    }

    fn try_extend(&mut self, bytes: &[u8]) -> postcard::Result<()> {
        self.take(bytes);
        Ok(())
    }

    fn finalize(self) -> postcard::Result<()> {
        Ok(())
    }
}

/// What a digest was taken of: the test counter's key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DigestSubject {
    Lightmap,
    AnimatedLightWeightMaps,
    /// Id 24 as it ships, after the unlit-chunk cull.
    AnimatedLightChunks,
    /// Id 24 as the weight-map bake places it, before the cull.
    PlacedAnimatedLightChunks,
    DeltaShVolumes,
    OctahedralShVolume,
    EnvironmentVolumes,
    ProbeDepthTiles,
    Portals,
    CellLocator,
    Teleporters,
    Geometry(GeometryState),
    /// Id 34 as the SH base baked it, before the SH analysis packs it.
    PreAnalysisShVolume,
    /// Id 35 as its bake left it, before the SH analysis packs it.
    PreAnalysisDirectShVolume,
    /// Id 27 as its bake left it, before the exact-zero drop.
    PreAnalysisDeltaShVolumes,
    /// Id 40 as the plan selected it and the id-41 bake kept it.
    PreAnalysisEntityShadowLights,
    /// Id 41 as its bake left it, before the exact-zero drop.
    PreAnalysisDirectShDeltaVolumes,
    /// Id 45 as its bake left it, before the exact-zero drop.
    PreAnalysisAnimatedDirectShDeltaVolumes,
    /// Id 57 with its own-tile flags clear, as the storage classifiers read it.
    ProvisionalMoverProbeChannel,
}

impl DigestSubject {
    #[cfg(test)]
    pub(crate) const COUNT: usize = 22;

    #[cfg(test)]
    pub(crate) fn slot(self) -> usize {
        match self {
            Self::Lightmap => 0,
            Self::AnimatedLightWeightMaps => 1,
            Self::AnimatedLightChunks => 2,
            Self::PlacedAnimatedLightChunks => 3,
            Self::DeltaShVolumes => 4,
            Self::OctahedralShVolume => 5,
            Self::EnvironmentVolumes => 6,
            Self::ProbeDepthTiles => 7,
            Self::Portals => 8,
            Self::CellLocator => 9,
            Self::Teleporters => 10,
            Self::Geometry(GeometryState::PreAtlas) => 11,
            Self::Geometry(GeometryState::Prepared) => 12,
            Self::Geometry(GeometryState::PreCut) => 13,
            Self::Geometry(GeometryState::Stamped) => 14,
            Self::PreAnalysisShVolume => 15,
            Self::PreAnalysisDirectShVolume => 16,
            Self::PreAnalysisDeltaShVolumes => 17,
            Self::PreAnalysisEntityShadowLights => 18,
            Self::PreAnalysisDirectShDeltaVolumes => 19,
            Self::PreAnalysisAnimatedDirectShDeltaVolumes => 20,
            Self::ProvisionalMoverProbeChannel => 21,
        }
    }
}

/// Count one digest of `subject` on this thread (tests only).
fn count(subject: DigestSubject) {
    #[cfg(test)]
    crate::bake_counters::bump(|counts| counts.digests.add(subject));
    #[cfg(not(test))]
    let _ = subject;
}

/// A value a stage key reads by digest.
pub(crate) trait Digestible {
    const SUBJECT: DigestSubject;

    /// Stream the canonical bytes, a section's wire bytes. Refuses what the
    /// section's own encoder refuses.
    fn write_canonical(&self, out: &mut DigestWriter) -> anyhow::Result<()>;
}

/// An absent section hashes as no bytes.
impl<T: Digestible> Digestible for Option<T> {
    const SUBJECT: DigestSubject = T::SUBJECT;

    fn write_canonical(&self, out: &mut DigestWriter) -> anyhow::Result<()> {
        match self {
            Some(value) => value.write_canonical(out),
            None => Ok(()),
        }
    }
}

/// A final section beside its digest. The digest is taken on the first
/// [`Digested::digest`] and kept, so every key that reads the section folds
/// one digest and a build without a cache hashes nothing.
pub(crate) struct Digested<'a, T> {
    value: &'a T,
    subject: DigestSubject,
    digest: OnceLock<Result<Digest, String>>,
}

impl<'a, T: Digestible> Digested<'a, T> {
    pub(crate) fn new(value: &'a T) -> Self {
        Self::counted_as(value, T::SUBJECT)
    }

    /// [`Self::new`] for a section a build digests at two points, counted
    /// under the subject of the point it stands for.
    pub(crate) fn counted_as(value: &'a T, subject: DigestSubject) -> Self {
        Self {
            value,
            subject,
            digest: OnceLock::new(),
        }
    }

    pub(crate) fn digest(&self) -> anyhow::Result<Digest> {
        self.digest
            .get_or_init(|| {
                count(self.subject);
                let mut out = DigestWriter::new();
                self.value
                    .write_canonical(&mut out)
                    .map(|()| out.finish())
                    .map_err(|error| format!("{error:#}"))
            })
            .clone()
            .map_err(anyhow::Error::msg)
    }
}

impl<T> Deref for Digested<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.value
    }
}
