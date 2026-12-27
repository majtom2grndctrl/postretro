// Probe record fixtures: geometry edits on the row of rooms, the record sets a build leaves, and the brute-force segment oracle a cold capture's rays and shadow segments give.
// See: context/lib/testing_guide.md §4

use std::path::Path;

use bvh::aabb::{Aabb, IntersectsAabb};
use glam::Vec3;
use nalgebra::Point3;
use postretro_level_format::alpha_lights::{AlphaLightsSection, AlphaShadowType};
use postretro_level_format::chunk_light_list::{ChunkEntry, ChunkLightListSection};

use super::SceneTracer;
use super::box_fit::WorldBounds;
use super::capture::{SUPERSAMPLE_OFFSETS, octahedral_direction, sample_uv};
use super::capture_brushes::{BrushFaces, CaptureBrushes};
use super::capture_exclusion::{ProbeExclusion, RayOutcome};
use super::capture_point::PointClassifier;
use super::placement::{PlacementScene, place_probes};
use super::probe_cache_test_fixtures::{ROOM_PITCH, part_files, rooms_open};
use super::probe_records::ProbeRecordSet;
use super::reflection_probes_test_fixtures::{GeometryBuilder, rect};
use super::roster::references;
use super::shading::CaptureScene;
use super::tests::{LitFloorRoom, alpha_light, with_inputs};
use crate::bake_control::BakeControl;
use crate::cache::ProbePart;
use crate::geometry::GeometryResult;
use crate::ray_traversal::{ShadowSegment, TraceRay};
use crate::reach_geometry::{ChangedTriangles, extent, triangle_boxes};
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::reflection_probes::LEVEL_PROBE_CAP;

/// Room `room`'s centre along x.
fn centre(room: u32) -> f32 {
    ROOM_PITCH * room as f32
}

/// A 1 m wide, 0.4 m high step 1.5 m along +x from room `room`'s centre,
/// facing its probe: the rays toward it re-trace. It stays under the
/// capture point's horizon, so no box-fit ray meets it and the probe's
/// placement holds.
pub(super) fn pillar(builder: &mut GeometryBuilder, room: u32) {
    let x = centre(room) + 1.5;
    let corners = rect(Vec3::new(x, 0.0, -0.5), Vec3::new(x, 0.4, 0.5), 0, x);
    builder.push_face(Vec3::NEG_X, &corners, 1, Vec3::ZERO, 0, [[0.0; 2]; 4]);
}

/// A panel in the gap between rooms 0 and 1, at x = 3.5: no ray from inside
/// either room reaches it, but room 0's shadow segments toward the gap
/// light ([`oracle_rooms`]) cross it.
pub(super) fn gap_panel(builder: &mut GeometryBuilder) {
    let corners = rect(Vec3::new(3.5, 0.5, -1.0), Vec3::new(3.5, 2.5, 1.0), 0, 3.5);
    builder.push_face(Vec3::NEG_X, &corners, 1, Vec3::ZERO, 0, [[0.0; 2]; 4]);
}

/// A slab 2 m under room `room`'s floor, facing up: the rays its open floor
/// lets out meet it. It grows the level's bounds downward.
pub(super) fn under_lid(builder: &mut GeometryBuilder, room: u32) {
    let c = centre(room);
    let corners = rect(
        Vec3::new(c - 3.0, -2.0, -3.0),
        Vec3::new(c + 3.0, -2.0, 3.0),
        1,
        -2.0,
    );
    builder.push_face(Vec3::Y, &corners, 1, Vec3::ZERO, 0, [[0.0; 2]; 4]);
}

/// Four rooms with a probe-bearing pool each, room 3's floor open, an sdf
/// light in each room and one in the gap between rooms 0 and 1 (light 4),
/// which room 0's chunk cell lists beside its own. `more` adds faces after
/// the rooms'.
pub(super) fn oracle_rooms(more: impl FnOnce(&mut GeometryBuilder)) -> LitFloorRoom {
    let mut room = rooms_open(4, Some(3), more);
    let mut lights: Vec<_> = (0..4)
        .map(|r| {
            alpha_light(
                [f64::from(centre(r)), 2.5, 1.0],
                [1.0, 0.8, 0.6],
                6.0,
                AlphaShadowType::Sdf,
            )
        })
        .collect();
    lights.push(alpha_light(
        [4.0, 1.5, 0.0],
        [1.0, 0.8, 0.6],
        6.0,
        AlphaShadowType::Sdf,
    ));
    room.extras.alpha_lights = AlphaLightsSection { lights };
    let lists: [&[u32]; 4] = [&[0, 4], &[1], &[2], &[3]];
    let mut offset = 0;
    room.extras.chunk_list = ChunkLightListSection {
        grid_origin: [-5.0; 3],
        cell_size: ROOM_PITCH,
        grid_dimensions: [4, 1, 1],
        has_grid: 1,
        per_chunk_cap: 4,
        offsets: lists
            .iter()
            .map(|list| {
                let entry = ChunkEntry {
                    offset,
                    count: list.len() as u32,
                };
                offset += list.len() as u32;
                entry
            })
            .collect(),
        light_indices: lists.concat(),
    };
    room
}

/// Every record set under a cache at `root`, by file name, decoded at
/// `interior`.
pub(super) fn record_sets(root: &Path, interior: u32) -> Vec<(String, ProbeRecordSet)> {
    part_files(root, ProbePart::Records)
        .into_iter()
        .map(|name| {
            let path = root.join("reflection-probes").join("records").join(&name);
            let payload = crate::cache::decode_entry_file_for_test(&path).expect("a whole part");
            let set = ProbeRecordSet::from_bytes(&payload, interior).expect("a record set");
            (name, set)
        })
        .collect()
}

/// The part counts under `root`: entries, summaries, records, snapshots,
/// filings.
pub(super) fn part_counts(root: &Path) -> [usize; 5] {
    ProbePart::ALL.map(|part| part_files(root, part).len())
}

/// What a cold capture's segments meet of an edit, per probe in placement
/// order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SegmentOracle {
    /// The rays whose primary segment meets a changed triangle's padded
    /// box, by index in capture order.
    pub(super) primary: Vec<u32>,
    /// Whether any shadow segment the capture traces meets one.
    pub(super) shadow: bool,
}

/// The oracle for `before` edited into `after` over `environment`: every
/// primary and shadow segment of a cold capture of `before`, each tested by
/// brute force against every changed triangle's padded box, with no tree.
/// A primary segment runs from the capture point to its hit or fill, or
/// without end for a miss or a leak guard, which matches production's
/// `primary_bound`, where a miss or leak guard is unbounded.
pub(super) fn segment_oracle(
    before: &LitFloorRoom,
    after: &GeometryResult,
    environment: &EnvironmentVolumesSection,
) -> Vec<SegmentOracle> {
    let (old, new) = (triangle_boxes(&before.geometry), triangle_boxes(after));
    let changed = ChangedTriangles::between(&old, &new, extent(&old).max(extent(&new)));
    let boxes: Vec<Aabb<f32, 3>> = changed
        .padded_boxes()
        .map(|(min, max)| {
            Aabb::with_bounds(
                Point3::new(min[0], min[1], min[2]),
                Point3::new(max[0], max[1], max[2]),
            )
        })
        .collect();
    let meets = |query: &dyn Fn(&Aabb<f32, 3>) -> bool| boxes.iter().any(query);
    with_inputs(before, environment, |inputs| {
        let tracer = SceneTracer::new(inputs.bvh, inputs.primitives, inputs.geometry);
        let bounds = WorldBounds::from_positions(
            inputs
                .geometry
                .geometry
                .vertices
                .iter()
                .map(|v| &v.position),
        )
        .unwrap();
        let classifier = PointClassifier::new(
            inputs.tree,
            inputs.exterior_leaves,
            inputs.environment_volumes,
        );
        let control = BakeControl::unrestricted();
        let probes = place_probes(
            inputs.environment_volumes,
            inputs.reflection_volumes,
            &[],
            &PlacementScene {
                tracer: &tracer,
                bounds: &bounds,
                classifier: &classifier,
                governor: control.governor(),
                log: &super::placement_log::PlacementLog::default(),
            },
            &super::placement::ProbeLimit::LevelCap(LEVEL_PROBE_CAP),
        )
        .unwrap();
        let brush_faces = BrushFaces::new(inputs.face_brushes, 0);
        let brush_ids = Vec::new();
        let brushes = CaptureBrushes {
            volumes: inputs.brush_volumes,
            see_through: inputs.see_through_brushes,
            face_brushes: inputs.face_brushes,
            faces: &brush_faces,
            ids: &brush_ids,
        };
        let references = references(&inputs.sh_volume.animation_descriptors);
        let scene = CaptureScene::of_stage(
            inputs,
            SceneTracer::new(inputs.bvh, inputs.primitives, inputs.geometry),
            brushes,
            &references,
            bounds.diagonal() as f32 + 1.0,
        )
        .unwrap();
        let interior = inputs.tile.interior();
        probes
            .iter()
            .map(|probe| {
                let exclusion = ProbeExclusion::new(&tracer, brushes, &[], probe);
                let origin = probe.capture_point_vec3();
                let mut out = SegmentOracle {
                    primary: Vec::new(),
                    shadow: false,
                };
                let mut ray = 0;
                for row in 0..interior {
                    for column in 0..interior {
                        for sample in 0..SUPERSAMPLE_OFFSETS.len() {
                            let (u, v) = sample_uv(interior, row, column, sample);
                            let direction = octahedral_direction(u, v);
                            let outcome = scene.trace(origin, direction, &exclusion);
                            let bound = match &outcome {
                                RayOutcome::Hit(hit) => hit.distance,
                                RayOutcome::Fill(fill) => fill.distance,
                                RayOutcome::Miss | RayOutcome::LeakGuard(_) => f32::INFINITY,
                            };
                            let query = TraceRay::new(origin, direction).query(bound);
                            if meets(&|aabb| query.intersects_aabb(aabb)) {
                                out.primary.push(ray);
                            }
                            if let Some((surface, _)) =
                                scene.surface_of(&outcome, origin, direction)
                            {
                                let crossed = std::cell::Cell::new(false);
                                scene.sdf_direct(&surface, |from, to| {
                                    if let Some(segment) = ShadowSegment::whole(from, to) {
                                        let query = segment.ray().query(segment.max_distance());
                                        crossed.set(
                                            crossed.get()
                                                || meets(&|aabb| query.intersects_aabb(aabb)),
                                        );
                                    }
                                    true
                                });
                                out.shadow |= crossed.get();
                            }
                            ray += 1;
                        }
                    }
                }
                out
            })
            .collect()
    })
}
