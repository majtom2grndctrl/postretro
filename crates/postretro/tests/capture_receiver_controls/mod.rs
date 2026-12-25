// Same-bake receiver controls and CPU-projected rest-pose triangle masks.
// See: context/lib/testing_guide.md §3

use std::fs::File;
use std::path::Path;

use glam::{Mat4, Vec2, Vec3};
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::cluster_sh_payloads::{
    CLUSTER_SH_BLOCK_RECORD_SIZE, CLUSTER_SH_CHUNK_HEADER_SIZE, CLUSTER_SH_SPARSE_ROW_RECORD_SIZE,
    ClusterShPayloadsSection, ClusterShPayloadsSourceKind, store_chunk,
};
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::sh_reconstruct::{Level, stored_delta_tiles};
use postretro_level_format::{SectionBlob, SectionId};

#[derive(Clone, Copy)]
pub(super) enum Receiver {
    Mover,
    Prop,
}

impl Receiver {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Mover => "closet mover",
            Self::Prop => "prop_mesh",
        }
    }
}

/// Keep the control under the same content root and copy every section byte
/// except the one receiver record. No rebake can change the lighting baseline.
pub(super) fn without_receiver(map: &Path, receiver: Receiver) -> tempfile::TempPath {
    let mut source = File::open(map).expect("open capture PRL");
    let meta = postretro_level_format::read_container(&mut source).expect("read PRL container");
    let mut sections = Vec::new();
    for entry in &meta.sections {
        let mut data =
            postretro_level_format::read_section_data(&mut source, &meta, entry.section_id)
                .expect("read PRL section")
                .expect("listed section exists");
        // Id 57 names movers by id, and the loader refuses one id 43 lacks.
        if matches!(receiver, Receiver::Mover)
            && entry.section_id == SectionId::MoverProbeChannel as u32
        {
            continue;
        }
        match receiver {
            Receiver::Mover if entry.section_id == SectionId::KinematicGeometry as u32 => {
                let mut section = postretro_level_format::kinematic_geometry::KinematicGeometrySection::from_bytes(&data)
                    .expect("decode movers");
                let before = section.movers.len();
                section
                    .movers
                    .retain(|mover| !mover.tags.iter().any(|tag| tag == "closet_door"));
                assert_eq!(
                    section.movers.len() + 1,
                    before,
                    "control removes exactly the closet door"
                );
                assert!(
                    section.movers.is_empty(),
                    "dropping id 57 whole needs the closet door to be the only mover"
                );
                data = section.to_bytes();
            }
            Receiver::Prop if entry.section_id == SectionId::MapEntity as u32 => {
                let mut section =
                    postretro_level_format::map_entity::MapEntitySection::from_bytes(&data)
                        .expect("decode map entities");
                let before = section.entries.len();
                section
                    .entries
                    .retain(|entity| entity.classname != "prop_mesh");
                assert_eq!(
                    section.entries.len() + 1,
                    before,
                    "fixture has exactly one prop_mesh"
                );
                data = section.to_bytes();
            }
            _ => {}
        }
        sections.push(SectionBlob {
            section_id: entry.section_id,
            version: entry.version,
            data,
        });
    }
    let mut output = tempfile::Builder::new()
        .prefix(".capture-receiver-control-")
        .suffix(".prl")
        .tempfile_in(map.parent().expect("map parent"))
        .expect("reserve receiver control PRL");
    postretro_level_format::write_prl(output.as_file_mut(), &sections)
        .expect("write receiver control");
    output.into_temp_path()
}

/// Zero only this light's direct-SH payload. Keep its baked rest descriptor,
/// indirect SH, world-lighting payloads, and every receiver unchanged.
pub(super) fn without_animated_direct(map: &Path, slot: u32) -> tempfile::TempPath {
    let mut source = File::open(map).expect("open capture PRL");
    let meta = postretro_level_format::read_container(&mut source).expect("read PRL container");
    let read_section = |source: &mut File, section_id: u32| {
        postretro_level_format::read_section_data(source, &meta, section_id)
            .expect("read PRL section")
            .expect("listed section exists")
    };
    let animated_direct = AnimatedDirectShDeltaVolumesSection::from_bytes(&read_section(
        &mut source,
        SectionId::AnimatedDirectShDeltaVolumes as u32,
    ))
    .expect("decode animated direct SH");
    let mut sections = Vec::new();
    let mut found = false;
    for entry in &meta.sections {
        let mut data = read_section(&mut source, entry.section_id);
        if entry.section_id == SectionId::AnimatedDirectShDeltaVolumes as u32 {
            let mut section = animated_direct.clone();
            zero_animated_direct_light(&mut section, slot);
            data = section.to_bytes();
            found = true;
        } else if entry.section_id == SectionId::ClusterShPayloads as u32 {
            // A streamed load reads id 45 only from these per-cluster copies,
            // so zeroing the whole-section body alone leaves the light intact.
            data = zero_streamed_animated_direct_light(&data, &animated_direct, slot);
        }
        sections.push(SectionBlob {
            section_id: entry.section_id,
            version: entry.version,
            data,
        });
    }
    assert!(found, "fixture must contain animated direct SH");
    let mut output = tempfile::Builder::new()
        .prefix(".capture-direct-control-")
        .suffix(".prl")
        .tempfile_in(map.parent().expect("map parent"))
        .expect("reserve direct control PRL");
    postretro_level_format::write_prl(output.as_file_mut(), &sections)
        .expect("write direct control");
    output.into_temp_path()
}

fn zero_animated_direct_light(section: &mut AnimatedDirectShDeltaVolumesSection, slot: u32) {
    let mut cursor = 0;
    let mut changed = false;
    for cell in 0..section.affinity_cell_count() {
        let level = Level::from_u8(section.cell_levels[cell]).expect("valid cell level");
        let stride = stored_delta_tiles(level, section.valid_probe_masks[cell])
            * section.delta_probe_f16_stride();
        for entry in section.affinity_offsets[cell]..section.affinity_offsets[cell + 1] {
            let light = section.affinity_lights[entry as usize] as usize;
            let payload = &mut section.delta_subblocks[cursor..cursor + stride];
            if section.animation_descriptor_indices[light] == slot {
                changed |= payload.iter().any(|&half| half != 0);
                payload.fill(0);
            }
            cursor += stride;
        }
    }
    assert_eq!(cursor, section.delta_subblocks.len());
    assert!(
        changed,
        "fixture alarm must have nonzero animated direct SH"
    );
}

/// Zero this light's id-45 sparse rows inside every id-50 cluster chunk's
/// raw form, then store each chunk again under its own codec and re-stamp
/// its index record. Block and entry offsets inside a chunk are unchanged,
/// so the metadata still validates against id 49 and the id-45 section it
/// was built from; a coded chunk's stored length may change.
fn zero_streamed_animated_direct_light(
    data: &[u8],
    animated_direct: &AnimatedDirectShDeltaVolumesSection,
    slot: u32,
) -> Vec<u8> {
    let mut section = ClusterShPayloadsSection::from_bytes(data).expect("decode id-50 payloads");
    let animated_direct_id = SectionId::AnimatedDirectShDeltaVolumes as u32;
    assert!(
        section.sources.iter().any(|source| {
            source.section_id == animated_direct_id
                && source.kind == ClusterShPayloadsSourceKind::SparseAffinity
        }),
        "fixture id 50 must stream id 45 as sparse affinity rows"
    );
    let metadata_len =
        ClusterShPayloadsSection::metadata_len_from_header(data).expect("id-50 metadata length");
    let stored_payload = &data[metadata_len..];
    let mut payload = Vec::with_capacity(stored_payload.len());
    let mut changed = false;
    for cluster_id in 0..section.index.len() {
        let entry = &section.index[cluster_id];
        let range =
            entry.payload_offset as usize..(entry.payload_offset + entry.payload_len) as usize;
        let stored = stored_payload[range].to_vec();
        if stored.is_empty() {
            section.index[cluster_id].payload_offset = payload.len() as u64;
            continue;
        }
        // Edit the chunk's raw form, then store it again under its codec.
        let codec = BlockCodec::from_u32(read_u32(&stored, 12)).expect("known chunk codec");
        let mut chunk = section
            .decode_stored_chunk(cluster_id as u32, stored)
            .expect("decode id-50 chunk");
        let block_count = read_u32(&chunk, 8) as usize;
        for block in 0..block_count {
            let record = CLUSTER_SH_CHUNK_HEADER_SIZE + block * CLUSTER_SH_BLOCK_RECORD_SIZE;
            if read_u32(&chunk, record) != animated_direct_id {
                continue;
            }
            let body_offset = read_u64(&chunk, record + 16) as usize;
            let body_len = read_u64(&chunk, record + 24) as usize;
            let body = &mut chunk[body_offset..body_offset + body_len];
            // Sparse rows: 16-byte header, row records, 16-byte
            // `(light, first_f16, f16_count, 0)` entries, then f16 tiles.
            let row_count = read_u32(body, 0) as usize;
            let entry_count = read_u32(body, 4) as usize;
            let entries = 16 + row_count * CLUSTER_SH_SPARSE_ROW_RECORD_SIZE;
            let tiles = entries + entry_count * 16;
            for sparse_entry in 0..entry_count {
                let record = entries + sparse_entry * 16;
                let light = read_u32(body, record) as usize;
                if animated_direct.animation_descriptor_indices[light] != slot {
                    continue;
                }
                let first = tiles + read_u32(body, record + 4) as usize * 2;
                let len = read_u32(body, record + 8) as usize * 2;
                let values = &mut body[first..first + len];
                changed |= values.iter().any(|&byte| byte != 0);
                values.fill(0);
            }
        }
        let stored = store_chunk(codec, chunk);
        let entry = &mut section.index[cluster_id];
        entry.payload_offset = payload.len() as u64;
        entry.payload_len = stored.len() as u64;
        entry.hash = *blake3::hash(&stored).as_bytes();
        payload.extend_from_slice(&stored);
    }
    section.header.payload_bytes = payload.len() as u64;
    assert!(
        changed,
        "fixture alarm must have nonzero streamed animated direct SH"
    );
    section
        .try_to_bytes(&payload)
        .expect("re-encode id-50 payloads")
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("u32 field"))
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("u64 field"))
}

#[test]
fn animated_direct_control_preserves_other_lights_and_section_layout() {
    let mut section = AnimatedDirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [2, 1, 1],
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![7, 9],
        valid_probe_masks: vec![1, 3],
        cell_levels: vec![0, 0],
        affinity_offsets: vec![0, 2, 3],
        affinity_lights: vec![0, 1, 0],
        delta_subblocks: vec![0x3c00; 4 * 6 * 6 * 3],
    };
    let mut expected = section.clone();
    let stride = section.delta_probe_f16_stride();
    expected.delta_subblocks[..stride].fill(0);
    expected.delta_subblocks[2 * stride..].fill(0);
    zero_animated_direct_light(&mut section, 7);
    assert_eq!(section, expected);
    assert_eq!(
        AnimatedDirectShDeltaVolumesSection::from_bytes(&section.to_bytes()).unwrap(),
        expected
    );
}

pub(super) fn receiver_mask(map: &Path, workspace: &Path, receiver: Receiver) -> Vec<(u32, u32)> {
    let world =
        postretro_level_loader::load_prl(&map.to_string_lossy()).expect("load capture fixture");
    let (positions, indices) = match receiver {
        Receiver::Mover => {
            let mover = world
                .kinematic_geometry
                .movers
                .iter()
                .find(|mover| mover.tags.iter().any(|tag| tag == "closet_door"))
                .expect("fixture contains closet door");
            (
                mover
                    .vertices
                    .iter()
                    .map(|vertex| Vec3::from_array(vertex.position) + mover.origin)
                    .collect::<Vec<_>>(),
                mover.indices.clone(),
            )
        }
        Receiver::Prop => {
            let entity = world
                .map_entities
                .iter()
                .find(|entity| entity.classname == "prop_mesh")
                .expect("fixture contains prop_mesh");
            let model_path = &entity
                .key_values
                .iter()
                .find(|(key, _)| key == "model")
                .expect("prop_mesh declares a model")
                .1;
            let model = postretro_model::gltf_loader::load_model(
                &workspace.join("content/dev").join(model_path),
            )
            .expect("fixture prop model must load and contain drawable geometry");
            assert!(
                !model.mesh.indices.is_empty(),
                "prop model must have triangles"
            );
            let mut palette = Vec::new();
            postretro_model::anim::sample_rest_pose(&model.skeleton, &mut palette);
            // The prop_mesh spawn rotation, through the same map-entity seam.
            let rotation = postretro_sim::scripting::map_entity::MapEntity::from(entity.clone())
                .model_rotation_quat();
            let transform =
                Mat4::from_rotation_translation(rotation, Vec3::from_array(entity.origin));
            let positions = model
                .mesh
                .vertices
                .iter()
                .map(|vertex| {
                    let position = Vec3::from_array(vertex.position).extend(1.0);
                    let mut skinned = glam::Vec4::ZERO;
                    for (&joint, &weight) in vertex.joints.iter().zip(&vertex.weights) {
                        skinned += Mat4::from_cols_array_2d(&palette[joint as usize].matrix)
                            * position
                            * (f32::from(weight) / 255.0);
                    }
                    (transform * skinned).truncate()
                })
                .collect();
            (positions, model.mesh.indices)
        }
    };
    project_triangle_mask(&positions, &indices)
}

fn project_triangle_mask(positions: &[Vec3], indices: &[u32]) -> Vec<(u32, u32)> {
    let width = super::RECEIVER_CAPTURE_WIDTH;
    let height = super::RECEIVER_CAPTURE_HEIGHT;
    let eye = Vec3::from_array(super::RECEIVER_EYE);
    let yaw = super::RECEIVER_YAW_DEG.to_radians();
    let pitch = super::RECEIVER_PITCH_DEG.to_radians();
    let direction = Vec3::new(
        -yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    );
    let aspect = width as f32 / height as f32;
    let vfov = 2.0 * ((super::RECEIVER_FOV_DEG.to_radians() / 2.0).tan() / aspect).atan();
    let view_proj = glam::camera::rh::proj::directx::perspective(vfov, aspect, 0.01, 1000.0)
        * glam::camera::rh::view::look_at_mat4(eye, eye + direction, Vec3::Y);
    let screen: Vec<_> = positions
        .iter()
        .map(|&position| {
            let clip = view_proj * position.extend(1.0);
            assert!(
                clip.w > 0.0,
                "capture fixture receiver must be in front of camera"
            );
            let ndc = clip.truncate() / clip.w;
            Vec2::new(
                (ndc.x + 1.0) * 0.5 * width as f32,
                (1.0 - ndc.y) * 0.5 * height as f32,
            )
        })
        .collect();
    let mut mask = vec![false; (width * height) as usize];
    for triangle in indices.as_chunks::<3>().0 {
        let [a, b, c] = [
            screen[triangle[0] as usize],
            screen[triangle[1] as usize],
            screen[triangle[2] as usize],
        ];
        let area = (b - a).perp_dot(c - a);
        if area.abs() < 1.0e-5 {
            continue;
        }
        let minimum = a.min(b).min(c).floor().max(Vec2::ZERO);
        let maximum = a
            .max(b)
            .max(c)
            .ceil()
            .min(Vec2::new(width as f32, height as f32));
        for y in minimum.y as u32..maximum.y as u32 {
            for x in minimum.x as u32..maximum.x as u32 {
                let pixel = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let u = (b - pixel).perp_dot(c - pixel) / area;
                let v = (c - pixel).perp_dot(a - pixel) / area;
                let w = 1.0 - u - v;
                if u >= 0.0 && v >= 0.0 && w >= 0.0 {
                    mask[(y * width + x) as usize] = true;
                }
            }
        }
    }
    // Erode the union by one pixel so rasterization edge rounding or bloom
    // outside a silhouette cannot count as a receiver sample.
    let mut pixels = Vec::new();
    for y in 1..height - 1 {
        for x in 1..width - 1 {
            if (y - 1..=y + 1).all(|sy| (x - 1..=x + 1).all(|sx| mask[(sy * width + sx) as usize]))
            {
                pixels.push((x, y));
            }
        }
    }
    assert!(
        pixels.len() >= 64,
        "fixture receiver must project to a substantial interior"
    );
    pixels
}
