// Free helpers for the renderer: default view-projection, vertex/index byte
// casts, line-index expansion, and PRL world -> LevelGeometry adaptation.
// See: context/lib/rendering_pipeline.md

use postretro_render_cpu::lightmap_pool::{PerPool, StreamedPoolSizing};

use super::*;

pub(crate) fn build_default_view_projection(aspect: f32) -> Mat4 {
    let eye = glam::Vec3::new(0.0, 200.0, 500.0);
    let center = glam::Vec3::ZERO;
    let up = glam::Vec3::Y;

    let view = glam::camera::rh::view::look_at_mat4(eye, center, up);
    let projection = glam::camera::rh::proj::directx::perspective(
        std::f32::consts::FRAC_PI_2,
        aspect,
        0.1,
        4096.0,
    );

    projection * view
}

pub(crate) fn cast_world_vertices_to_bytes(
    data: &[postretro_render_data::geometry::WorldVertex],
) -> Vec<u8> {
    let byte_len = data.len() * postretro_render_data::geometry::WorldVertex::STRIDE;
    let mut bytes = Vec::with_capacity(byte_len);
    for vertex in data {
        for &c in &vertex.position {
            bytes.extend_from_slice(&c.to_ne_bytes());
        }
        for &c in &vertex.base_uv {
            bytes.extend_from_slice(&c.to_ne_bytes());
        }
        for &c in &vertex.normal_oct {
            bytes.extend_from_slice(&c.to_ne_bytes());
        }
        for &c in &vertex.tangent_packed {
            bytes.extend_from_slice(&c.to_ne_bytes());
        }
        for &c in &vertex.lightmap_uv {
            bytes.extend_from_slice(&c.to_ne_bytes());
        }
        bytes.extend_from_slice(&vertex.lightmap_block.to_ne_bytes());
        bytes.extend_from_slice(&vertex.animated_block.to_ne_bytes());
    }
    bytes
}

/// The forward pass's owner vertex stream as bytes: per vertex one `Uint16x4`
/// of owners, then one `Uint32` holding the mask offset (i16 x low, i16 y
/// high), at least one entry so the buffer is never empty. An `owners` slice
/// that does not match `vertex_count` packs all-empty, so a vertex never reads
/// another vertex's owners. An empty slice is the normal no-owner case
/// (hand-built geometry only: the loader always delivers a full-length stream,
/// all-empty for a level without id 42); a non-empty mismatch means the
/// loader's stream disagrees with the geometry, so it warns.
pub(crate) fn cast_spec_owners_to_bytes(
    owners: &[postretro_level_format::shadowmask_atlas::SpecOwnerVertex],
    vertex_count: usize,
) -> Vec<u8> {
    use postretro_level_format::shadowmask_atlas::SpecOwnerVertex;
    let count = vertex_count.max(1);
    let owners = if owners.len() == vertex_count {
        owners
    } else {
        if !owners.is_empty() {
            log::warn!(
                "[Renderer] spec owner stream holds {} entries for {vertex_count} vertices; \
                 world static specular adds nothing from face owners",
                owners.len()
            );
        }
        &[]
    };
    let mut bytes = Vec::with_capacity(count * SPEC_OWNER_STRIDE);
    for index in 0..count {
        let vertex = owners.get(index).unwrap_or(&SpecOwnerVertex::EMPTY);
        for owner in vertex.owners {
            bytes.extend_from_slice(&owner.to_ne_bytes());
        }
        let [x, y] = vertex.mask_offset;
        let packed = u32::from(x as u16) | (u32::from(y as u16) << 16);
        bytes.extend_from_slice(&packed.to_ne_bytes());
    }
    bytes
}

/// Bytes per owner-stream vertex: one face's four u16 owners, then its packed
/// mask offset.
pub(crate) const SPEC_OWNER_STRIDE: usize = SPEC_OWNER_MASK_OFFSET_AT + 4;

/// Where the packed mask offset sits in an owner-stream vertex: past the four
/// u16 owners.
pub(crate) const SPEC_OWNER_MASK_OFFSET_AT: usize =
    std::mem::size_of::<postretro_level_format::shadowmask_atlas::FaceOwners>();

// Each triangle [a, b, c] → three line pairs [a,b, b,c, c,a].
// Shared edges are emitted multiple times; fine for a debug overlay.
pub(crate) fn build_line_indices_from_triangles(tri_indices: &[u32]) -> Vec<u32> {
    let tri_count = tri_indices.len() / 3;
    let mut lines = Vec::with_capacity(tri_count * 6);
    for tri in tri_indices.as_chunks::<3>().0 {
        let (a, b, c) = (tri[0], tri[1], tri[2]);
        lines.push(a);
        lines.push(b);
        lines.push(b);
        lines.push(c);
        lines.push(c);
        lines.push(a);
    }
    lines
}

pub(crate) fn bytemuck_cast_slice_u32(data: &[u32]) -> Vec<u8> {
    let byte_len = std::mem::size_of_val(data);
    let mut bytes = Vec::with_capacity(byte_len);
    for &val in data {
        bytes.extend_from_slice(&val.to_ne_bytes());
    }
    bytes
}

/// See: context/lib/boot_sequence.md §3 (Level Install Order)
pub fn level_world_to_geometry<'a>(
    world: &'a postretro_level_loader::LevelWorld,
    texture_materials: &'a [TextureMaterial],
) -> LevelGeometry<'a> {
    let sh_storage = match world.sh_stream_manifest() {
        Some(manifest) => LevelGeometryShStorage::Streaming {
            manifest,
            baked_max_lead: world.baked_max_lead(),
        },
        None => LevelGeometryShStorage::Legacy,
    };
    LevelGeometry {
        vertices: &world.vertices,
        vertex_spec_owners: &world.vertex_spec_owners,
        vertex_emissive_volumes: &world.vertex_emissive_volumes,
        reflection_probes: world
            .reflection_probes
            .as_ref()
            .map(|section| LevelReflectionProbes {
                section,
                geometry_face_count: world.face_meta.len(),
            }),
        emissive_volumes: &world.emissive.volumes,
        area_glow_lights: &world.area_glow.lights,
        indices: &world.indices,
        bvh: &world.bvh,
        lights: &world.lights,
        light_influences: &world.light_influences,
        sh_volume: world.sh_volume(),
        sh_storage,
        probe_depth_tiles: world.probe_depth_tiles(),
        lightmap: world.lightmap.as_ref(),
        lightmap_streaming: world.lightmap_stream_manifest().map(|manifest| {
            LevelGeometryLightmapStreaming {
                content_tag: manifest.content_tag(),
                // The loader refuses a level with blocks and id 51 that lacks
                // id 58; a level with no blocks has no pool to size.
                pool_sizing: StreamedPoolSizing::from_bound(
                    manifest
                        .pool_bound()
                        .map_or(PerPool::default(), |bound| bound.layers()),
                ),
            }
        }),
        chunk_light_list: world.chunk_light_list.as_ref(),
        animated_light_chunks: world.animated_light_chunks.as_ref(),
        animated_light_weight_maps: world.animated_light_weight_maps.as_ref(),
        delta_sh_volumes: world.delta_sh_volumes(),
        direct_sh_volume: world.direct_sh_volume(),
        direct_sh_delta_volumes: world.direct_sh_delta_volumes(),
        animated_direct_sh_delta_volumes: world.animated_direct_sh_delta_volumes(),
        billboard_direct_scatter_volume: world.billboard_direct_scatter_volume(),
        animated_billboard_direct_scatter_delta_volumes: world
            .animated_billboard_direct_scatter_delta_volumes(),
        mover_probe_channel: world.mover_probe_channel(),
        entity_shadow_lights: world.entity_shadow_lights(),
        shadowmask_atlas: world.shadowmask_atlas(),
        sdf_atlas: world.sdf_atlas.as_ref(),
        lightmap_mode: world.lightmap_mode,
        cell_draw_index: world.cell_draw_index.as_ref(),
        kinematic_geometry: Some(&world.kinematic_geometry),
        cells: &world.cells,
        texture_materials,
        texture_surfaces: &world.surface_classes.textures,
        sky: world.sky.as_ref(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_render_data::geometry::WorldVertex;

    #[test]
    fn lightmap_block_and_animated_block_serialize_as_u16x2_at_byte_offset_32() {
        let vertex = WorldVertex {
            position: [0.0, 0.0, 0.0],
            base_uv: [0.0, 0.0],
            normal_oct: [0, 0],
            tangent_packed: [0, 0],
            lightmap_uv: [0, 0],
            lightmap_block: 0x1234,
            animated_block: 0xBEEF,
        };
        let bytes = cast_world_vertices_to_bytes(&[vertex]);
        assert_eq!(bytes.len(), WorldVertex::STRIDE);
        assert_eq!(
            WorldVertex::STRIDE,
            36,
            "the geometry vertex stays 36 bytes"
        );
        assert_eq!(u16::from_ne_bytes([bytes[32], bytes[33]]), 0x1234);
        assert_eq!(u16::from_ne_bytes([bytes[34], bytes[35]]), 0xBEEF);
    }

    #[test]
    fn spec_owner_stream_packs_owners_then_the_mask_offset_per_vertex_and_never_short() {
        use postretro_level_format::shadowmask_atlas::{NO_FACE_OWNERS, SpecOwnerVertex};
        let owners = [
            SpecOwnerVertex {
                owners: [1, 2, 0xFFFF, 0xFFFF],
                mask_offset: [-3, 260],
            },
            SpecOwnerVertex {
                owners: [7, 0xFFFF, 0xFFFF, 0xFFFF],
                mask_offset: [0, -1],
            },
        ];
        let bytes = cast_spec_owners_to_bytes(&owners, 2);
        assert_eq!(SPEC_OWNER_STRIDE, 12);
        assert_eq!(bytes.len(), 2 * SPEC_OWNER_STRIDE);
        let read = |at: usize| u16::from_ne_bytes([bytes[at], bytes[at + 1]]);
        let word = |at: usize| u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!([read(0), read(2), read(4), read(6)], owners[0].owners);
        assert_eq!(word(8), 0xFFFD | (260 << 16), "i16 x low, i16 y high");
        assert_eq!([read(12), read(14), read(16), read(18)], owners[1].owners);
        assert_eq!(word(20), 0xFFFF_0000);

        // A stream that does not match the vertices installs all-empty at
        // the vertex count, never short: no owners and a zero offset.
        for (stream, vertices) in [(&owners[..1], 3), (&[][..], 2), (&owners[..], 0)] {
            let bytes = cast_spec_owners_to_bytes(stream, vertices);
            assert_eq!(bytes.len(), vertices.max(1) * SPEC_OWNER_STRIDE);
            for vertex in bytes.as_chunks::<SPEC_OWNER_STRIDE>().0 {
                let (owners, offset) = vertex.split_at(SPEC_OWNER_MASK_OFFSET_AT);
                assert!(
                    owners
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .all(|owner| u16::from_ne_bytes(*owner) == NO_FACE_OWNERS[0]),
                    "{vertices} vertices"
                );
                assert_eq!(offset, [0; 4], "{vertices} vertices");
            }
        }
    }

    #[test]
    fn spec_owner_stream_warns_once_only_on_a_non_empty_length_mismatch() {
        // The capture sees only this thread; the cast runs inline on it.
        use postretro_level_format::shadowmask_atlas::SpecOwnerVertex;
        let owners = [SpecOwnerVertex::EMPTY; 2];
        let capture = postretro_test_log_capture::LogCapture::start();

        cast_spec_owners_to_bytes(&owners[..1], 3);
        capture.assert_logged_once(
            log::Level::Warn,
            "[Renderer] spec owner stream holds 1 entries for 3 vertices",
        );
        assert_eq!(capture.records().len(), 1, "one warning, nothing else");

        capture.clear();
        cast_spec_owners_to_bytes(&[], 3);
        cast_spec_owners_to_bytes(&owners, 2);
        assert!(
            capture.records().is_empty(),
            "an empty slice and a matching stream log nothing: {:?}",
            capture.records()
        );
    }
}
