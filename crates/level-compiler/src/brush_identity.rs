// Stable brush and brush-side identity: content digests that survive a re-save, which reorders brushes and their sides.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality, Stable identity)

use crate::geometry::SourceSideDigest;
use crate::map_data::{BrushSide, BrushVolume};

/// A brush side's stable identity: its polygon's order-free digest
/// ([`SourceSideDigest`]) and its texture name's. Coincident sides with
/// different textures differ; a re-save that reorders sides or their plane
/// points moves no id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct StableSideId {
    pub(crate) polygon: u128,
    pub(crate) texture: u64,
}

impl StableSideId {
    pub(crate) fn of(side: &BrushSide) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro stable identity: side texture v1\0");
        hasher.update(side.texture.as_bytes());
        let bytes = hasher.finalize();
        Self {
            polygon: SourceSideDigest::of_polygon(&side.vertices).0,
            texture: u64::from_le_bytes(bytes.as_bytes()[..8].try_into().expect("8 of 32 bytes")),
        }
    }
}

/// A brush's stable identity: the digest of its non-degenerate sides'
/// identities as a set. Two brushes equal in every side tie; their hulls
/// and surfaces are equal, so a tie between them decides nothing a capture
/// reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct StableBrushId(pub(crate) u128);

impl StableBrushId {
    pub(crate) fn of(brush: &BrushVolume) -> Self {
        let mut sides: Vec<StableSideId> = brush
            .sides
            .iter()
            .filter(|side| side.vertices.len() >= 3)
            .map(StableSideId::of)
            .collect();
        sides.sort_unstable();
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro stable identity: brush v1\0");
        for side in sides {
            hasher.update(&side.polygon.to_le_bytes());
            hasher.update(&side.texture.to_le_bytes());
        }
        let bytes = hasher.finalize();
        Self(u128::from_le_bytes(
            bytes.as_bytes()[..16].try_into().expect("16 of 32 bytes"),
        ))
    }

    /// Every brush's identity, index-aligned with `brushes`.
    pub(crate) fn of_all(brushes: &[BrushVolume]) -> Vec<Self> {
        brushes.iter().map(Self::of).collect()
    }
}

#[cfg(test)]
#[path = "brush_identity_tests.rs"]
mod tests;
