// Where a sun's segment ends in a level with a sky, and which faces show one.
// See: context/lib/build_pipeline.md §Ray traversal

use bvh::aabb::{Bounded, IntersectsAabb};
use bvh::bvh::BvhNode;
use glam::Vec3;

use super::pad::{box_pad, pad_box};
use super::{BoundedRay, RAY_EPSILON, TraceRay, triangle_points};
use crate::geometry::{GeometryResult, SkyFaces, SkyTree, SkyTriangle};
use crate::map_data::{LightType, MapLight, ShadowType};

/// What a face that shows a sky does to a shadow segment. Every segment
/// tracer takes one, so no caller can trace a light without saying which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AtSky {
    /// The segment ends there, lit: a sun's, at the sky face nearest its
    /// receiver. What stands beyond that face blocks nothing.
    Lit,
    /// The face is a wall: every other light's segment, and every test of
    /// where the walls are.
    Blocked,
}

impl AtSky {
    /// A sun whose shadows trace in play stays blocked in every bake too: the
    /// field it traces holds a sky face as a wall, so a bounce through one
    /// would light a room its direct light never enters.
    #[inline]
    pub(crate) fn for_light(light: &MapLight) -> Self {
        match (light.light_type, light.shadow_type) {
            (LightType::Directional, ShadowType::StaticLightMap) => Self::Lit,
            (LightType::Directional, ShadowType::Sdf)
            | (LightType::Point | LightType::Spot | LightType::Area, _) => Self::Blocked,
        }
    }
}

/// Flag every face that occludes and whose texture `shows_sky` names. A
/// see-through brush's face draws its sky but stands in no bake tree, so it
/// admits no sun. Leaves the geometry untouched when no face shows a sky.
pub(crate) fn flag_sky_faces(geometry: &mut GeometryResult, shows_sky: impl Fn(&str) -> bool) {
    let textures: Vec<bool> = geometry
        .texture_names
        .names
        .iter()
        .map(|name| shows_sky(name))
        .collect();
    let shows: Vec<bool> = geometry
        .geometry
        .faces
        .iter()
        .enumerate()
        .map(|(face, meta)| {
            !geometry.is_see_through(face)
                && textures.get(meta.texture_index as usize) == Some(&true)
        })
        .collect();
    if !shows.contains(&true) {
        return;
    }
    geometry.stamp_sky_ids(&shows);
    set_sky_faces(geometry, shows);
}

/// Hold `shows` as `geometry`'s sky faces, over its triangles as they are now.
/// Their ids are the caller's: [`flag_sky_faces`] stamps them, and the
/// oversize cut's sub-faces keep their parents'.
pub(crate) fn set_sky_faces(geometry: &mut GeometryResult, shows: Vec<bool>) {
    let corners: Vec<[Vec3; 3]> = geometry
        .face_index_ranges
        .iter()
        .zip(&shows)
        .filter(|&(_, &shows)| shows)
        .flat_map(|(range, _)| {
            (range.index_offset..range.index_offset + range.index_count).step_by(3)
        })
        .map(|tri| triangle_points(geometry, tri as usize))
        .collect();
    let extent = corners
        .iter()
        .flatten()
        .fold(0.0f32, |extent, corner| extent.max(corner.abs().max_element()));
    let pad = box_pad(extent);
    let triangles = corners
        .into_iter()
        .map(|corners| {
            let [a, b, c] = corners;
            let min = a.min(b).min(c).to_array();
            let max = a.max(b).max(c).to_array();
            SkyTriangle::new(corners, pad_box(min, max, pad))
        })
        .collect();
    geometry.sky = SkyFaces::new(shows, triangles);
}

/// The box query over a segment's lift: the [`RAY_EPSILON`] behind the start
/// of its `ray`, back to its receiver.
pub(super) fn lift_query(ray: &TraceRay) -> BoundedRay {
    BoundedRay::new(ray.origin(), -ray.direction(), RAY_EPSILON)
}

/// Whether a sky face stands in the lift of a sun's `ray`, so the receiver is
/// closer to the sky than the ray's start. A texel sample under a sloped
/// ceiling can be. [`end_at_sky`] takes up where this leaves off, at 0.
pub(super) fn sky_in_lift(geometry: &GeometryResult, ray: &TraceRay) -> bool {
    let Some(tree) = geometry.sky.tree() else {
        return false;
    };
    let mut crossed = false;
    for_each_offered(tree, &lift_query(ray), &mut |corners| {
        crossed = crossed || ray.hit(corners, -RAY_EPSILON, f32::MIN_POSITIVE).is_some();
    });
    crossed
}

/// The far bound of a sun's `ray`, which starts at its receiver and ran to
/// `max_distance`: just short of the nearest sky crossing, so nothing at or
/// past the sky blocks it, the sky face included. `None` when it crosses none.
pub(super) fn end_at_sky(
    geometry: &GeometryResult,
    ray: &TraceRay,
    max_distance: f32,
) -> Option<f32> {
    let tree = geometry.sky.tree()?;
    let query = ray.query(max_distance);
    let mut nearest: Option<f64> = None;
    for_each_offered(tree, &query, &mut |corners| {
        if let Some(hit) = ray.hit(corners, 0.0, max_distance)
            && nearest.is_none_or(|kept| hit.t < kept)
        {
            nearest = Some(hit.t);
            query.shrink_to(hit.t as f32);
        }
    });
    nearest.map(just_short_of)
}

/// A bound below a crossing at `t`: one `f32` under it rounded down, so the
/// hit test, which scales its bound rather than divide, reads it as below too.
pub(super) fn just_short_of(t: f64) -> f32 {
    let rounded = t as f32;
    if f64::from(rounded) > t {
        rounded.next_down().next_down()
    } else {
        rounded.next_down()
    }
}

/// A bound past a crossing at `t`: [`just_short_of`] the other way.
pub(super) fn just_past(t: f64) -> f32 {
    let rounded = t as f32;
    if f64::from(rounded) < t {
        rounded.next_up().next_up()
    } else {
        rounded.next_up()
    }
}

/// The near bound of a sun's `ray` traced from the light toward its receiver
/// `receiver_distance` along it: just past the last sky crossing, the one
/// nearest the receiver, so nothing at or before it blocks. `None` when it
/// crosses none.
pub(super) fn start_at_sky(
    geometry: &GeometryResult,
    ray: &TraceRay,
    receiver_distance: f32,
) -> Option<f32> {
    let tree = geometry.sky.tree()?;
    let query = ray.query(receiver_distance);
    let mut last: Option<f64> = None;
    for_each_offered(tree, &query, &mut |corners| {
        if let Some(hit) = ray.hit(corners, 0.0, receiver_distance)
            && last.is_none_or(|kept| hit.t > kept)
        {
            last = Some(hit.t);
        }
    });
    last.map(just_past)
}

/// Visit the corners of every sky triangle whose padded box `query` accepts.
/// The answers above take a minimum or a maximum over crossings, and each
/// crossing lies in its triangle's box, so neither depends on the order here.
fn for_each_offered(tree: &SkyTree, query: &BoundedRay, visit: &mut impl FnMut([Vec3; 3])) {
    match tree.bvh.nodes.first() {
        None => {}
        // A root that is a leaf has no stored box: test its own.
        Some(&BvhNode::Leaf { shape_index, .. }) => {
            let triangle = &tree.triangles[shape_index];
            if query.intersects_aabb(&triangle.aabb()) {
                visit(triangle.corners);
            }
        }
        Some(BvhNode::Node { .. }) => offered_below(tree, 0, query, visit),
    }
}

/// [`for_each_offered`] below a node whose box `query` entered. Recursive, so
/// no tree depth bounds it.
fn offered_below(
    tree: &SkyTree,
    node: usize,
    query: &BoundedRay,
    visit: &mut impl FnMut([Vec3; 3]),
) {
    match tree.bvh.nodes[node] {
        BvhNode::Node {
            ref child_l_aabb,
            child_l_index,
            ref child_r_aabb,
            child_r_index,
            ..
        } => {
            if query.intersects_aabb(child_l_aabb) {
                offered_below(tree, child_l_index, query, visit);
            }
            if query.intersects_aabb(child_r_aabb) {
                offered_below(tree, child_r_index, query, visit);
            }
        }
        BvhNode::Leaf { shape_index, .. } => visit(tree.triangles[shape_index].corners),
    }
}

#[cfg(test)]
#[path = "sky_tests.rs"]
mod tests;
