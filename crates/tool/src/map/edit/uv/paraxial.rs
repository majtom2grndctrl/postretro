//! Standard format's texture projection, `ParaxialUVCoordSystem` in
//! TrenchBroom 2026.2 (`lib/TbMdlLib/src/ParaxialUVCoordSystem.cpp`): the
//! axes are Quake's base pair for the axial direction the face leans on
//! most, turned by the rotation field. A transform cannot carry the axes,
//! so it recomputes rotation, scale and offset from the carried axes
//! projected back onto a base pair; that is exact for axis-aligned quarter
//! turns and approximate otherwise.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;

use super::{Attributes, uv_coords};
use crate::map::query::diff::lock::{BASE_AXES, plane_normal_index};
use crate::map::vm::{self, Mat4, Quat};

/// The face's coordinate system: its base-axis index and its turned axes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Paraxial {
    index: usize,
    pub(crate) axes: [DVec3; 2],
}

impl Paraxial {
    /// `setRotation`: the base pair for `normal`, turned by `rotation`
    /// degrees (`rotateAxes`).
    pub(crate) fn new(normal: DVec3, rotation: f32) -> Self {
        let index = plane_normal_index(normal);
        let [_, u, v] = BASE_AXES[index];
        let turn = Quat::new(vm::cross(v, u), vm::to_radians64(f64::from(rotation)));
        let correct = |axis: DVec3| {
            DVec3::new(
                vm::correct(axis.x, 0),
                vm::correct(axis.y, 0),
                vm::correct(axis.z, 0),
            )
        };
        Self {
            index,
            axes: [correct(turn.rotate(u)), correct(turn.rotate(v))],
        }
    }

    /// `normal()`: the base normal the face projects along.
    fn normal(&self) -> DVec3 {
        BASE_AXES[self.index][0]
    }
}

/// `axes(index)`'s third value: the positive axis of the projection plane.
fn projection_axis(index: usize) -> DVec3 {
    BASE_AXES[(index / 2) * 2][0]
}

/// `transform` with alignment lock on, for a face moved from `old_boundary`
/// onto a plane whose normal is `new_normal`. The texture axes, scaled, are
/// projected onto the face along the base normal, carried by `transform`,
/// and projected onto the new base plane. Rotation comes from the angle
/// between the new base `u` (or `v`, for a texture taller than wide) and
/// its carried axis, scale from the carried lengths; the offsets keep the
/// texel at `invariant` (the face's centre before the move) where it was,
/// wrapped by `size`. `None` leaves the face as it was: an axis that cannot
/// be projected onto the face. The caller has already left a face held at
/// scale 0 alone.
pub(super) fn transform(
    attributes: &mut Attributes,
    old_boundary: &vm::Plane,
    mut new_normal: DVec3,
    transform: &Mat4,
    size: [f32; 2],
    invariant: DVec3,
) -> Option<()> {
    // TrenchBroom's guard against rounding: a normal that barely moved
    // keeps the old one.
    if vm::nearly_equal(new_normal, old_boundary.normal, 0.01) {
        new_normal = old_boundary.normal;
    }
    let old = Paraxial::new(old_boundary.normal, attributes.rotation);
    let old_coords = attributes.offset_sum(uv_coords(old.axes, invariant, attributes.scale));

    let scale = attributes.scale.map(f64::from);
    let origin = transform.point(DVec3::ZERO);
    let on_boundary = |point: DVec3| old_boundary.project_along(point, old.normal());
    let boundary_origin = on_boundary(DVec3::ZERO)?;
    let u_on = on_boundary(old.axes[0] * scale[0])?;
    let v_on = on_boundary(old.axes[1] * scale[1])?;
    let carried_u = transform.point(u_on - boundary_origin) - origin;
    let carried_v = transform.point(v_on - boundary_origin) - origin;

    let prefer_u = size[0] >= size[1];
    let new_index = plane_normal_index(new_normal);
    let [_, base_u, base_v] = BASE_AXES[new_index];
    let uv_plane = vm::Plane {
        normal: projection_axis(new_index),
        distance: 0.0,
    };
    let projected_u = uv_plane.project(carried_u);
    let projected_v = uv_plane.project(carried_v);
    let unit_u = vm::normalize(projected_u);
    let unit_v = vm::normalize(projected_v);

    let signed_angle = |base: DVec3, unit: DVec3| -> f32 {
        let radians = vm::acos32(vm::dot(base, unit) as f32);
        if vm::dot(vm::cross(base, unit), uv_plane.normal) < 0.0 {
            -radians
        } else {
            radians
        }
    };
    let mut radians = if prefer_u {
        signed_angle(base_u, unit_u)
    } else {
        signed_angle(base_v, unit_v)
    };
    // TrenchBroom: "for some reason, when the texture plane normal is the Y
    // axis, we must rotate clockwise": the ±y entries of the base axes.
    if new_index / 2 == 2 {
        radians = -radians;
    }
    let rotation = vm::correct(vm::normalize_degrees(vm::to_degrees32(radians)), 4);
    let new = Paraxial::new(new_normal, rotation);

    let mut new_scale = [
        vm::correct(vm::length(projected_u) as f32, 4),
        vm::correct(vm::length(projected_v) as f32, 4),
    ];
    for (axis, unit) in [unit_u, unit_v].into_iter().enumerate() {
        if vm::dot(new.axes[axis], unit) < 0.0 {
            new_scale[axis] = -new_scale[axis];
        }
    }

    let new_coords = uv_coords(new.axes, transform.point(invariant), new_scale);
    attributes.lock_offset(old_coords, new_coords, size);
    attributes.scale = new_scale;
    attributes.rotation = rotation;
    Some(())
}
