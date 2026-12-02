// Unit tests for the per-light partition payload: chart record and directory codecs,
// geometric presence, dark lights, and the segment enumeration the warm diff reads.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use glam::Vec3;

use super::chart_records::{ChartTexel, TILE_BLOCKED, TILE_CLEAR, TILE_UNTESTED};
use super::*;
use crate::geometry::{StableFaceId, StableTriangleId};
use crate::lightmap_bake::{
    contribution_covers_shadowmask, light_contribution_and_direction, light_is_dark,
    light_texel_reached,
};
use crate::map_data::{FalloffModel, LightType, MapLight, ShadowType};
use crate::reach_geometry::TriangleBox;
use crate::texel_footprint::{
    PENUMBRA_FLOOR_DEFAULT, SegmentKind, TexelFrame, TexelSampler, TexelSite,
};

fn id(n: u64) -> StableFaceId {
    StableFaceId {
        geometry: 0x1234_5678_9abc_def0_u128 << 8 | u128::from(n),
        variant: n * 3,
    }
}

fn charts() -> Vec<StoredChart> {
    vec![
        StoredChart {
            id: id(1),
            frame: 77,
            records: ChartRecords {
                texels: vec![
                    ChartTexel {
                        local: 0,
                        raw_visibility: 1.0,
                    },
                    ChartTexel {
                        local: 5,
                        raw_visibility: 0.25,
                    },
                    ChartTexel {
                        local: 9,
                        raw_visibility: 0.0,
                    },
                ],
                tiles: vec![TILE_CLEAR, TILE_BLOCKED, TILE_UNTESTED],
            },
        },
        StoredChart {
            id: id(2),
            frame: 78,
            records: ChartRecords::default(),
        },
    ]
}

#[test]
fn partition_codec_round_trips_and_rejects_every_malformed_payload() {
    let charts = charts();
    let bytes = encode_partition(&charts);
    assert_eq!(decode_partition(&bytes), Some(charts.clone()));
    assert_eq!(decode_partition(&encode_partition(&[])), Some(Vec::new()));

    for len in 0..bytes.len() {
        assert_eq!(decode_partition(&bytes[..len]), None, "truncated to {len}");
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(decode_partition(&trailing), None, "trailing byte");

    // Chart 0's records start after the count (4), id and frame (40) and
    // the two lengths (8): three tile bytes, then the texels.
    let tiles_at = 4 + 40 + 8;
    let texels_at = tiles_at + 3;
    let mut bad_tile = bytes.clone();
    bad_tile[tiles_at] = TILE_BLOCKED + 1;
    assert_eq!(decode_partition(&bad_tile), None, "unknown tile verdict");

    let mut unsorted = charts.clone();
    unsorted[0].records.texels.swap(0, 1);
    assert_eq!(decode_partition(&encode_partition(&unsorted)), None);
    let mut out_of_range = charts.clone();
    out_of_range[0].records.texels[1].raw_visibility = 1.5;
    assert_eq!(decode_partition(&encode_partition(&out_of_range)), None);
    let mut nan = charts;
    nan[0].records.texels[1].raw_visibility = f32::NAN;
    let decoded = decode_partition(&encode_partition(&nan)).expect("NaN is a storable value");
    assert!(decoded[0].records.texels[1].raw_visibility.is_nan());
    assert!(bytes.len() > texels_at);
}

#[test]
fn directory_codec_round_trips_and_rejects_every_malformed_payload() {
    let triangle = |n: u64, ordinal: u32| TriangleBox {
        id: StableTriangleId {
            face: id(n),
            ordinal,
        },
        offset: u32::MAX,
        min: [0.0, -1.0, 2.0],
        max: [1.0, 0.5, 3.25],
    };
    let directory = LightDirectory {
        embedded: true,
        reach: vec![triangle(1, 0), triangle(1, 1), triangle(4, 0)],
        partitions: vec![
            DirectoryPartition {
                input: [3; 32],
                charts: vec![
                    DirectoryChart {
                        id: id(1),
                        frame: 7,
                    },
                    DirectoryChart {
                        id: id(4),
                        frame: u128::MAX,
                    },
                ],
            },
            DirectoryPartition {
                input: [9; 32],
                charts: Vec::new(),
            },
        ],
    };
    let bytes = directory.encode();
    assert_eq!(LightDirectory::decode(&bytes), Some(directory.clone()));
    for len in 0..bytes.len() {
        assert_eq!(
            LightDirectory::decode(&bytes[..len]),
            None,
            "truncated to {len}"
        );
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(LightDirectory::decode(&trailing), None);
    let mut flag = bytes.clone();
    flag[0] = 2;
    assert_eq!(LightDirectory::decode(&flag), None, "unknown flag byte");
    let mut infinite = directory;
    infinite.reach[1].max[2] = f32::INFINITY;
    assert_eq!(LightDirectory::decode(&infinite.encode()), None);
}

fn light(light_type: LightType) -> MapLight {
    MapLight {
        origin: glam::DVec3::new(0.5, 2.0, 0.25),
        carrier: String::new(),
        light_type,
        intensity: 1.0,
        color: [1.0, 0.5, 0.25],
        falloff_model: FalloffModel::InverseSquared,
        falloff_range: 6.0,
        light_size: 0.3,
        angular_diameter: 0.5,
        cone_angle_inner: Some(0.3),
        cone_angle_outer: Some(0.6),
        cone_direction: Some([0.0, -1.0, 0.0]),
        animation: None,
        bake_only: false,
        is_dynamic: false,
        casts_entity_shadows: false,
        is_animated: false,
        tags: Vec::new(),
        shadow_type: ShadowType::StaticLightMap,
        area: None,
    }
}

/// Geometric presence is a superset of photometric presence at every
/// colour and intensity: a texel any tint or brightness covers is reached,
/// and reach does not move with either. Dark lights cover nothing.
#[test]
fn geometric_presence_holds_every_photometrically_covered_texel() {
    let tints = [[1.0, 1.0, 1.0], [1.0e-6, 0.0, 0.0], [0.0, 0.0, 1.0e3]];
    let intensities = [1.0e-7_f32, 1.0, 50.0];
    let normals = [Vec3::Y, Vec3::new(0.0, 0.6, 0.8), Vec3::X, -Vec3::Y];
    let mut reached = 0;
    for light_type in [LightType::Point, LightType::Spot, LightType::Directional] {
        for x in -12..=12 {
            for z in -12..=12 {
                let p = Vec3::new(x as f32 * 0.6, 0.0, z as f32 * 0.6);
                for normal in normals {
                    let base = light(light_type);
                    let is_reached = light_texel_reached(&base, p, normal);
                    reached += usize::from(is_reached);
                    for color in tints {
                        for intensity in intensities {
                            let lit = MapLight {
                                color,
                                intensity,
                                ..base.clone()
                            };
                            assert_eq!(light_texel_reached(&lit, p, normal), is_reached);
                            let (contribution, _) =
                                light_contribution_and_direction(&lit, p, normal);
                            if contribution_covers_shadowmask(contribution.length_squared()) {
                                assert!(is_reached, "{light_type:?} covers {p} unreached");
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(reached > 100, "the sweep must reach texels: {reached}");
}

#[test]
fn a_light_is_dark_exactly_when_it_can_cover_nothing() {
    let base = light(LightType::Point);
    assert!(!light_is_dark(&base));
    assert!(light_is_dark(&MapLight {
        intensity: 0.0,
        ..base.clone()
    }));
    assert!(light_is_dark(&MapLight {
        color: [0.0; 3],
        ..base.clone()
    }));
    assert!(!light_is_dark(&MapLight {
        color: [0.0, 0.0, 1.0e-9],
        ..base
    }));
}

/// The warm diff's segment enumeration holds every segment the sampler
/// traces, whatever the answers: record the segments one real visibility
/// call traces under clear, blocked and alternating answers, and each must
/// be among those enumerated, with its kind.
#[test]
fn segment_enumeration_holds_every_segment_the_sampler_traces() {
    let light = light(LightType::Point);
    let chart_frame = TexelFrame::new(Vec3::X * 0.25, Vec3::Z * 0.25);
    for penumbra_floor in [PENUMBRA_FLOOR_DEFAULT, !PENUMBRA_FLOOR_DEFAULT] {
        let sampler = TexelSampler::new(&light, 4, penumbra_floor, false);
        for (n, world_p) in [Vec3::new(0.3, 0.0, 0.1), Vec3::new(1.7, 0.0, -0.9)]
            .into_iter()
            .enumerate()
        {
            let site = TexelSite {
                world_p,
                normal: Vec3::Y,
                seed: 0x9e37_79b9 + n as u64,
                frame: chart_frame,
                may_clip: true,
            };
            let mut enumerated = Vec::new();
            sampler.for_each_segment(&light, &site, |kind, from, to| {
                enumerated.push((kind, from, to));
            });
            assert!(!enumerated.is_empty());
            for answer in 0..3u32 {
                let traced = std::cell::RefCell::new(Vec::new());
                let pick = |i: usize| match answer {
                    0 => true,
                    1 => false,
                    _ => i.is_multiple_of(2),
                };
                let record = |kind: SegmentKind| {
                    let traced = &traced;
                    move |from: Vec3, to: Vec3| {
                        let mut traced = traced.borrow_mut();
                        let i = traced.len();
                        traced.push((kind, from, to));
                        pick(i)
                    }
                };
                sampler.visibility(
                    &light,
                    &site,
                    record(SegmentKind::Shadow),
                    record(SegmentKind::Clip),
                    record(SegmentKind::LeadIn),
                );
                for segment in traced.into_inner() {
                    assert!(
                        enumerated.contains(&segment),
                        "floor {penumbra_floor}, answers {answer}: {segment:?} not enumerated"
                    );
                }
            }
        }
    }
}
