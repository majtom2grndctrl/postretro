// Named ReflectionProbes (id 54) refusals: the decoder's checks and the
// loader's checks against Geometry (id 17) and Cells.
// See: context/lib/build_pipeline.md §PRL section IDs

use thiserror::Error;

use super::ReflectionProbeClass;

/// Every way id 54 refuses a level. Each message names the section.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ReflectionProbesError {
    /// An older version names a re-bake; a later one, an engine older than
    /// the file.
    #[error(
        "ReflectionProbesVersionMismatch: version {version}, expected {expected}; {}",
        version_remedy(*.version, *.expected)
    )]
    VersionMismatch { version: u16, expected: u16 },
    #[error("ReflectionProbesTruncated: truncated {what}")]
    Truncated { what: String },
    #[error(
        "ReflectionProbesColourMipCount: {count} colour mip(s) of a {tile_dimension}² tile; \
         the count must be at least 1 and every mip whole 4×4 blocks of at least 4²"
    )]
    ColourMipCount { count: u32, tile_dimension: u32 },
    #[error(
        "ReflectionProbesFluidBindingOrder: binding {index} (volume {volume}, face {face}) is \
         out of order"
    )]
    FluidBindingOrder {
        index: usize,
        volume: u32,
        face: u32,
    },
    #[error("ReflectionProbesFluidFaceBoundTwice: volume {volume} face {face} is bound twice")]
    FluidFaceBoundTwice { volume: u32, face: u32 },
    #[error("ReflectionProbesWorldBindingOrder: binding {index} (face {face}) is out of order")]
    WorldBindingOrder { index: usize, face: u32 },
    #[error("ReflectionProbesWorldFaceBoundTwice: face {face} is bound twice")]
    WorldFaceBoundTwice { face: u32 },
    #[error(
        "ReflectionProbesBindingProbePastCount: {list} binding {index} names probe {probe}, past \
         the {probe_count} probes"
    )]
    BindingProbePastCount {
        list: BindingList,
        index: usize,
        probe: u32,
        probe_count: usize,
    },
    #[error(
        "ReflectionProbesWorldFacePastGeometry: world binding {index} names face {face}, past \
         Geometry (id 17)'s {face_count} faces"
    )]
    WorldFacePastGeometry {
        index: usize,
        face: u32,
        face_count: usize,
    },
    #[error(
        "ReflectionProbesTileIndexPastRegion: probe {probe}'s {class} tile {tile} is past the \
         {count} {class} tiles"
    )]
    TileIndexPastRegion {
        class: ReflectionProbeClass,
        probe: usize,
        tile: u32,
        count: usize,
    },
    #[error("ReflectionProbesTileIndexReused: probe {probe} reuses {class} tile {tile}")]
    TileIndexReused {
        class: ReflectionProbeClass,
        probe: usize,
        tile: u32,
    },
    #[error("ReflectionProbesRelationOffsets: {0}")]
    RelationOffsets(String),
    #[error(
        "ReflectionProbesRelationCellOrder: probe {probe}'s cells do not ascend strictly at \
         cell {cell}"
    )]
    RelationCellOrder { probe: usize, cell: u32 },
    #[error(
        "ReflectionProbesRelationCellPastCount: probe {probe} names cell {cell}, past the \
         {cell_count} cells"
    )]
    RelationCellPastCount {
        probe: usize,
        cell: u32,
        cell_count: usize,
    },
    #[error(
        "ReflectionProbesEmptyRelationWithBound: an empty relation with pool bounds water \
         {water}, world {world}; a level without a usable id 51 writes both bounds 0"
    )]
    EmptyRelationWithBound { water: u32, world: u32 },
    /// Every other structural refusal: a header off the engine's contract, a
    /// malformed probe or share entry, a payload of the wrong length.
    #[error("ReflectionProbesInvalid: {0}")]
    Invalid(String),
}

fn version_remedy(version: u16, expected: u16) -> &'static str {
    if version > expected {
        "this engine is older than the file; update the engine"
    } else {
        "re-bake the level"
    }
}

/// Which binding list a refusal names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingList {
    Fluid,
    World,
}

impl std::fmt::Display for BindingList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Fluid => "fluid",
            Self::World => "world",
        })
    }
}
