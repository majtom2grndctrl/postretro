// Compiler extraction for the KinematicGeometry PRL section.
// See: context/lib/build_pipeline.md §PRL Compilation.

use std::collections::HashMap;

use postretro_level_format::kinematic_geometry::{
    KinematicGeometrySection, KinematicMoverRecord, KinematicPathNode, MemberLight,
};
use postretro_level_format::texture_names::TextureNamesSection;

use crate::geometry::extract_kinematic_mover_geometry;
use crate::geometry_utils::clip_winding_to_half_spaces;
use crate::light_namespaces::AlphaLightsNs;
use crate::map_data::{BrushVolume, CarriedLightLink, MapKinematicMover};
use crate::partition::Aabb;
use crate::portals::{PORTAL_EPSILON, Portal};
use crate::surface_classes::SurfaceClasses;

/// Ignore only numerical clipping dust. Any real uncovered portal area must
/// survive the carve so the camera flood stays conservative toward drawing.
const MIN_UNCOVERED_PORTAL_AREA_M2: f64 = 1.0e-12;
const MIN_BRUSH_AABB_EXTENT: f64 = 1.0e-12;

/// A portal corner no farther than this outside a brush plane lies on it. A
/// flush door's planes bound no portal of their own: the occluder tier splits
/// on the wall's faces and the jambs' ends, and the map parser reads those
/// and the door's planes in f32, so on an oblique wall a door's face or edge
/// and the wall plane it lies on stand a few micrometres apart, either way:
/// up to 1.6e-6 m measured on a 45° wall 36 m long, and this allows about six
/// times that. Anything wider would seal slots that are really open; the
/// cost is that a slot narrower than this, along a door's edge or between
/// two of a door's brushes, reads as sealed.
const ON_FACE_EPSILON_M: f64 = 1.0e-5;

pub(crate) fn encode_kinematic_geometry_section(
    movers: &[MapKinematicMover],
    surface_classes: &SurfaceClasses,
    carried_lights_by_mover: &[Vec<MemberLight>],
    generated_portals: &[Portal],
    texture_names: &mut TextureNamesSection,
) -> Option<KinematicGeometrySection> {
    if movers.is_empty() {
        return None;
    }

    let mover_records = movers
        .iter()
        .enumerate()
        .map(|(mover_index, mover)| {
            let geometry =
                extract_kinematic_mover_geometry(&mover.brush_volumes, texture_names, mover.origin);
            let sealed_portal_ids =
                sealed_portal_ids_for_mover(mover, surface_classes, generated_portals);
            for &portal_id in &sealed_portal_ids {
                log::info!(
                    "[Compiler] kinematic mover {} seals generated portal {}",
                    mover.mover_id,
                    portal_id
                );
            }

            KinematicMoverRecord {
                mover_id: mover.mover_id,
                name: mover.name.clone(),
                tags: mover.tags.clone(),
                origin: [
                    mover.origin.x as f32,
                    mover.origin.y as f32,
                    mover.origin.z as f32,
                ],
                nodes: mover
                    .nodes
                    .iter()
                    .map(|node| KinematicPathNode {
                        name: node.name.clone(),
                        origin: node.origin.as_vec3().to_array(),
                    })
                    .collect(),
                speed: mover.speed,
                wait_ms: mover.wait_ms,
                spin_axis: mover.spin_axis,
                spin_speed_deg_s: mover.spin_speed_deg_s,
                spin_accel_deg_s2: mover.spin_accel_deg_s2,
                carry_yaw: mover.carry_yaw,
                block_policy: mover.block_policy.clone(),
                crush_damage: mover.crush_damage,
                crush_interval_ms: mover.crush_interval_ms,
                auto_close_ms: mover.auto_close_ms,
                open_event: mover.open_event.clone(),
                close_event: mover.close_event.clone(),
                blocked_event: mover.blocked_event.clone(),
                crush_event: mover.crush_event.clone(),
                open_sound: mover.open_sound.clone(),
                close_sound: mover.close_sound.clone(),
                blocked_sound: mover.blocked_sound.clone(),
                crush_sound: mover.crush_sound.clone(),
                crush_damage_type: mover.crush_damage_type.clone(),
                sealed_portal_ids,
                carried_lights: carried_lights_by_mover
                    .get(mover_index)
                    .cloned()
                    .unwrap_or_default(),
                move_mode: mover.move_mode.to_wire(),
                start_on_spawn: mover.start_on_spawn,
                vertices: geometry.vertices,
                indices: geometry.indices,
                face_meta: geometry.faces,
            }
        })
        .collect();

    Some(KinematicGeometrySection {
        movers: mover_records,
    })
}

/// Translate compiler-source light indices into the positional AlphaLights
/// namespace at the one seam where both index spaces are available.
pub fn member_lights_by_mover(
    movers: &[MapKinematicMover],
    links: &[CarriedLightLink],
    alpha_lights: &AlphaLightsNs<'_>,
) -> Vec<Vec<MemberLight>> {
    let alpha_index_by_source: HashMap<usize, u32> = alpha_lights
        .entries()
        .iter()
        .enumerate()
        .map(|(alpha_index, entry)| (entry.source_index, alpha_index as u32))
        .collect();
    let mover_index_by_id: HashMap<u32, usize> = movers
        .iter()
        .enumerate()
        .map(|(mover_index, mover)| (mover.mover_id, mover_index))
        .collect();
    let mut members = vec![Vec::new(); movers.len()];

    for link in links {
        let Some(&alpha_light_index) = alpha_index_by_source.get(&link.source_light_index) else {
            continue;
        };
        let Some(&mover_index) = mover_index_by_id.get(&link.mover_id) else {
            continue;
        };
        members[mover_index].push(MemberLight {
            alpha_light_index,
            local_offset: link.local_offset,
        });
    }

    members
}

/// Return generated portal ids covered by the union of a mover's closed-pose
/// convex brush volumes. A brush with a see-through side seals nothing, so a
/// portal counts only where the mover's opaque brushes alone cover it. Portal
/// enumeration supplies the IDs directly, so the emitted list is deterministic,
/// ascending, and duplicate-free.
fn sealed_portal_ids_for_mover(
    mover: &MapKinematicMover,
    surface_classes: &SurfaceClasses,
    portals: &[Portal],
) -> Vec<u32> {
    let brushes: Vec<&BrushVolume> = mover
        .brush_volumes
        .iter()
        .zip(surface_classes.see_through_brushes(&mover.brush_volumes))
        .filter_map(|(brush, see_through)| (!see_through).then_some(brush))
        .collect();
    let Some(mover_brush_bounds) = mover_brush_bounds(&brushes) else {
        return Vec::new();
    };

    portals
        .iter()
        .enumerate()
        .filter_map(|(portal_id, portal)| {
            let portal_bounds = portal_bounds(portal)?;
            mover_brush_bounds
                .intersects(&portal_bounds)
                .then_some(())?;
            portal_fully_covered_by_brush_union(portal, &brushes)
                .then(|| u32::try_from(portal_id).ok())
                .flatten()
        })
        .collect()
}

fn mover_brush_bounds(brushes: &[&BrushVolume]) -> Option<Aabb> {
    if brushes.is_empty() || brushes.iter().any(|brush| !brush_is_valid(brush)) {
        return None;
    }

    let mut bounds = Aabb::empty();
    for brush in brushes {
        bounds.expand_aabb(&brush.aabb);
    }
    bounds.is_valid().then_some(bounds)
}

/// A brush must describe a finite, non-zero-volume convex solid before it can
/// remove any portal area. Rejecting malformed input is deliberately safer
/// than guessing that it covers a sightline.
fn brush_is_valid(brush: &BrushVolume) -> bool {
    brush.planes.len() >= 4
        && brush.aabb.is_valid()
        && aabb_has_volume(&brush.aabb)
        && brush.planes.iter().all(|plane| {
            plane.normal.is_finite()
                && plane.distance.is_finite()
                && plane.normal.length_squared() > f64::EPSILON
        })
}

fn aabb_has_volume(bounds: &Aabb) -> bool {
    (bounds.max.x - bounds.min.x) > MIN_BRUSH_AABB_EXTENT
        && (bounds.max.y - bounds.min.y) > MIN_BRUSH_AABB_EXTENT
        && (bounds.max.z - bounds.min.z) > MIN_BRUSH_AABB_EXTENT
}

fn portal_bounds(portal: &Portal) -> Option<Aabb> {
    (portal.polygon.len() >= 3
        && portal.polygon.iter().all(|vertex| vertex.is_finite())
        && polygon_area(&portal.polygon) > MIN_UNCOVERED_PORTAL_AREA_M2)
        .then(|| portal_polygon_is_valid(&portal.polygon))
        .filter(|is_valid| *is_valid)
        .map(|_| Aabb::from_points(&portal.polygon))
        .filter(Aabb::is_valid)
}

/// The generated-portal contract promises a finite convex winding. Preserve
/// the conservative failure mode if a malformed caller violates that contract:
/// do not try to carve an arbitrary non-convex or non-planar polygon.
fn portal_polygon_is_valid(vertices: &[glam::DVec3]) -> bool {
    let unnormalized_normal = newell_normal(vertices);
    if unnormalized_normal.length_squared() <= f64::EPSILON {
        return false;
    }

    let normal = unnormalized_normal.normalize();
    let plane_distance = normal.dot(vertices[0]);
    if vertices
        .iter()
        .any(|vertex| (normal.dot(*vertex) - plane_distance).abs() > PORTAL_EPSILON)
    {
        return false;
    }

    let mut winding_sign = 0.0_f64;
    for index in 0..vertices.len() {
        let current = vertices[index];
        let next = vertices[(index + 1) % vertices.len()];
        let after_next = vertices[(index + 2) % vertices.len()];
        let edge = next - current;
        if edge.length_squared() <= f64::EPSILON {
            return false;
        }

        let turn = edge.cross(after_next - next).dot(normal);
        if turn.abs() <= f64::EPSILON {
            continue;
        }
        if winding_sign != 0.0 && turn.signum() != winding_sign {
            return false;
        }
        winding_sign = turn.signum();
    }

    winding_sign != 0.0
}

/// Twice the area-weighted normal of a polygon, by Newell's sum.
fn newell_normal(vertices: &[glam::DVec3]) -> glam::DVec3 {
    let mut normal = glam::DVec3::ZERO;
    for index in 0..vertices.len() {
        normal += vertices[index].cross(vertices[(index + 1) % vertices.len()]);
    }
    normal
}

/// Carve each convex brush from the still-uncovered portal fragments. The
/// first pass uses the exact portal-generation tolerance. A second zero-
/// tolerance certification prevents that intentionally forgiving clip margin
/// from swallowing a physically open, sub-epsilon seam. In both, a brush
/// plane no corner of a fragment lies more than `ON_FACE_EPSILON_M` outside
/// cuts nothing off it: what lies past it is parse noise, not a seam.
fn portal_fully_covered_by_brush_union(portal: &Portal, brushes: &[&BrushVolume]) -> bool {
    portal_is_covered_with_clip_epsilon(portal, brushes, PORTAL_EPSILON)
        && portal_is_covered_with_clip_epsilon(portal, brushes, 0.0)
}

fn portal_is_covered_with_clip_epsilon(
    portal: &Portal,
    brushes: &[&BrushVolume],
    clip_epsilon: f64,
) -> bool {
    let mut uncovered = vec![portal.polygon.clone()];

    for brush in brushes {
        let mut next_uncovered = Vec::new();
        for fragment in uncovered {
            next_uncovered.extend(carve_fragment_outside_brush(fragment, brush, clip_epsilon));
        }
        uncovered = next_uncovered;

        if !uncovered
            .iter()
            .any(|fragment| polygon_area(fragment) > MIN_UNCOVERED_PORTAL_AREA_M2)
        {
            return true;
        }
    }

    !uncovered
        .iter()
        .any(|fragment| polygon_area(fragment) > MIN_UNCOVERED_PORTAL_AREA_M2)
}

/// Split one convex uncovered fragment against every brush plane. At each
/// plane the portion outside that plane stays uncovered; only the portion
/// satisfying every brush half-space is discarded as covered. A plane no
/// corner lies more than `ON_FACE_EPSILON_M` outside leaves the fragment
/// whole: on the plane of a door's face, a portal lying there on whichever
/// side, and past a door's edge, a noise sliver.
fn carve_fragment_outside_brush(
    fragment: Vec<glam::DVec3>,
    brush: &BrushVolume,
    clip_epsilon: f64,
) -> Vec<Vec<glam::DVec3>> {
    let mut candidate_inside = fragment;
    let mut outside_fragments = Vec::new();

    for plane in &brush.planes {
        let outside_by = candidate_inside
            .iter()
            .map(|vertex| plane.normal.dot(*vertex) - plane.distance)
            .fold(f64::NEG_INFINITY, f64::max);
        if outside_by <= ON_FACE_EPSILON_M {
            continue;
        }
        let has_outside_area = outside_by > clip_epsilon;
        if has_outside_area
            && let Some(outside) = clip_winding_to_half_spaces(
                candidate_inside.clone(),
                &[(plane.normal, plane.distance)],
                clip_epsilon,
            )
        {
            outside_fragments.push(outside);
        }

        let Some(inside) = clip_winding_to_half_spaces(
            candidate_inside,
            &[(-plane.normal, -plane.distance)],
            clip_epsilon,
        ) else {
            return outside_fragments;
        };
        candidate_inside = inside;
    }

    // The remaining candidate is inside every brush plane, hence covered.
    outside_fragments
}

fn polygon_area(vertices: &[glam::DVec3]) -> f64 {
    if vertices.len() < 3 {
        return 0.0;
    }

    let mut area = glam::DVec3::ZERO;
    let first = vertices[0];
    for index in 1..vertices.len() - 1 {
        area += (vertices[index] - first).cross(vertices[index + 1] - first);
    }
    area.length() * 0.5
}

#[cfg(test)]
mod tests {
    use glam::DVec3;
    use postretro_level_format::surface_class::SurfaceClass;

    use super::*;
    use crate::map_data::{
        BrushPlane, BrushSide, CarriedLightLink, FalloffModel, KinematicMoveMode, LightType,
        MapLight, MapPathNode, ShadowType, TextureProjection,
    };
    use crate::partition::Aabb;

    fn box_brush(min: DVec3, max: DVec3) -> BrushVolume {
        BrushVolume {
            planes: vec![
                BrushPlane {
                    normal: DVec3::X,
                    distance: max.x,
                },
                BrushPlane {
                    normal: DVec3::NEG_X,
                    distance: -min.x,
                },
                BrushPlane {
                    normal: DVec3::Y,
                    distance: max.y,
                },
                BrushPlane {
                    normal: DVec3::NEG_Y,
                    distance: -min.y,
                },
                BrushPlane {
                    normal: DVec3::Z,
                    distance: max.z,
                },
                BrushPlane {
                    normal: DVec3::NEG_Z,
                    distance: -min.z,
                },
            ],
            sides: Vec::new(),
            aabb: Aabb { min, max },
        }
    }

    fn mover(brush_volumes: Vec<BrushVolume>) -> MapKinematicMover {
        MapKinematicMover {
            mover_id: 7,
            name: "closet_door".to_string(),
            tags: Vec::new(),
            origin: DVec3::ZERO,
            authored_origin: None,
            nodes: vec![
                MapPathNode {
                    name: "closed".to_string(),
                    origin: DVec3::ZERO,
                },
                MapPathNode {
                    name: "open".to_string(),
                    origin: DVec3::Y * 3.0,
                },
            ],
            speed: 1.0,
            wait_ms: 0.0,
            spin_axis: [0.0; 3],
            spin_speed_deg_s: 0.0,
            spin_accel_deg_s2: 0.0,
            carry_yaw: false,
            block_policy: "displace".to_string(),
            crush_damage: 0.0,
            crush_interval_ms: 0.0,
            auto_close_ms: None,
            open_event: None,
            close_event: None,
            blocked_event: None,
            crush_event: None,
            open_sound: None,
            close_sound: None,
            blocked_sound: None,
            crush_sound: None,
            move_mode: KinematicMoveMode::Once,
            start_on_spawn: false,
            brush_volumes,
            crush_damage_type: None,
            light_ramp_start: 0.0,
            light_ramp_end: 1.0,
            light_bounces: None,
            light_poses: None,
        }
    }

    fn point_light(bake_only: bool) -> MapLight {
        MapLight {
            origin: DVec3::ZERO,
            light_type: LightType::Point,
            carrier: String::new(),
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffModel::Linear,
            falloff_range: 10.0,
            light_size: 0.0,
            angular_diameter: 0.0,
            cone_angle_inner: None,
            cone_angle_outer: None,
            cone_direction: None,
            animation: None,
            bake_only,
            is_dynamic: !bake_only,
            casts_entity_shadows: false,
            is_animated: false,
            tags: Vec::new(),
            shadow_type: ShadowType::StaticLightMap,
            area: None,
        }
    }

    fn portal_at_x(x: f64) -> Portal {
        portal_at_x_with_y_range(x, -1.0, 1.0)
    }

    fn portal_at_x_with_y_range(x: f64, min_y: f64, max_y: f64) -> Portal {
        Portal {
            polygon: vec![
                DVec3::new(x, min_y, -1.0),
                DVec3::new(x, max_y, -1.0),
                DVec3::new(x, max_y, 1.0),
                DVec3::new(x, min_y, 1.0),
            ],
            front_leaf: 0,
            back_leaf: 1,
        }
    }

    /// The portals an all-opaque `mover` seals.
    fn sealed_portal_ids(mover: &MapKinematicMover, portals: &[Portal]) -> Vec<u32> {
        sealed_portal_ids_for_mover(mover, &SurfaceClasses::default(), portals)
    }

    #[test]
    fn single_brush_closed_door_marks_only_fully_covered_portals() {
        let door = mover(vec![box_brush(
            DVec3::new(-0.1, -2.0, -2.0),
            DVec3::new(0.1, 2.0, 2.0),
        )]);
        let portals = vec![portal_at_x(0.0), portal_at_x(2.0)];

        assert_eq!(sealed_portal_ids(&door, &portals), vec![0]);
    }

    #[test]
    fn flush_two_brush_door_union_covers_portal() {
        let door = mover(vec![
            box_brush(DVec3::new(-0.1, -2.0, -2.0), DVec3::new(0.1, 0.0, 2.0)),
            box_brush(DVec3::new(-0.1, 0.0, -2.0), DVec3::new(0.1, 2.0, 2.0)),
        ]);

        assert_eq!(sealed_portal_ids(&door, &[portal_at_x(0.0)]), vec![0]);
    }

    #[test]
    fn two_brush_door_with_real_seam_gap_does_not_cover_portal() {
        let door = mover(vec![
            box_brush(DVec3::new(-0.1, -2.0, -2.0), DVec3::new(0.1, -0.1, 2.0)),
            box_brush(DVec3::new(-0.1, 0.1, -2.0), DVec3::new(0.1, 2.0, 2.0)),
        ]);

        assert!(sealed_portal_ids(&door, &[portal_at_x(0.0)]).is_empty());
    }

    /// The across and along axes of a door turned 45° about the vertical.
    fn oblique_axes() -> (DVec3, DVec3) {
        (
            DVec3::new(1.0, 0.0, 1.0).normalize(),
            DVec3::new(1.0, 0.0, -1.0).normalize(),
        )
    }

    fn oblique_point(across: f64, along: f64, up: f64) -> DVec3 {
        let (u, v) = oblique_axes();
        u * across + v * along + DVec3::Y * up
    }

    /// The face and the middle of `oblique_door`, along its two turned axes.
    const OBLIQUE_FACE: f64 = 8.0;
    const OBLIQUE_MIDDLE: f64 = 2.0;

    /// A door turned 45° about the vertical, 0.2 m thick, 2 m wide and 2 m
    /// tall, its outward face across at `OBLIQUE_FACE`.
    fn oblique_door() -> MapKinematicMover {
        let (u, v) = oblique_axes();
        let (face, middle) = (OBLIQUE_FACE, OBLIQUE_MIDDLE);
        let mut corners = Vec::new();
        for across in [face - 0.2, face] {
            for along in [middle - 1.0, middle + 1.0] {
                for up in [0.0, 2.0] {
                    corners.push(oblique_point(across, along, up));
                }
            }
        }
        let plane = |normal: DVec3, distance: f64| BrushPlane { normal, distance };
        mover(vec![BrushVolume {
            planes: vec![
                plane(u, face),
                plane(-u, -(face - 0.2)),
                plane(v, middle + 1.0),
                plane(-v, -(middle - 1.0)),
                plane(DVec3::Y, 2.0),
                plane(DVec3::NEG_Y, 0.0),
            ],
            sides: Vec::new(),
            aabb: Aabb::from_points(&corners),
        }])
    }

    /// A portal 1 m tall on `oblique_door`'s face, every corner `dust` off
    /// it, from 0.5 m inside one edge to `far_edge` along.
    fn oblique_portal(dust: f64, far_edge: f64) -> Portal {
        let (face, middle) = (OBLIQUE_FACE + dust, OBLIQUE_MIDDLE);
        Portal {
            polygon: vec![
                oblique_point(face, middle - 0.5, 0.5),
                oblique_point(face, far_edge, 0.5),
                oblique_point(face, far_edge, 1.5),
                oblique_point(face, middle - 0.5, 1.5),
            ],
            front_leaf: 0,
            back_leaf: 1,
        }
    }

    #[test]
    fn portal_on_an_oblique_door_face_within_parse_noise_either_side_is_sealed() {
        // Every corner off the face by the same amount, as a portal on the
        // wall plane a flush door shares lands. Off by rounding or parse
        // noise on either side, the portal lies on the face. Just past the
        // tolerance, or a millimetre in front of it, the zero-tolerance pass
        // still finds it open.
        let door = oblique_door();
        let inside_edge = OBLIQUE_MIDDLE + 0.5;
        for dust in [3e-13, -3e-13, 7e-10, -7e-10, 2e-6, -2e-6, 0.0] {
            assert_eq!(
                sealed_portal_ids(&door, &[oblique_portal(dust, inside_edge)]),
                vec![0],
                "a portal {dust:e} m off the door's face is sealed"
            );
        }
        for dust in [1.2 * ON_FACE_EPSILON_M, 1e-3] {
            assert!(
                sealed_portal_ids(&door, &[oblique_portal(dust, inside_edge)]).is_empty(),
                "a portal {dust:e} m in front of the door's face is not"
            );
        }
    }

    #[test]
    fn portal_past_an_oblique_door_edge_by_parse_noise_is_sealed() {
        // A portal bounded by a jamb's end that the door's edge lies on up
        // to parse noise: a sliver of it runs past the door's edge. A noise
        // sliver is no slot; one just past the tolerance is.
        let door = oblique_door();
        let edge = OBLIQUE_MIDDLE + 1.0;
        assert_eq!(
            sealed_portal_ids(&door, &[oblique_portal(0.0, edge + 2e-6)]),
            vec![0],
            "a portal 2 µm past the door's edge is sealed"
        );
        assert!(
            sealed_portal_ids(
                &door,
                &[oblique_portal(0.0, edge + 1.2 * ON_FACE_EPSILON_M)]
            )
            .is_empty(),
            "a portal past the door's edge by more than the tolerance is not"
        );
    }

    #[test]
    fn two_brush_door_seam_just_over_the_tolerance_does_not_cover_portal() {
        // The cost of the tolerance, pinned: a seam under it between two of
        // a door's brushes reads as sealed, one just over it stays open.
        let door_with_seam = |seam: f64| {
            mover(vec![
                box_brush(DVec3::new(-0.1, -2.0, -2.0), DVec3::new(0.1, 0.0, 2.0)),
                box_brush(DVec3::new(-0.1, seam, -2.0), DVec3::new(0.1, 2.0, 2.0)),
            ])
        };
        assert!(
            sealed_portal_ids(
                &door_with_seam(1.2 * ON_FACE_EPSILON_M),
                &[portal_at_x(0.0)]
            )
            .is_empty()
        );
        assert_eq!(
            sealed_portal_ids(
                &door_with_seam(0.5 * ON_FACE_EPSILON_M),
                &[portal_at_x(0.0)]
            ),
            vec![0]
        );
    }

    #[test]
    fn partial_single_brush_overlap_does_not_cover_portal() {
        let door = mover(vec![box_brush(
            DVec3::new(-0.1, -2.0, -2.0),
            DVec3::new(0.1, 0.0, 2.0),
        )]);

        assert!(sealed_portal_ids(&door, &[portal_at_x(0.0)]).is_empty());
    }

    #[test]
    fn mover_records_every_portal_covered_by_its_brush_union() {
        let door = mover(vec![box_brush(
            DVec3::new(-0.1, -4.0, -2.0),
            DVec3::new(0.1, 4.0, 2.0),
        )]);
        let portals = vec![
            portal_at_x_with_y_range(0.0, -3.0, -1.0),
            portal_at_x(2.0),
            portal_at_x_with_y_range(0.0, 1.0, 3.0),
        ];

        assert_eq!(sealed_portal_ids(&door, &portals), vec![0, 2]);
    }

    #[test]
    fn invalid_portal_or_brush_does_not_cover() {
        let valid_portal = portal_at_x(0.0);
        let mut flat_brush = box_brush(DVec3::new(-0.1, -2.0, -2.0), DVec3::new(0.1, 2.0, 2.0));
        flat_brush.aabb.max.z = flat_brush.aabb.min.z;

        assert!(sealed_portal_ids(&mover(vec![flat_brush]), &[valid_portal]).is_empty());

        let invalid_portal = Portal {
            polygon: vec![
                DVec3::new(0.0, -1.0, 0.0),
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(0.0, 1.0, 0.0),
            ],
            front_leaf: 0,
            back_leaf: 1,
        };
        let valid_door = mover(vec![box_brush(
            DVec3::new(-0.1, -2.0, -2.0),
            DVec3::new(0.1, 2.0, 2.0),
        )]);

        assert!(sealed_portal_ids(&valid_door, &[invalid_portal]).is_empty());
    }

    /// `brush` with a quad on each of its planes: `texture` on the first, and
    /// an opaque one on the rest.
    fn wearing(mut brush: BrushVolume, texture: &str) -> BrushVolume {
        let (min, max) = (brush.aabb.min, brush.aabb.max);
        let (centre, half) = ((min + max) * 0.5, (max - min) * 0.5);
        let side = |(index, plane): (usize, &BrushPlane)| {
            let normal = plane.normal;
            let [x, y, z] = normal.abs().to_array();
            let (u, v) = (DVec3::new(y, z, x), DVec3::new(z, x, y));
            let corner = |a: f64, b: f64| centre + (normal + u * a + v * b) * half;
            BrushSide {
                vertices: vec![
                    corner(-1.0, -1.0),
                    corner(1.0, -1.0),
                    corner(1.0, 1.0),
                    corner(-1.0, 1.0),
                ],
                normal,
                distance: plane.distance,
                texture: if index == 0 { texture } else { "steel" }.to_string(),
                tex_projection: TextureProjection::default(),
            }
        };
        brush.sides = brush.planes.iter().enumerate().map(side).collect();
        brush
    }

    #[test]
    fn a_see_through_side_keeps_its_brush_from_sealing_a_portal() {
        let classes = SurfaceClasses::for_test(&[
            ("fence", SurfaceClass::Cutout),
            ("glass", SurfaceClass::Translucent),
        ]);
        let door = |texture: &str| {
            let leaf = box_brush(DVec3::new(-0.1, -2.0, -2.0), DVec3::new(0.1, 2.0, 2.0));
            mover(vec![wearing(leaf, texture)])
        };
        for (texture, sealed) in [("steel", vec![0]), ("fence", vec![]), ("glass", vec![])] {
            assert_eq!(
                sealed_portal_ids_for_mover(&door(texture), &classes, &[portal_at_x(0.0)]),
                sealed,
                "{texture}"
            );
        }
    }

    #[test]
    fn a_door_with_a_glass_pane_seals_only_what_its_opaque_brushes_cover() {
        let classes = SurfaceClasses::for_test(&[("glass", SurfaceClass::Translucent)]);
        let door = |pane: &str| {
            mover(vec![
                box_brush(DVec3::new(-0.1, -2.0, -2.0), DVec3::new(0.1, 0.0, 2.0)),
                wearing(
                    box_brush(DVec3::new(-0.1, 0.0, -2.0), DVec3::new(0.1, 2.0, 2.0)),
                    pane,
                ),
            ])
        };
        let below = portal_at_x_with_y_range(0.0, -2.0, 0.0);
        let behind_the_pane = portal_at_x_with_y_range(0.0, 0.0, 2.0);
        let across_both = portal_at_x_with_y_range(0.0, -1.0, 1.0);
        let portals = [behind_the_pane, below, across_both];
        let sealed = |pane| sealed_portal_ids_for_mover(&door(pane), &classes, &portals);
        assert_eq!(sealed("glass"), [1]);
        assert_eq!(sealed("steel"), [0, 1, 2]);
    }

    /// The section numbers the brushes that hold a face, and a brush that
    /// holds none takes no number.
    #[test]
    fn each_face_names_the_brush_it_bounds() {
        let slab = |y: f64, texture| {
            let (min, max) = (DVec3::new(-0.1, y, -2.0), DVec3::new(0.1, y + 1.0, 2.0));
            wearing(box_brush(min, max), texture)
        };
        let mut faceless = slab(1.0, "steel");
        for side in &mut faceless.sides {
            side.vertices.clear();
        }
        let mut textures = TextureNamesSection { names: Vec::new() };
        let section = encode_kinematic_geometry_section(
            &[mover(vec![
                slab(0.0, "steel"),
                faceless,
                slab(2.0, "glass"),
            ])],
            &SurfaceClasses::default(),
            &[],
            &[],
            &mut textures,
        )
        .expect("mover must produce a kinematic section");
        let faces = &section.movers[0].face_meta;
        let brushes: Vec<u32> = faces.iter().map(|face| face.source_brush).collect();
        assert_eq!(brushes, [0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1]);
        let glass = textures.names.iter().position(|name| name == "glass");
        assert_eq!(Some(faces[6].texture_index as usize), glass);

        let decoded = KinematicGeometrySection::from_bytes(&section.to_bytes()).unwrap();
        assert_eq!(decoded, section);
    }

    #[test]
    fn encoding_is_deterministic_and_portal_ids_are_ascending_unique() {
        let door = mover(vec![box_brush(
            DVec3::new(-0.1, -4.0, -2.0),
            DVec3::new(0.1, 4.0, 2.0),
        )]);
        let portals = vec![
            portal_at_x_with_y_range(0.0, -3.0, -1.0),
            portal_at_x(2.0),
            portal_at_x_with_y_range(0.0, 1.0, 3.0),
        ];
        let mut first_textures = TextureNamesSection { names: Vec::new() };
        let first = encode_kinematic_geometry_section(
            std::slice::from_ref(&door),
            &SurfaceClasses::default(),
            &[],
            &portals,
            &mut first_textures,
        )
        .expect("mover must produce a kinematic section");
        let mut second_textures = TextureNamesSection { names: Vec::new() };
        let second = encode_kinematic_geometry_section(
            &[door],
            &SurfaceClasses::default(),
            &[],
            &portals,
            &mut second_textures,
        )
        .expect("mover must produce a kinematic section");

        let sealed_ids = &first.movers[0].sealed_portal_ids;
        assert_eq!(sealed_ids, &[0, 2]);
        assert!(sealed_ids.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(first.to_bytes(), second.to_bytes());
    }

    #[test]
    fn member_lights_use_positional_alpha_light_indices() {
        let mover = mover(Vec::new());
        let lights = vec![point_light(true), point_light(false), point_light(false)];
        let alpha_lights = AlphaLightsNs::from_lights(&lights);
        let members = member_lights_by_mover(
            &[mover],
            &[
                CarriedLightLink {
                    source_light_index: 1,
                    mover_id: 7,
                    local_offset: [1.0, 2.0, 3.0],
                },
                CarriedLightLink {
                    source_light_index: 2,
                    mover_id: 7,
                    local_offset: [-1.0, 0.0, 0.5],
                },
            ],
            &alpha_lights,
        );

        assert_eq!(
            members,
            vec![vec![
                MemberLight {
                    alpha_light_index: 0,
                    local_offset: [1.0, 2.0, 3.0],
                },
                MemberLight {
                    alpha_light_index: 1,
                    local_offset: [-1.0, 0.0, 0.5],
                },
            ]]
        );
    }
}
