use super::*;
use crate::environment_volumes::EnvironmentPlane;

fn brush() -> EnvironmentBrush {
    EnvironmentBrush {
        aabb_min: [0.0; 3],
        aabb_max: [1.0; 3],
        planes: (0..3)
            .flat_map(|axis| {
                [-1.0, 1.0].map(|sign| {
                    let mut normal = [0.0; 3];
                    normal[axis] = sign;
                    EnvironmentPlane {
                        normal,
                        distance: if sign > 0.0 { 1.0 } else { 0.0 },
                    }
                })
            })
            .collect(),
    }
}

/// One volume of each kind; the last is a union of two brushes.
fn section() -> BlockingVolumesSection {
    let volume = |blocks, brushes| BlockingVolumeRecord { blocks, brushes };
    BlockingVolumesSection {
        volumes: vec![
            volume(BlockedBodies::EVERYONE, vec![brush()]),
            volume(BlockedBodies::PLAYERS, vec![brush()]),
            volume(BlockedBodies::NPCS, vec![brush(), brush()]),
        ],
    }
}

// Byte offsets into `section().to_bytes()`.
const RECORD_COUNT: usize = 2;
const FIRST_BLOCKS: usize = 6;
const BRUSH_COUNT: usize = FIRST_BLOCKS + 1;
const AABB_MIN: usize = BRUSH_COUNT + 4;
const PLANE_COUNT: usize = AABB_MIN + 24;
const FIRST_NORMAL: usize = PLANE_COUNT + 4;
const SECOND_BLOCKS: usize = FIRST_NORMAL + 6 * 16;

fn patched(offset: usize, value: &[u8]) -> Vec<u8> {
    let mut bytes = section().to_bytes();
    bytes[offset..offset + value.len()].copy_from_slice(value);
    bytes
}

fn refusal(bytes: &[u8]) -> String {
    BlockingVolumesSection::from_bytes(bytes)
        .expect_err("malformed bytes must be refused")
        .to_string()
}

fn assert_refused(bytes: &[u8], names: &[&str]) {
    let message = refusal(bytes);
    for name in names {
        assert!(message.contains(name), "`{message}` lacks `{name}`");
    }
}

#[test]
fn blocking_volumes_round_trip_in_map_order_at_the_promised_length() {
    let section = section();
    let bytes = section.to_bytes();
    assert_eq!(bytes.len(), section.byte_len());
    assert_eq!(BlockingVolumesSection::from_bytes(&bytes).unwrap(), section);
    assert_eq!(
        crate::SectionId::from_u32(66),
        Some(crate::SectionId::BlockingVolumes)
    );
}

#[test]
fn blocking_volumes_byte_layout_is_pinned() {
    let plane = |normal: [f32; 3], distance: f32| EnvironmentPlane { normal, distance };
    let planes = [
        plane([-1.0, 0.0, 0.0], 0.5),
        plane([0.0, -1.0, 0.0], 0.25),
        plane([0.0, 0.0, -1.0], 0.125),
        plane([0.5, 0.75, 0.25], 6.0),
    ];
    let section = BlockingVolumesSection {
        volumes: vec![BlockingVolumeRecord {
            blocks: BlockedBodies::NPCS,
            brushes: vec![EnvironmentBrush {
                aabb_min: [-1.0, -2.0, -3.0],
                aabb_max: [4.0, 5.0, 6.0],
                planes: planes.to_vec(),
            }],
        }],
    };

    let mut expected = vec![
        1, 0, // version
        1, 0, 0, 0, // record count
        2, // blocks: bit 1, NPCs
        1, 0, 0, 0, // brush count
    ];
    let floats = |out: &mut Vec<u8>, values: &[f32]| {
        out.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    };
    floats(&mut expected, &[-1.0, -2.0, -3.0, 4.0, 5.0, 6.0]);
    expected.extend([4, 0, 0, 0]);
    for plane in &planes {
        floats(&mut expected, &plane.normal);
        floats(&mut expected, &[plane.distance]);
    }
    assert_eq!(section.to_bytes(), expected);
    assert_eq!(BlockedBodies::PLAYERS.bits(), 1);
    assert_eq!(BlockedBodies::EVERYONE.bits(), 3);
}

#[test]
fn blocking_volumes_of_another_version_are_refused() {
    for version in [0u16, 2] {
        assert_refused(
            &patched(0, &version.to_le_bytes()),
            &["blocking volumes", &format!("version {version}")],
        );
    }
}

#[test]
fn blocking_volumes_with_no_record_are_refused() {
    assert_refused(&[1, 0, 0, 0, 0, 0], &["record count is 0"]);
}

#[test]
fn a_blocking_volume_that_names_no_known_body_is_refused() {
    for bits in [0u8, 4, 7, 255] {
        assert_refused(
            &patched(SECOND_BLOCKS, &[bits]),
            &["volume 1", &format!("blocks mask {bits}")],
        );
    }
}

#[test]
fn an_invalid_blocking_volume_shape_is_refused_and_placed() {
    let zero = 0u32.to_le_bytes();
    let refused = |offset, value: &[u8], names: &[&str]| {
        assert_refused(&patched(offset, value), names);
    };
    refused(BRUSH_COUNT, &zero, &["volume 0", "no brushes"]);
    refused(
        AABB_MIN,
        &2.0f32.to_le_bytes(),
        &["volume 0 brush 0", "AABB min exceeds max"],
    );
    refused(
        AABB_MIN,
        &f32::NAN.to_le_bytes(),
        &["volume 0 brush 0", "not finite"],
    );
    refused(
        PLANE_COUNT,
        &3u32.to_le_bytes(),
        &["volume 0 brush 0", "3 planes"],
    );
    refused(
        FIRST_NORMAL,
        &[0; 12],
        &["volume 0 brush 0 plane 0", "zero plane normal"],
    );
}

#[test]
fn blocking_volume_counts_past_the_data_are_refused_before_allocating() {
    let huge = u32::MAX.to_le_bytes();
    assert_refused(
        &patched(RECORD_COUNT, &huge),
        &["record count", "remaining"],
    );
    assert_refused(
        &patched(BRUSH_COUNT, &huge),
        &["volume 0 brush count", "remaining"],
    );
    assert_refused(
        &patched(PLANE_COUNT, &huge),
        &["volume 0 brush 0 plane count", "remaining"],
    );
}

#[test]
fn blocking_volumes_cut_short_anywhere_are_refused_as_truncated() {
    let bytes = section().to_bytes();
    for len in 0..bytes.len() {
        let message = refusal(&bytes[..len]);
        assert!(
            message.contains("truncated") || message.contains("remaining"),
            "length {len}: {message}"
        );
    }
}

#[test]
fn blocking_volumes_with_trailing_bytes_are_refused() {
    let mut bytes = section().to_bytes();
    bytes.push(0);
    assert_refused(&bytes, &["trailing bytes"]);
}
