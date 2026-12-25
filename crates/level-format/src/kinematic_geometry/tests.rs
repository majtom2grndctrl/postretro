// KinematicGeometry (id 43): round trips, and each payload the decoder refuses.
// See: context/lib/build_pipeline.md §PRL section IDs (KinematicGeometry, id 43).

use super::*;
use crate::SectionId;

fn sample_vertex(position: [f32; 3]) -> Vertex {
    Vertex::new(
        position,
        [0.25, 0.5],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        true,
        [0.0, 0.0],
        0,
    )
}

fn face(texture_index: u32, source_brush: u32) -> KinematicFaceMeta {
    KinematicFaceMeta {
        leaf_index: 0,
        texture_index,
        source_brush,
    }
}

/// One mover of two brushes: two faces of the first, one of the second.
fn sample_section() -> KinematicGeometrySection {
    KinematicGeometrySection {
        movers: vec![KinematicMoverRecord {
            mover_id: 7,
            name: "lift_a".to_string(),
            tags: vec!["platform".to_string(), "arena".to_string()],
            origin: [1.0, 2.0, 3.0],
            path: "wp_a".to_string(),
            speed: 2.5,
            wait_ms: 125.0,
            move_mode: MOVE_MODE_PING_PONG,
            start_on_spawn: true,
            vertices: [0.0, 1.0, 2.0]
                .into_iter()
                .flat_map(|z| [[0.0, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z]])
                .map(sample_vertex)
                .collect(),
            indices: (0..9).collect(),
            face_meta: vec![face(3, 0), face(4, 0), face(3, 1)],
            spin_axis: [0.0, 1.0, 0.0],
            spin_speed_deg_s: 90.0,
            spin_accel_deg_s2: 45.0,
            carry_yaw: true,
            block_policy: "stop".to_string(),
            crush_damage: 20.0,
            crush_interval_ms: 250.0,
            auto_close_ms: Some(3_000.0),
            open_event: Some("open".to_string()),
            close_event: Some("close".to_string()),
            blocked_event: Some("blocked".to_string()),
            crush_event: Some("crush".to_string()),
            sealed_portal_ids: vec![2, 7],
            carried_lights: vec![MemberLight {
                alpha_light_index: 3,
                local_offset: [0.5, 1.0, -0.25],
            }],
            open_sound: Some("sfx/lift_open".to_string()),
            close_sound: Some("sfx/lift_close".to_string()),
            blocked_sound: Some("sfx/lift_blocked".to_string()),
            crush_sound: Some("sfx/lift_crush".to_string()),
            crush_damage_type: Some("ballistic".to_string()),
        }],
        waypoints: vec![
            KinematicWaypointRecord {
                name: "wp_a".to_string(),
                next: "wp_b".to_string(),
                origin: [1.0, 2.0, 3.0],
            },
            KinematicWaypointRecord {
                name: "wp_b".to_string(),
                next: String::new(),
                origin: [1.0, 3.0, 3.0],
            },
        ],
    }
}

#[test]
fn round_trip_preserves_every_mover_field() {
    let section = sample_section();
    let bytes = section.to_bytes();
    assert_eq!(bytes.len(), section.byte_len());
    assert_eq!(
        KinematicGeometrySection::from_bytes(&bytes).unwrap(),
        section
    );
}

#[test]
fn round_trips_a_mix_of_present_and_absent_mover_sounds() {
    let mut section = sample_section();
    section.movers[0].close_sound = None;
    section.movers[0].blocked_sound = None;

    let restored = KinematicGeometrySection::from_bytes(&section.to_bytes()).unwrap();

    let mover = &restored.movers[0];
    assert_eq!(mover.open_sound.as_deref(), Some("sfx/lift_open"));
    assert_eq!(mover.close_sound, None);
    assert_eq!(mover.blocked_sound, None);
    assert_eq!(mover.crush_sound.as_deref(), Some("sfx/lift_crush"));
    assert_eq!(restored, section);
}

#[test]
fn empty_section_round_trips_with_version_and_zero_counts() {
    let section = KinematicGeometrySection::default();
    let bytes = section.to_bytes();
    assert_eq!(bytes, vec![9, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        KinematicGeometrySection::from_bytes(&bytes).unwrap(),
        section
    );
}

// Regression: a scalar with no presence marker read an authored zero as absent.
#[test]
fn an_authored_zero_auto_close_round_trips_as_present() {
    let mut section = sample_section();
    section.movers[0].auto_close_ms = Some(0.0);

    let restored = KinematicGeometrySection::from_bytes(&section.to_bytes()).unwrap();

    assert_eq!(restored.movers[0].auto_close_ms, Some(0.0));
}

#[test]
fn refuses_every_other_version_and_names_a_recompile() {
    for version in (0..KINEMATIC_GEOMETRY_VERSION).chain([KINEMATIC_GEOMETRY_VERSION + 1]) {
        let mut bytes = sample_section().to_bytes();
        bytes[..2].copy_from_slice(&version.to_le_bytes());
        let error = KinematicGeometrySection::from_bytes(&bytes)
            .expect_err("one version loads")
            .to_string();
        assert!(
            error.contains(&format!("unsupported version {version} (expected 9)"))
                && error.contains("recompile the .prl"),
            "{error}"
        );
    }
}

#[test]
fn a_face_entry_ends_with_its_source_brush() {
    let bytes = sample_section().to_bytes();
    let last_face = first_spin_offset(&bytes) - FACE_ENCODED_BYTES;
    let mut expected = Vec::new();
    for value in [0u32, 3, 1] {
        expected.extend_from_slice(&value.to_le_bytes());
    }
    assert_eq!(&bytes[last_face..][..FACE_ENCODED_BYTES], expected);
}

#[test]
fn source_brushes_start_at_zero_and_repeat_or_step_by_one() {
    let decode = |brushes: &[u32]| {
        let mut section = sample_section();
        section.movers[0].face_meta = brushes.iter().map(|&brush| face(3, brush)).collect();
        KinematicGeometrySection::from_bytes(&section.to_bytes())
    };
    for brushes in [&[][..], &[0], &[0, 0, 0], &[0, 1, 2], &[0, 0, 1, 1, 2]] {
        assert!(decode(brushes).is_ok(), "{brushes:?}");
    }
    for (brushes, face, expected) in [
        (&[1][..], 0, "0"),
        (&[u32::MAX], 0, "0"),
        (&[0, 2], 1, "0 or one more"),
        (&[0, 1, 0], 2, "1 or one more"),
        (&[0, 1, 1, 3], 3, "1 or one more"),
    ] {
        let error = decode(brushes).expect_err("out of sequence").to_string();
        assert!(
            error.contains(&format!("face_meta {face} source_brush"))
                && error.contains(&format!("must be {expected};")),
            "{brushes:?}: {error}"
        );
    }
}

#[test]
fn rejects_a_face_entry_without_its_source_brush() {
    let mut section = sample_section();
    section.movers[0].face_meta = vec![face(3, 0)];
    let mut bytes = section.to_bytes();
    bytes.truncate(first_spin_offset(&bytes) - 4);
    let error = KinematicGeometrySection::from_bytes(&bytes).expect_err("a truncated face entry");
    assert!(error.to_string().contains("face_meta count 1 exceeds"));
}

#[test]
fn face_ranges_follow_each_fan_and_leave_the_rest_to_no_face() {
    let ranges = |indices: &[u32], faces: usize| -> Vec<(usize, usize)> {
        let faces = vec![face(0, 0); faces];
        face_index_ranges(indices, &faces)
            .map(|(_, range)| (range.start, range.end))
            .collect()
    };
    let quad_then_triangle = [0, 1, 2, 0, 2, 3, 4, 5, 6];
    assert_eq!(ranges(&quad_then_triangle, 2), [(0, 6), (6, 9)]);
    assert_eq!(ranges(&quad_then_triangle, 1), [(0, 6)]);
    assert_eq!(ranges(&quad_then_triangle, 3), [(0, 6), (6, 9)]);
    assert!(ranges(&[], 1).is_empty());
}

#[test]
fn rejects_invalid_utf8() {
    let mut bytes = KinematicGeometrySection {
        movers: Vec::new(),
        waypoints: vec![KinematicWaypointRecord {
            name: "a".to_string(),
            next: String::new(),
            origin: [0.0, 0.0, 0.0],
        }],
    }
    .to_bytes();
    let name_payload = 2 + 4 + 4 + 4;
    bytes[name_payload] = 0xff;
    assert!(KinematicGeometrySection::from_bytes(&bytes).is_err());
}

#[test]
fn rejects_invalid_bool() {
    let mut bytes = sample_section().to_bytes();
    let index = find_first_move_mode_and_bool_offset(&bytes).1;
    bytes[index] = 2;
    assert!(KinematicGeometrySection::from_bytes(&bytes).is_err());
}

#[test]
fn rejects_invalid_carry_yaw_bool() {
    let mut bytes = sample_section().to_bytes();
    let index = first_spin_offset(&bytes) + 20;
    bytes[index] = 2;
    assert!(KinematicGeometrySection::from_bytes(&bytes).is_err());
}

#[test]
fn rejects_truncated_spin_fields() {
    let mut bytes = sample_section().to_bytes();
    let spin_offset = first_spin_offset(&bytes);
    bytes.truncate(spin_offset + 20);
    assert!(KinematicGeometrySection::from_bytes(&bytes).is_err());
}

// Regression: a truncated sealed-ID count used to reserve before
// proving the declared IDs fit in the remaining section payload.
#[test]
fn rejects_truncated_sealed_portal_ids_before_reserving() {
    let mut bytes = sample_section().to_bytes();
    let count_offset = first_sealed_portal_count_offset(&bytes);
    bytes[count_offset..count_offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    bytes.truncate(count_offset + 4);

    let error = KinematicGeometrySection::from_bytes(&bytes)
        .expect_err("a truncated sealed portal-ID list must reject before reserving");

    assert!(error.to_string().contains("sealed_portal_ids count"));
}

// Regression: malformed member counts must reject before allocation,
// even when no complete member record remains in the section payload.
#[test]
fn rejects_truncated_carried_lights_before_reserving() {
    let mut bytes = sample_section().to_bytes();
    let count_offset = first_carried_light_count_offset(&bytes);
    bytes[count_offset..count_offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    bytes.truncate(count_offset + 4);

    let error = KinematicGeometrySection::from_bytes(&bytes)
        .expect_err("a truncated carried-light list must reject before reserving");

    assert!(error.to_string().contains("carried_lights count"));
}

#[test]
fn rejects_oversized_carried_lights_count_before_reserving() {
    let mut bytes = sample_section().to_bytes();
    let count_offset = first_carried_light_count_offset(&bytes);
    bytes[count_offset..count_offset + 4].copy_from_slice(&2u32.to_le_bytes());
    bytes.truncate(count_offset + 4);

    let error = KinematicGeometrySection::from_bytes(&bytes)
        .expect_err("an oversized carried-light count must reject before reserving");

    assert!(
        error
            .to_string()
            .contains("carried_lights count 2 requires 32 bytes")
    );
}

#[test]
fn rejects_non_finite_member_light_local_offset() {
    let mut bytes = sample_section().to_bytes();
    let count_offset = first_carried_light_count_offset(&bytes);
    let local_offset = count_offset + 4 + 4;
    bytes[local_offset..local_offset + 4].copy_from_slice(&f32::NAN.to_le_bytes());

    let error = KinematicGeometrySection::from_bytes(&bytes)
        .expect_err("a non-finite carried-light local offset must reject");

    assert!(error.to_string().contains("local_offset is non-finite"));
}

#[test]
fn rejects_non_finite_spin_values() {
    let spin_offset = first_spin_offset(&sample_section().to_bytes());

    for (field_offset, value) in [
        (0usize, f32::NAN),
        (12usize, f32::NAN),
        (16usize, f32::INFINITY),
    ] {
        let mut bytes = sample_section().to_bytes();
        bytes[spin_offset + field_offset..spin_offset + field_offset + 4]
            .copy_from_slice(&value.to_le_bytes());
        assert!(KinematicGeometrySection::from_bytes(&bytes).is_err());
    }
}

#[test]
fn rejects_nonzero_spin_with_axis_that_normalizes_to_zero() {
    for spin_axis in [[0.0; 3], [f32::MIN_POSITIVE; 3]] {
        let mut section = sample_section();
        section.movers[0].spin_axis = spin_axis;
        section.movers[0].spin_speed_deg_s = 90.0;

        let error = KinematicGeometrySection::from_bytes(&section.to_bytes())
            .expect_err("nonzero spin requires a normalizable axis");

        assert!(error.to_string().contains("spin_axis normalizes to zero"));
    }
}

#[test]
fn accepts_zero_spin_with_zero_axis_for_delayed_or_disabled_spin() {
    let mut section = sample_section();
    section.movers[0].spin_axis = [0.0; 3];
    section.movers[0].spin_speed_deg_s = 0.0;

    let restored = KinematicGeometrySection::from_bytes(&section.to_bytes()).unwrap();

    assert_eq!(restored.movers[0].spin_axis, [0.0; 3]);
    assert_eq!(restored.movers[0].spin_speed_deg_s, 0.0);
}

#[test]
fn rejects_invalid_move_mode() {
    let mut bytes = sample_section().to_bytes();
    let index = find_first_move_mode_and_bool_offset(&bytes).0;
    bytes[index] = 9;
    assert!(KinematicGeometrySection::from_bytes(&bytes).is_err());
}

#[test]
fn rejects_nonzero_lightmap_data() {
    let mut section = sample_section();
    section.movers[0].vertices[0].lightmap_uv = [1, 0];
    assert!(KinematicGeometrySection::from_bytes(&section.to_bytes()).is_err());
}

#[test]
fn rejects_duplicate_mover_ids() {
    let mut section = sample_section();
    section.movers.push(section.movers[0].clone());

    assert!(KinematicGeometrySection::from_bytes(&section.to_bytes()).is_err());
}

#[test]
fn rejects_empty_mover_geometry() {
    let mut section = sample_section();
    section.movers[0].vertices.clear();
    section.movers[0].indices.clear();

    assert!(KinematicGeometrySection::from_bytes(&section.to_bytes()).is_err());
}

#[test]
fn section_id_is_43_and_from_u32_matches() {
    assert_eq!(SectionId::KinematicGeometry as u32, 43);
    assert_eq!(SectionId::from_u32(43), Some(SectionId::KinematicGeometry));
}

fn find_first_move_mode_and_bool_offset(bytes: &[u8]) -> (usize, usize) {
    let mut offset = 0usize;
    offset += 2; // version
    offset += 4; // mover count
    offset += 4; // mover_id
    skip_string(bytes, &mut offset); // name
    let tag_count = read_u32_for_test(bytes, &mut offset);
    for _ in 0..tag_count {
        skip_string(bytes, &mut offset);
    }
    offset += 12; // origin
    skip_string(bytes, &mut offset); // path
    offset += 4; // speed
    offset += 4; // wait
    (offset, offset + 1)
}

fn first_spin_offset(bytes: &[u8]) -> usize {
    let mut offset = find_first_move_mode_and_bool_offset(bytes).1 + 1;
    let vertex_count = read_u32_for_test(bytes, &mut offset) as usize;
    offset += vertex_count * VERTEX_ENCODED_BYTES;
    let index_count = read_u32_for_test(bytes, &mut offset) as usize;
    offset += index_count * 4;
    let face_count = read_u32_for_test(bytes, &mut offset) as usize;
    offset + face_count * FACE_ENCODED_BYTES
}

fn first_sealed_portal_count_offset(bytes: &[u8]) -> usize {
    let mut offset = first_spin_offset(bytes) + 21;
    skip_string(bytes, &mut offset); // block_policy
    offset += 4; // crush_damage
    offset += 4; // crush_interval_ms
    skip_optional_f32(bytes, &mut offset); // auto_close_ms
    for _ in 0..4 {
        skip_optional_string(bytes, &mut offset);
    }
    offset
}

fn first_carried_light_count_offset(bytes: &[u8]) -> usize {
    let mut offset = first_sealed_portal_count_offset(bytes);
    let sealed_portal_count = read_u32_for_test(bytes, &mut offset) as usize;
    offset + sealed_portal_count * std::mem::size_of::<u32>()
}

fn skip_string(bytes: &[u8], offset: &mut usize) {
    let len = read_u32_for_test(bytes, offset) as usize;
    *offset += len;
}

fn skip_optional_f32(bytes: &[u8], offset: &mut usize) {
    let is_present = bytes[*offset];
    *offset += 1;
    if is_present == 1 {
        *offset += 4;
    }
}

fn skip_optional_string(bytes: &[u8], offset: &mut usize) {
    let is_present = bytes[*offset];
    *offset += 1;
    if is_present == 1 {
        skip_string(bytes, offset);
    }
}

fn read_u32_for_test(bytes: &[u8], offset: &mut usize) -> u32 {
    let value = u32::from_le_bytes([
        bytes[*offset],
        bytes[*offset + 1],
        bytes[*offset + 2],
        bytes[*offset + 3],
    ]);
    *offset += 4;
    value
}
