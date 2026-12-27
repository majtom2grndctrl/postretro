// Geometry extraction: fan-triangulate faces and build the vertex/index buffers
// in the `Geometry` section format. UV and tangent math lives in
// `geometry/texture_projection.rs`; identity digests in `geometry/identity.rs`.
// See: context/lib/build_pipeline.md §PRL, rendering_pipeline.md §6

use std::collections::HashSet;

use glam::DVec3;
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::kinematic_geometry::KinematicFaceMeta;
use postretro_level_format::texture_names::TextureNamesSection;

use crate::map_data::Face;
use crate::map_format::MapFormat;
use crate::partition::BspTree;

mod identity;
mod sky_faces;
mod texture_projection;

pub(crate) use identity::canonical_rotation;
pub(crate) use identity::{FaceIdAssigner, face_content_digest, narrow};
pub use identity::{SourceSideDigest, StableFaceId, StableTriangleId};
pub use sky_faces::{SkyFaces, SkyTree, SkyTriangle};
pub use texture_projection::brush_side_texel_uv;
use texture_projection::{compute_tangent_basis, compute_texel_uv, engine_to_quake};

/// Compile-time-only range of the shared index buffer owned by a single face.
/// These are consumed by BVH primitive collection and then discarded — the
/// serialized `FaceMeta` in `GeometrySection` does not carry them because all
/// runtime index ranges belong to BVH leaves.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct FaceIndexRange {
    pub index_offset: u32,
    pub index_count: u32,
}

/// Result of geometry extraction: geometry section, texture name table, the
/// per-face index ranges used downstream by the BVH builder, and each face's
/// stable identity.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct GeometryResult {
    pub geometry: GeometrySection,
    pub texture_names: TextureNamesSection,
    /// One entry per face in `geometry.faces`, in the same order.
    pub face_index_ranges: Vec<FaceIndexRange>,
    /// Each face's content identity, index-aligned with `geometry.faces`;
    /// compile-time only, like `face_index_ranges`. Read it through
    /// [`GeometryResult::face_id`]. Empty only in hand-built test geometry.
    /// Whole-geometry keys fold it with the rest of the result: an id also
    /// covers the face's source side, which no output byte carries.
    pub face_ids: Vec<StableFaceId>,
    /// Whether each face is a side of a see-through brush, index-aligned with
    /// `geometry.faces`; empty when no face is. Such a face draws and
    /// receives light, but blocks none. The flag is the brush's, so an
    /// opaque-textured side carries it too. Read it through
    /// [`GeometryResult::is_see_through`].
    pub see_through: Vec<bool>,
    /// The faces that show a sky; empty when none does. A flagged face's id
    /// says so too, which is how keys read it, so no digest folds this and no
    /// serialized form carries it. Read it through
    /// [`GeometryResult::shows_sky`].
    #[serde(skip)]
    pub sky: SkyFaces,
}

impl GeometryResult {
    /// Whether output face `face` is a side of a see-through brush: light
    /// passes it in every bake, and it casts no dynamic shadow.
    pub fn is_see_through(&self, face: usize) -> bool {
        self.see_through.get(face).copied().unwrap_or(false)
    }

    /// Flag every face whose brush `see_through_brushes` names. Both tables
    /// index the map's whole brush list; `face_brushes` is index-aligned
    /// with `geometry.faces`. Leaves the flags empty when no face is a
    /// see-through brush's, so an opaque map's geometry digests as before.
    pub fn flag_see_through_faces(
        &mut self,
        face_brushes: &[Option<u32>],
        see_through_brushes: &[bool],
    ) {
        debug_assert_eq!(face_brushes.len(), self.face_index_ranges.len());
        let flags: Vec<bool> = face_brushes
            .iter()
            .map(|brush| {
                brush.is_some_and(|brush| {
                    see_through_brushes
                        .get(brush as usize)
                        .copied()
                        .unwrap_or(false)
                })
            })
            .collect();
        self.see_through = if flags.contains(&true) {
            flags
        } else {
            Vec::new()
        };
    }

    /// The index ranges of the faces that block light, with their face
    /// indices, in face order: what every occluder set is built from.
    pub fn occluding_faces(&self) -> impl Iterator<Item = (usize, &FaceIndexRange)> {
        self.face_index_ranges
            .iter()
            .enumerate()
            .filter(move |&(face, _)| !self.is_see_through(face))
    }
}

/// Fan-triangulate faces, compute texel-space UVs and tangent-space basis,
/// and build a `GeometrySection` with faces ordered by `tree` leaf.
///
/// Each face's corners start at its lexicographically least `f32` corner,
/// winding kept ([`canonical_rotation`]), so unchanged geometry emits the
/// same corners in the same order whatever the source's side or point order.
/// Each face gets its stable identity ([`StableFaceId`]).
///
/// Per-vertex normals come from the face plane. Tangents come from the UV
/// s-axis (texture U direction) projected onto the face plane and
/// renormalized. Bitangent sign is `sign(cross(normal, tangent) . t_axis)`.
///
/// Coordinates are expected to be in engine space (Y-up) -- the Quake-to-engine
/// transform is applied earlier, at the parse boundary in `parse.rs`. UV
/// computation reverses this transform per-vertex to recover Quake-space
/// positions for texture projection.
///
/// Only empty leaves contribute geometry. Solid leaves are skipped. The
/// `leaf_index` field in `FaceMeta` stores the face's `tree` leaf index.
/// The pipeline passes the cell view, whose leaves are runtime cells (many
/// BSP leaves to one), so that index is the runtime cell id in `Cells`,
/// resolved through `CellLocator` / `LevelWorld::locate_cell`. It becomes
/// the BVH leaf's `cell_id`, which the BVH traversal compute shader checks
/// against the per-frame visible-cell bitmask before emitting a draw
/// command.
///
/// Leaves listed in `exterior_leaves` contribute no faces but are still
/// iterated. Pass `&HashSet::new()` to disable exterior culling.
pub fn extract_geometry(
    faces: &[Face],
    tree: &BspTree,
    exterior_leaves: &HashSet<usize>,
) -> GeometryResult {
    extract_geometry_with_brushes(faces, tree, exterior_leaves).0
}

/// [`extract_geometry`], plus each output face's source brush
/// (`Face::brush_index`, indexing `MapData::brush_volumes`), index-aligned
/// with `geometry.faces`. The table stays beside the result, out of the
/// serialized geometry, and follows the oversize cut through
/// [`remap_per_face`].
pub fn extract_geometry_with_brushes(
    faces: &[Face],
    tree: &BspTree,
    exterior_leaves: &HashSet<usize>,
) -> (GeometryResult, Vec<Option<u32>>) {
    if faces.is_empty() {
        let empty = GeometryResult {
            geometry: GeometrySection {
                vertices: Vec::new(),
                indices: Vec::new(),
                faces: Vec::new(),
            },
            texture_names: TextureNamesSection { names: Vec::new() },
            face_index_ranges: Vec::new(),
            face_ids: Vec::new(),
            see_through: Vec::new(),
            sky: Default::default(),
        };
        return (empty, Vec::new());
    }

    // Build deduplicated texture name list (encounter order).
    let mut texture_names: Vec<String> = Vec::new();
    let mut texture_indices: Vec<u32> = Vec::with_capacity(faces.len());
    for face in faces {
        let idx = texture_names
            .iter()
            .position(|n| n == &face.texture)
            .unwrap_or_else(|| {
                texture_names.push(face.texture.clone());
                texture_names.len() - 1
            });
        texture_indices.push(idx as u32);
    }

    // Build a face ordering sorted by `tree` leaf index. Exterior leaves
    // contribute no faces but are iterated for ordering consistency.
    let ordered_faces = build_leaf_ordered_faces(tree, exterior_leaves);

    let inverse_scale: f64 = 1.0 / MapFormat::IdTech2.units_to_meters();

    let mut vertices: Vec<Vertex> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut face_metas: Vec<FaceMeta> = Vec::new();
    let mut face_index_ranges: Vec<FaceIndexRange> = Vec::new();
    let mut face_brushes: Vec<Option<u32>> = Vec::with_capacity(ordered_faces.len());
    let mut face_ids: Vec<StableFaceId> = Vec::with_capacity(ordered_faces.len());
    let mut assigner = FaceIdAssigner::default();

    for &(face_idx, bsp_leaf_idx) in &ordered_faces {
        let face = &faces[face_idx];
        face_brushes.push(Some(face.brush_index as u32));

        let base_vertex = vertices.len() as u32;

        // Normal from face plane (engine space, already unit-length).
        let normal_f32 = [
            face.normal.x as f32,
            face.normal.y as f32,
            face.normal.z as f32,
        ];

        // Compute tangent and bitangent sign from texture projection axes.
        let (tangent_f32, bitangent_sign) = compute_tangent_basis(face);

        // Emit vertices with position (engine space), UV (texel space),
        // and packed normal/tangent. This is the **output precision boundary**
        // for geometry: positional math is computed in f64, then narrowed to
        // f32 at the PRL vertex buffer write. Identity and corner order read
        // the narrowed corners, so a source edit below f32 moves neither.
        let corners: Vec<[f32; 3]> = face.vertices.iter().copied().map(narrow).collect();
        let start = canonical_rotation(&corners);
        let count = corners.len();
        let canonical: Vec<[f32; 3]> = (0..count).map(|k| corners[(start + k) % count]).collect();
        face_ids.push(assigner.assign(face_content_digest(
            face.source_side,
            &canonical,
            &face.texture,
        )));
        for (k, &position) in canonical.iter().enumerate() {
            let v = face.vertices[(start + k) % count];
            let quake_pos = engine_to_quake(v) * inverse_scale;
            let (u, v_coord) = compute_texel_uv(quake_pos, face.normal, &face.tex_projection);
            vertices.push(Vertex::new(
                position,
                [u as f32, v_coord as f32],
                normal_f32,
                tangent_f32,
                bitangent_sign,
                // Lightmap UVs default to (0, 0); the lightmap bake stage
                // overwrites per-vertex UVs after it places each face's
                // chart in the atlas.
                [0.0, 0.0],
                0,
            ));
        }

        // Fan-triangulate from the canonical first corner: (0, 1, 2),
        // (0, 2, 3), ..., (0, n-2, n-1). A triangle's ordinal in this fan
        // is the `ordinal` of its `StableTriangleId`.
        let index_offset = indices.len() as u32;
        let vert_count = face.vertices.len();
        for i in 1..vert_count.saturating_sub(1) {
            indices.push(base_vertex);
            indices.push(base_vertex + i as u32);
            indices.push(base_vertex + i as u32 + 1);
        }
        let index_count = (indices.len() as u32) - index_offset;

        face_metas.push(FaceMeta {
            leaf_index: bsp_leaf_idx as u32,
            texture_index: texture_indices[face_idx],
        });
        face_index_ranges.push(FaceIndexRange {
            index_offset,
            index_count,
        });
    }

    let result = GeometryResult {
        geometry: GeometrySection {
            vertices,
            indices,
            faces: face_metas,
        },
        texture_names: TextureNamesSection {
            names: texture_names,
        },
        face_index_ranges,
        face_ids,
        see_through: Vec::new(),
        sky: Default::default(),
    };
    (result, face_brushes)
}

/// A per-face table after the oversize cut, such as the face → brush table:
/// each sub-face takes its parent's value (`face_remap[old]` is the range of
/// faces that replaced `old`), and a face the cut emptied, whose range is
/// empty, leaves no entry. A post-cut slot no range reaches stays `None`.
pub fn remap_per_face<T: Copy>(
    per_face: &[Option<T>],
    face_remap: &[std::ops::Range<usize>],
) -> Vec<Option<T>> {
    debug_assert_eq!(
        per_face.len(),
        face_remap.len(),
        "one remap range per pre-cut face"
    );
    let total = face_remap.last().map_or(0, |range| range.end);
    let mut remapped = vec![None; total];
    for (value, range) in per_face.iter().zip(face_remap) {
        for slot in &mut remapped[range.clone()] {
            *slot = *value;
        }
    }
    remapped
}

/// A mover's brushes as origin-relative PRL geometry.
pub struct KinematicMoverGeometry {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub faces: Vec<KinematicFaceMeta>,
}

/// Project a kinematic mover's brushes into origin-relative PRL geometry, one
/// triangle fan per side, brush by brush.
///
/// The texture-name table is shared with static geometry, so mover faces append
/// any mover-only materials to the existing `TextureNames` section and store
/// those indices in their face entries. Positions are local to `origin`; UVs are
/// computed from authored world-space vertices so texture projection remains
/// identical to static brush geometry. Movers skip lightmap baking, so
/// lightmap UV/layer stay zero.
pub fn extract_kinematic_mover_geometry(
    brushes: &[crate::map_data::BrushVolume],
    texture_names: &mut TextureNamesSection,
    origin: DVec3,
) -> KinematicMoverGeometry {
    let inverse_scale: f64 = 1.0 / MapFormat::IdTech2.units_to_meters();
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut face_metas = Vec::new();
    let mut source_brush = 0;

    for brush in brushes {
        let first_face = face_metas.len();
        for side in &brush.sides {
            if side.vertices.len() < 3 {
                continue;
            }

            let texture_index = texture_names
                .names
                .iter()
                .position(|name| name == &side.texture)
                .unwrap_or_else(|| {
                    texture_names.names.push(side.texture.clone());
                    texture_names.names.len() - 1
                }) as u32;

            let face = Face {
                vertices: side.vertices.clone(),
                normal: side.normal,
                distance: side.distance,
                texture: side.texture.clone(),
                tex_projection: side.tex_projection.clone(),
                brush_index: 0,
                source_side: SourceSideDigest::default(),
            };
            let normal_f32 = [
                side.normal.x as f32,
                side.normal.y as f32,
                side.normal.z as f32,
            ];
            let (tangent_f32, bitangent_sign) = compute_tangent_basis(&face);
            let base_vertex = vertices.len() as u32;

            for &world_vertex in &side.vertices {
                let local_vertex = world_vertex - origin;
                let quake_pos = engine_to_quake(world_vertex) * inverse_scale;
                let (u, v_coord) = compute_texel_uv(quake_pos, face.normal, &face.tex_projection);
                vertices.push(Vertex::new(
                    [
                        local_vertex.x as f32,
                        local_vertex.y as f32,
                        local_vertex.z as f32,
                    ],
                    [u as f32, v_coord as f32],
                    normal_f32,
                    tangent_f32,
                    bitangent_sign,
                    [0.0, 0.0],
                    0,
                ));
            }

            for i in 1..side.vertices.len().saturating_sub(1) {
                indices.push(base_vertex);
                indices.push(base_vertex + i as u32);
                indices.push(base_vertex + i as u32 + 1);
            }

            face_metas.push(KinematicFaceMeta {
                leaf_index: 0,
                texture_index,
                source_brush,
            });
        }
        // Only a brush that holds a face takes a number.
        if face_metas.len() > first_face {
            source_brush += 1;
        }
    }

    KinematicMoverGeometry {
        vertices,
        indices,
        faces: face_metas,
    }
}

/// Build a list of (face_index, leaf_index) pairs ordered by `tree` leaf.
///
/// Iterates `tree`'s leaves in order, skipping solid leaves. Each empty
/// leaf's raw index is used as the `leaf_index` in face metadata: on the
/// cell view the pipeline passes, the runtime cell id.
///
/// Leaves in `exterior_leaves` contribute no faces but are still iterated
/// so the output ordering follows `tree`'s whole leaf array.
fn build_leaf_ordered_faces(
    tree: &BspTree,
    exterior_leaves: &HashSet<usize>,
) -> Vec<(usize, usize)> {
    let capacity: usize = tree
        .leaves
        .iter()
        .enumerate()
        .filter(|(idx, l)| !l.is_solid && !exterior_leaves.contains(idx))
        .map(|(_, l)| l.face_indices.len())
        .sum();
    let mut ordered = Vec::with_capacity(capacity);

    for (bsp_leaf_idx, leaf) in tree.leaves.iter().enumerate() {
        if leaf.is_solid {
            continue;
        }
        if !exterior_leaves.contains(&bsp_leaf_idx) {
            for &face_idx in &leaf.face_indices {
                ordered.push((face_idx, bsp_leaf_idx));
            }
        }
    }

    ordered
}

/// Log geometry extraction statistics.
pub fn log_stats(result: &GeometryResult, interior_cell_count: usize) {
    let section = &result.geometry;
    let triangle_count = section.indices.len() / 3;
    log::info!("Vertices: {} (28 bytes each)", section.vertices.len());
    log::info!("Indices: {}", section.indices.len());
    log::info!("Triangles: {triangle_count}");
    log::info!("Faces: {}", section.faces.len());
    log::info!("Interior cells: {interior_cell_count}");
    log::info!("Unique textures: {}", result.texture_names.names.len());
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) mod identity_tests;
