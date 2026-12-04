// Digest-once keys: the SH base volume's geometry terms against the field-wise hash they replace.
// See: context/lib/build_pipeline.md §Build Cache (SH base, Key inputs)

use super::layer::LayerKeys;
use crate::digest::{GeometryDigests, GeometryState};
use crate::geometry::GeometryResult;

/// The volume key's geometry terms as they stood before digest-once keys:
/// positions, indices, each face's texture index and index range, and each
/// face's stable geometry id, field by field; then every face's whole id.
fn legacy_terms(geometry: &GeometryResult) -> ([u8; 32], [u8; 32]) {
    let section = &geometry.geometry;
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sh patch layer geometry\0");
    hasher.update(&(section.vertices.len() as u64).to_le_bytes());
    for vertex in &section.vertices {
        for axis in vertex.position {
            hasher.update(&axis.to_le_bytes());
        }
    }
    hasher.update(&(section.indices.len() as u64).to_le_bytes());
    for index in &section.indices {
        hasher.update(&index.to_le_bytes());
    }
    hasher.update(&(section.faces.len() as u64).to_le_bytes());
    for (face, range) in section.faces.iter().zip(&geometry.face_index_ranges) {
        for word in [face.texture_index, range.index_offset, range.index_count] {
            hasher.update(&word.to_le_bytes());
        }
    }
    for face in 0..section.faces.len() {
        hasher.update(&geometry.face_id(face).geometry.to_le_bytes());
    }
    let layer = *hasher.finalize().as_bytes();
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"sh base face ids\0");
    hasher.update(&(section.faces.len() as u64).to_le_bytes());
    for face in 0..section.faces.len() {
        let id = geometry.face_id(face);
        hasher.update(&id.geometry.to_le_bytes());
        hasher.update(&id.variant.to_le_bytes());
    }
    (layer, *hasher.finalize().as_bytes())
}

fn digest_terms(geometry: &GeometryResult) -> ([u8; 32], [u8; 32]) {
    let digests = GeometryDigests::of(geometry, GeometryState::PreAtlas).unwrap();
    let keys = LayerKeys::new(geometry, &digests, None, crate::ray_traversal::TRACER_EPOCH);
    (keys.shared_fingerprint(), keys.face_id_fingerprint())
}

// The gathered volume's geometry terms, folded from the pre-atlas state's
// component digests, hit and miss where the field-wise hash did: the shared
// layer fingerprint on positions, indices, texture indices, face ranges and
// face geometry ids; the face-id fingerprint on either id part; neither on a
// cell id, a texture name or a vertex attribute the patch set never reads.
#[test]
fn volume_geometry_terms_hit_and_miss_where_the_field_wise_hash_does() {
    let base = crate::fixture_pipeline::load_fixture("test_animated_weight_maps_mixed").geometry;
    let (legacy_layer, legacy_ids) = legacy_terms(&base);
    let (digest_layer, digest_ids) = digest_terms(&base);
    type Edit = fn(&mut GeometryResult);
    // (edit, misses the layer term, misses the face-id term)
    let edits: [(&str, bool, bool, Edit); 13] = [
        ("an unchanged copy", false, false, |_| {}),
        ("a position", true, false, |g| {
            g.geometry.vertices[0].position[1] += 0.5
        }),
        ("a normal", false, false, |g| {
            g.geometry.vertices[0].normal_oct[0] ^= 1
        }),
        ("a uv", false, false, |g| {
            g.geometry.vertices[0].uv[0] += 0.5
        }),
        ("a lightmap uv", false, false, |g| {
            g.geometry.vertices[0].lightmap_uv[0] ^= 1
        }),
        ("the indices", true, false, |g| {
            g.geometry.indices.swap(0, 1)
        }),
        ("a face cell", false, false, |g| {
            g.geometry.faces[0].leaf_index ^= 1
        }),
        ("a face texture", true, false, |g| {
            g.geometry.faces[0].texture_index ^= 1
        }),
        ("a face range", true, false, |g| {
            g.face_index_ranges[0].index_count ^= 1
        }),
        ("a face geometry id", true, true, |g| {
            g.face_ids[0].geometry ^= 1
        }),
        ("a face variant", false, true, |g| {
            g.face_ids[0].variant ^= 1
        }),
        ("a texture name", false, false, |g| {
            g.texture_names.names.push("x".into())
        }),
        ("a duplicated vertex", true, false, |g| {
            let last = g.geometry.vertices.last().unwrap().clone();
            g.geometry.vertices.push(last);
        }),
    ];
    for (what, layer_misses, ids_miss, edit) in edits {
        let mut edited = base.clone();
        edit(&mut edited);
        let (legacy_layer_edit, legacy_ids_edit) = legacy_terms(&edited);
        let (digest_layer_edit, digest_ids_edit) = digest_terms(&edited);
        assert_eq!(
            legacy_layer_edit != legacy_layer,
            layer_misses,
            "legacy layer: {what}"
        );
        assert_eq!(
            digest_layer_edit != digest_layer,
            layer_misses,
            "digest layer: {what}"
        );
        assert_eq!(
            legacy_ids_edit != legacy_ids,
            ids_miss,
            "legacy ids: {what}"
        );
        assert_eq!(
            digest_ids_edit != digest_ids,
            ids_miss,
            "digest ids: {what}"
        );
    }
}
