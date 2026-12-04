// Per-component digests of one geometry state, and the whole digest folded from them.
// See: context/lib/build_pipeline.md §Build Cache (Key inputs)

use postretro_level_format::geometry::{GeometrySection, Vertex};
use serde::{Serialize, Serializer};

use super::{Digest, DigestSubject, DigestWriter, count};
use crate::geometry::GeometryResult;

/// Where in the pipeline a geometry digest was taken. Keys fold the state
/// they read, so none serves a state it never hashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GeometryState {
    /// After animated blocks are stamped and fluid textures interned: what
    /// reflection-probe capture reads.
    Stamped,
}

/// One geometry state, digested once: each component a key may read on its
/// own, as blake3 over that component's postcard bytes. Together the
/// components cover every byte `postcard(GeometryResult)` holds.
pub(crate) struct GeometryDigests {
    pub(crate) state: GeometryState,
    pub(crate) positions: Digest,
    pub(crate) normals_and_tangents: Digest,
    pub(crate) uvs: Digest,
    pub(crate) lightmap_uvs_and_blocks: Digest,
    pub(crate) indices: Digest,
    pub(crate) faces: Digest,
    pub(crate) texture_names: Digest,
    pub(crate) face_ranges: Digest,
    pub(crate) face_ids: Digest,
}

impl GeometryDigests {
    pub(crate) fn of(geometry: &GeometryResult, state: GeometryState) -> anyhow::Result<Self> {
        count(DigestSubject::Geometry(state));
        // Exhaustive: a new field must join a component before this builds.
        let GeometryResult {
            geometry:
                GeometrySection {
                    vertices,
                    indices,
                    faces,
                },
            texture_names,
            face_index_ranges,
            face_ids,
        } = geometry;
        Ok(Self {
            state,
            positions: per_vertex(vertices, |parts| parts.0)?,
            normals_and_tangents: per_vertex(vertices, |parts| parts.1)?,
            uvs: per_vertex(vertices, |parts| parts.2)?,
            lightmap_uvs_and_blocks: per_vertex(vertices, |parts| parts.3)?,
            indices: postcard_digest(indices)?,
            faces: postcard_digest(faces)?,
            texture_names: postcard_digest(texture_names)?,
            face_ranges: postcard_digest(face_index_ranges)?,
            face_ids: postcard_digest(face_ids)?,
        })
    }

    /// Every component, labelled, in a fixed order: what a key that hashed
    /// the whole geometry folds.
    pub(crate) fn whole(&self) -> Digest {
        let mut hasher = blake3::Hasher::new();
        for (label, digest) in [
            ("positions", self.positions),
            ("normals and tangents", self.normals_and_tangents),
            ("uvs", self.uvs),
            ("lightmap uvs and blocks", self.lightmap_uvs_and_blocks),
            ("indices", self.indices),
            ("faces", self.faces),
            ("texture names", self.texture_names),
            ("face ranges", self.face_ranges),
            ("face ids", self.face_ids),
        ] {
            hasher.update(label.as_bytes());
            hasher.update(digest.as_bytes());
        }
        Digest(*hasher.finalize().as_bytes())
    }
}

/// A vertex's fields, grouped by the component that reads them. Destructured
/// whole, so a new field fails to build until a component takes it.
type VertexParts = (
    [f32; 3],
    ([u16; 2], [u16; 2]),
    [f32; 2],
    ([u16; 2], u16, u16),
);

fn vertex_parts(vertex: &Vertex) -> VertexParts {
    let &Vertex {
        position,
        uv,
        normal_oct,
        tangent_packed,
        lightmap_uv,
        lightmap_block,
        animated_block,
    } = vertex;
    (
        position,
        (normal_oct, tangent_packed),
        uv,
        (lightmap_uv, lightmap_block, animated_block),
    )
}

fn per_vertex<U: Serialize>(
    vertices: &[Vertex],
    part: impl Fn(VertexParts) -> U,
) -> anyhow::Result<Digest> {
    postcard_digest(&Projected(vertices, |vertex: &Vertex| {
        part(vertex_parts(vertex))
    }))
}

/// A slice serialized as the sequence of one projection of its items: the
/// postcard bytes of the `Vec` of those projections, without building it.
struct Projected<'a, T, F>(&'a [T], F);

impl<T, U: Serialize, F: Fn(&T) -> U> Serialize for Projected<'_, T, F> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(&self.1))
    }
}

fn postcard_digest(value: &(impl Serialize + ?Sized)) -> anyhow::Result<Digest> {
    let mut out = DigestWriter::new();
    postcard::serialize_with_flavor(value, &mut out)
        .map_err(|error| anyhow::anyhow!("postcard-serializing a geometry component: {error}"))?;
    Ok(out.finish())
}
