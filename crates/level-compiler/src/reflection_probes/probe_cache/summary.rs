// Reflection-probe hit-face summary: the stable ids of the faces a probe's primary rays hit, or read through the leak guard or a fill.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)

use crate::geometry::{GeometryResult, StableFaceId};

/// Summary magic, ahead of the face count.
const MAGIC: &[u8; 4] = b"RPS1";
/// Bytes one face takes: its geometry part, then its variant.
const FACE_BYTES: usize = 16 + 8;

/// A probe's hit faces by stable identity, sorted and deduplicated. It holds
/// face ids only: the lighting structures each face reads are derived when
/// builds are compared, never stored: the summary records what a ray
/// reached, not what shading read. Under one identity key the primary rays
/// are fixed, so the summary is exact for any build sharing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::reflection_probes) struct HitFaceSummary {
    faces: Vec<StableFaceId>,
}

impl HitFaceSummary {
    /// The summary of the shaded `faces` (Geometry face indices, any order,
    /// repeats allowed).
    pub(in crate::reflection_probes) fn of_faces(
        geometry: &GeometryResult,
        faces: impl IntoIterator<Item = u32>,
    ) -> Self {
        let mut faces: Vec<StableFaceId> = faces
            .into_iter()
            .map(|face| geometry.face_id(face as usize))
            .collect();
        faces.sort_unstable();
        faces.dedup();
        Self { faces }
    }

    pub(in crate::reflection_probes) fn faces(&self) -> &[StableFaceId] {
        &self.faces
    }

    pub(super) fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(MAGIC.len() + 8 + self.faces.len() * FACE_BYTES);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&(self.faces.len() as u64).to_le_bytes());
        for face in &self.faces {
            out.extend_from_slice(&face.geometry.to_le_bytes());
            out.extend_from_slice(&face.variant.to_le_bytes());
        }
        out
    }

    /// `None` for bytes no [`Self::to_bytes`] wrote, or faces out of order.
    pub(super) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let rest = bytes.strip_prefix(MAGIC)?;
        let (count, rest) = rest.split_first_chunk::<8>()?;
        let count = usize::try_from(u64::from_le_bytes(*count)).ok()?;
        if rest.len() != count.checked_mul(FACE_BYTES)? {
            return None;
        }
        let faces: Vec<StableFaceId> = rest
            .as_chunks::<FACE_BYTES>()
            .0
            .iter()
            .map(|chunk| {
                let (geometry, variant) = chunk.split_at(16);
                StableFaceId {
                    geometry: u128::from_le_bytes(geometry.try_into().expect("16 bytes")),
                    variant: u64::from_le_bytes(variant.try_into().expect("8 bytes")),
                }
            })
            .collect();
        faces
            .windows(2)
            .all(|pair| pair[0] < pair[1])
            .then_some(Self { faces })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn face(geometry: u128, variant: u64) -> StableFaceId {
        StableFaceId { geometry, variant }
    }

    #[test]
    fn a_summary_round_trips_and_refuses_what_it_never_wrote() {
        let summary = HitFaceSummary {
            faces: vec![face(1, 0), face(1, 2), face(u128::MAX, 7)],
        };
        let bytes = summary.to_bytes();
        assert_eq!(bytes.len(), 4 + 8 + 3 * FACE_BYTES, "24 B per face");
        assert_eq!(HitFaceSummary::from_bytes(&bytes), Some(summary));
        assert_eq!(HitFaceSummary::from_bytes(&bytes[..bytes.len() - 1]), None);
        let unsorted = HitFaceSummary {
            faces: vec![face(2, 0), face(1, 0)],
        };
        assert_eq!(HitFaceSummary::from_bytes(&unsorted.to_bytes()), None);
        assert_eq!(HitFaceSummary::from_bytes(b"RPE1"), None);
    }
}
