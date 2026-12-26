// Per-component digests of one geometry state, and the whole digest folded from them.
// See: context/lib/build_pipeline.md §Build Cache (Key inputs)

use std::sync::OnceLock;

use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use serde::{Serialize, Serializer};

use super::{Digest, DigestSubject, DigestWriter, count, fold};
use crate::geometry::{FaceIndexRange, GeometryResult, StableFaceId};

/// Where in the pipeline a geometry digest was taken. Keys fold the state
/// they read, so none serves a state it never hashed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GeometryState {
    /// Extracted, before atlas preparation: what the navmesh, the chunk
    /// light list and the SH base read.
    PreAtlas,
    /// After atlas preparation cut oversize faces and wrote lightmap UVs and
    /// blocks: what the animated weight maps read, and the SDF when no face
    /// was cut.
    Prepared,
    /// Atlas preparation's copy from before its cut, shared vertices already
    /// split: what the SDF reads when a face was cut. Only its surface is
    /// digested ([`SurfaceDigests`]).
    PreCut,
    /// After animated blocks are stamped and fluid textures interned: what
    /// reflection-probe capture reads.
    Stamped,
}

/// One geometry state, digested once: each component a key may read on its
/// own, as blake3 over that component's postcard bytes. Together the
/// components cover every byte `postcard(GeometryResult)` holds.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GeometryDigests {
    pub(crate) state: GeometryState,
    pub(crate) positions: Digest,
    pub(crate) normals: Digest,
    pub(crate) tangents: Digest,
    pub(crate) uvs: Digest,
    pub(crate) lightmap_uvs_and_blocks: Digest,
    pub(crate) indices: Digest,
    /// Each face's cell (`FaceMeta::leaf_index`).
    pub(crate) face_cells: Digest,
    /// Each face's texture index (`FaceMeta::texture_index`).
    pub(crate) face_textures: Digest,
    pub(crate) texture_names: Digest,
    pub(crate) face_ranges: Digest,
    /// Each face's stable id, geometry part.
    pub(crate) face_geometry_ids: Digest,
    /// Each face's stable id, variant part.
    pub(crate) face_variants: Digest,
    /// Which faces are a see-through brush's, and their index ranges
    /// ([`see_through_faces`]).
    pub(crate) see_through: Option<Digest>,
    /// The pre-atlas state only: every face by stable id, with its
    /// triangles' corners and its texture's name, in stable-id order
    /// (`stable_faces`). A view of the components above, not one of them,
    /// so [`Self::whole`] leaves it out.
    pub(crate) stable_faces: Option<Digest>,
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
            see_through: _,
            // A face that shows a sky says so in its id's variant.
            sky: _,
        } = geometry;
        Ok(Self {
            state,
            positions: per_vertex(vertices, |parts| parts.0)?,
            normals: per_vertex(vertices, |parts| parts.1)?,
            tangents: per_vertex(vertices, |parts| parts.2)?,
            uvs: per_vertex(vertices, |parts| parts.3)?,
            lightmap_uvs_and_blocks: per_vertex(vertices, |parts| parts.4)?,
            indices: postcard_digest(indices)?,
            face_cells: per_item(faces, |face| face_parts(face).0)?,
            face_textures: per_item(faces, |face| face_parts(face).1)?,
            texture_names: postcard_digest(texture_names)?,
            face_ranges: postcard_digest(face_index_ranges)?,
            face_geometry_ids: per_item(face_ids, |id| face_id_parts(id).0)?,
            face_variants: per_item(face_ids, |id| face_id_parts(id).1)?,
            see_through: see_through_faces(geometry)?,
            stable_faces: (state == GeometryState::PreAtlas).then(|| stable_faces(geometry)),
        })
    }

    /// Every component, labelled, in a fixed order: what a key that hashed
    /// the whole geometry folds.
    pub(crate) fn whole(&self) -> Digest {
        let mut hasher = blake3::Hasher::new();
        for (label, digest) in [
            ("positions", self.positions),
            ("normals", self.normals),
            ("tangents", self.tangents),
            ("uvs", self.uvs),
            ("lightmap uvs and blocks", self.lightmap_uvs_and_blocks),
            ("indices", self.indices),
            ("face cells", self.face_cells),
            ("face textures", self.face_textures),
            ("texture names", self.texture_names),
            ("face ranges", self.face_ranges),
            ("face geometry ids", self.face_geometry_ids),
            ("face variants", self.face_variants),
        ] {
            fold(&mut hasher, label, digest);
        }
        fold_see_through(&mut hasher, self.see_through);
        Digest(*hasher.finalize().as_bytes())
    }

    /// The positions, the index buffer and the see-through faces, as
    /// [`SurfaceDigests::of`] digests them.
    pub(crate) fn surface(&self) -> SurfaceDigests {
        SurfaceDigests {
            positions: self.positions,
            indices: self.indices,
            see_through: self.see_through,
        }
    }
}

/// One geometry state's [`GeometryDigests`], taken when a key first reads
/// them and kept for every later reader. It borrows the geometry until its
/// last reader, so no stage can change the state between the digest and a
/// key that folds it.
pub(crate) struct LazyGeometryDigests<'g> {
    geometry: &'g GeometryResult,
    state: GeometryState,
    digests: OnceLock<Result<GeometryDigests, String>>,
}

impl<'g> LazyGeometryDigests<'g> {
    pub(crate) fn new(geometry: &'g GeometryResult, state: GeometryState) -> Self {
        Self {
            geometry,
            state,
            digests: OnceLock::new(),
        }
    }

    /// The digests, taken on the first call.
    pub(crate) fn get(&self) -> anyhow::Result<&GeometryDigests> {
        self.digests
            .get_or_init(|| {
                GeometryDigests::of(self.geometry, self.state).map_err(|error| format!("{error:#}"))
            })
            .as_ref()
            .map_err(|error| anyhow::anyhow!("{error}"))
    }
}

/// One geometry state's vertex positions, index buffer and see-through
/// faces: the triangles and which of them block light, without any
/// attribute. Each is the matching [`GeometryDigests`] component.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SurfaceDigests {
    pub(crate) positions: Digest,
    pub(crate) indices: Digest,
    pub(crate) see_through: Option<Digest>,
}

impl SurfaceDigests {
    /// For a state no key reads whole, so its other components are never
    /// hashed.
    pub(crate) fn of(geometry: &GeometryResult, state: GeometryState) -> anyhow::Result<Self> {
        count(DigestSubject::Geometry(state));
        let section = &geometry.geometry;
        Ok(Self {
            positions: per_vertex(&section.vertices, |parts| parts.0)?,
            indices: postcard_digest(&section.indices)?,
            see_through: see_through_faces(geometry)?,
        })
    }
}

/// Every see-through brush's face, by index, with its index range: a brush
/// whose class flips moves no other component. `None` with no such face,
/// and [`fold_see_through`] then folds nothing.
fn see_through_faces(geometry: &GeometryResult) -> anyhow::Result<Option<Digest>> {
    let faces: Vec<(u32, FaceIndexRange)> = geometry
        .face_index_ranges
        .iter()
        .enumerate()
        .filter(|&(face, _)| geometry.is_see_through(face))
        .map(|(face, &range)| (face as u32, range))
        .collect();
    (!faces.is_empty())
        .then(|| postcard_digest(&faces))
        .transpose()
}

/// Fold which faces are see-through into a key over what blocks light. A map
/// with none folds nothing: its key is the one it had before brushes could
/// be see-through.
pub(crate) fn fold_see_through(hasher: &mut blake3::Hasher, see_through: Option<Digest>) {
    if let Some(digest) = see_through {
        fold(hasher, "see-through faces", digest);
    }
}

/// Every face in stable-id order: its id, its index count, its triangles'
/// corners in emission order (a canonical fan) and its texture's name; then,
/// when any is, which are a see-through brush's. A
/// renumbering of faces, vertices or textures that keeps content keeps it:
/// the mover memos' whole-world key reads it
/// (`surface_radiance::world_key::mover_world_key`).
fn stable_faces(geometry: &GeometryResult) -> Digest {
    let section = &geometry.geometry;
    let mut faces: Vec<(StableFaceId, usize)> = (0..geometry.face_index_ranges.len())
        .map(|face| (geometry.face_id(face), face))
        .collect();
    faces.sort_unstable();
    let mut hasher = blake3::Hasher::new();
    hasher.update(&(faces.len() as u64).to_le_bytes());
    let mut see_through = Vec::new();
    for (rank, (id, face)) in faces.into_iter().enumerate() {
        if geometry.is_see_through(face) {
            see_through.push(rank as u64);
        }
        hasher.update(&id.geometry.to_le_bytes());
        hasher.update(&id.variant.to_le_bytes());
        let range = geometry.face_index_ranges[face];
        hasher.update(&range.index_count.to_le_bytes());
        let first = range.index_offset as usize;
        for &index in &section.indices[first..first + range.index_count as usize] {
            for c in section.vertices[index as usize].position {
                hasher.update(&c.to_bits().to_le_bytes());
            }
        }
        let texture = section.faces[face].texture_index;
        let name = geometry
            .texture_names
            .names
            .get(texture as usize)
            .map_or("", String::as_str);
        hasher.update(&(name.len() as u64).to_le_bytes());
        hasher.update(name.as_bytes());
    }
    if !see_through.is_empty() {
        hasher.update(b"see-through faces\0");
        for rank in see_through {
            hasher.update(&rank.to_le_bytes());
        }
    }
    Digest(*hasher.finalize().as_bytes())
}

/// A vertex's fields, grouped by the component that reads them. Destructured
/// whole, so a new field fails to build until a component takes it.
type VertexParts = ([f32; 3], [u16; 2], [u16; 2], [f32; 2], ([u16; 2], u16, u16));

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
        normal_oct,
        tangent_packed,
        uv,
        (lightmap_uv, lightmap_block, animated_block),
    )
}

fn face_parts(face: &FaceMeta) -> (u32, u32) {
    let &FaceMeta {
        leaf_index,
        texture_index,
    } = face;
    (leaf_index, texture_index)
}

fn face_id_parts(id: &StableFaceId) -> (u128, u64) {
    let &StableFaceId { geometry, variant } = id;
    (geometry, variant)
}

fn per_vertex<U: Serialize>(
    vertices: &[Vertex],
    part: impl Fn(VertexParts) -> U,
) -> anyhow::Result<Digest> {
    per_item(vertices, |vertex| part(vertex_parts(vertex)))
}

fn per_item<T, U: Serialize>(items: &[T], part: impl Fn(&T) -> U) -> anyhow::Result<Digest> {
    postcard_digest(&Projected(items, part))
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
